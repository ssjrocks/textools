//! Tools that swap characters for others that look or read differently.

use super::util::*;
use super::words::{by_line, reverse_all, reverse_into};
use super::*;
use crate::pipe::*;
use std::collections::HashMap;
use std::sync::OnceLock;
use unicode_normalization::char::{decompose_canonical, decompose_compatible};

pub fn tools() -> Vec<Tool> {
    const C: &str = "Letter styles";
    vec![
        tool("bold-text", "Bold text", C, "𝗕𝗼𝗹𝗱 letters that work anywhere text does.", bold)
            .also("bold text generator unicode font social media")
            .button("Convert")
            .opts(vec![check("extra", "Italic too", false)]),
        tool("italic-text", "Italic text", C, "𝘐𝘵𝘢𝘭𝘪𝘤 letters that work anywhere text does.", italic)
            .also("italic text generator unicode font slanted")
            .button("Convert")
            .opts(vec![check("extra", "Bold too", false)]),
        tool("cursive-text", "Cursive text", C, "𝒞𝓊𝓇𝓈𝒾𝓋ℯ handwriting letters.", cursive)
            .also("cursive text generator script handwriting fancy unicode font")
            .button("Convert")
            .opts(vec![check("extra", "Bold", true)]),
        tool("old-english-text", "Old English text", C, "𝔒𝔩𝔡 𝔈𝔫𝔤𝔩𝔦𝔰𝔥 blackletter letters.", fraktur)
            .also("old english text generator gothic blackletter fraktur unicode font")
            .button("Convert")
            .opts(vec![check("extra", "Bold", false)]),
        tool("upside-down-text", "Upside down text", C, "Turn text ɯop ǝpᴉsdn, and back again.", upside_down)
            .also("flip text rotate mirror")
            .button("Flip")
            .opts(vec![choice("scope", "Turn", &[
                ("all", "The whole text, as if turning the page"),
                ("lines", "Each line"),
                ("letters", "Only the letters"),
            ])]),
        tool("normalize-unicode", "Normalize Unicode text", C, "Turn bold, cursive, circled and other fancy letters back into plain ones.", normalize)
            .also("normalize unicode text plain remove fancy font")
            .button("Normalize")
            .opts(vec![check("all", "Also ligatures, fractions and other special forms", false)]),
        tool("rot13", "ROT13 and Caesar cipher", C, "Shift every letter along the alphabet.", rot)
            .also("rot13 caesar cipher shift encode decode")
            .button("Shift")
            .opts(vec![
                int("shift", "Shift letters by", 13, -25, 25).help("13 undoes itself. For other shifts, use the negative number to go back."),
                check("digits", "Shift digits too", false),
            ]),
    ]
}

/// First letters of the styled alphabets: capitals, small letters, digits.
struct Style {
    upper: u32,
    lower: u32,
    digit: u32,
    /// Letters Unicode keeps somewhere else.
    holes: &'static [(char, char)],
}

fn styled(c: char, s: &Style) -> char {
    if let Some(h) = s.holes.iter().find(|h| h.0 == c) {
        return h.1;
    }
    let x = match c {
        'A'..='Z' => s.upper + (c as u32 - 'A' as u32),
        'a'..='z' => s.lower + (c as u32 - 'a' as u32),
        '0'..='9' if s.digit != 0 => s.digit + (c as u32 - '0' as u32),
        _ => return c,
    };
    char::from_u32(x).unwrap_or(c)
}

fn style(ctx: &Ctx, t: &Tree, s: Style) -> Result<Output> {
    ctx.phase("Converting", t.len());
    let ascii: Vec<Vec<u8>> = (0..128u8).map(|b| styled(b as char, &s).to_string().into_bytes()).collect();
    Ok(Output::one(transform(ctx, t, Cut::Char, |b, o| {
        let v = o.raw();
        v.reserve(b.data.len() * 3);
        for (x, y, c) in chars(b.data) {
            match c {
                Some(c) if c.is_ascii() => v.extend_from_slice(&ascii[c as usize]),
                // Letters that already have a style get the new one instead.
                Some(c) => match math_letter(c) {
                    Some(p) => v.extend_from_slice(&ascii[p as usize]),
                    None => v.extend_from_slice(&b.data[x..y]),
                },
                None => v.extend_from_slice(&b.data[x..y]),
            }
        }
        Ok(())
    })?))
}

