//! Tools that take something out of a text or tidy it up.

use super::util::*;
use super::words::by_line;
use super::*;
use crate::find::{find_literal, replace_all, Matcher, Query, Template};
use crate::pipe::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use unicode_normalization::char::decompose_canonical;

pub fn tools() -> Vec<Tool> {
    const C: &str = "Clean up";
    vec![
        tool("remove-extra-spaces", "Remove extra spaces", C, "Trim lines and squeeze runs of spaces.", extra_spaces)
            .also("trim whitespace leading trailing clean collapse")
            .button("Clean up")
            .opts(vec![
                check("leading", "Spaces at the start of lines", true),
                check("trailing", "Spaces at the end of lines", true),
                choice("inside", "Between words", &[("one", "Leave one space"), ("none", "Remove all spaces"), ("keep", "Leave as is")]),
                check("ends", "Empty lines at the start and end of the text", true),
            ]),
        tool("add-spaces", "Add spaces", C, "Insert spaces after a number of characters, after certain text or after each line.", add_spaces)
            .also("insert space every characters")
            .button("Add")
            .opts(vec![
                int("every", "After every … characters", 10, 0, 1_000_000_000).help("0 turns this off."),
                text("after", "After this text", ""),
                check("line_end", "After every line", false),
                int("count", "How many spaces", 1, 1, 1000),
            ]),
        tool("remove-accents", "Remove letter accents", C, "é becomes e, ñ becomes n, ø becomes o.", accents)
            .also("diacritics umlaut latin ascii")
            .button("Remove"),
        tool("remove-characters", "Remove unwanted characters", C, "Delete any characters you choose, or whole kinds of them.", characters)
            .also("strip symbols numbers letters non-alphanumeric special diacritics delete")
            .button("Remove")
            .opts(vec![
                choice("kind", "Remove", &[
                    ("custom", "These characters"),
                    ("non-alnum", "Everything but letters and digits"),
                    ("symbols", "Basic symbols"),
                    ("accented", "Letters with accents"),
                    ("letters", "Letters A to Z"),
                    ("digits", "Digits"),
                    ("punct", "Punctuation"),
                    ("special", "Special characters"),
                ]),
                raw("list", "Characters", "").when("kind", &["custom"]),
                check("keep_space", "Keep spaces and line breaks", true).when("kind", &["non-alnum", "special"]),
            ]),
        tool("remove-punctuation", "Remove punctuation", C, "Delete commas, periods, quotes and other marks.", punctuation)
            .also("strip punctuation symbols")
            .button("Remove")
            .opts(vec![
                raw("list", "Marks to remove", "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~"),
                check("typographic", "Also curly quotes, dashes and other languages' marks", true),
            ]),
        tool("remove-vowels", "Disemvowel", C, "Remove the vowels, or any other letters.", disemvowel)
            .also("disemvowel tool vowels")
            .button("Remove")
            .opts(vec![raw("letters", "Letters to remove", "aeiou")]),
        tool("restore-vowels", "Re-emvowel", C, "Guess the full words from words without vowels.", reemvowel)
            .also("disemvowel tool restore vowels")
            .button("Restore")
            .opts(vec![check("all", "List every possible word", false)]),
        tool("remove-emojis", "Remove emojis", C, "Take out emojis, symbols or everything beyond plain ASCII.", emojis)
            .also("emoticons smileys unicode symbols")
            .button("Remove")
            .opts(vec![choice("kind", "Remove", &[
                ("emoji", "Emojis"),
                ("symbols", "Emojis and symbols"),
                ("unicode", "Everything that isn't plain ASCII"),
            ])]),
        tool("strip-html", "Strip HTML tags", C, "Keep only the text of a web page or snippet.", strip_html)
            .also("remove html tags plain text")
            .button("Strip")
            .opts(vec![
                check("clean", "Remove empty lines", true),
                check("trim", "Trim spaces around each line", true),
                check("decode", "Turn &amp;amp; and the like into characters", false),
            ]),
        tool("add-commas", "Add commas to numbers", C, "1234567 becomes 1,234,567.", commas)
            .also("thousands separator format numbers periods")
            .button("Add")
            .opts(vec![choice("style", "Style", &[("comma", "1,234,567.89"), ("period", "1.234.567,89")])]),
        tool("smart-quotes", "Smart and straight quotes", C, "Turn curly quotes into straight ones or the other way round.", quotes)
            .also("replace smart/straight quotes curly typographic")
            .button("Convert")
            .opts(vec![choice("to", "Change to", &[("straight", "Straight quotes \" '"), ("smart", "Curly quotes “ ” ‘ ’")])]),
        tool("tabs-to-spaces", "Tabs to spaces", C, "Replace tabs with a fixed number of spaces.", tabs)
            .also("convert tab indentation expand")
            .button("Convert")
            .opts(vec![
                int("width", "Spaces for each tab", 4, 0, 1000),
                check("leading", "Only at the start of lines", false),
            ]),
        tool("spaces-to-tabs", "Spaces to tabs", C, "Replace runs of spaces with tabs.", spaces)
            .also("convert indentation unexpand")
            .button("Convert")
            .opts(vec![int("width", "Spaces for each tab", 4, 1, 1000)]),
        tool("line-endings", "Convert line endings", C, "Switch between Unix, Windows and old Mac line endings.", endings)
            .also("unix dos windows crlf lf eol newline")
            .button("Convert")
            .opts(vec![choice("to", "Change to", &[("unix", "Unix (LF)"), ("dos", "Windows (CRLF)"), ("mac", "Old Mac (CR)")])]),
    ]
}

