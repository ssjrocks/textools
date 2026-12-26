//! Encoding and decoding: HTML, web addresses, character codes, binary, encryption.

use super::util::*;
use super::*;
use crate::pipe::*;
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;

pub fn tools() -> Vec<Tool> {
    const C: &str = "Convert";
    let dir = |a: &'static str, b: &'static str| choice("direction", "Direction", &[("encode", a), ("decode", b)]);
    vec![
        tool("html-encode", "HTML encode and decode", C, "Turn symbols into HTML entities such as &copy;, and back.", html)
            .also("html entities encode decode character reference")
            .button("Convert")
            .opts(vec![
                dir("Text to HTML", "HTML to text"),
                choice("others", "Characters without a name", &[("keep", "Leave as they are"), ("number", "Write as numbers")]).when("direction", &["encode"]),
            ]),
        tool("html-escape", "HTML escape and unescape", C, "Escape only & < > so code can be shown on a web page, and back.", escape)
            .also("html escape unescape code")
            .button("Convert")
            .opts(vec![
                dir("Escape", "Unescape"),
                check("quotes", "Quotes too", false),
            ]),
        tool("url-encode", "URL encode and decode", C, "Turn special characters into %20 and the like, and back.", url)
            .also("url encode decode percent encoding uri")
            .button("Convert")
            .opts(vec![
                dir("Encode", "Decode"),
                choice("part", "The text is", &[("value", "Part of an address (encode : / ? & too)"), ("whole", "A whole address (leave : / ? & alone)")]).when("direction", &["encode"]),
                check("plus", "Use + for spaces", false),
            ]),
        tool("character-codes", "Unicode character codes", C, "Write characters as codes for HTML, C++ or UTF-16, and back.", codes)
            .also("ascii to unicode converter hex decimal utf-16 escape code points")
            .button("Convert")
            .opts(vec![
                dir("Characters to codes", "Codes to characters"),
                choice("format", "Write as", &[
                    ("html-dec", "HTML decimal  &#90;"),
                    ("html-hex", "HTML hex  &#x5a;"),
                    ("utf16-hex", "UTF-16 hex  0x005a"),
                    ("utf16-dec", "UTF-16 decimal  90"),
                    ("c", "C/C++ source  \\u005a"),
                ]).when("direction", &["encode"]),
                check("custom", "Choose what goes around each code", false).when("direction", &["encode"]),
                text("left", "Before each code", "&#").when_on("custom"),
                text("right", "After each code", ";").when_on("custom"),
                choice("only", "Convert", &[("all", "All characters"), ("non-ascii", "Only characters beyond ASCII"), ("skip", "All but these"), ("these", "Only these")]).when("direction", &["encode"]),
                raw("chars", "Characters", "").when("only", &["skip", "these"]),
                check("breaks", "Convert line breaks too", false).when("direction", &["encode"]),
            ]),
        tool("binary-code", "Binary code translator", C, "Turn text into ones and zeros, and back.", binary)
            .also("text to binary to text bits bytes")
            .button("Convert")
            .opts(vec![
                dir("Text to binary", "Binary to text"),
                check("space", "Space between bytes", true).when("direction", &["encode"]),
            ]),
        tool("encrypt-text", "Encrypt and decrypt", C, "Protect text with a password.", encryption)
            .also("encryption generator decrypt password secret tea cipher")
            .button("Convert")
            .opts(vec![
                dir("Encrypt", "Decrypt"),
                password("password", "Password"),
                choice("method", "Method", &[("strong", "Strong (XChaCha20-Poly1305)"), ("tea", "Text Mechanic compatible (weak)")])
                    .help("Use the second one only for text from or for textmechanic.com."),
            ]),
    ]
}

fn decoding(o: &Opts) -> bool {
    o.str("direction") == "decode"
}

