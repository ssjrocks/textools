//! Tools that work on words and letters: find and replace, letter case, reversing, counting.

use super::util::*;
use super::*;
use crate::ext::{arrange, eol_of, How, Marks, Seen};
use crate::find::{replace_all, search, Matcher, Query, Template};
use crate::order::By;
use crate::pipe::*;
use crate::store::Spill;
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use unicode_segmentation::UnicodeSegmentation;

pub fn tools() -> Vec<Tool> {
    const C: &str = "Words and letters";
    vec![
        tool("find-replace", "Find and replace", C, "Replace text everywhere, plain or with regular expressions.", replace)
            .also("search substitute regex big file")
            .button("Replace")
            .opts(vec![
                area("find", "Find", ""),
                area("replace", "Replace with", ""),
                check("case", "Match case", false),
                check("word", "Whole words only", false),
                check("regex", "Regular expression", false)
                    .help("In the replacement, $1 is the first group and \\n a new line."),
                check("all", "Replace every match", true),
            ]),
        tool("convert-case", "Change letter case", C, "Upper case, lower case, titles, sentences, snake_case and more.", convert_case)
            .also("convert case letter case converter uppercase lowercase title case ap title sentence capitalize random camel snake kebab studly pascal")
            .button("Convert")
            .opts(vec![
                choice("style", "Style", &[
                    ("upper", "UPPERCASE"),
                    ("lower", "lowercase"),
                    ("sentence", "Sentence case"),
                    ("title", "Title Case"),
                    ("ap-title", "AP Title Case"),
                    ("words", "Every Word"),
                    ("words-lower", "eVERY wORD (first letter small)"),
                    ("sentence-lower", "first letter of sentences small"),
                    ("random", "rANdOm cAsE"),
                    ("invert", "Swap upper and lower"),
                    ("snake", "snake_case"),
                    ("kebab", "kebab-case"),
                    ("camel", "camelCase"),
                    ("studly", "StudlyCaps"),
                ]),
                check("rest", "Make the other letters small", true).when("style", &["sentence", "words"]),
                check("lines", "Every line starts a sentence", true).when("style", &["sentence", "sentence-lower"]),
            ]),
        tool("reverse-letters", "Reverse letters", C, "Write the text backwards, whole or line by line.", reverse_letters)
            .also("reverse text generator flip text backwards mirror")
            .button("Reverse")
            .opts(vec![choice("scope", "Reverse", &[("lines", "Each line"), ("all", "The whole text")])]),
        tool("reverse-words", "Reverse words", C, "Put the words in the opposite order.", reverse_words)
            .also("reverse wording flip wording word order")
            .button("Reverse")
            .opts(vec![choice("scope", "Reverse", &[("lines", "Each line"), ("all", "The whole text")])]),
        tool("reverse-word-letters", "Reverse the letters of each word", C, "Spell every word backwards and keep the word order.", reverse_word_letters)
            .also("reverse each word's lettering")
            .button("Reverse"),
        tool("remove-duplicate-words", "Remove duplicate words", C, "Keep only the first of each repeated word.", dedupe_words)
            .also("unique words repeated")
            .button("Remove duplicates")
            .opts(vec![
                choice("scope", "Compare within", &[("lines", "Each line"), ("all", "The whole text")]),
                check("case", "Case sensitive", false),
                check("punct", "Punctuation matters", false).help("Off: \"word\" and \"word,\" are the same."),
                check("remove_empty", "Remove empty lines", false),
            ]),
        tool("scramble-words", "Scramble words", C, "Mix up the letters inside each word.", scramble)
            .also("word scrambler jumble anagram")
            .button("Scramble")
            .opts(vec![check("ends", "Keep the first and last letter", false)]),
        tool("descramble-words", "Descramble words", C, "Turn scrambled letters back into common English words.", descramble)
            .also("unscramble word descrambler anagram solver")
            .button("Descramble"),
        tool("shuffle-line-parts", "Randomize strings", C, "Shuffle the letters or the parts of each line.", randomize)
            .also("string randomizer shuffle characters words random order")
            .button("Randomize")
            .opts(vec![text("delimiter", "Delimiter", "")
                .help("Leave empty to shuffle letters. Use a space to shuffle words.")]),
        tool("count-text", "Count words and characters", C, "Words, characters, sentences, paragraphs, lines and your own search.", count)
            .also("word count statistics length count characters words sentences lines letters")
            .button("Count")
            .report()
            .opts(vec![
                check("skip_html", "Don't count HTML tags", false),
                check("breaks", "Count line breaks as spaces", false),
                area("custom", "Also count this text", ""),
                check("case", "Match case for that text", false),
            ]),
        tool("word-frequency", "Word frequency", C, "List every different word with how often it occurs.", frequency)
            .also("count unique words occurrence histogram")
            .button("Count")
            .fresh()
            .opts(vec![
                check("case", "Case sensitive", false),
                choice("sort", "Sort", &[("count", "Most frequent first"), ("word", "By word")]),
            ]),
    ]
}

// ---------------------------------------------------------------------------- find/replace

fn replace(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let regex = o.bool("regex");
    let crlf = eol_of(t)?.len() == 2;
    // Line breaks typed into the fields should match the ones in the text.
    let fix = |s: &str| {
        let s = s.replace("\r\n", "\n");
        if crlf && !regex { s.replace('\n', "\r\n") } else { s }
    };
    let q = Query { text: fix(o.str("find")), regex, case: o.bool("case"), word: o.bool("word"), crlf };
    let m = Matcher::new(&q)?;
    let rep = match &m.regex {
        Some(re) if regex => Template::parse(&fix(o.str("replace")), re),
        _ => Template::Plain(fix(o.str("replace")).into_bytes()),
    };
    ctx.phase("Replacing", t.len());
    if !o.bool("all") {
        let Some((a, b)) = search(ctx, t, &m, 0)? else {
            return Ok(Output::msg(t.clone(), "Nothing found"));
        };
        // Replace just that match, with its surroundings in view for groups and anchors.
        let from = char_floor(t, a.saturating_sub(8))?;
        let w = t.slice(from, (b + 64).min(t.len())).to_vec()?;
        let mut v = Vec::new();
        rep.expand(&m, &w, (a - from) as usize, &mut v);
        return Ok(Output::msg(t.splice(a, b, &Tree::from_bytes(v)), "1 match replaced"));
    }
    let (r, n) = replace_all(ctx, t, &m, &rep)?;
    let r = if n == 0 { t.clone() } else { r };
    Ok(Output::msg(r, format!("{} replaced", plural(n, "match", "matches"))))
}