/// Horizontal white space: everything but line breaks.
fn is_hspace(c: Option<char>) -> bool {
    is_space(c) && !matches!(c, Some('\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'))
}

/// Squeeze (or remove) the runs of spaces inside a line. `before` and `after`: is there a
/// space right before or after this stretch?
fn squeeze(d: &[u8], none: bool, before: bool, after: bool, v: &mut Vec<u8>) {
    let mut run: Option<usize> = None;
    let mut p = 0;
    let flush = |s: usize, e: usize, v: &mut Vec<u8>| {
        // A run that began earlier has been dealt with there.
        if none || (s == 0 && before) {
            return;
        }
        if count_chars(&d[s..e]) == 1 && !(e == d.len() && after) {
            v.extend_from_slice(&d[s..e]);
        } else {
            v.push(b' ');
        }
    };
    while p < d.len() {
        let (c, n) = decode(&d[p..]);
        if is_hspace(c) {
            run.get_or_insert(p);
        } else {
            if let Some(s) = run.take() {
                flush(s, p, v);
            }
            v.extend_from_slice(&d[p..p + n]);
        }
        p += n;
    }
    if let Some(s) = run {
        flush(s, d.len(), v);
    }
}

fn squeeze_long(ctx: &Ctx, t: &Tree, none: bool) -> Result<Tree> {
    transform(ctx, t, Cut::Char, |b, o| {
        let end = b.off + b.data.len() as u64;
        let (l, r) = (t.read(b.off.saturating_sub(4), b.off)?, t.read(end, end + 4)?);
        let before = !l.is_empty() && is_hspace(decode_last(&l).0);
        let after = !r.is_empty() && is_hspace(decode(&r).0);
        squeeze(b.data, none, before, after, o.raw());
        Ok(())
    })
}

fn extra_spaces(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let (lead, trail, inside) = (o.bool("leading"), o.bool("trailing"), o.str("inside").to_string());
    ctx.phase("Cleaning up", t.len());
    let mut r = transform_lines(
        ctx,
        t,
        |b, o| {
            for (s, c, e) in lines(b.data) {
                let (mut x, mut y) = (s, c);
                let l = &b.data[s..c];
                let body = trim_start(l);
                let first = c - body.len();
                let last = s + trim_end(l).len();
                if lead || body.is_empty() && trail {
                    x = first;
                }
                if trail {
                    y = last.max(x);
                }
                if inside == "keep" {
                    o.keep(x, y);
                } else {
                    // Indentation that stays is not squeezed, only what is between words.
                    let (f, z) = (first.clamp(x, y), last.clamp(first.clamp(x, y), y));
                    let k = &b.data[f..z];
                    o.keep(x, f);
                    if k.windows(2).any(|w| (w[0] == b' ' || w[0] == b'\t') && (inside == "none" || w[1] == b' ' || w[1] == b'\t')) || !k.is_ascii() {
                        squeeze(k, inside == "none", false, false, o.raw());
                    } else {
                        o.keep(f, z);
                    }
                    if inside != "none" {
                        o.keep(z, y);
                    }
                }
                o.keep(c, e);
            }
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            let (f, z) = trim_range(ctx, t, a, c)?;
            let x = if lead || (f == z && trail) { f } else { a };
            let y = if trail { z.max(x) } else { c };
            if inside == "keep" {
                s.copy(t, x, y)?;
            } else {
                let (f, z) = (f.clamp(x, y), z.clamp(f.clamp(x, y), y));
                s.copy(t, x, f)?;
                let m = squeeze_long(ctx, &t.slice(f, z), inside == "none")?;
                s.copy(&m, 0, m.len())?;
                if inside != "none" {
                    s.copy(t, z, y)?;
                }
            }
            s.copy(t, c, b)
        },
    )?;
    if o.bool("ends") && !r.is_empty() {
        let (a, b) = trim_range(ctx, &r, 0, r.len())?;
        if a == b {
            r = Tree::default();
        } else {
            let a = r.rfind_nl(a, u64::MAX)?.map_or(0, |p| p + 1);
            let b = r.find_nl(b, u64::MAX)?.map_or(r.len(), |p| p + 1);
            r = r.slice(a, b);
        }
    }
    let n = t.len() - r.len();
    Ok(Output::msg(r, format!("{} removed", plural(n, "byte of white space", "bytes of white space"))))
}