/// Replace single characters; `f` writes the replacement and says whether there is one.
fn map_chars(ctx: &Ctx, t: &Tree, f: impl Fn(char, &mut Vec<u8>) -> bool + Sync) -> Result<Tree> {
    let ascii: Vec<Option<Vec<u8>>> = (0..128u8)
        .map(|b| {
            let mut v = Vec::new();
            f(b as char, &mut v).then_some(v)
        })
        .collect();
    transform(ctx, t, Cut::Char, |b, o| {
        let d = b.data;
        let (mut p, mut from, mut v) = (0, 0, Vec::new());
        while p < d.len() {
            if d[p] < 0x80 {
                if let Some(r) = &ascii[d[p] as usize] {
                    o.keep(from, p);
                    o.push(r);
                    from = p + 1;
                }
                p += 1;
                continue;
            }
            let (c, l) = decode(&d[p..]);
            v.clear();
            if c.is_some_and(|c| f(c, &mut v)) {
                o.keep(from, p);
                o.push(&v);
                from = p + l;
            }
            p += l;
        }
        o.keep(from, d.len());
        Ok(())
    })
}

/// Replace codes such as `&amp;` that may lie across the edge of two blocks. `parse` looks at
/// a possible code (it starts with a byte for which `starts` is true), writes what it stands
/// for and returns its length. No code is longer than 48 bytes.
fn map_codes(
    ctx: &Ctx,
    t: &Tree,
    starts: impl Fn(u8) -> bool + Sync,
    parse: impl Fn(&[u8], &mut Vec<u8>) -> Option<usize> + Sync,
) -> Result<Tree> {
    const MAX: u64 = 48;
    transform(ctx, t, Cut::Char, |b, o| {
        let (w, s, e) = super::clean::with_context(t, b, MAX)?;
        let mut v = Vec::new();
        let mut p = s;
        // Does a code from the block before reach into this one?
        for q in 0..s {
            if starts(w[q]) {
                if let Some(n) = parse(&w[q..], &mut v) {
                    if q + n > s {
                        p = q + n;
                        break;
                    }
                }
            }
        }
        let mut from = p;
        while p < e {
            if starts(w[p]) {
                v.clear();
                if let Some(n) = parse(&w[p..], &mut v) {
                    o.keep(from - s, p - s);
                    o.push(&v);
                    p += n;
                    from = p;
                    continue;
                }
            }
            p += 1;
        }
        if from < e {
            o.keep(from - s, e - s);
        }
        Ok(())
    })
}

fn put(c: char, v: &mut Vec<u8>) {
    v.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
}

// ------------------------------------------------------------------------------------ HTML

struct Entities {
    by_name: HashMap<&'static [u8], (String, bool)>,
    by_char: HashMap<char, &'static str>,
}

fn entities() -> &'static Entities {
    static E: OnceLock<Entities> = OnceLock::new();
    E.get_or_init(|| {
        let mut e = Entities { by_name: HashMap::new(), by_char: HashMap::new() };
        for l in include_str!("../../data/entities.txt").lines() {
            let mut f = l.split(' ');
            let name = f.next().unwrap();
            let (mut s, mut old, mut best) = (String::new(), false, false);
            for x in f {
                match x {
                    "L" => old = true,
                    "*" => best = true,
                    x => s.push(char::from_u32(u32::from_str_radix(x, 16).unwrap()).unwrap()),
                }
            }
            let mut c = s.chars();
            if let (true, Some(c), None) = (best, c.next(), c.next()) {
                // Plain punctuation has names too, but nobody wants a text full of &period;
                if !c.is_ascii() || "&<>\"".contains(c) {
                    e.by_char.insert(c, name);
                }
            }
            e.by_name.insert(name.as_bytes(), (s, old));
        }
        e
    })
}

fn number(d: &[u8], hex: bool) -> Option<(u32, usize)> {
    let n = d.iter().take(10).take_while(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }).count();
    let x = u64::from_str_radix(std::str::from_utf8(&d[..n]).ok()?, if hex { 16 } else { 10 }).ok()?;
    Some((x.min(u32::MAX as u64) as u32, n))
}