// ------------------------------------------------------------------------------ letter case

fn upper_into(c: char, v: &mut Vec<u8>) {
    let mut b = [0; 4];
    for x in c.to_uppercase() {
        v.extend_from_slice(x.encode_utf8(&mut b).as_bytes());
    }
}
fn lower_into(c: char, v: &mut Vec<u8>) {
    let mut b = [0; 4];
    for x in c.to_lowercase() {
        v.extend_from_slice(x.encode_utf8(&mut b).as_bytes());
    }
}

fn whole_case(data: &[u8], upper: bool, v: &mut Vec<u8>) {
    v.reserve(data.len() + 8);
    let mut p = 0;
    while p < data.len() {
        // Plain ASCII stretches are converted many bytes at a time.
        let n = data[p..].iter().position(|b| *b >= 0x80).unwrap_or(data.len() - p);
        let s = v.len();
        v.extend_from_slice(&data[p..p + n]);
        if upper {
            v[s..].make_ascii_uppercase();
        } else {
            v[s..].make_ascii_lowercase();
        }
        p += n;
        while p < data.len() && data[p] >= 0x80 {
            let (c, n) = decode(&data[p..]);
            match c {
                Some(c) if upper => upper_into(c, v),
                Some(c) => lower_into(c, v),
                None => v.extend_from_slice(&data[p..p + n]),
            }
            p += n;
        }
    }
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric())
}
fn is_apostrophe(c: Option<char>) -> bool {
    matches!(c, Some('\'' | '\u{2019}'))
}

/// Is the text just before `off` in the middle of a word?
fn mid_word(t: &Tree, off: u64) -> Result<bool> {
    let w = t.read(off.saturating_sub(4), off)?;
    Ok(!w.is_empty() && is_word(decode_last(&w).0))
}

/// Does a new sentence start at `off`, or will one start after the next space? Looks back over
/// spaces, quotes and brackets.
fn sentence_starts(t: &Tree, off: u64, by_line: bool) -> Result<(bool, bool)> {
    let mut e = off;
    let mut space = false;
    while e > 0 {
        let s = char_floor(t, e.saturating_sub(4096))?;
        let w = t.read(s, e)?;
        let mut b = &w[..];
        while !b.is_empty() {
            let (c, n) = decode_last(b);
            match c {
                Some('\n') if by_line => return Ok((true, false)),
                c if is_space(c) => space = true,
                Some('.' | '!' | '?' | '…') => return Ok((space, true)),
                Some('"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}') => {}
                _ => return Ok((false, false)),
            }
            b = &b[..b.len() - n];
        }
        e = s;
    }
    Ok((true, false))
}

fn sentence_case(d: &[u8], (mut start, mut ended): (bool, bool), mut mid: bool, lower_first: bool, rest: bool, by_line: bool, v: &mut Vec<u8>) {
    let mut it = chars(d).peekable();
    while let Some((a, b, c)) = it.next() {
        match c {
            Some(x) if x.is_alphanumeric() => {
                let next_word = it.peek().is_some_and(|n| is_word(n.2));
                if start && x.is_alphabetic() {
                    if lower_first { lower_into(x, v) } else { upper_into(x, v) }
                } else if rest && !lower_first {
                    // "I" stays a capital in English.
                    if (x == 'I' || x == 'i') && !mid && !next_word {
                        v.push(b'I');
                    } else {
                        lower_into(x, v);
                    }
                } else {
                    v.extend_from_slice(&d[a..b]);
                }
                start = false;
                ended = false;
                mid = true;
                continue;
            }
            Some('.' | '!' | '?' | '…') => ended = true,
            Some('\n') if by_line => start = true,
            c if is_space(c) => {
                if ended {
                    start = true;
                }
            }
            Some('"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}' | '(' | '[' | '\u{201c}' | '\u{2018}') => {}
            _ => {
                ended = false;
                if !matches!(c, Some('-' | '*' | '•' | '¿' | '¡' | '#' | '>')) {
                    start = false;
                }
            }
        }
        mid = false;
        v.extend_from_slice(&d[a..b]);
    }
}

const SMALL_AP: &[&str] = &[
    "a", "an", "and", "as", "at", "but", "by", "en", "for", "if", "in", "nor", "of", "off", "on",
    "or", "per", "so", "the", "to", "up", "via", "vs", "yet",
];
const SMALL_MORE: &[&str] = &[
    "about", "above", "across", "after", "along", "amid", "among", "around", "atop", "before",
    "behind", "below", "beneath", "beside", "between", "beyond", "down", "during", "from", "inside",
    "into", "like", "near", "onto", "over", "past", "since", "than", "through", "toward", "towards",
    "under", "until", "unto", "upon", "with", "within", "without",
];

/// What has to be remembered about a line of a title that arrives in several parts.
struct Title {
    ap: bool,
    /// No word has been written yet.
    first: bool,
    /// The part before ended in the middle of a word.
    mid: bool,
    /// The gap since the last word: did a sentence end in it, and its last byte.
    ended: bool,
    last: Option<u8>,
}
impl Title {
    fn new(ap: bool) -> Self {
        Title { ap, first: true, mid: false, ended: false, last: None }
    }
    /// `end` is where the last word of the whole line ends, `None` if that is the last one here.
    fn part(&mut self, l: &[u8], end: Option<usize>, v: &mut Vec<u8>) {
        // Find the words first, so the last one can be told apart.
        let mut words: Vec<(usize, usize)> = Vec::new();
        let mut open: Option<usize> = None;
        let mut it = chars(l).peekable();
        while let Some((a, _, c)) = it.next() {
            let inside = is_word(c)
                || (open.is_some() && is_apostrophe(c) && it.peek().is_some_and(|n| is_word(n.2)));
            match (inside, open) {
                (true, None) => open = Some(a),
                (false, Some(s)) => {
                    words.push((s, a));
                    open = None;
                }
                _ => {}
            }
        }
        if let Some(s) = open {
            words.push((s, l.len()));
        }
        let end = end.unwrap_or_else(|| words.last().map_or(0, |w| w.1));
        let mut p = 0;
        for &(a, b) in &words {
            self.gap(&l[p..a]);
            v.extend_from_slice(&l[p..a]);
            // After a colon or the end of a sentence a new title starts.
            let restart = self.ended && self.last.is_some_and(|c| !c.is_ascii_punctuation() || c == b'"');
            let mut low = Vec::with_capacity(b - a);
            whole_case(&l[a..b], false, &mut low);
            let s = std::str::from_utf8(&low).unwrap_or("");
            let small = SMALL_AP.contains(&s) || (!self.ap && SMALL_MORE.contains(&s));
            if (self.mid && a == 0) || (small && !self.first && b != end && !restart) {
                v.extend_from_slice(&low);
            } else {
                let (c, n) = decode(&low);
                match c {
                    Some(c) => upper_into(c, v),
                    None => v.extend_from_slice(&low[..n]),
                }
                v.extend_from_slice(&low[n..]);
            }
            self.first = false;
            self.ended = false;
            self.last = None;
            p = b;
        }
        self.gap(&l[p..]);
        v.extend_from_slice(&l[p..]);
        self.mid = open.is_some();
    }
    fn gap(&mut self, g: &[u8]) {
        self.ended |= g.iter().any(|c| matches!(c, b':' | b'.' | b'!' | b'?'));
        self.last = g.last().copied().or(self.last);
    }
}