/// Insert something after every `n` characters of a line.
pub fn insert_every(ctx: &Ctx, t: &Tree, n: u64, ins: &[u8]) -> Result<Tree> {
    let feed = |d: &[u8], col: &mut u64, v: &mut Vec<u8>| {
        let mut p = 0;
        while p < d.len() {
            // `col` characters are on this row already; a full row gets the text before the next one.
            if *col == n {
                v.extend_from_slice(ins);
                *col = 0;
            }
            let room = (n - *col) as usize;
            let mut e = p;
            let mut k = 0;
            if d[p..].len() > room && d[p..p + room].is_ascii() {
                e = p + room;
                k = room;
            } else {
                while e < d.len() && k < room {
                    e += 1;
                    while e < d.len() && d[e] & 0xC0 == 0x80 {
                        e += 1;
                    }
                    k += 1;
                }
            }
            v.extend_from_slice(&d[p..e]);
            *col += k as u64;
            p = e;
        }
    };
    transform_lines(
        ctx,
        t,
        |b, o| {
            let v = o.raw();
            for (s, c, e) in lines(b.data) {
                feed(&b.data[s..c], &mut 0, v);
                v.extend_from_slice(&b.data[c..e]);
            }
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            let mut col = 0;
            sub_blocks(ctx, t, a, c, Cut::Char, |_, d, _| {
                let mut v = Vec::new();
                feed(d, &mut col, &mut v);
                s.write(&v)
            })?;
            s.copy(t, c, b)
        },
    )
}

fn plain(s: Vec<u8>) -> Query {
    Query { text: String::from_utf8_lossy(&s).into(), case: true, ..Default::default() }
}

fn add_spaces(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let mut t = t[0].clone();
    let sp = vec![b' '; o.int("count") as usize];
    let after = o.text("after");
    if !after.is_empty() {
        ctx.phase("Adding spaces", t.len());
        let with = [after.clone(), sp.clone()].concat();
        t = replace_all(ctx, &t, &Matcher::new(&plain(after))?, &Template::Plain(with))?.0;
    }
    if o.int("every") > 0 {
        ctx.phase("Adding spaces", t.len());
        t = insert_every(ctx, &t, o.int("every") as u64, &sp)?;
    }
    if o.bool("line_end") {
        ctx.phase("Adding spaces", t.len());
        let src = t.clone();
        t = transform_lines(
            ctx,
            &src,
            |b, o| {
                for (s, c, e) in lines(b.data) {
                    o.keep(s, c);
                    o.push(&sp);
                    o.keep(c, e);
                }
                Ok(())
            },
            |s, _, a, b| {
                let c = giant_ends(&src, a, b)?.0;
                s.copy(&src, a, c)?;
                s.write(&sp)?;
                s.copy(&src, c, b)
            },
        )?;
    }
    Ok(Output::one(t))
}

// ----------------------------------------------------------------------- single characters

/// Remove every character `drop` says yes to. Returns how many were removed.
fn remove_where(ctx: &Ctx, t: &Tree, drop: impl Fn(char) -> bool + Sync) -> Result<Output> {
    let ascii: Vec<bool> = (0..128u8).map(|b| drop(b as char)).collect();
    let n = AtomicU64::new(0);
    ctx.phase("Removing", t.len());
    let r = transform(ctx, t, Cut::Char, |b, o| {
        let d = b.data;
        let (mut p, mut from, mut gone) = (0, 0, 0);
        while p < d.len() {
            let (hit, l) = if d[p] < 0x80 {
                (ascii[d[p] as usize], 1)
            } else {
                let (c, l) = decode(&d[p..]);
                (c.is_some_and(&drop), l)
            };
            if hit {
                o.keep(from, p);
                from = p + l;
                gone += 1;
            }
            p += l;
        }
        o.keep(from, d.len());
        n.fetch_add(gone, Relaxed);
        Ok(())
    })?;
    Ok(Output::msg(r, format!("{} removed", plural(n.into_inner(), "character", "characters"))))
}

const ASCII_PUNCT: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

fn typographic(c: char) -> bool {
    matches!(c as u32,
        0xA1 | 0xA7 | 0xAB | 0xB6 | 0xB7 | 0xBB | 0xBF | 0x2010..=0x2027 | 0x2030..=0x205E
        | 0x3001..=0x3003 | 0x3008..=0x3011 | 0x3014..=0x301F | 0x30FB
        | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFF65
        | 0x60C | 0x61B | 0x61F | 0x6D4 | 0x964 | 0x965)
}