/// One entity at the start of `d`, which begins with "&".
fn entity(d: &[u8], v: &mut Vec<u8>) -> Option<usize> {
    if d.get(1) == Some(&b'#') {
        let hex = matches!(d.get(2), Some(b'x' | b'X'));
        let s = if hex { 3 } else { 2 };
        let (x, n) = number(&d[s.min(d.len())..], hex)?;
        let end = s + n;
        // Codes 128 to 159 mean the Windows characters, as in browsers.
        let c = match x {
            0x80..=0x9F => encoding_rs::WINDOWS_1252.decode_without_bom_handling(&[x as u8]).0.chars().next(),
            0 => None,
            x => char::from_u32(x),
        };
        put(c.unwrap_or('\u{FFFD}'), v);
        return Some(end + usize::from(d.get(end) == Some(&b';')));
    }
    let n = d[1..].iter().take(33).take_while(|c| c.is_ascii_alphanumeric()).count();
    let (s, old) = entities().by_name.get(&d[1..1 + n])?;
    if d.get(1 + n) == Some(&b';') {
        v.extend_from_slice(s.as_bytes());
        return Some(n + 2);
    }
    if *old && d.get(1 + n) != Some(&b'=') {
        v.extend_from_slice(s.as_bytes());
        return Some(n + 1);
    }
    None
}

pub fn html_decode(ctx: &Ctx, t: &Tree) -> Result<Tree> {
    ctx.phase("Decoding", t.len());
    map_codes(ctx, t, |b| b == b'&', entity)
}

fn html(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    if decoding(o) {
        return Ok(Output::one(html_decode(ctx, &t[0])?));
    }
    let numbers = o.str("others") == "number";
    let e = entities();
    ctx.phase("Encoding", t[0].len());
    Ok(Output::one(map_chars(ctx, &t[0], |c, v| match e.by_char.get(&c) {
        _ if c == '\'' => {
            v.extend_from_slice(b"&#39;");
            true
        }
        Some(n) => {
            v.extend_from_slice(format!("&{n};").as_bytes());
            true
        }
        None if numbers && !c.is_ascii() => {
            v.extend_from_slice(format!("&#{};", c as u32).as_bytes());
            true
        }
        None => false,
    })?))
}

fn escape(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let quotes = o.bool("quotes");
    if !decoding(o) {
        ctx.phase("Escaping", t[0].len());
        return Ok(Output::one(map_chars(ctx, &t[0], |c, v| {
            v.extend_from_slice(match c {
                '&' => b"&amp;",
                '<' => b"&lt;",
                '>' => b"&gt;",
                '"' if quotes => b"&quot;",
                '\'' if quotes => b"&#39;",
                _ => return false,
            });
            true
        })?));
    }
    ctx.phase("Unescaping", t[0].len());
    Ok(Output::one(map_codes(ctx, &t[0], |b| b == b'&', |d, v| {
        let all: &[(&[u8], u8)] = &[(b"&amp;", b'&'), (b"&lt;", b'<'), (b"&gt;", b'>'), (b"&quot;", b'"'), (b"&#39;", b'\''), (b"&#039;", b'\''), (b"&apos;", b'\'')];
        let (s, c) = all[..if quotes { all.len() } else { 3 }].iter().find(|x| d.starts_with(x.0))?;
        v.push(*c);
        Some(s.len())
    })?))
}

fn url(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let plus = o.bool("plus");
    if decoding(o) {
        ctx.phase("Decoding", t[0].len());
        return Ok(Output::one(map_codes(ctx, &t[0], |b| b == b'%' || (plus && b == b'+'), |d, v| {
            if d[0] == b'+' {
                v.push(b' ');
                return Some(1);
            }
            if d.len() < 3 || !d[1].is_ascii_hexdigit() || !d[2].is_ascii_hexdigit() {
                return None;
            }
            v.push(number(&d[1..3], true)?.0 as u8);
            Some(3)
        })?));
    }
    let keep: &[u8] = if o.str("part") == "whole" { b"-_.~:/?#[]@!$&'()*+,;=%" } else { b"-_.~" };
    let safe: Vec<bool> = (0..=255u8).map(|b| b.is_ascii_alphanumeric() || keep.contains(&b) || b == b'\n' || b == b'\r').collect();
    ctx.phase("Encoding", t[0].len());
    Ok(Output::one(transform(ctx, &t[0], Cut::Char, |b, o| {
        let mut from = 0;
        for (i, c) in b.data.iter().enumerate() {
            if safe[*c as usize] {
                continue;
            }
            o.keep(from, i);
            if *c == b' ' && plus {
                o.push(b"+");
            } else {
                const H: &[u8] = b"0123456789ABCDEF";
                o.push(&[b'%', H[*c as usize >> 4], H[*c as usize & 15]]);
            }
            from = i + 1;
        }
        o.keep(from, b.data.len());
        Ok(())
    })?))
}