/// Where the last word before `b` ends.
fn last_word_end(ctx: &Ctx, t: &Tree, a: u64, mut b: u64) -> Result<u64> {
    while b > a {
        ctx.check()?;
        let s = char_floor(t, b.saturating_sub(ctx.block.min(1 << 20)).max(a))?;
        let s = if s < b { s } else { a };
        let w = t.read(s, b)?;
        if let Some((_, e, _)) = chars(&w).filter(|c| is_word(c.2)).last() {
            return Ok(s + e as u64);
        }
        b = s;
    }
    Ok(a)
}

/// Program-style names. `any`: the line already has a word before this part.
fn ident_line(l: &[u8], style: &str, any: &mut bool, mut mid: bool, v: &mut Vec<u8>) {
    let mut prev: Option<char> = None;
    let mut it = chars(l).peekable();
    while let Some((_, _, c)) = it.next() {
        let Some(c) = c else { continue };
        if !c.is_alphanumeric() {
            if !is_apostrophe(Some(c)) {
                mid = false;
            }
            prev = None;
            continue;
        }
        // "helloWorld" and "HTMLPage" contain two words each.
        let hump = c.is_uppercase()
            && prev.is_some_and(|p| {
                p.is_lowercase()
                    || p.is_numeric()
                    || (p.is_uppercase() && it.peek().is_some_and(|n| n.2.is_some_and(|c| c.is_lowercase())))
            });
        let new = !mid || hump;
        if new && *any {
            match style {
                "snake" => v.push(b'_'),
                "kebab" => v.push(b'-'),
                _ => {}
            }
        }
        if new && (style == "studly" || (style == "camel" && *any)) {
            upper_into(c, v);
        } else {
            lower_into(c, v);
        }
        *any = true;
        mid = true;
        prev = Some(c);
    }
}

fn convert_case(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let style = o.str("style").to_string();
    let (rest, by_line) = (o.bool("rest"), o.bool("lines"));
    ctx.phase("Changing case", t.len());
    let r = match style.as_str() {
        "upper" | "lower" => {
            transform(ctx, t, Cut::Char, |b, o| {
                whole_case(b.data, style == "upper", o.raw());
                Ok(())
            })?
        }
        "random" | "invert" => transform(ctx, t, Cut::Char, |b, o| {
            let mut rng = StdRng::from_os_rng();
            let v = o.raw();
            for (x, y, c) in chars(b.data) {
                match c {
                    Some(c) if c.is_alphabetic() => {
                        let up = if style == "random" { rng.random() } else { c.is_lowercase() };
                        if up { upper_into(c, v) } else { lower_into(c, v) }
                    }
                    _ => v.extend_from_slice(&b.data[x..y]),
                }
            }
            Ok(())
        })?,
        "sentence" | "sentence-lower" => transform(ctx, t, Cut::Word, |b, o| {
            let start = sentence_starts(t, b.off, by_line)?;
            sentence_case(b.data, start, mid_word(t, b.off)?, style == "sentence-lower", rest, by_line, o.raw());
            Ok(())
        })?,
        "words" | "words-lower" => transform(ctx, t, Cut::Word, |b, o| {
            let v = o.raw();
            let mut mid = mid_word(t, b.off)?;
            for (x, y, c) in chars(b.data) {
                match c {
                    Some(c) if c.is_alphanumeric() => {
                        match (mid, style.as_str()) {
                            (false, "words") => upper_into(c, v),
                            (false, _) => lower_into(c, v),
                            (true, "words") if rest => lower_into(c, v),
                            _ => v.extend_from_slice(&b.data[x..y]),
                        }
                        mid = true;
                    }
                    c => {
                        mid = mid && is_apostrophe(c);
                        v.extend_from_slice(&b.data[x..y]);
                    }
                }
            }
            Ok(())
        })?,
        "title" | "ap-title" => {
            let ap = style == "ap-title";
            transform_lines(
                ctx,
                t,
                |b, o| {
                    let v = o.raw();
                    for (s, c, e) in lines(b.data) {
                        Title::new(ap).part(&b.data[s..c], None, v);
                        v.extend_from_slice(&b.data[c..e]);
                    }
                    Ok(())
                },
                |s, _, a, b| {
                    let end = last_word_end(ctx, t, a, b)?;
                    let mut line = Title::new(ap);
                    sub_blocks(ctx, t, a, b, Cut::Word, |off, d, _| {
                        let mut v = Vec::new();
                        line.part(d, Some(end.saturating_sub(off) as usize), &mut v);
                        s.write(&v)
                    })
                },
            )?
        }
        _ => transform_lines(
            ctx,
            t,
            |b, o| {
                let v = o.raw();
                for (s, c, e) in lines(b.data) {
                    ident_line(&b.data[s..c], &style, &mut false, false, v);
                    v.extend_from_slice(&b.data[c..e]);
                }
                Ok(())
            },
            |s, _, a, b| {
                let c = giant_ends(t, a, b)?.0;
                let mut any = false;
                sub_blocks(ctx, t, a, c, Cut::Word, |off, d, _| {
                    let mut v = Vec::new();
                    let mid = off > a && mid_word(t, off)?;
                    ident_line(d, &style, &mut any, mid, &mut v);
                    s.write(&v)
                })?;
                s.copy(t, c, b)
            },
        )?,
    };
    Ok(Output::one(r))
}