/// The plain character behind a mathematical letter or digit.
fn math_letter(c: char) -> Option<char> {
    if !matches!(c as u32, 0x1D400..=0x1D7FF | 0x2100..=0x214F) {
        return None;
    }
    let (mut r, mut n) = (None, 0);
    decompose_compatible(c, |d| {
        r = Some(d);
        n += 1;
    });
    r.filter(|r| n == 1 && r.is_ascii_alphanumeric())
}

fn bold(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    style(ctx, &t[0], if o.bool("extra") {
        Style { upper: 0x1D63C, lower: 0x1D656, digit: 0x1D7EC, holes: &[] }
    } else {
        Style { upper: 0x1D5D4, lower: 0x1D5EE, digit: 0x1D7EC, holes: &[] }
    })
}
fn italic(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    style(ctx, &t[0], if o.bool("extra") {
        Style { upper: 0x1D63C, lower: 0x1D656, digit: 0x1D7EC, holes: &[] }
    } else {
        Style { upper: 0x1D608, lower: 0x1D622, digit: 0, holes: &[] }
    })
}
fn cursive(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    style(ctx, &t[0], if o.bool("extra") {
        Style { upper: 0x1D4D0, lower: 0x1D4EA, digit: 0, holes: &[] }
    } else {
        Style { upper: 0x1D49C, lower: 0x1D4B6, digit: 0, holes: &[
            ('B', 'ℬ'), ('E', 'ℰ'), ('F', 'ℱ'), ('H', 'ℋ'), ('I', 'ℐ'), ('L', 'ℒ'), ('M', 'ℳ'), ('R', 'ℛ'),
            ('e', 'ℯ'), ('g', 'ℊ'), ('o', 'ℴ'),
        ] }
    })
}
fn fraktur(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    style(ctx, &t[0], if o.bool("extra") {
        Style { upper: 0x1D56C, lower: 0x1D586, digit: 0, holes: &[] }
    } else {
        Style { upper: 0x1D504, lower: 0x1D51E, digit: 0, holes: &[('C', 'ℭ'), ('H', 'ℌ'), ('I', 'ℑ'), ('R', 'ℜ'), ('Z', 'ℨ')] }
    })
}

// ---------------------------------------------------------------------------- upside down

fn flipped(c: char) -> char {
    static M: OnceLock<HashMap<char, char>> = OnceLock::new();
    let m = M.get_or_init(|| {
        // Pairs that turn into each other.
        const P: &str = "A∀ Bꓭ CƆ Dᗡ EƎ FℲ G⅁ Jſ K⋊ L⅂ MW PԀ Rᴚ T⊥ U∩ VΛ Y⅄ aɐ bq cɔ dp eǝ fɟ gƃ hɥ iᴉ jɾ kʞ mɯ nu rɹ tʇ vʌ wʍ yʎ \
                         1Ɩ 2ᄅ 3Ɛ 4ㄣ 5ϛ 69 7ㄥ .˙ ,' \"„ ?¿ !¡ () [] {} <> &⅋ _‾ ;؛ “„";
        // Look-alikes other flipping tools use, only turned back.
        const B: &str = "Gפ L˥ Bᙠ B𐐒 J΄ iı Gᗛ Rᴿ yʎ";
        let mut m = HashMap::new();
        for w in P.split(' ') {
            let mut c = w.chars();
            let (a, b) = (c.next().unwrap(), c.next().unwrap());
            m.entry(a).or_insert(b);
            m.entry(b).or_insert(a);
        }
        for w in B.split(' ') {
            let mut c = w.chars();
            let (a, b) = (c.next().unwrap(), c.next().unwrap());
            m.entry(b).or_insert(a);
        }
        m
    });
    m.get(&c).copied().unwrap_or(c)
}

fn upside_down(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    ctx.phase("Flipping", t[0].len());
    let r = transform(ctx, &t[0], Cut::Char, |b, o| {
        let v = o.raw();
        for (x, y, c) in chars(b.data) {
            match c {
                Some(c) => v.extend_from_slice(flipped(c).encode_utf8(&mut [0; 4]).as_bytes()),
                None => v.extend_from_slice(&b.data[x..y]),
            }
        }
        Ok(())
    })?;
    ctx.phase("Turning around", r.len());
    Ok(Output::one(match o.str("scope") {
        "all" => reverse_all(ctx, &r)?,
        "lines" => by_line(ctx, &r, reverse_into, |l| reverse_all(ctx, l))?,
        _ => r,
    }))
}

// ------------------------------------------------------------------------------ normalize