// ------------------------------------------------------------------------ character codes

/// `\u005a`, `\U0001F600`, `\x5a`, `U+005A`, `0x005a` and HTML numbers.
fn code(d: &[u8], v: &mut Vec<u8>) -> Option<usize> {
    let hex = |s: usize, n: usize| -> Option<u32> {
        let x = d.get(s..s + n)?;
        x.iter().all(|c| c.is_ascii_hexdigit()).then(|| u32::from_str_radix(std::str::from_utf8(x).unwrap(), 16).unwrap())
    };
    // UTF-16 writes characters beyond 65535 as two codes.
    let unit = |s: usize| -> Option<u32> {
        let p = d.get(s..s + 2)?;
        (p == b"\\u" || p == b"0x").then(|| hex(s + 2, 4)).flatten()
    };
    match d[0] {
        b'&' if d.get(1) == Some(&b'#') => {
            let start = v.len();
            let n = entity(d, v)?;
            // Two numbers for one character, as written by the UTF-16 formats.
            if v[start..] == *"\u{FFFD}".as_bytes() {
                let hexa = matches!(d.get(2), Some(b'x' | b'X'));
                let hi = number(&d[if hexa { 3 } else { 2 }..], hexa)?.0;
                let r = &d[n..];
                if (0xD800..0xDC00).contains(&hi) && r.starts_with(b"&#") {
                    let hexa = matches!(r.get(2), Some(b'x' | b'X'));
                    let (lo, k) = number(&r[if hexa { 3 } else { 2 }..], hexa)?;
                    if (0xDC00..0xE000).contains(&lo) {
                        v.truncate(start);
                        put(char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00))?, v);
                        let e = n + k + if hexa { 3 } else { 2 };
                        return Some(e + usize::from(d.get(e) == Some(&b';')));
                    }
                }
            }
            Some(n)
        }
        b'\\' if d.get(1) == Some(&b'U') => {
            put(char::from_u32(hex(2, 8)?)?, v);
            Some(10)
        }
        b'\\' if d.get(1) == Some(&b'x') => {
            put(char::from_u32(hex(2, 2)?)?, v);
            Some(4)
        }
        b'U' if d.get(1) == Some(&b'+') => {
            let n = d[2..].iter().take(6).take_while(|c| c.is_ascii_hexdigit()).count();
            if n < 4 {
                return None;
            }
            put(char::from_u32(hex(2, n)?)?, v);
            Some(2 + n)
        }
        b'\\' | b'0' => {
            let x = unit(0)?;
            if (0xD800..0xDC00).contains(&x) {
                if let Some(y @ 0xDC00..=0xDFFF) = unit(6) {
                    put(char::from_u32(0x10000 + ((x - 0xD800) << 10) + (y - 0xDC00))?, v);
                    return Some(12);
                }
            }
            put(char::from_u32(x).unwrap_or('\u{FFFD}'), v);
            Some(6)
        }
        _ => None,
    }
}

fn codes(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    if decoding(o) {
        ctx.phase("Decoding", t[0].len());
        return Ok(Output::one(map_codes(ctx, &t[0], |b| matches!(b, b'&' | b'\\' | b'U' | b'0'), code)?));
    }
    let f = o.str("format");
    let (l, r) = if o.bool("custom") {
        (o.text("left"), o.text("right"))
    } else {
        let (l, r): (&str, &str) = match f {
            "html-hex" => ("&#x", ";"),
            "utf16-hex" => ("0x", ""),
            "utf16-dec" => ("", " "),
            "c" => ("\\u", ""),
            _ => ("&#", ";"),
        };
        (l.as_bytes().to_vec(), r.as_bytes().to_vec())
    };
    let (only, set, breaks) = (o.str("only"), o.str("chars"), o.bool("breaks"));
    ctx.phase("Encoding", t[0].len());
    Ok(Output::one(map_chars(ctx, &t[0], |c, v| {
        let yes = match c {
            '\n' | '\r' => breaks,
            c => match only {
                "non-ascii" => !c.is_ascii(),
                "skip" => !set.contains(c),
                "these" => set.contains(c),
                _ => true,
            },
        };
        if !yes {
            return false;
        }
        let mut one = |s: String| {
            v.extend_from_slice(&l);
            v.extend_from_slice(s.as_bytes());
            v.extend_from_slice(&r);
        };
        match f {
            "html-dec" => one((c as u32).to_string()),
            "html-hex" => one(format!("{:x}", c as u32)),
            _ => {
                for u in c.encode_utf16(&mut [0; 2]) {
                    one(if f == "utf16-dec" { u.to_string() } else { format!("{u:04x}") });
                }
            }
        }
        true
    })?))
}

