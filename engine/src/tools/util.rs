//! Small helpers shared by the tools.

use crate::ctx::{Ctx, Result};
use crate::order::{ByteIter, Fold, Slice, Stream};
use crate::pipe::*;
use crate::tree::Tree;
use xxhash_rust::xxh3::{xxh3_128, Xxh3};

/// Decode the character at the start of `b`. Invalid bytes give `None` with length 1.
#[inline]
pub fn decode(b: &[u8]) -> (Option<char>, usize) {
    let c = b[0];
    if c < 0x80 {
        return (Some(c as char), 1);
    }
    let n = match c {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return (None, 1),
    };
    if b.len() < n {
        return (None, 1);
    }
    match std::str::from_utf8(&b[..n]) {
        Ok(s) => (s.chars().next(), n),
        Err(_) => (None, 1),
    }
}
/// Decode the character that ends `b`.
#[inline]
pub fn decode_last(b: &[u8]) -> (Option<char>, usize) {
    for n in 1..=b.len().min(4) {
        let s = &b[b.len() - n..];
        if s[0] & 0xC0 != 0x80 {
            let (c, l) = decode(s);
            return if l == n { (c, n) } else { (None, 1) };
        }
    }
    (None, 1)
}

pub fn is_space(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_whitespace() || c == '\u{feff}')
}

/// Visit characters with their bytes. Invalid bytes come one at a time as `None`.
#[inline]
pub fn chars(b: &[u8]) -> impl Iterator<Item = (usize, usize, Option<char>)> + '_ {
    let mut p = 0;
    std::iter::from_fn(move || {
        if p >= b.len() {
            return None;
        }
        let (c, n) = decode(&b[p..]);
        p += n;
        Some((p - n, p, c))
    })
}
pub fn count_chars(b: &[u8]) -> usize {
    b.iter().filter(|c| **c & 0xC0 != 0x80).count()
}

pub fn trim_start(mut b: &[u8]) -> &[u8] {
    while !b.is_empty() {
        let (c, n) = decode(b);
        if !is_space(c) {
            break;
        }
        b = &b[n..];
    }
    b
}
pub fn trim_end(mut b: &[u8]) -> &[u8] {
    while !b.is_empty() {
        let (c, n) = decode_last(b);
        if !is_space(c) {
            break;
        }
        b = &b[..b.len() - n];
    }
    b
}
pub fn trim(b: &[u8]) -> &[u8] {
    trim_end(trim_start(b))
}
pub fn blank(b: &[u8]) -> bool {
    trim_start(b).is_empty()
}

/// Trim a range that isn't in memory.
pub fn trim_range(ctx: &Ctx, t: &Tree, mut a: u64, mut b: u64) -> Result<(u64, u64)> {
    let step = ctx.block.clamp(8, 1 << 20);
    while a < b {
        ctx.check()?;
        let e = (a + step).min(b);
        let w = t.read(a, e)?;
        let r = trim_start(&w);
        a = e - r.len() as u64;
        // A character cut in half at the edge looks like text; look again from there.
        if r.len() > 3 || e == b {
            break;
        }
        if !r.is_empty() && a + 4 <= b {
            let w = t.read(a, (a + 4).min(b))?;
            if !is_space(decode(&w).0) {
                break;
            }
        }
    }
    while a < b {
        ctx.check()?;
        let s = b.saturating_sub(step).max(a);
        let w = t.read(s, b)?;
        let r = trim_end(&w);
        b = s + r.len() as u64;
        if r.len() > 3 || s == a {
            break;
        }
        if !r.is_empty() && b >= a + 4 {
            let w = t.read(b - 4, b)?;
            if !is_space(decode_last(&w).0) {
                break;
            }
        }
    }
    Ok((a, b))
}