fn characters(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let sp = o.bool("keep_space");
    let set: HashSet<char> = o.str("list").chars().collect();
    match o.str("kind") {
        "non-alnum" => remove_where(ctx, &t[0], |c| !c.is_alphanumeric() && !(sp && c.is_whitespace())),
        "symbols" => remove_where(ctx, &t[0], |c| "$+<=>^`|~@#%&*_\\/©®™°€£¥¢§¶".contains(c)),
        "accented" => remove_where(ctx, &t[0], |c| c.is_alphabetic() && unaccent(c).is_some()),
        "letters" => remove_where(ctx, &t[0], |c| c.is_ascii_alphabetic()),
        "digits" => remove_where(ctx, &t[0], |c| c.is_ascii_digit()),
        "punct" => remove_where(ctx, &t[0], |c| ASCII_PUNCT.contains(c) || typographic(c)),
        "special" => remove_where(ctx, &t[0], |c| {
            !(c.is_ascii_alphanumeric() || (sp && c.is_whitespace()))
        }),
        _ if set.is_empty() => Err(Error::Msg("Enter the characters to remove.".into())),
        _ => remove_where(ctx, &t[0], |c| set.contains(&c)),
    }
}

fn punctuation(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let set: HashSet<char> = o.str("list").chars().collect();
    let more = o.bool("typographic");
    remove_where(ctx, &t[0], |c| set.contains(&c) || (more && typographic(c)))
}

fn disemvowel(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let set: HashSet<char> = o.str("letters").chars().flat_map(|c| c.to_lowercase().chain(c.to_uppercase())).collect();
    remove_where(ctx, &t[0], |c| set.contains(&c))
}

fn reemvowel(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    static D: std::sync::OnceLock<HashMap<String, Vec<&'static str>>> = std::sync::OnceLock::new();
    let d = D.get_or_init(|| {
        let mut m: HashMap<String, Vec<&'static str>> = HashMap::new();
        for w in include_str!("../../data/words.txt").lines() {
            let k: String = w.chars().filter(|c| !"aeiou".contains(*c)).collect();
            m.entry(k).or_default().push(w);
        }
        m
    });
    let all = o.bool("all");
    ctx.phase("Restoring vowels", t[0].len());
    Ok(Output::one(transform(ctx, &t[0], Cut::Word, |b, o| {
        super::words::each_word(b.data, o.raw(), |w, v| match d.get(&w.to_ascii_lowercase()) {
            Some(l) if all && l.len() > 1 => {
                let l: Vec<_> = l.iter().take(20).copied().collect();
                v.extend_from_slice(format!("[{}]", l.join("|")).as_bytes());
            }
            Some(l) => v.extend_from_slice(l[0].as_bytes()),
            None => v.extend_from_slice(w.as_bytes()),
        });
        Ok(())
    })?))
}

/// The plain letter behind an accented Latin letter.
pub fn unaccent(c: char) -> Option<&'static str> {
    // Letters whose stroke or hook isn't a separate mark in Unicode.
    const T: &[(char, &str)] = &[
        ('đ', "d"), ('Đ', "D"), ('ø', "o"), ('Ø', "O"), ('ł', "l"), ('Ł', "L"), ('ħ', "h"), ('Ħ', "H"),
        ('ŧ', "t"), ('Ŧ', "T"), ('ı', "i"), ('ŀ', "l"), ('Ŀ', "L"), ('ð', "d"), ('Ð', "D"), ('ɨ', "i"),
        ('ƀ', "b"), ('ǥ', "g"), ('Ǥ', "G"), ('ƶ', "z"), ('Ƶ', "Z"), ('ɍ', "r"), ('Ɍ', "R"), ('ǿ', "o"), ('Ǿ', "O"),
    ];
    if (c as u32) < 0xC0 || (c as u32) > 0x1EFF {
        return None;
    }
    if let Some(x) = T.iter().find(|x| x.0 == c) {
        return Some(x.1);
    }
    let (mut base, mut marks) = (None, false);
    decompose_canonical(c, |d| {
        if matches!(d as u32, 0x300..=0x36F) {
            marks = true;
        } else {
            base = Some(d);
        }
    });
    let b = base?;
    if !marks {
        return None;
    }
    if b.is_ascii_alphabetic() {
        const L: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let i = L.find(b)?;
        return Some(&L[i..i + 1]);
    }
    match b {
        'æ' => Some("æ"),
        'Æ' => Some("Æ"),
        'ø' => Some("o"),
        'Ø' => Some("O"),
        _ => None,
    }
}