// --------------------------------------------------------------------------------- binary

/// How many of something each block holds, added up over the blocks before it.
fn running(ctx: &Ctx, t: &Tree, count: impl Fn(&[u8]) -> u64 + Sync) -> Result<Vec<u64>> {
    let mut v = vec![0];
    par_blocks(ctx, t, Cut::Char, false, || (), |_, b| Ok(count(b.data)), |_, i| {
        if let Item::Block(n) = i {
            v.push(v.last().unwrap() + n);
        }
        Ok(())
    }, |_| Ok(()))?;
    Ok(v)
}

fn binary(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    if !decoding(o) {
        let space = o.bool("space");
        ctx.phase("Converting", t.len());
        return Ok(Output::one(transform(ctx, t, Cut::Char, |b, o| {
            let v = o.raw();
            v.reserve(b.data.len() * 9);
            for (i, c) in b.data.iter().enumerate() {
                if space && (i > 0 || b.off > 0) {
                    v.push(b' ');
                }
                v.extend((0..8).rev().map(|k| b'0' + (c >> k & 1)));
            }
            Ok(())
        })?));
    }
    let bit = |c: &u8| matches!(c, b'0' | b'1');
    ctx.phase("Reading", t.len());
    let before = running(ctx, t, |d| d.iter().filter(|c| bit(c)).count() as u64)?;
    let total = *before.last().unwrap();
    if total == 0 && !t.is_empty() {
        return Err(Error::Msg("There are no ones and zeros in this text.".into()));
    }
    ctx.phase("Converting", t.len());
    let r = transform(ctx, t, Cut::Char, |b, o| {
        let v = o.raw();
        // Bits that finish a byte begun in the block before belong to that block.
        let skip = (8 - before[b.idx as usize] % 8) % 8;
        let (mut x, mut n) = (0u8, 0);
        for c in b.data.iter().filter(|c| bit(c)).skip(skip as usize) {
            x = x << 1 | (c & 1);
            n += 1;
            if n == 8 {
                v.push(x);
                n = 0;
            }
        }
        if n > 0 {
            let mut r = reader(ctx, t, b.off + b.data.len() as u64, t.len());
            while n < 8 {
                let Some(c) = r.next_byte()? else { break };
                if bit(&c) {
                    x = x << 1 | (c & 1);
                    n += 1;
                }
            }
            if n == 8 {
                v.push(x);
            }
        }
        Ok(())
    })?;
    let left = total % 8;
    Ok(Output::msg(r, if left > 0 { format!("The last {} didn't make a whole byte", plural(left, "bit", "bits")) } else { String::new() }))
}

// ----------------------------------------------------------------------------- encryption

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_put(d: &[u8], v: &mut Vec<u8>) {
    for c in d.chunks(3) {
        let x = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            v.push(if k <= c.len() { B64[(x >> (18 - 6 * k)) as usize & 63] } else { b'=' });
        }
    }
}
fn b64_get(d: &[u8]) -> Option<Vec<u8>> {
    let mut v = Vec::with_capacity(d.len() / 4 * 3);
    let d = match d {
        [r @ .., b'=', b'='] => r,
        [r @ .., b'='] => r,
        d => d,
    };
    for c in d.chunks(4) {
        if c.len() == 1 {
            return None;
        }
        let mut x = 0u32;
        for k in 0..4 {
            let b = match c.get(k) {
                Some(b) => match b {
                    b'A'..=b'Z' => b - b'A',
                    b'a'..=b'z' => b - b'a' + 26,
                    b'0'..=b'9' => b - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => return None,
                },
                None => 0,
            };
            x = x << 6 | b as u32;
        }
        v.extend_from_slice(&x.to_be_bytes()[1..c.len()]);
    }
    Some(v)
}

