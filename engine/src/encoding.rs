//! Text encodings: guessing them, reading them into UTF-8 and writing them back.

use crate::ctx::{Ctx, Error, Result};
use crate::pipe::*;
use crate::tools::util::chars;
use crate::tree::Tree;
use encoding_rs::{DecoderResult, EncoderResult, Encoding};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Encodings offered in the menus, most useful first.
pub const NAMES: &[&str] = &[
    "UTF-8", "UTF-16LE", "UTF-16BE", "windows-1252", "windows-1250", "windows-1251", "windows-1253", "windows-1254",
    "windows-1255", "windows-1256", "windows-1257", "windows-1258", "windows-874", "ISO-8859-2", "ISO-8859-3", "ISO-8859-4",
    "ISO-8859-5", "ISO-8859-6", "ISO-8859-7", "ISO-8859-8", "ISO-8859-10", "ISO-8859-13", "ISO-8859-14", "ISO-8859-15",
    "ISO-8859-16", "KOI8-R", "KOI8-U", "IBM866", "macintosh", "GBK", "gb18030", "Big5", "Shift_JIS", "EUC-JP", "ISO-2022-JP", "EUC-KR",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guess {
    pub name: &'static str,
    /// Bytes of the byte order mark at the start.
    pub bom: u64,
    /// The text has bytes that aren't text in any of the common encodings.
    pub binary: bool,
}

/// Look at the start and a few places further on.
pub fn guess(t: &Tree) -> Result<Guess> {
    let g = |name, bom| Ok(Guess { name, bom, binary: false });
    let head = t.read(0, 64 << 10)?;
    match head[..] {
        [0xEF, 0xBB, 0xBF, ..] => return g("UTF-8", 3),
        [0xFF, 0xFE, ..] if t.len() % 2 == 0 => return g("UTF-16LE", 2),
        [0xFE, 0xFF, ..] if t.len() % 2 == 0 => return g("UTF-16BE", 2),
        _ => {}
    }
    // UTF-16 without a mark: western text has a zero in every other byte.
    if head.len() >= 4 && t.len() % 2 == 0 {
        let zeros = |k: usize| head.iter().skip(k).step_by(2).filter(|b| **b == 0).count();
        let (even, odd, half) = (zeros(0), zeros(1), head.len() / 2);
        if odd * 10 > half * 7 && even * 20 < half {
            return g("UTF-16LE", 0);
        }
        if even * 10 > half * 7 && odd * 20 < half {
            return g("UTF-16BE", 0);
        }
    }
    let mut bad = false;
    let mut zero = false;
    for i in 0..5u64 {
        let a = char_floor(t, t.len() / 5 * i)?;
        let w = t.read(a, (a + (32 << 10)).min(t.len()))?;
        zero |= w.contains(&0);
        if let Err(e) = std::str::from_utf8(&w) {
            // A character cut off by the end of the sample is fine.
            bad |= e.error_len().is_some() || a + w.len() as u64 == t.len();
        }
    }
    Ok(Guess { name: if bad && !zero { "windows-1252" } else { "UTF-8" }, bom: 0, binary: bad && zero })
}

fn find(name: &str) -> Result<&'static Encoding> {
    Encoding::for_label(name.as_bytes()).ok_or_else(|| Error::Msg(format!("Unknown text encoding: {name}")))
}

/// Read bytes in some encoding as UTF-8.
pub fn decode(ctx: &Ctx, t: &Tree, name: &str) -> Result<Tree> {
    if name.eq_ignore_ascii_case("UTF-8") {
        return Ok(t.clone());
    }
    let e = find(name)?;
    ctx.phase(&format!("Reading {}", e.name()), t.len());
    if e == encoding_rs::UTF_16LE || e == encoding_rs::UTF_16BE {
        return utf16(ctx, t, e == encoding_rs::UTF_16BE);
    }
    if e.is_single_byte() {
        return transform(ctx, t, Cut::Char, |b, o| {
            if b.data.is_ascii() {
                o.keep(0, b.data.len());
            } else {
                o.push(e.decode_without_bom_handling(b.data).0.as_bytes());
            }
            Ok(())
        });
    }
    // Where characters begin in these can only be told by reading from the start.
    let mut s = Sink::new(ctx, t.len(), u64::MAX);
    let mut d = e.new_decoder_without_bom_handling();
    let mut p = 0;
    while p < t.len() {
        ctx.check()?;
        let w = t.read(p, p + (1 << 20))?;
        p += w.len() as u64;
        let mut out = vec![0u8; d.max_utf8_buffer_length(w.len()).unwrap_or(w.len() * 4 + 16)];
        let (_, n, m, _) = d.decode_to_utf8(&w, &mut out, p == t.len());
        debug_assert_eq!(n, w.len());
        s.write(&out[..m])?;
        ctx.add(w.len() as u64);
    }
    s.finish()
}