// -------------------------------------------------------------------------------- reversing

/// Append `d` backwards. Accents and joined emoji stay attached to their letters.
pub fn reverse_into(d: &[u8], v: &mut Vec<u8>) {
    if d.is_ascii() {
        let s = v.len();
        v.extend(d.iter().rev());
        // "\r\n" came out as "\n\r".
        let r = &mut v[s..];
        for i in memchr::memchr_iter(b'\r', d) {
            if d.get(i + 1) == Some(&b'\n') {
                let k = d.len() - 2 - i;
                r[k] = b'\r';
                r[k + 1] = b'\n';
            }
        }
        return;
    }
    let parts: Vec<_> = d.utf8_chunks().collect();
    for c in parts.iter().rev() {
        v.extend(c.invalid().iter().rev());
        for g in c.valid().graphemes(true).rev() {
            v.extend_from_slice(g.as_bytes());
        }
    }
}

pub fn reverse_all(ctx: &Ctx, t: &Tree) -> Result<Tree> {
    Ok(transform_n(
        ctx,
        t,
        Cut::Char,
        true,
        1,
        |b, o| {
            reverse_into(b.data, o[0].raw());
            Ok(())
        },
        |_, _, _, _| unreachable!(),
    )?
    .pop()
    .unwrap())
}

/// Apply `f` to every line, and `whole` to the text of lines too long for memory.
pub fn by_line(
    ctx: &Ctx,
    t: &Tree,
    f: impl Fn(&[u8], &mut Vec<u8>) + Sync,
    whole: impl Fn(&Tree) -> Result<Tree> + Send + Sync,
) -> Result<Tree> {
    transform_lines(
        ctx,
        t,
        |b, o| {
            let v = o.raw();
            v.reserve(b.data.len());
            for (s, c, e) in lines(b.data) {
                f(&b.data[s..c], v);
                v.extend_from_slice(&b.data[c..e]);
            }
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            let r = whole(&t.slice(a, c))?;
            s.copy(&r, 0, r.len())?;
            s.copy(t, c, b)
        },
    )
}

fn reverse_letters(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    ctx.phase("Reversing", t[0].len());
    Ok(Output::one(if o.str("scope") == "all" {
        reverse_all(ctx, &t[0])?
    } else {
        by_line(ctx, &t[0], reverse_into, |l| reverse_all(ctx, l))?
    }))
}

fn reverse_words_into(d: &[u8], v: &mut Vec<u8>) {
    let mut e = d.len();
    while e > 0 {
        let ws = d[e - 1].is_ascii_whitespace();
        // Runs of white space move unchanged, which also keeps "\r\n" together.
        let s = d[..e].iter().rposition(|b| b.is_ascii_whitespace() != ws).map_or(0, |i| i + 1);
        v.extend_from_slice(&d[s..e]);
        e = s;
    }
}

fn reverse_words_all(ctx: &Ctx, t: &Tree) -> Result<Tree> {
    Ok(transform_n(
        ctx,
        t,
        Cut::Token,
        true,
        1,
        |b, o| {
            reverse_words_into(b.data, o[0].raw());
            Ok(())
        },
        |s, _, a, b| {
            // One endless word followed by white space (or the other way round at the start).
            let m = word_end(ctx, t, a, b)?;
            s[0].copy(t, m, b)?;
            s[0].copy(t, a, m)
        },
    )?
    .pop()
    .unwrap())
}

/// Where the first run (of word or space bytes) in `[a, b)` ends.
pub fn word_end(ctx: &Ctx, t: &Tree, a: u64, b: u64) -> Result<u64> {
    let ws = t.byte(a)?.is_ascii_whitespace();
    let mut r = reader(ctx, t, a, b);
    loop {
        ctx.check()?;
        let at = r.offset();
        let c = r.chunk()?;
        if c.is_empty() {
            return Ok(b);
        }
        if let Some(i) = c.iter().position(|x| x.is_ascii_whitespace() != ws) {
            return Ok(at + i as u64);
        }
        let n = c.len();
        r.consume(n);
    }
}

fn reverse_words(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    ctx.phase("Reversing", t[0].len());
    Ok(Output::one(if o.str("scope") == "all" {
        reverse_words_all(ctx, &t[0])?
    } else {
        by_line(ctx, &t[0], reverse_words_into, |l| reverse_words_all(ctx, l))?
    }))
}