const HEAD: &[u8] = b"-----BEGIN TEXTOOLS ENCRYPTED TEXT-----";
const TAIL: &[u8] = b"-----END TEXTOOLS ENCRYPTED TEXT-----";
/// Base64 lines of 76 characters hold 57 bytes; a piece is a whole number of lines.
const LINE: usize = 57;
const PIECE_LINES: usize = 1024;
const PIECE: u64 = (LINE * PIECE_LINES - 16) as u64;
const PIECE_CHARS: u64 = (PIECE_LINES * 76) as u64;

fn cipher(pass: &str, salt: &[u8]) -> Result<XChaCha20Poly1305> {
    if pass.is_empty() {
        return Err(Error::Msg("Enter a password.".into()));
    }
    let mut key = [0u8; 32];
    // Slow on purpose: this is what makes guessing the password expensive.
    let p = Params::new(64 << 10, 3, 1, Some(32)).map_err(|e| Error::Msg(e.to_string()))?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, p)
        .hash_password_into(pass.as_bytes(), salt, &mut key)
        .map_err(|e| Error::Msg(e.to_string()))?;
    Ok(XChaCha20Poly1305::new(&key.into()))
}
/// Every piece has its own number, and the last one is marked, so pieces can't be swapped,
/// left out or cut off without being noticed.
fn nonce(prefix: &[u8], i: u64, last: bool) -> XNonce {
    let mut n = [0u8; 24];
    n[..19].copy_from_slice(prefix);
    n[19..23].copy_from_slice(&(i as u32).to_be_bytes());
    n[23] = last as u8;
    n.into()
}

fn encrypt(ctx: &Ctx, t: &Tree, pass: &str) -> Result<Tree> {
    let mut head = [0u8; 35];
    rand::rng().fill_bytes(&mut head);
    let c = cipher(pass, &head[..16])?;
    let n = t.len().div_ceil(PIECE).max(1);
    if n > u32::MAX as u64 {
        return Err(Error::Msg("This text is too long to encrypt in one go.".into()));
    }
    let group = (ctx.block / PIECE).max(1);
    let chunks = n.div_ceil(group);
    ctx.phase("Encrypting", chunks);
    let body = generate(ctx, chunks, t.len() / 3 * 4, |g, v| {
        for i in g * group..((g + 1) * group).min(n) {
            let d = t.read(i * PIECE, ((i + 1) * PIECE).min(t.len()))?;
            let e = c.encrypt(&nonce(&head[16..], i, i + 1 == n), &d[..]).map_err(|_| Error::Msg("Encryption failed.".into()))?;
            for l in e.chunks(LINE) {
                b64_put(l, v);
                v.push(b'\n');
            }
        }
        Ok(())
    }, &[TAIL, b"\n"].concat())?;
    let mut h = [HEAD, b"\n"].concat();
    b64_put(&head, &mut h);
    h.push(b'\n');
    Ok(Tree::from_bytes(h).concat(&body))
}

/// Keep only the characters used by base64.
fn only_b64(ctx: &Ctx, t: &Tree) -> Result<Tree> {
    transform(ctx, t, Cut::Char, |b, o| {
        o.raw().extend(b.data.iter().filter(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'=')));
        Ok(())
    })
}