fn accents(ctx: &Ctx, _: &Opts, t: &[Tree]) -> Result<Output> {
    let n = AtomicU64::new(0);
    ctx.phase("Removing accents", t[0].len());
    let r = transform(ctx, &t[0], Cut::Char, |b, o| {
        let d = b.data;
        let (mut p, mut from, mut hits, mut latin) = (0, 0, 0, false);
        while p < d.len() {
            if d[p] < 0x80 {
                latin = d[p].is_ascii_alphabetic();
                p += 1;
                continue;
            }
            let (c, l) = decode(&d[p..]);
            if let Some(c) = c {
                // A separate accent after a Latin letter goes too.
                let rep = if latin && matches!(c as u32, 0x300..=0x36F) { Some("") } else { unaccent(c) };
                if let Some(r) = rep {
                    o.keep(from, p);
                    o.push(r.as_bytes());
                    from = p + l;
                    hits += 1;
                    latin = true;
                } else {
                    latin = false;
                }
            }
            p += l;
        }
        o.keep(from, d.len());
        n.fetch_add(hits, Relaxed);
        Ok(())
    })?;
    Ok(Output::msg(r, format!("{} removed", plural(n.into_inner(), "accent", "accents"))))
}

/// Characters that are drawn as emoji by themselves.
fn is_emoji(c: char) -> bool {
    matches!(c as u32,
        0x1F000..=0x1F0FF | 0x1F18E | 0x1F191..=0x1F19A | 0x1F1E6..=0x1F1FF | 0x1F200..=0x1F2FF
        | 0x1F300..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F7E0..=0x1F7EB | 0x1F7F0 | 0x1F900..=0x1F9FF
        | 0x1FA70..=0x1FAFF
        | 0x231A | 0x231B | 0x23E9..=0x23F3 | 0x23F8..=0x23FA | 0x25FD | 0x25FE
        | 0x2600..=0x2604 | 0x260E | 0x2611 | 0x2614 | 0x2615 | 0x2618 | 0x261D | 0x2620 | 0x2622
        | 0x2623 | 0x2626 | 0x262A | 0x262E | 0x262F | 0x2638..=0x263A | 0x2640 | 0x2642
        | 0x2648..=0x2653 | 0x265F | 0x2660 | 0x2663 | 0x2665 | 0x2666 | 0x2668 | 0x267B | 0x267E
        | 0x267F | 0x2692..=0x2697 | 0x2699 | 0x269B | 0x269C | 0x26A0 | 0x26A1 | 0x26A7 | 0x26AA
        | 0x26AB | 0x26B0 | 0x26B1 | 0x26BD | 0x26BE | 0x26C4 | 0x26C5 | 0x26C8 | 0x26CE | 0x26CF
        | 0x26D1 | 0x26D3 | 0x26D4 | 0x26E9 | 0x26EA | 0x26F0..=0x26F5 | 0x26F7..=0x26FA | 0x26FD
        | 0x2702 | 0x2705 | 0x2708..=0x270D | 0x270F | 0x2712 | 0x2714 | 0x2716 | 0x271D | 0x2721
        | 0x2728 | 0x2733 | 0x2734 | 0x2744 | 0x2747 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757
        | 0x2763 | 0x2764 | 0x2795..=0x2797 | 0x27A1 | 0x27B0 | 0x27BF | 0x2B1B | 0x2B1C | 0x2B50
        | 0x2B55 | 0x3030 | 0x303D | 0x3297 | 0x3299)
}
fn is_symbol(c: char) -> bool {
    matches!(c as u32,
        0xA6 | 0xA9 | 0xAC | 0xAE | 0xB0 | 0xB1 | 0xB6 | 0xD7 | 0xF7 | 0x2020..=0x2023 | 0x2100..=0x2BFF
        | 0x3000..=0x3004 | 0x3012 | 0x3013 | 0x3020 | 0x3030..=0x303F | 0x3200..=0x33FF
        | 0xFE00..=0xFE0F | 0x13000..=0x1345F | 0x1D000..=0x1D24F | 0x1F000..=0x1FBFF)
}

fn emojis(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let symbols = match o.str("kind") {
        "unicode" => return remove_where(ctx, &t[0], |c| !c.is_ascii()),
        k => k == "symbols",
    };
    let n = AtomicU64::new(0);
    ctx.phase("Removing emojis", t[0].len());
    // Parts that belong to the emoji before them: joiners, skin tones, variants and tags.
    let joins = |c: Option<char>| {
        c.is_some_and(|c| matches!(c as u32, 0xFE0E | 0xFE0F | 0x200D | 0x20E3 | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F))
    };
    let r = transform(ctx, &t[0], Cut::Char, |b, o| {
        let d = b.data;
        let (mut p, mut from, mut hits) = (0, 0, 0);
        while p < d.len() {
            let (c, mut l) = decode(&d[p..]);
            let next = |at: usize| if at < d.len() { decode(&d[at..]) } else { (None, 0) };
            let (n1, l1) = next(p + l);
            let hit = match c {
                Some(c) if d[p] >= 0x80 => {
                    is_emoji(c) || (symbols && is_symbol(c)) || n1 == Some('\u{FE0F}')
                }
                // Keycaps: a digit, # or * drawn as a button.
                Some('0'..='9' | '#' | '*') => {
                    n1 == Some('\u{20E3}') || (n1 == Some('\u{FE0F}') && next(p + l + l1).0 == Some('\u{20E3}'))
                }
                _ => false,
            };
            if hit {
                o.keep(from, p);
                let mut joined = false;
                loop {
                    let (c, k) = next(p + l);
                    // After a joiner the next picture belongs to the same emoji.
                    if joins(c) || (joined && c.is_some_and(|c| !c.is_ascii())) {
                        joined = c == Some('\u{200D}');
                        l += k;
                    } else {
                        break;
                    }
                }
                from = p + l;
                hits += 1;
            }
            p += l;
        }
        o.keep(from, d.len());
        n.fetch_add(hits, Relaxed);
        Ok(())
    })?;
    Ok(Output::msg(r, format!("{} removed", plural(n.into_inner(), "emoji or symbol", "emojis and symbols"))))
}