/// Call `f` for each run of letters and digits; everything else is copied.
pub fn each_word(d: &[u8], v: &mut Vec<u8>, mut f: impl FnMut(&str, &mut Vec<u8>)) {
    let mark = |c: char| {
        matches!(c as u32, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
    };
    let mut open: Option<usize> = None;
    for (a, b, c) in chars(d) {
        if is_word(c) || (open.is_some() && c.is_some_and(mark)) {
            open.get_or_insert(a);
            continue;
        }
        if let Some(s) = open.take() {
            f(std::str::from_utf8(&d[s..a]).unwrap_or(""), v);
        }
        v.extend_from_slice(&d[a..b]);
    }
    if let Some(s) = open {
        f(std::str::from_utf8(&d[s..]).unwrap_or(""), v);
    }
}

fn reverse_word_letters(ctx: &Ctx, _: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    ctx.phase("Reversing", t.len());
    let one = |d: &[u8], v: &mut Vec<u8>| each_word(d, v, |w, v| reverse_into(w.as_bytes(), v));
    Ok(Output::one(
        transform_n(
            ctx,
            t,
            Cut::Token,
            false,
            1,
            |b, o| {
                one(b.data, o[0].raw());
                Ok(())
            },
            |s, _, a, b| {
                // An endless "word" may still hold punctuation: reverse the stretches between.
                let mut open: Option<u64> = None;
                let flush = |s: &mut Sink, a: u64, b: u64| -> Result<()> {
                    let r = reverse_all(ctx, &t.slice(a, b))?;
                    s.copy(&r, 0, r.len())
                };
                sub_blocks(ctx, t, a, b, Cut::Char, |off, d, _| {
                    for (x, y, c) in chars(d) {
                        if is_word(c) {
                            open.get_or_insert(off + x as u64);
                        } else {
                            if let Some(p) = open.take() {
                                flush(&mut s[0], p, off + x as u64)?;
                            }
                            s[0].write(&d[x..y])?;
                        }
                    }
                    Ok(())
                })?;
                if let Some(p) = open {
                    flush(&mut s[0], p, b)?;
                }
                Ok(())
            },
        )?
        .pop()
        .unwrap(),
    ))
}

// --------------------------------------------------------------------------- shuffled words

fn scramble(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let ends = o.bool("ends");
    ctx.phase("Scrambling", t[0].len());
    Ok(Output::one(transform(ctx, &t[0], Cut::Word, |b, o| {
        let mut rng = StdRng::from_os_rng();
        each_word(b.data, o.raw(), |w, v| {
            let mut c: Vec<char> = w.chars().collect();
            let capital = c[0].is_uppercase() && c[1..].iter().any(|c| c.is_lowercase());
            let k = usize::from(ends).min(c.len() / 2);
            let n = c.len();
            let mid = &mut c[k..n - k];
            let before = mid.to_vec();
            for _ in 0..4 {
                mid.shuffle(&mut rng);
                if mid != before {
                    break;
                }
            }
            for (i, c) in c.into_iter().enumerate() {
                match (capital, i) {
                    (true, 0) => upper_into(c, v),
                    (true, _) => lower_into(c, v),
                    _ => v.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
                }
            }
        });
        Ok(())
    })?))
}

fn descramble(ctx: &Ctx, _: &Opts, t: &[Tree]) -> Result<Output> {
    static D: std::sync::OnceLock<HashMap<Vec<u8>, &'static str>> = std::sync::OnceLock::new();
    let d = D.get_or_init(|| {
        let mut m = HashMap::new();
        // Most common words come first in the list, so they win.
        for w in include_str!("../../data/words.txt").lines() {
            let mut k = w.as_bytes().to_vec();
            k.sort_unstable();
            m.entry(k).or_insert(w);
        }
        m
    });
    ctx.phase("Descrambling", t[0].len());
    let (hit, all) = (AtomicU64::new(0), AtomicU64::new(0));
    let r = transform(ctx, &t[0], Cut::Word, |b, o| {
        each_word(b.data, o.raw(), |w, v| {
            if !w.bytes().all(|b| b.is_ascii_alphabetic()) {
                return v.extend_from_slice(w.as_bytes());
            }
            all.fetch_add(1, Relaxed);
            let mut k = w.to_ascii_lowercase().into_bytes();
            k.sort_unstable();
            match d.get(&k) {
                Some(x) => {
                    hit.fetch_add(1, Relaxed);
                    v.extend_from_slice(x.as_bytes())
                }
                None => v.extend_from_slice(w.as_bytes()),
            }
        });
        Ok(())
    })?;
    Ok(Output::msg(
        r,
        format!("Recognised {} of {}", group(hit.into_inner()), plural(all.into_inner(), "word", "words")),
    ))
}

fn randomize(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let delim = o.text("delimiter");
    if delim.contains(&b'\n') {
        return Err(Error::Msg("The delimiter can't be a line break. Use Sort lines to shuffle lines.".into()));
    }
    ctx.phase("Shuffling", t[0].len());
    let one = |l: &[u8], v: &mut Vec<u8>| {
        let mut rng = rand::rng();
        let mut p: Vec<&[u8]> = if delim.is_empty() {
            chars(l).map(|(a, b, _)| &l[a..b]).collect()
        } else {
            split(l, &delim).collect()
        };
        p.shuffle(&mut rng);
        for (i, x) in p.iter().enumerate() {
            if i > 0 {
                v.extend_from_slice(&delim);
            }
            v.extend_from_slice(x);
        }
    };
    Ok(Output::one(by_line(ctx, &t[0], one, |l| {
        // Give every part its own line, shuffle the lines, and put the parts back together.
        let parts = if delim.is_empty() {
            transform(ctx, l, Cut::Char, |b, o| {
                let v = o.raw();
                for (x, y, _) in chars(b.data) {
                    v.extend_from_slice(&b.data[x..y]);
                    v.push(b'\n');
                }
                Ok(())
            })?
        } else {
            let q = Query { text: String::from_utf8_lossy(&delim).into(), case: true, ..Default::default() };
            replace_all(ctx, l, &Matcher::new(&q)?, &Template::Plain(b"\n".to_vec()))?.0
        };
        let s = arrange(ctx, &parts, &How::Shuffled)?;
        transform(ctx, &s, Cut::Char, |b, o| {
            let mut p = 0;
            while let Some(i) = memchr::memchr(b'\n', &b.data[p..]) {
                o.keep(p, p + i);
                o.push(&delim);
                p += i + 1;
            }
            o.keep(p, b.data.len());
            Ok(())
        })
    })?))
}

pub fn split<'a>(l: &'a [u8], delim: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
    let mut p = Some(0);
    std::iter::from_fn(move || {
        let s = p?;
        match memchr::memmem::find(&l[s..], delim).filter(|_| !delim.is_empty()) {
            Some(i) => {
                p = Some(s + i + delim.len());
                Some(&l[s..s + i])
            }
            None => {
                p = None;
                Some(&l[s..])
            }
        }
    })
}

// -------------------------------------------------------------------------- duplicate words

fn bare(w: &[u8], punct: bool) -> &[u8] {
    if punct {
        return w;
    }
    let mut s = w;
    while !s.is_empty() {
        let (c, n) = decode(s);
        if c.is_none_or(|c| c.is_alphanumeric()) {
            break;
        }
        s = &s[n..];
    }
    while !s.is_empty() {
        let (c, n) = decode_last(s);
        if c.is_none_or(|c| c.is_alphanumeric()) {
            break;
        }
        s = &s[..s.len() - n];
    }
    s
}

/// Words separated by white space, as (start, end).
fn tokens(d: &[u8]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut p = 0;
    std::iter::from_fn(move || {
        let s = p + d[p..].iter().position(|b| !b.is_ascii_whitespace())?;
        let e = d[s..].iter().position(|b| b.is_ascii_whitespace()).map_or(d.len(), |i| s + i);
        p = e;
        Some((s, e))
    })
}