fn plain(c: char, all: bool, v: &mut Vec<u8>) -> bool {
    const SMALL_CAPS: &str = "ᴀaʙbᴄcᴅdᴇeꜰfɢgʜhɪiᴊjᴋkʟlᴍmɴnᴏoᴘpꞯqʀrꜱsᴛtᴜuᴠvᴡwʏyᴢz";
    let x = c as u32;
    if x < 0x80 {
        return false;
    }
    // Lines drawn through or under letters, and invisible style marks.
    if matches!(x, 0x332 | 0x333 | 0x335..=0x338 | 0x20D0..=0x20E0 | 0x20E2..=0x20F0) {
        return true;
    }
    let letter = |n: u32| (b'A' + (n % 26) as u8) as char;
    let one = match x {
        // White on black circles and squares.
        0x1F150..=0x1F169 => Some(letter(x - 0x1F150)),
        0x1F170..=0x1F189 => Some(letter(x - 0x1F170)),
        0x1F1E6..=0x1F1FF if all => Some(letter(x - 0x1F1E6)),
        0x2776..=0x277E => char::from_digit(x - 0x2776 + 1, 10),
        0x24F5..=0x24FD => char::from_digit(x - 0x24F5 + 1, 10),
        0x24FF => Some('0'),
        _ => {
            let mut it = SMALL_CAPS.chars();
            loop {
                match (it.next(), it.next()) {
                    (Some(a), Some(b)) if a == c => break Some(b),
                    (Some(_), Some(_)) => {}
                    _ => break None,
                }
            }
        }
    };
    if let Some(o) = one {
        v.extend_from_slice(o.encode_utf8(&mut [0; 4]).as_bytes());
        return true;
    }
    let fancy = matches!(x,
        0x1D400..=0x1D7FF | 0x2460..=0x24EA | 0xFF01..=0xFF5E | 0x1F100..=0x1F16C | 0x3000 | 0x1D2C..=0x1D6A
        | 0x2070..=0x209C | 0x2B0..=0x2B8 | 0x2E0..=0x2E4 | 0x2102 | 0x210A..=0x2115 | 0x2119..=0x211D
        | 0x2124 | 0x2128 | 0x212C..=0x2134 | 0x2139 | 0x2145..=0x2149 | 0x3200..=0x33FF);
    if !fancy && !all {
        return false;
    }
    let mut a = ['\0'; 32];
    let (mut n, mut same, mut i) = (0, true, 0);
    decompose_compatible(c, |d| {
        if n < 32 {
            a[n] = d;
        }
        n += 1;
    });
    decompose_canonical(c, |d| {
        same &= i < n && i < 32 && a[i] == d;
        i += 1;
    });
    if same && i == n || n > 32 {
        return false;
    }
    a[..n].iter().for_each(|d| v.extend_from_slice(d.encode_utf8(&mut [0; 4]).as_bytes()));
    true
}

fn normalize(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let all = o.bool("all");
    ctx.phase("Normalizing", t[0].len());
    Ok(Output::one(transform(ctx, &t[0], Cut::Char, |b, o| {
        let (d, mut p, mut from, mut v) = (b.data, 0, 0, Vec::new());
        while p < d.len() {
            if d[p] < 0x80 {
                p += 1;
                continue;
            }
            let (c, l) = decode(&d[p..]);
            v.clear();
            if c.is_some_and(|c| plain(c, all, &mut v)) {
                o.keep(from, p);
                o.push(&v);
                from = p + l;
            }
            p += l;
        }
        o.keep(from, d.len());
        Ok(())
    })?))
}

fn rot(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let n = o.int("shift");
    let mut m: [u8; 256] = std::array::from_fn(|i| i as u8);
    for i in 0..26 {
        let j = (i as i64 + n).rem_euclid(26) as u8;
        m[(b'a' + i) as usize] = b'a' + j;
        m[(b'A' + i) as usize] = b'A' + j;
    }
    if o.bool("digits") {
        for i in 0..10 {
            // The usual companion of ROT13 is ROT5.
            let by = if n == 13 { 5 } else { n };
            m[(b'0' + i) as usize] = b'0' + (i as i64 + by).rem_euclid(10) as u8;
        }
    }
    ctx.phase("Shifting", t[0].len());
    Ok(Output::one(transform(ctx, &t[0], Cut::Char, |b, o| {
        o.raw().extend(b.data.iter().map(|c| m[*c as usize]));
        Ok(())
    })?))
}