/// Identity of a line or word, optionally ignoring upper and lower case.
pub fn hash(b: &[u8], fold: bool, tmp: &mut Vec<u8>) -> u128 {
    if !fold {
        return xxh3_128(b);
    }
    tmp.clear();
    if b.is_ascii() {
        tmp.extend_from_slice(b);
        tmp.make_ascii_lowercase();
    } else {
        let mut f = Fold::new(Slice(b));
        while let Some(x) = f.next() {
            tmp.push(x);
        }
    }
    xxh3_128(tmp)
}
/// The same for a range that isn't in memory.
pub fn hash_range(ctx: &Ctx, t: &Tree, a: u64, b: u64, fold: bool) -> Result<u128> {
    let mut h = Xxh3::new();
    if fold {
        let mut f = Fold::new(Stream::new(t, a, b));
        let mut buf = Vec::with_capacity(64 << 10);
        while let Some(x) = f.next() {
            buf.push(x);
            if buf.len() == 64 << 10 {
                ctx.check()?;
                h.update(&buf);
                buf.clear();
            }
        }
        h.update(&buf);
    } else {
        let mut r = reader(ctx, t, a, b);
        loop {
            ctx.check()?;
            let c = r.chunk()?;
            if c.is_empty() {
                break;
            }
            h.update(c);
            let n = c.len();
            r.consume(n);
        }
    }
    Ok(h.digest128())
}

/// Put `sep` between the lines of a text instead of line breaks.
pub fn join_lines(ctx: &Ctx, t: &Tree, sep: &[u8]) -> Result<Tree> {
    if sep == b"\n" {
        return Ok(t.clone());
    }
    let len = t.len();
    transform(ctx, t, Cut::Char, |b, o| {
        let mut p = 0;
        while let Some(i) = memchr::memchr(b'\n', &b.data[p..]) {
            o.keep(p, p + i);
            if b.off + (p + i) as u64 + 1 < len {
                o.push(sep);
            }
            p += i + 1;
        }
        o.keep(p, b.data.len());
        Ok(())
    })
}

/// Separators offered by the generators and extractors.
pub const SEPARATORS: &[(&str, &str)] = &[
    ("line", "Line break"),
    ("comma", "Comma"),
    ("space", "Space"),
    ("comma-space", "Comma and space"),
    ("hyphen", "Hyphen"),
    ("custom", "Custom"),
];
pub fn separator(o: &super::Opts) -> Vec<u8> {
    match o.str("separator") {
        "comma" => b",".to_vec(),
        "space" => b" ".to_vec(),
        "comma-space" => b", ".to_vec(),
        "hyphen" => b"-".to_vec(),
        "custom" => o.text("custom_separator"),
        _ => b"\n".to_vec(),
    }
}
pub fn separator_opts() -> [super::Opt; 2] {
    [
        super::choice("separator", "Separator", SEPARATORS),
        super::text("custom_separator", "Custom separator", "; ").when("separator", &["custom"]),
    ]
}

/// Tell people before starting when a result can't possibly fit.
pub fn check_space(ctx: &Ctx, bytes: u128) -> Result<()> {
    let dir = crate::sys::temp_dir().map_err(|e| crate::ctx::io_err("Can't use the folder for temporary files", &e))?;
    let free = crate::sys::free_space(&dir).unwrap_or(u64::MAX);
    if bytes > free as u128 && bytes > (ctx.mem / 4) as u128 {
        let need = if bytes > 1 << 60 { "far too much".into() } else { crate::store::human(bytes as u64) };
        return Err(crate::Error::Msg(format!(
            "The result would be about {need}, but only {} is free on the disk for temporary files.",
            crate::store::human(free)
        )));
    }
    Ok(())
}

/// A text that ended without a line break shouldn't gain one because its last line was removed.
pub fn same_tail(input: &Tree, out: Tree) -> Result<Tree> {
    if input.is_empty() || out.is_empty() || input.byte(input.len() - 1)? == b'\n' || out.byte(out.len() - 1)? != b'\n' {
        return Ok(out);
    }
    let n = if out.len() > 1 && out.byte(out.len() - 2)? == b'\r' { 2 } else { 1 };
    Ok(out.slice(0, out.len() - n))
}