fn decrypt(ctx: &Ctx, t: &Tree, pass: &str) -> Result<Tree> {
    let bad = || Error::Msg("This isn't text encrypted by Textools, or part of it is missing.".into());
    let find = |a, s| crate::find::find_literal(t, a, t.len(), s);
    let a = find(0, HEAD)?.ok_or_else(bad)? + HEAD.len() as u64;
    let b = find(a, TAIL)?.ok_or_else(bad)?;
    ctx.phase("Reading", b - a);
    let d = only_b64(ctx, &t.slice(a, b))?;
    if d.len() < 48 {
        return Err(bad());
    }
    let head = b64_get(&d.read(0, 48)?).filter(|h| h.len() == 35).ok_or_else(bad)?;
    let d = d.slice(48, d.len());
    let c = cipher(pass, &head[..16])?;
    let n = d.len().div_ceil(PIECE_CHARS).max(1);
    let group = (ctx.block / PIECE).max(1);
    let chunks = n.div_ceil(group);
    ctx.phase("Decrypting", chunks);
    generate(ctx, chunks, d.len() / 4 * 3, |g, v| {
        for i in g * group..((g + 1) * group).min(n) {
            let e = b64_get(&d.read(i * PIECE_CHARS, ((i + 1) * PIECE_CHARS).min(d.len()))?).ok_or_else(bad)?;
            let p = c.decrypt(&nonce(&head[16..], i, i + 1 == n), &e[..]).map_err(|_| {
                Error::Msg(if i == 0 { "Wrong password, or the text was changed." } else { "The text was changed or part of it is missing." }.into())
            })?;
            v.extend_from_slice(&p);
        }
        Ok(())
    }, b"")
}

// The method of textmechanic.com: JavaScript's escape(), XTEA on blocks of eight characters,
// awkward characters written as !number!, then base64.

fn tea_key(pass: &str) -> Result<[u32; 4]> {
    if pass.is_empty() {
        return Err(Error::Msg("Enter a password.".into()));
    }
    let u: Vec<u32> = pass.encode_utf16().take(16).map(|c| c as u32).collect();
    Ok(std::array::from_fn(|i| (0..4).fold(0, |a, k| a | u.get(i * 4 + k).copied().unwrap_or(0) << (8 * k))))
}
fn tea(b: &mut [u8; 8], k: &[u32; 4], back: bool) {
    let mut y = u32::from_le_bytes(b[..4].try_into().unwrap());
    let mut z = u32::from_le_bytes(b[4..].try_into().unwrap());
    const D: u32 = 0x9E3779B9;
    let mix = |x: u32, s: u32, k: u32| ((x << 4 ^ x >> 5).wrapping_add(x)) ^ s.wrapping_add(k);
    let mut s = if back { D.wrapping_mul(32) } else { 0 };
    for _ in 0..32 {
        if back {
            z = z.wrapping_sub(mix(y, s, k[(s >> 11 & 3) as usize]));
            s = s.wrapping_sub(D);
            y = y.wrapping_sub(mix(z, s, k[(s & 3) as usize]));
        } else {
            y = y.wrapping_add(mix(z, s, k[(s & 3) as usize]));
            s = s.wrapping_add(D);
            z = z.wrapping_add(mix(y, s, k[(s >> 11 & 3) as usize]));
        }
    }
    b[..4].copy_from_slice(&y.to_le_bytes());
    b[4..].copy_from_slice(&z.to_le_bytes());
}

/// Work through a text in pieces of a fixed size.
fn pieces(ctx: &Ctx, t: &Tree, unit: u64, name: &str, f: impl Fn(&[u8], &mut Vec<u8>) -> Result<()> + Sync) -> Result<Tree> {
    let step = ctx.block.div_ceil(unit) * unit;
    let chunks = t.len().div_ceil(step);
    ctx.phase(name, chunks);
    generate(ctx, chunks, t.len(), |i, v| f(&t.read(i * step, ((i + 1) * step).min(t.len()))?, v), b"")
}

fn tea_encrypt(ctx: &Ctx, t: &Tree, pass: &str) -> Result<Tree> {
    let k = tea_key(pass)?;
    ctx.phase("Preparing", t.len());
    let t = super::clean::convert_eol(ctx, t, "unix")?;
    let t = map_chars(ctx, &t, |c, v| {
        if c.is_ascii_alphanumeric() || "@*_+-./".contains(c) {
            return false;
        }
        for u in c.encode_utf16(&mut [0; 2]) {
            v.extend_from_slice(if *u < 256 { format!("%{u:02X}") } else { format!("%u{u:04X}") }.as_bytes());
        }
        true
    })?;
    let t = pieces(ctx, &t, 8, "Encrypting", |d, v| {
        for c in d.chunks(8) {
            let mut b = [0u8; 8];
            b[..c.len()].copy_from_slice(c);
            tea(&mut b, &k, false);
            for x in b {
                if matches!(x, 0 | 9..=13 | 0xA0 | b'\'' | b'"' | b'!') {
                    v.extend_from_slice(format!("!{x}!").as_bytes());
                } else {
                    v.push(x);
                }
            }
        }
        Ok(())
    })?;
    pieces(ctx, &t, 3, "Writing", |d, v| {
        b64_put(d, v);
        Ok(())
    })
}