fn find_word_dupes(ctx: &Ctx, t: &Tree, fold: bool, punct: bool) -> Result<Marks> {
    ctx.phase("Looking for duplicates", t.len());
    let mut seen = Seen::new(ctx, t.len(), t.len() / 8);
    let parts = seen.part_count();
    par_blocks(
        ctx,
        t,
        Cut::Word,
        false,
        Vec::new,
        |tmp, b| {
            Ok(Seen::group(
                parts,
                tokens(b.data).filter_map(|(s, e)| {
                    let w = bare(&b.data[s..e], punct);
                    (!w.is_empty()).then(|| (hash(w, fold, tmp), b.off + s as u64))
                }),
            ))
        },
        |_, item| match item {
            Item::Block(g) => seen.add(g),
            Item::Giant(..) => unreachable!(),
        },
        |_| Ok(()),
    )?;
    seen.duplicates(ctx)
}

/// Leaves out repeated words of one line together with the spaces in front of them.
#[derive(Default)]
struct WordDropper {
    /// Spaces seen but not passed on yet.
    gap: Option<(u64, u64)>,
    wrote: bool,
    dropped: bool,
}
impl WordDropper {
    fn space(&mut self, a: u64, b: u64) {
        match &mut self.gap {
            Some(g) if g.1 == a => g.1 = b,
            Some(_) => {}
            // The first words of the line were left out: their spaces go with them.
            None if self.dropped && !self.wrote => {}
            None => self.gap = Some((a, b)),
        }
    }
    fn feed(&mut self, d: &[u8], off: u64, mut dup: impl FnMut(u64, &[u8]) -> bool, mut emit: impl FnMut(u64, u64) -> Result<()>) -> Result<()> {
        let mut p = 0;
        for (s, e) in tokens(d) {
            if s > p {
                self.space(off + p as u64, off + s as u64);
            }
            p = e;
            if dup(off + s as u64, &d[s..e]) {
                // Spaces before the first word of a line are indentation and stay.
                if self.wrote {
                    self.gap = None;
                }
                self.dropped = true;
                continue;
            }
            if let Some((a, b)) = self.gap.take() {
                emit(a, b)?;
            }
            emit(off + s as u64, off + e as u64)?;
            self.wrote = true;
        }
        if p < d.len() {
            self.space(off + p as u64, off + d.len() as u64);
        }
        Ok(())
    }
}

fn dedupe_words(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let (fold, punct, drop_empty) = (!o.bool("case"), o.bool("punct"), o.bool("remove_empty"));
    let marks = match o.str("scope") {
        "all" => Some(find_word_dupes(ctx, t, fold, punct)?),
        _ => None,
    };
    let n = AtomicU64::new(0);
    ctx.phase("Removing duplicates", t.len());
    let r = transform_lines(
        ctx,
        t,
        |b, o| {
            let m = match &marks {
                Some(m) => m.range(b.off, b.off + b.data.len() as u64)?,
                None => Vec::new(),
            };
            let mut m = m.iter().peekable();
            let (mut tmp, mut set, mut gone) = (Vec::new(), HashSet::new(), 0);
            let base = b.off;
            for (s, c, e) in lines(b.data) {
                let l = &b.data[s..c];
                if drop_empty && blank(l) {
                    continue;
                }
                set.clear();
                let mut w = WordDropper::default();
                w.feed(
                    l,
                    base + s as u64,
                    |at, x| {
                        let d = if marks.is_some() {
                            m.next_if(|m| m.seq == at).is_some()
                        } else {
                            let k = bare(x, punct);
                            !k.is_empty() && !set.insert(hash(k, fold, &mut tmp))
                        };
                        gone += d as u64;
                        d
                    },
                    |x, y| {
                        o.keep((x - base) as usize, (y - base) as usize);
                        Ok(())
                    },
                )?;
                if let Some((x, y)) = w.gap {
                    o.keep((x - base) as usize, (y - base) as usize);
                }
                o.keep(c, e);
            }
            n.fetch_add(gone, Relaxed);
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            if drop_empty {
                let (x, y) = trim_range(ctx, t, a, c)?;
                if x == y {
                    return Ok(());
                }
            }
            // Within one endless line, look for duplicates in that line only.
            let own;
            let (m, base) = match &marks {
                Some(m) => (m, 0),
                None => {
                    own = find_word_dupes(ctx, &t.slice(a, c), fold, punct)?;
                    (&own, a)
                }
            };
            let mut w = WordDropper::default();
            sub_blocks(ctx, t, a, c, Cut::Word, |off, d, _| {
                let v = m.range(off - base, off - base + d.len() as u64)?;
                let mut it = v.iter().peekable();
                w.feed(
                    d,
                    off,
                    |at, _| {
                        let d = it.next_if(|m| m.seq == at - base).is_some();
                        n.fetch_add(d as u64, Relaxed);
                        d
                    },
                    |x, y| s.copy(t, x, y),
                )
            })?;
            if let Some((x, y)) = w.gap {
                s.copy(t, x, y)?;
            }
            s.copy(t, c, b)
        },
    )?;
    Ok(Output::msg(r, format!("{} removed", plural(n.into_inner(), "duplicate word", "duplicate words"))))
}

// --------------------------------------------------------------------------------- counting

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Stats {
    pub chars: u64,
    pub spaces: u64,
    pub words: u64,
    pub sentences: u64,
    pub paragraphs: u64,
    pub lines: u64,
    pub filled: u64,
    pub longest: u64,
    /// The text ends in the middle of a sentence.
    open: bool,
}

/// Count within a stretch that has no line breaks to worry about. `mid`: starts inside a word;
/// `after`: the character that follows.
fn count_span(d: &[u8], mid: bool, after: Option<char>, s: &mut Stats) {
    let mut in_word = mid;
    let closes = |c: Option<char>| is_space(c) || matches!(c, Some('"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}'));
    if d.is_ascii() {
        s.chars += d.len() as u64;
        for (i, b) in d.iter().enumerate() {
            let ws = b.is_ascii_whitespace();
            s.spaces += ws as u64;
            s.words += (!ws && !in_word) as u64;
            in_word = !ws;
            if ws {
                continue;
            }
            match b {
                b'.' | b'!' | b'?' => {
                    let next = d.get(i + 1).map(|c| *c as char).or(after);
                    // The end of a sentence is followed by a space, a closing quote or nothing.
                    if (next.is_none() || closes(next)) && s.open {
                        s.sentences += 1;
                        s.open = false;
                    }
                }
                b'"' | b'\'' | b')' | b']' => {}
                _ => s.open = true,
            }
        }
        return;
    }
    let mut it = chars(d).peekable();
    while let Some((_, _, c)) = it.next() {
        s.chars += 1;
        let ws = is_space(c);
        s.spaces += ws as u64;
        s.words += (!ws && !in_word) as u64;
        in_word = !ws;
        match c {
            _ if ws => {}
            Some('.' | '!' | '?' | '…' | '。' | '！' | '？') => {
                let wide = matches!(c, Some('。' | '！' | '？'));
                let next = it.peek().map_or(after, |n| n.2);
                let ends = wide || (it.peek().is_none() && after.is_none()) || closes(next);
                if ends && s.open {
                    s.sentences += 1;
                    s.open = false;
                }
            }
            Some('"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}') => {}
            _ => s.open = true,
        }
    }
}