// ------------------------------------------------------------------------------------ HTML

/// Length of the tag at the start of `b`, or `None` if it is just a "<" sign.
fn tag_len(b: &[u8]) -> Option<usize> {
    if !b.get(1).is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?')) {
        return None;
    }
    if b[1] == b'/' && !b.get(2).is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    // The first character of the name was checked above; the rest of it must look like one too.
    let name = b[1..].iter().position(|c| !(c.is_ascii_alphanumeric() || matches!(c, b'/' | b'!' | b'?' | b'-' | b':' | b'[')))? + 1;
    if !matches!(b[name], b'>' | b'\n' | b'\r' | b'\t' | b' ' | b'/') {
        return None;
    }
    let mut quote = 0u8;
    let mut eq = false;
    for (i, c) in b.iter().enumerate().skip(name) {
        match c {
            _ if quote != 0 => {
                if *c == quote {
                    quote = 0;
                }
            }
            b'>' => return Some(i + 1),
            b'"' | b'\'' if eq => quote = *c,
            _ => {}
        }
        if !c.is_ascii_whitespace() {
            eq = *c == b'=';
        }
    }
    None
}

/// Text without tags, comments, scripts and styles.
pub fn strip_tags(ctx: &Ctx, t: &Tree) -> Result<Tree> {
    const LOOK: u64 = 64 << 10; // a tag longer than this is taken as text
    let mut out = Sink::new(ctx, t.len(), copy_threshold(ctx, t));
    let len = t.len();
    let step = ctx.block.max(4 * LOOK).min(4 << 20);
    let (mut pos, mut keep) = (0u64, 0u64);
    let mut w: Vec<u8> = Vec::new();
    let mut base = 0u64;
    while pos < len {
        ctx.check()?;
        let have = base + w.len() as u64;
        if pos + LOOK > have && have < len {
            base = pos;
            w = t.read(pos, (pos + step).min(len))?;
            ctx.done.store(pos, Relaxed);
        }
        let at = (pos - base) as usize;
        let Some(i) = memchr::memchr(b'<', &w[at..]) else {
            pos = base + w.len() as u64;
            continue;
        };
        if at + i > 0 && base + ((at + i) as u64) + LOOK > base + w.len() as u64 && base + (w.len() as u64) < len {
            pos = base + (at + i) as u64; // look at it again with enough text behind it
            continue;
        }
        let s = &w[at + i..];
        let sp = pos + i as u64;
        let end = if s.starts_with(b"<!--") {
            find_literal(t, sp + 4, len, b"-->")?.map(|e| e + 3)
        } else if let Some(n) = tag_len(&s[..s.len().min(LOOK as usize)]) {
            let mut e = sp + n as u64;
            let low = s[..n.min(10)].to_ascii_lowercase();
            for (open, close) in [(&b"<script"[..], "</script"), (b"<style", "</style")] {
                if low.starts_with(open) && s[n - 2] != b'/' {
                    let q = Query { text: close.into(), ..Default::default() };
                    let m = Matcher::new(&q)?;
                    if let Some((_, x)) = crate::find::search(&Ctx::with(ctx.mem, 1), t, &m, e)? {
                        e = t.find_literal_byte(x, b'>')?.map_or(len, |p| p + 1);
                    }
                }
            }
            Some(e)
        } else {
            None
        };
        match end {
            Some(e) => {
                out.copy(t, keep, sp)?;
                keep = e;
                pos = e;
            }
            None => pos = sp + 1,
        }
        if pos >= base + w.len() as u64 {
            w.clear();
            base = pos;
        }
    }
    out.copy(t, keep.min(len), len)?;
    out.finish()
}

fn strip_html(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    ctx.phase("Removing tags", t[0].len());
    let mut r = strip_tags(ctx, &t[0])?;
    if o.bool("decode") {
        r = super::codec::html_decode(ctx, &r)?;
    }
    let (clean, trim_) = (o.bool("clean"), o.bool("trim"));
    if clean {
        r = super::run(ctx, "remove-empty-lines", &json!({"trim": trim_}), &[r])?.texts.remove(0).1;
    } else if trim_ {
        let src = r.clone();
        ctx.phase("Trimming", src.len());
        r = by_line(ctx, &src, |l, v| v.extend_from_slice(trim(l)), |l| {
            let (a, b) = trim_range(ctx, l, 0, l.len())?;
            Ok(l.slice(a, b))
        })?;
    }
    Ok(Output::one(r))
}