fn utf16(ctx: &Ctx, t: &Tree, big: bool) -> Result<Tree> {
    let step = block_size(ctx, t).div_ceil(2) * 2;
    let chunks = t.len().div_ceil(step);
    let unit = |b: &[u8]| if big { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) };
    let low = |u: u16| (0xDC00..0xE000).contains(&u);
    let high = |u: u16| (0xD800..0xDC00).contains(&u);
    ctx.phase("Reading UTF-16", chunks);
    generate(
        ctx,
        chunks,
        t.len(),
        |i, v| {
            let a = i * step;
            let from = a.saturating_sub(2);
            let w = t.read(from, a + step + 2)?;
            let mut u: Vec<u16> = w.chunks_exact(2).map(unit).collect();
            let odd = w.len() % 2 == 1;
            // A pair that lies across the edge belongs to the chunk it starts in.
            let own = ((a - from) / 2) as usize;
            let end = own + (step / 2) as usize;
            if u.len() > end && !(high(u[end - 1]) && low(u[end])) {
                u.truncate(end);
            }
            let start = if own > 0 && u.len() > own && high(u[own - 1]) && low(u[own]) { own + 1 } else { own };
            let mut b = [0; 4];
            v.reserve(u.len() * 2);
            for c in char::decode_utf16(u[start.min(u.len())..].iter().copied()) {
                v.extend_from_slice(c.unwrap_or('\u{FFFD}').encode_utf8(&mut b).as_bytes());
            }
            if odd {
                v.extend_from_slice("\u{FFFD}".as_bytes());
            }
            Ok(())
        },
        b"",
    )
}

/// Write a text in some encoding. Also returns how many characters it can't express; those
/// become question marks.
pub fn encode(ctx: &Ctx, t: &Tree, name: &str, bom: bool) -> Result<(Tree, u64)> {
    let e = find(name)?;
    let lost = AtomicU64::new(0);
    if e == encoding_rs::UTF_8 {
        let r = if bom { Tree::from_bytes(vec![0xEF, 0xBB, 0xBF]).concat(t) } else { t.clone() };
        return Ok((r, 0));
    }
    ctx.phase(&format!("Converting to {}", e.name()), t.len());
    if e == encoding_rs::UTF_16LE || e == encoding_rs::UTF_16BE {
        let big = e == encoding_rs::UTF_16BE;
        let r = transform(ctx, t, Cut::Char, |b, o| {
            let v = o.raw();
            v.reserve(b.data.len() * 2);
            for (_, _, c) in chars(b.data) {
                for u in c.unwrap_or('\u{FFFD}').encode_utf16(&mut [0; 2]) {
                    v.extend_from_slice(&if big { u.to_be_bytes() } else { u.to_le_bytes() });
                }
            }
            Ok(())
        })?;
        let mark = if !bom { vec![] } else if big { vec![0xFE, 0xFF] } else { vec![0xFF, 0xFE] };
        return Ok((Tree::from_bytes(mark).concat(&r), 0));
    }
    let r = transform(ctx, t, Cut::Char, |b, o| {
        if b.data.is_ascii() && e.is_ascii_compatible() {
            o.keep(0, b.data.len());
            return Ok(());
        }
        let v = o.raw();
        let s = String::from_utf8_lossy(b.data);
        let mut s = &s[..];
        let mut enc = e.new_encoder();
        let mut n = 0;
        loop {
            let need = enc.max_buffer_length_from_utf8_without_replacement(s.len()).unwrap_or(s.len() * 4 + 16);
            v.reserve(need);
            let (r, read) = enc.encode_from_utf8_to_vec_without_replacement(s, v, true);
            s = &s[read..];
            match r {
                EncoderResult::InputEmpty => break,
                EncoderResult::OutputFull => {}
                EncoderResult::Unmappable(_) => {
                    n += 1;
                    v.push(b'?');
                }
            }
        }
        lost.fetch_add(n, Relaxed);
        Ok(())
    })?;
    Ok((r, lost.into_inner()))
}

/// Would reading the bytes in this encoding give errors? Used to warn before converting.
pub fn fits(sample: &[u8], name: &str) -> bool {
    let Ok(e) = find(name) else { return false };
    let mut d = e.new_decoder_without_bom_handling();
    let mut out = String::with_capacity(sample.len() * 4 + 16);
    !matches!(d.decode_to_string_without_replacement(sample, &mut out, false).0, DecoderResult::Malformed(..))
}