struct Part {
    s: Stats,
    first_filled: bool,
    last_filled: bool,
    starts: u64,
}

pub fn stats(ctx: &Ctx, t: &Tree) -> Result<Stats> {
    let mut all = Stats::default();
    let mut prev = false; // the previous line had text
    par_blocks(
        ctx,
        t,
        Cut::Line,
        false,
        || (),
        |_, b| {
            let mut p = Part { s: Stats::default(), first_filled: false, last_filled: false, starts: 0 };
            for (i, (s, c, _)) in lines(b.data).enumerate() {
                let l = &b.data[s..c];
                let before = p.s.chars;
                count_span(l, false, None, &mut p.s);
                p.s.longest = p.s.longest.max(p.s.chars - before);
                p.s.lines += 1;
                let f = !blank(l);
                p.s.filled += f as u64;
                if i == 0 {
                    p.first_filled = f;
                } else {
                    p.starts += (f && !p.last_filled) as u64;
                }
                p.last_filled = f;
            }
            Ok(p)
        },
        |_, item| {
            let p = match item {
                Item::Block(p) => p,
                Item::Giant(a, b) => {
                    let c = giant_ends(t, a, b)?.0;
                    let mut s = Stats { lines: 1, ..Default::default() };
                    let mut mid = false;
                    sub_blocks(ctx, t, a, c, Cut::Word, |off, d, last| {
                        let e = off + d.len() as u64;
                        let after = if last { None } else { decode(&t.read(e, e + 4)?).0 };
                        count_span(d, mid, after, &mut s);
                        mid = !is_space(decode_last(d).0);
                        Ok(())
                    })?;
                    s.longest = s.chars;
                    let f = s.words > 0;
                    s.filled = f as u64;
                    Part { s, first_filled: f, last_filled: f, starts: 0 }
                }
            };
            let s = &p.s;
            all.chars += s.chars;
            all.spaces += s.spaces;
            all.words += s.words;
            all.sentences += s.sentences;
            all.lines += s.lines;
            all.filled += s.filled;
            all.longest = all.longest.max(s.longest);
            all.paragraphs += p.starts + (p.first_filled && !prev) as u64;
            all.open = s.open || (all.open && s.sentences == 0);
            prev = p.last_filled;
            Ok(())
        },
        |_| Ok(()),
    )?;
    if all.open {
        all.sentences += 1;
    }
    Ok(all)
}

fn count(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let mut t = t[0].clone();
    if o.bool("skip_html") {
        ctx.phase("Leaving out HTML tags", t.len());
        t = super::clean::strip_tags(ctx, &t)?;
    }
    ctx.phase("Counting", t.len());
    let s = stats(ctx, &t)?;
    let breaks = if o.bool("breaks") { s.lines.saturating_sub(1) } else { 0 };
    let mut v = vec![
        ("Words".to_string(), group(s.words)),
        ("Characters".into(), group(s.chars + breaks)),
        ("Characters without spaces".into(), group(s.chars - s.spaces)),
        ("Sentences".into(), group(s.sentences)),
        ("Paragraphs".into(), group(s.paragraphs)),
        ("Lines".into(), group(s.lines)),
        ("Lines with text".into(), group(s.filled)),
        ("Longest line".into(), plural(s.longest, "character", "characters")),
        ("Size".into(), format!("{} bytes", group(t.len()))),
    ];
    if s.words > 0 {
        let avg = (s.chars - s.spaces) as f64 / s.words as f64;
        v.push(("Average word length".into(), format!("{avg:.1}")));
    }
    let custom = o.str("custom");
    if !custom.is_empty() {
        ctx.phase("Counting your text", t.len());
        let q = Query { text: custom.into(), case: o.bool("case"), ..Default::default() };
        let n = crate::find::count_all(ctx, &t, &Matcher::new(&q)?)?;
        v.push((format!("\"{}\"", custom.replace('\n', "⏎")), group(n)));
    }
    Ok(Output {
        message: format!("{}, {}", plural(s.words, "word", "words"), plural(s.chars + breaks, "character", "characters")),
        stats: v,
        ..Default::default()
    })
}

// ------------------------------------------------------------------------------- frequency

fn put_count(v: &mut Vec<u8>, w: &[u8], n: u64) {
    v.extend_from_slice(&(w.len() as u32).to_le_bytes());
    v.extend_from_slice(&n.to_le_bytes());
    v.extend_from_slice(w);
}
fn each_count(ctx: &Ctx, sp: &Spill, mut f: impl FnMut(&[u8], u64) -> Result<bool>) -> Result<()> {
    let mut buf = Vec::new();
    let (mut pos, mut at) = (0, 0);
    loop {
        while buf.len() - at >= 12 {
            let n = u32::from_le_bytes(buf[at..at + 4].try_into().unwrap()) as usize;
            if buf.len() - at < 12 + n {
                break;
            }
            let c = u64::from_le_bytes(buf[at + 4..at + 12].try_into().unwrap());
            if !f(&buf[at + 12..at + 12 + n], c)? {
                return Ok(());
            }
            at += 12 + n;
        }
        ctx.check()?;
        if pos == sp.len {
            return Ok(());
        }
        buf.drain(..at);
        at = 0;
        // Words are limited to the block size, so this always makes progress.
        let n = (sp.len - pos).min((256 << 10).max(buf.len() as u64));
        let l = buf.len();
        buf.resize(l + n as usize, 0);
        sp.read_at(pos, &mut buf[l..])?;
        pos += n;
    }
}