// --------------------------------------------------------------------- numbers, quotes, tabs

/// A block with some text around it: the bytes and where the block starts and ends in them.
pub fn with_context(t: &Tree, b: &Blk, n: u64) -> Result<(Vec<u8>, usize, usize)> {
    let a = b.off.saturating_sub(n);
    let e = b.off + b.data.len() as u64;
    let mut v = t.read(a, b.off)?;
    let s = v.len();
    v.extend_from_slice(b.data);
    let z = v.len();
    v.extend(t.read(e, e + n)?);
    Ok((v, s, z))
}

fn commas(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let (sep, dec) = if o.str("style") == "period" { (b'.', b',') } else { (b',', b'.') };
    let n = AtomicU64::new(0);
    ctx.phase("Formatting numbers", t[0].len());
    let r = transform(ctx, &t[0], Cut::Word, |b, o| {
        // Numbers may run over the edges of a block, so look at the text around it.
        let (w, from, to) = with_context(&t[0], b, 4096)?;
        let (mut p, mut done, mut hits) = (from, from, 0);
        while p < to {
            if !w[p].is_ascii_digit() {
                p += 1;
                continue;
            }
            let mut s = p;
            while s > 0 && w[s - 1].is_ascii_digit() {
                s -= 1;
            }
            let e = p + w[p..].iter().position(|c| !c.is_ascii_digit()).unwrap_or(w.len() - p);
            // The part after the decimal sign stays as it is.
            let fraction = s >= 2 && w[s - 1] == dec && w[s - 2].is_ascii_digit();
            if e - s > 3 && !fraction {
                for i in p.max(s + 1)..e.min(to) {
                    if (e - i) % 3 == 0 {
                        o.keep(done - from, i - from);
                        o.push(&[sep]);
                        done = i;
                    }
                }
                hits += (s >= from) as u64;
            }
            p = e;
        }
        o.keep(done - from, to - from);
        n.fetch_add(hits, Relaxed);
        Ok(())
    })?;
    Ok(Output::msg(r, format!("{} formatted", plural(n.into_inner(), "number", "numbers"))))
}

fn quotes(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let smart = o.str("to") == "smart";
    let n = AtomicU64::new(0);
    ctx.phase("Converting quotes", t[0].len());
    let r = transform(ctx, &t[0], Cut::Char, |b, o| {
        let mut hits = 0;
        if !smart {
            let mut from = 0;
            for (x, y, c) in chars(b.data) {
                let r: &[u8] = match c {
                    Some('\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' | '\u{2035}') => b"'",
                    Some('\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' | '\u{2036}') => b"\"",
                    Some('\u{2034}') => b"'''",
                    _ => continue,
                };
                o.keep(from, x);
                o.push(r);
                from = y;
                hits += 1;
            }
            o.keep(from, b.data.len());
        } else {
            let (w, s, e) = with_context(&t[0], b, 16)?;
            let mut from = s;
            let mut p = s;
            while let Some(i) = memchr::memchr2(b'"', b'\'', &w[p..e]) {
                let q = p + i;
                let prev = if q == 0 { None } else { decode_last(&w[..q]).0 };
                let next = &w[q + 1..];
                let open = prev.is_none_or(|c| {
                    c.is_whitespace() || matches!(c, '(' | '[' | '{' | '<' | '-' | '–' | '—' | '/' | '=' | '\u{201c}' | '\u{2018}' | '"' | '\'')
                }) && next.first().is_some_and(|c| !c.is_ascii_whitespace());
                let r = if w[q] == b'"' {
                    if open { '\u{201c}' } else { '\u{201d}' }
                } else {
                    // '90s, 'tis and friends start with an apostrophe, not an opening quote.
                    let low: Vec<u8> = next.iter().take(6).map(|c| c.to_ascii_lowercase()).collect();
                    let short = next.first().is_some_and(|c| c.is_ascii_digit())
                        || ["tis", "twas", "em", "til", "cause", "bout", "round", "n"].iter().any(|x| {
                            low.starts_with(x.as_bytes()) && !low.get(x.len()).is_some_and(|c| c.is_ascii_alphanumeric())
                        });
                    if open && !short { '\u{2018}' } else { '\u{2019}' }
                };
                o.keep(from - s, q - s);
                o.push_char(r);
                hits += 1;
                from = q + 1;
                p = q + 1;
            }
            o.keep(from - s, e - s);
        }
        n.fetch_add(hits, Relaxed);
        Ok(())
    })?;
    Ok(Output::msg(r, format!("{} converted", plural(n.into_inner(), "quote", "quotes"))))
}