fn tea_decrypt(ctx: &Ctx, t: &Tree, pass: &str) -> Result<Tree> {
    let k = tea_key(pass)?;
    let bad = || Error::Msg("This isn't text encrypted by Text Mechanic.".into());
    ctx.phase("Reading", t.len());
    let t = only_b64(ctx, t)?;
    let t = pieces(ctx, &t, 4, "Reading", |d, v| {
        v.extend(b64_get(d).ok_or_else(bad)?);
        Ok(())
    })?;
    // Numbers between exclamation marks: whether a block starts inside one depends on how
    // many marks came before.
    let marks = running(ctx, &t, |d| memchr::memchr_iter(b'!', d).count() as u64)?;
    if marks.last().unwrap() % 2 == 1 {
        return Err(bad());
    }
    let t = transform(ctx, &t, Cut::Char, |b, o| {
        let end = b.off + b.data.len() as u64;
        let more = t.read(end, end + 8)?;
        let d = [b.data, &more].concat();
        let v = o.raw();
        let mut p = 0;
        if marks[b.idx as usize] % 2 == 1 {
            p = memchr::memchr(b'!', &d).ok_or_else(bad)? + 1;
        }
        while p < b.data.len() {
            if d[p] != b'!' {
                v.push(d[p]);
                p += 1;
                continue;
            }
            let e = p + 1 + memchr::memchr(b'!', &d[p + 1..]).ok_or_else(bad)?;
            v.push(std::str::from_utf8(&d[p + 1..e]).ok().and_then(|s| s.parse().ok()).ok_or_else(bad)?);
            p = e + 1;
        }
        Ok(())
    })?;
    if t.len() % 8 != 0 {
        return Err(bad());
    }
    let mut t = pieces(ctx, &t, 8, "Decrypting", |d, v| {
        for c in d.chunks(8) {
            let mut b: [u8; 8] = c.try_into().unwrap();
            tea(&mut b, &k, true);
            v.extend_from_slice(&b);
        }
        Ok(())
    })?;
    while !t.is_empty() && t.byte(t.len() - 1)? == 0 {
        t = t.slice(0, t.len() - 1);
    }
    let broken = AtomicU64::new(0);
    let r = map_codes(ctx, &t, |b| b == b'%' || b >= 0x80 || b < 0x20, |d, v| {
        if d[0] != b'%' {
            broken.fetch_add(1, Relaxed);
            put(d[0] as char, v);
            return Some(1);
        }
        let unit = |s: usize| {
            (d.get(s..s + 2)? == b"%u").then(|| number(d.get(s + 2..s + 6)?, true).filter(|x| x.1 == 4)).flatten().map(|x| x.0)
        };
        if let Some(x) = unit(0) {
            if let (0xD800..=0xDBFF, Some(y @ 0xDC00..=0xDFFF)) = (x, unit(6)) {
                put(char::from_u32(0x10000 + ((x - 0xD800) << 10) + (y - 0xDC00))?, v);
                return Some(12);
            }
            put(char::from_u32(x).unwrap_or('\u{FFFD}'), v);
            return Some(6);
        }
        let (x, n) = number(d.get(1..3)?, true)?;
        if n < 2 {
            return None;
        }
        put(char::from_u32(x)?, v);
        Some(3)
    })?;
    // escape() leaves only plain characters, so anything else means a wrong password.
    if broken.into_inner() > 0 {
        return Err(Error::Msg("Wrong password, or this isn't text encrypted by Text Mechanic.".into()));
    }
    Ok(r)
}

fn encryption(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let p = o.str("password");
    let t = &t[0];
    Ok(Output::one(match (o.str("method") == "tea", decoding(o)) {
        (false, false) => encrypt(ctx, t, p)?,
        (false, true) => decrypt(ctx, t, p)?,
        (true, false) => tea_encrypt(ctx, t, p)?,
        (true, true) => tea_decrypt(ctx, t, p)?,
    }))
}