fn frequency(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let fold = !o.bool("case");
    let k = (t.len() * 3 / (ctx.mem / 8) + 1).clamp(16, 512) as usize;
    let flush = (ctx.mem / 16 / k as u64).clamp(16 << 10, 1 << 20) as usize;
    let mut parts: Vec<(Vec<u8>, Spill)> =
        (0..k).map(|_| (Vec::new(), Spill::new(ctx.mem / 8 / k as u64))).collect();
    let mut total = 0u64;
    ctx.phase("Counting words", t.len());
    let hash_of = |w: &[u8]| xxhash_rust::xxh3::xxh3_64(w);
    par_blocks(
        ctx,
        t,
        Cut::Word,
        false,
        || (),
        |_, b| {
            let mut m: HashMap<Vec<u8>, u64> = HashMap::new();
            let mut low = Vec::new();
            let mut n = 0u64;
            for (s, e) in tokens(b.data) {
                let w = bare(&b.data[s..e], false);
                if w.is_empty() {
                    continue;
                }
                let w = if fold {
                    low.clear();
                    whole_case(w, false, &mut low);
                    &low[..]
                } else {
                    w
                };
                n += 1;
                match m.get_mut(w) {
                    Some(c) => *c += 1,
                    None => {
                        m.insert(w.to_vec(), 1);
                    }
                }
            }
            let mut g = vec![Vec::new(); k];
            for (w, c) in m {
                put_count(&mut g[(hash_of(&w) % k as u64) as usize], &w, c);
            }
            Ok((g, n))
        },
        |_, item| {
            let Item::Block((g, n)) = item else { unreachable!() };
            total += n;
            for (d, (buf, sp)) in g.into_iter().zip(&mut parts) {
                buf.extend_from_slice(&d);
                if buf.len() >= flush {
                    sp.write(buf)?;
                    buf.clear();
                }
            }
            Ok(())
        },
        |_| Ok(()),
    )?;
    let sink = Mutex::new(Sink::new(ctx, t.len() / 16, 4096));
    let distinct = AtomicU64::new(0);
    let mut size = 0;
    for (b, s) in &mut parts {
        s.write(b)?;
        *b = Vec::new();
        size += s.len;
    }
    ctx.phase("Adding up", size);
    let tables = ctx.threads.min(8);
    let cap = ctx.mem / 4 / tables as u64;
    let queue = Mutex::new(parts.into_iter());
    let fail = Mutex::new(None);
    let one = |sp: Spill| -> Result<()> {
        let mut stack = vec![(sp, 0u32)];
        while let Some((sp, depth)) = stack.pop() {
            let mut m: HashMap<Vec<u8>, u64> = HashMap::new();
            let (mut used, mut full) = (0u64, false);
            each_count(ctx, &sp, |w, c| {
                match m.get_mut(w) {
                    Some(x) => *x += c,
                    None => {
                        used += w.len() as u64 + 72;
                        m.insert(w.to_vec(), c);
                    }
                }
                full = used > cap && depth < 8;
                Ok(!full)
            })?;
            if full {
                // Too many different words for one table: split this part further.
                drop(m);
                let mut sub: Vec<(Vec<u8>, Spill)> = (0..16).map(|_| (Vec::new(), Spill::new(64 << 10))).collect();
                each_count(ctx, &sp, |w, c| {
                    let i = (hash_of(w) >> (60 - depth * 4)) as usize & 15;
                    let (b, s) = &mut sub[i];
                    put_count(b, w, c);
                    if b.len() > 64 << 10 {
                        s.write(b)?;
                        b.clear();
                    }
                    Ok(true)
                })?;
                for (b, mut s) in sub {
                    s.write(&b)?;
                    stack.push((s, depth + 1));
                }
                continue;
            }
            distinct.fetch_add(m.len() as u64, Relaxed);
            let mut v = Vec::new();
            for (w, c) in m {
                v.extend_from_slice(format!("{c}\t").as_bytes());
                v.extend_from_slice(&w);
                v.push(b'\n');
                if v.len() > 1 << 20 {
                    sink.lock().unwrap().write(&v)?;
                    v.clear();
                }
            }
            sink.lock().unwrap().write(&v)?;
        }
        Ok(())
    };
    std::thread::scope(|s| {
        for _ in 0..tables {
            s.spawn(|| loop {
                let Some((_, sp)) = queue.lock().unwrap().next() else { return };
                if fail.lock().unwrap().is_some() {
                    return;
                }
                let n = sp.len;
                if let Err(e) = guard(|| one(sp)) {
                    fail.lock().unwrap().get_or_insert(e);
                }
                ctx.add(n);
            });
        }
    });
    if let Some(e) = fail.into_inner().unwrap() {
        return Err(e);
    }
    let raw = sink.into_inner().unwrap().finish()?;
    // The words arrive in any order. By exact spelling first, so that words which are equal in the
    // list's own order ("Apple" and "apple", "1" and "01") always end up the same way round.
    let order = |by, fold| How::Sorted(crate::order::Order { by, fold, desc: false, column: Some((b"\t".to_vec(), 2)) });
    let exact = arrange(ctx, &raw, &order(By::Alpha, false))?;
    let by_word = arrange(ctx, &exact, &order(By::Natural, true))?;
    let sorted = if o.str("sort") == "word" {
        by_word
    } else {
        super::lines::sort_by(ctx, &by_word, By::Number, true)?
    };
    ctx.phase("Writing the list", sorted.len());
    let r = transform_lines(
        ctx,
        &sorted,
        |b, o| {
            let v = o.raw();
            for (s, c, _) in lines(b.data) {
                let l = &b.data[s..c];
                let i = memchr::memchr(b'\t', l).unwrap_or(0);
                let n: u64 = std::str::from_utf8(&l[..i]).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
                v.extend_from_slice(&l[i + 1..]);
                v.extend_from_slice(format!("\t{n}\t{:.2}%\n", n as f64 * 100.0 / total.max(1) as f64).as_bytes());
            }
            Ok(())
        },
        |s, _, a, b| s.copy(&sorted, a, b),
    )?;
    let head = Tree::from_bytes(b"Word\tCount\tShare\n".to_vec());
    Ok(Output::msg(
        head.concat(&r),
        format!("{} in total, {} different", plural(total, "word", "words"), group(distinct.into_inner())),
    ))
}