fn tabs(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let sp = vec![b' '; o.int("width") as usize];
    let n = AtomicU64::new(0);
    ctx.phase("Converting tabs", t[0].len());
    let r = if o.bool("leading") {
        transform_lines(
            ctx,
            &t[0],
            |b, o| {
                let mut hits = 0;
                for (s, _, e) in lines(b.data) {
                    let k = b.data[s..e].iter().position(|c| !matches!(c, b'\t' | b' ')).unwrap_or(e - s);
                    if memchr::memchr(b'\t', &b.data[s..s + k]).is_none() {
                        o.keep(s, e);
                        continue;
                    }
                    for c in &b.data[s..s + k] {
                        if *c == b'\t' {
                            hits += 1;
                            o.push(&sp);
                        } else {
                            o.push(b" ");
                        }
                    }
                    o.keep(s + k, e);
                }
                n.fetch_add(hits, Relaxed);
                Ok(())
            },
            |s, _, a, b| {
                let mut p = a;
                let mut r = reader(ctx, &t[0], a, b);
                while let Some(c) = r.next_byte()?.filter(|c| matches!(c, b'\t' | b' ')) {
                    if c == b'\t' {
                        n.fetch_add(1, Relaxed);
                        s.write(&sp)?;
                    } else {
                        s.write(b" ")?;
                    }
                    p += 1;
                }
                s.copy(&t[0], p, b)
            },
        )?
    } else {
        transform(ctx, &t[0], Cut::Char, |b, o| {
            let (mut p, mut hits) = (0, 0);
            for i in memchr::memchr_iter(b'\t', b.data) {
                o.keep(p, i);
                o.push(&sp);
                p = i + 1;
                hits += 1;
            }
            o.keep(p, b.data.len());
            n.fetch_add(hits, Relaxed);
            Ok(())
        })?
    };
    Ok(Output::msg(r, format!("{} replaced", plural(n.into_inner(), "tab", "tabs"))))
}

fn spaces(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let w = o.int("width") as u64;
    let n = AtomicU64::new(0);
    ctx.phase("Converting spaces", t[0].len());
    let flush = |run: &mut u64, v: &mut Vec<u8>| {
        n.fetch_add(*run / w, Relaxed);
        v.resize(v.len() + (*run / w) as usize, b'\t');
        v.resize(v.len() + (*run % w) as usize, b' ');
        *run = 0;
    };
    let feed = |d: &[u8], run: &mut u64, v: &mut Vec<u8>| {
        let mut p = 0;
        while p < d.len() {
            let k = d[p..].iter().position(|c| *c != b' ').unwrap_or(d.len() - p);
            *run += k as u64;
            p += k;
            if p == d.len() {
                break;
            }
            if *run > 0 {
                flush(run, v);
            }
            let k = memchr::memchr(b' ', &d[p..]).unwrap_or(d.len() - p);
            v.extend_from_slice(&d[p..p + k]);
            p += k;
        }
    };
    let r = transform_lines(
        ctx,
        &t[0],
        |b, o| {
            let v = o.raw();
            v.reserve(b.data.len());
            let mut run = 0;
            feed(b.data, &mut run, v);
            flush(&mut run, v);
            Ok(())
        },
        |s, _, a, b| {
            let mut run = 0;
            let mut v = Vec::new();
            sub_blocks(ctx, &t[0], a, b, Cut::Char, |_, d, _| {
                feed(d, &mut run, &mut v);
                s.write(&v)?;
                v.clear();
                Ok(())
            })?;
            // An endless run of spaces at the very end.
            while run >= w << 20 {
                let mut part = w << 20;
                run -= part;
                flush(&mut part, &mut v);
                s.write(&v)?;
                v.clear();
            }
            flush(&mut run, &mut v);
            s.write(&v)
        },
    )?;
    Ok(Output::msg(r, format!("{} added", plural(n.into_inner(), "tab", "tabs"))))
}

pub fn endings(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    Ok(Output::one(convert_eol(ctx, &t[0], o.str("to"))?))
}

pub fn convert_eol(ctx: &Ctx, t: &Tree, to: &str) -> Result<Tree> {
    let nl: &[u8] = match to {
        "dos" => b"\r\n",
        "mac" => b"\r",
        _ => b"\n",
    };
    ctx.phase("Converting line endings", t.len());
    // Blocks never end between "\r" and "\n".
    transform(ctx, t, Cut::Char, |b, o| {
        let d = b.data;
        let (mut p, mut from) = (0, 0);
        while let Some(i) = memchr::memchr2(b'\r', b'\n', &d[p..]) {
            let s = p + i;
            let e = if d[s] == b'\r' && d.get(s + 1) == Some(&b'\n') { s + 2 } else { s + 1 };
            if &d[s..e] != nl {
                o.keep(from, s);
                o.push(nl);
                from = e;
            }
            p = e;
        }
        o.keep(from, d.len());
        Ok(())
    })
}
