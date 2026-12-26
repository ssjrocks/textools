//! Tools that work on whole lines.

use super::util::*;
use super::*;
use crate::ext::{arrange, eol_of, How, Mark, Seen};
use crate::find::{range_matches, Matcher, Query};
use crate::order::{By, Order};
use crate::pipe::*;
use rand::Rng;
use std::collections::HashSet;
use std::sync::Mutex;

pub fn tools() -> Vec<Tool> {
    const C: &str = "Lines and lists";
    vec![
        tool("sort-lines", "Sort lines", C, "Sort alphabetically, naturally, by number or by length, or shuffle.", sort)
            .also("sort text sort text lines alphabetical natural random shuffle order")
            .button("Sort")
            .opts(vec![
                choice("order", "Order", &[
                    ("alpha", "Alphabetical (A-Z)"),
                    ("alpha-desc", "Alphabetical (Z-A)"),
                    ("natural", "Natural (A2 before A10)"),
                    ("natural-desc", "Natural, reversed"),
                    ("number", "By number (0-9)"),
                    ("number-desc", "By number (9-0)"),
                    ("length", "Shortest first"),
                    ("length-desc", "Longest first"),
                    ("reverse", "Reverse the current order"),
                    ("shuffle", "Shuffle randomly"),
                ]),
                check("case", "Case sensitive", false).when("order", &["alpha", "alpha-desc", "natural", "natural-desc"]),
                check("unique", "Remove duplicate lines too", false),
                text("delimiter", "Column delimiter", "")
                    .help("Leave empty to count characters. Use a space to sort by word.")
                    .when("order", &["alpha", "alpha-desc", "natural", "natural-desc", "number", "number-desc"]),
                int("column", "Sort from column", 1, 1, 1_000_000)
                    .help("1 sorts by the whole line.")
                    .when("order", &["alpha", "alpha-desc", "natural", "natural-desc", "number", "number-desc"]),
            ]),
        tool("reverse-list", "Reverse list", C, "Turn the list upside down: the last line comes first.", reverse)
            .also("flip lines invert order")
            .button("Reverse"),
        tool("remove-duplicate-lines", "Remove duplicate lines", C, "Keep the first of each identical line. The order stays the same.", dedupe)
            .also("unique lines dedupe distinct")
            .button("Remove duplicates")
            .opts(vec![
                check("case", "Case sensitive", true),
                check("trim", "Trim spaces around each line", false),
                check("remove_empty", "Remove empty lines", false),
                check("show_removed", "List the removed lines", false)
                    .help("Opens a second text saying which line each one repeated."),
            ]),
        tool("remove-empty-lines", "Remove empty lines", C, "Delete lines with nothing in them.", remove_empty)
            .also("blank lines delete")
            .button("Remove")
            .opts(vec![
                check("whitespace", "Also lines with only spaces or tabs", true),
                check("trim", "Trim spaces around the other lines", false),
            ]),
        tool("remove-lines-containing", "Remove lines containing", C, "Delete or keep the lines that contain certain words.", containing)
            .also("filter lines grep keep lines not containing extract matching")
            .button("Apply")
            .opts(vec![
                area("terms", "Search for", "").help("One word or phrase per line."),
                choice("action", "Lines that match", &[("remove", "Remove them"), ("keep", "Keep only them")]),
                choice("combine", "With several words", &[("any", "Any of them (OR)"), ("all", "All of them (AND)")]),
                check("case", "Match case", false),
                check("regex", "Regular expressions", false),
                check("show_removed", "Show the removed lines", false),
            ]),
        tool("add-prefix-suffix", "Add prefix and suffix", C, "Put text at the start and end of every line.", affix)
            .also("add prefix/suffix into line wrap quote")
            .button("Add")
            .opts(vec![
                text("prefix", "Prefix", ""),
                text("suffix", "Suffix", ""),
                check("skip_empty", "Skip empty lines", true),
            ]),
        tool("number-lines", "Number lines", C, "Number each line with digits, letters or roman numerals.", number)
            .also("add line numbers enumerate number each line")
            .button("Number")
            .opts(vec![
                choice("style", "Style", &[("number", "1, 2, 3"), ("roman", "Roman numerals"), ("letters", "A, B, C")]),
                raw("start", "Start at", "1").help("A number, or a letter or numeral in the chosen style."),
                check("upper", "Capital letters", true).when("style", &["roman", "letters"]),
                check("pad", "Pad with zeros (001, 002)", false).when("style", &["number"]),
                text("prefix", "Before the number", ""),
                text("suffix", "After the number", ". "),
                choice("side", "Side", &[("left", "Start of the line"), ("right", "End of the line")]),
            ]),
        tool("random-lines", "Pick random lines", C, "Draw lines at random, each at most once.", pick)
            .also("random line picker raffle winner draw choose")
            .button("Pick")
            .fresh()
            .opts(vec![
                int("count", "How many", 1, 1, 100_000),
                check("number", "Number the picks", true),
                check("remaining", "Also give the list without the picks", false),
            ]),
    ]
}

pub fn order_from(o: &Opts) -> How {
    let s = o.str("order");
    let (by, desc) = match s.strip_suffix("-desc") {
        Some(b) => (b, true),
        None => (s, false),
    };
    let by = match by {
        "natural" => By::Natural,
        "number" => By::Number,
        "length" => By::Length,
        _ => By::Alpha,
    };
    let column = (by != By::Length && o.int("column") > 1)
        .then(|| (o.text("delimiter"), o.int("column") as usize));
    How::Sorted(Order { by, desc, fold: !o.bool("case"), column })
}

fn sort(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let mut input = t[0].clone();
    let mut note = String::new();
    if o.bool("unique") {
        let (u, n) = unique(ctx, &input, !o.bool("case"), false, false)?;
        input = u;
        note = format!("{} removed", plural(n, "duplicate", "duplicates"));
    }
    let r = match o.str("order") {
        "reverse" => reversed(ctx, &input)?,
        "shuffle" => arrange(ctx, &input, &How::Shuffled)?,
        _ => arrange(ctx, &input, &order_from(o))?,
    };
    Ok(Output::msg(r, note))
}

pub fn sort_natural(ctx: &Ctx, t: &Tree) -> Result<Tree> {
    arrange(ctx, t, &How::Sorted(Order { by: By::Natural, fold: true, desc: false, column: None }))
}
pub fn sort_by(ctx: &Ctx, t: &Tree, by: By, desc: bool) -> Result<Tree> {
    arrange(ctx, t, &How::Sorted(Order { by, fold: false, desc, column: None }))
}

fn reverse(ctx: &Ctx, _: &Opts, t: &[Tree]) -> Result<Output> {
    Ok(Output::one(reversed(ctx, &t[0])?))
}

/// Remove the line ending that was added after the last line, if the input had none there.
pub fn fix_tail(input: &Tree, out: Tree, eol: &[u8]) -> Result<Tree> {
    if input.is_empty() || out.is_empty() || input.byte(input.len() - 1)? == b'\n' {
        return Ok(out);
    }
    Ok(out.slice(0, out.len() - eol.len() as u64))
}

pub fn reversed(ctx: &Ctx, t: &Tree) -> Result<Tree> {
    ctx.phase("Reversing", t.len());
    let eol = eol_of(t)?;
    let r = transform_n(
        ctx,
        t,
        Cut::Line,
        true,
        1,
        |b, o| {
            let d = b.data;
            let v = o[0].raw();
            v.reserve(d.len() + 2);
            let mut e = d.len();
            while e > 0 {
                let c = if d[e - 1] == b'\n' { e - 1 } else { e };
                let s = memchr::memrchr(b'\n', &d[..c]).map_or(0, |i| i + 1);
                let mut l = &d[s..c];
                if eol.len() == 2 {
                    l = l.strip_suffix(b"\r").unwrap_or(l);
                }
                v.extend_from_slice(l);
                v.extend_from_slice(eol);
                e = s;
            }
            Ok(())
        },
        |s, _, a, b| {
            let (c, _) = giant_ends(t, a, b)?;
            s[0].copy(t, a, c)?;
            s[0].write(eol)
        },
    )?
    .pop()
    .unwrap();
    fix_tail(t, r, eol)
}

/// Find lines that repeat an earlier one. Marks hold the position of the first occurrence.
fn find_dupes(ctx: &Ctx, t: &Tree, fold: bool, trimmed: bool) -> Result<crate::ext::Marks> {
    ctx.phase("Looking for duplicates", t.len());
    let est = t.newlines().map_or(t.len() / 16, |n| n + 1);
    let mut seen = Seen::new(ctx, t.len(), est);
    let parts = seen.part_count();
    par_blocks(
        ctx,
        t,
        Cut::Line,
        false,
        Vec::new,
        |tmp, b| {
            Ok(Seen::group(
                parts,
                lines(b.data).map(|(s, c, _)| {
                    let l = &b.data[s..c];
                    (hash(if trimmed { trim(l) } else { l }, fold, tmp), b.off + s as u64)
                }),
            ))
        },
        |_, item| {
            let g = match item {
                Item::Block(g) => g,
                Item::Giant(a, b) => {
                    let (mut x, mut c) = (a, giant_ends(t, a, b)?.0);
                    if trimmed {
                        (x, c) = trim_range(ctx, t, x, c)?;
                    }
                    Seen::group(parts, std::iter::once((hash_range(ctx, t, x, c, fold)?, a)))
                }
            };
            seen.add(g)
        },
        |_| Ok(()),
    )?;
    seen.duplicates(ctx)
}

/// Remove repeated lines. Returns the text and how many were removed.
pub fn unique(ctx: &Ctx, t: &Tree, fold: bool, trimmed: bool, drop_empty: bool) -> Result<(Tree, u64)> {
    let (mut v, n, _) = remove_dupes(ctx, t, fold, trimmed, drop_empty, false)?;
    Ok((same_tail(t, v.remove(0))?, n))
}

fn remove_dupes(
    ctx: &Ctx,
    t: &Tree,
    fold: bool,
    trimmed: bool,
    drop_empty: bool,
    list: bool,
) -> Result<(Vec<Tree>, u64, u64)> {
    let marks = find_dupes(ctx, t, fold, trimmed)?;
    if marks.count == 0 && !trimmed && !drop_empty && !list {
        return Ok((vec![t.clone()], 0, 0));
    }
    if list {
        ensure_index(ctx, t)?;
    }
    ctx.phase("Removing duplicates", t.len());
    let empties = std::sync::atomic::AtomicU64::new(0);
    let label = |m: &Mark| {
        let no = |at| t.newlines_before(at).unwrap_or(0) + 1;
        format!("Line {} was a duplicate of line {}: ", no(m.seq), no(m.value))
    };
    let r = transform_n(
        ctx,
        t,
        Cut::Line,
        false,
        if list { 2 } else { 1 },
        |b, o| {
            let m = marks.range(b.off, b.off + b.data.len() as u64)?;
            let mut m = m.iter().peekable();
            let mut gone = 0;
            for (s, c, e) in lines(b.data) {
                let seq = b.off + s as u64;
                let l = &b.data[s..c];
                if drop_empty && blank(l) {
                    if m.peek().is_some_and(|m| m.seq == seq) {
                        m.next();
                    }
                    gone += 1;
                    continue;
                }
                if let Some(d) = m.next_if(|m| m.seq == seq) {
                    if list {
                        o[1].push(label(d).as_bytes());
                        o[1].push(l);
                        o[1].push(b"\n");
                    }
                    continue;
                }
                if trimmed {
                    let x = trim_start(l);
                    let a = c - x.len();
                    o[0].keep(a, a + trim_end(x).len());
                    o[0].keep(c, e);
                } else {
                    o[0].keep(s, e);
                }
            }
            empties.fetch_add(gone, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            if let Some(d) = marks.range(a, a + 1)?.first() {
                if list {
                    s[1].write(label(d).as_bytes())?;
                    s[1].copy(t, a, c)?;
                    s[1].write(b"\n")?;
                }
                return Ok(());
            }
            let (x, y) = if trimmed || drop_empty { trim_range(ctx, t, a, c)? } else { (a, c) };
            if drop_empty && x == y {
                empties.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Ok(());
            }
            if trimmed {
                s[0].copy(t, x, y)?;
                s[0].copy(t, c, b)
            } else {
                s[0].copy(t, a, b)
            }
        },
    )?;
    Ok((r, marks.count, empties.into_inner()))
}

fn dedupe(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let list = o.bool("show_removed");
    let (v, n, e) =
        remove_dupes(ctx, &t[0], !o.bool("case"), o.bool("trim"), o.bool("remove_empty"), list)?;
    let mut m = format!("{} removed", plural(n, "duplicate", "duplicates"));
    if e > 0 {
        m += &format!(", {} removed", plural(e, "empty line", "empty lines"));
    }
    let mut texts: Vec<_> = v.into_iter().map(|t| (String::new(), t)).collect();
    texts[0].1 = same_tail(&t[0], std::mem::take(&mut texts[0].1))?;
    if list {
        texts[1].0 = "Removed lines".into();
    }
    Ok(Output { texts, message: m, ..Default::default() })
}

fn remove_empty(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let (ws, tr) = (o.bool("whitespace"), o.bool("trim"));
    ctx.phase("Removing empty lines", t.len());
    let n = std::sync::atomic::AtomicU64::new(0);
    let r = transform_lines(
        ctx,
        t,
        |b, o| {
            let mut gone = 0;
            for (s, c, e) in lines(b.data) {
                let l = &b.data[s..c];
                if l.is_empty() || (ws && blank(l)) {
                    gone += 1;
                } else if tr {
                    let x = trim_start(l);
                    let a = c - x.len();
                    o.keep(a, a + trim_end(x).len());
                    o.keep(c, e);
                } else {
                    o.keep(s, e);
                }
            }
            n.fetch_add(gone, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            let (x, y) = trim_range(ctx, t, a, c)?;
            if ws && x == y {
                n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Ok(());
            }
            if tr {
                s.copy(t, x, y)?;
                s.copy(t, c, b)
            } else {
                s.copy(t, a, b)
            }
        },
    )?;
    Ok(Output::msg(same_tail(t, r)?, format!("{} removed", plural(n.into_inner(), "line", "lines"))))
}

fn containing(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let terms = o.lines("terms");
    if terms.is_empty() {
        return Err(Error::Msg("Enter at least one word to search for.".into()));
    }
    let (regex, case, all) = (o.bool("regex"), o.bool("case"), o.str("combine") == "all");
    let crlf = eol_of(t)?.len() == 2;
    let make = |s: &str, re: bool| {
        Matcher::new(&Query { text: s.into(), regex: re, case, word: false, crlf })
    };
    // "Any of them" becomes one expression so each line is searched once.
    let ms: Vec<Matcher> = if !all && terms.len() > 1 {
        let p: Vec<String> = terms
            .iter()
            .map(|s| if regex { format!("(?:{s})") } else { regex::escape(s) })
            .collect();
        for s in &terms {
            make(s, regex)?; // report a mistake against the word it is in
        }
        vec![make(&p.join("|"), true)?]
    } else {
        terms.iter().map(|s| make(s, regex)).collect::<Result<_>>()?
    };
    let keep = o.str("action") == "keep";
    let list = o.bool("show_removed");
    // Search whole blocks at once if a match can't run over a line end.
    let fast = ms.len() == 1 && !ms[0].multiline && !ms[0].text_anchor;
    let n = std::sync::atomic::AtomicU64::new(0);
    ctx.phase("Filtering lines", t.len());
    let r = transform_n(
        ctx,
        t,
        Cut::Line,
        false,
        if list { 2 } else { 1 },
        |b, o| {
            let d = b.data;
            let mut gone = 0u64;
            if fast {
                let mut p = 0;
                while p < d.len() {
                    let (s, e) = match ms[0].find_at(d, p) {
                        Some((s, _)) if s < d.len() => (
                            memchr::memrchr(b'\n', &d[p..s]).map_or(p, |i| p + i + 1),
                            memchr::memchr(b'\n', &d[s..]).map_or(d.len(), |i| s + i + 1),
                        ),
                        _ => (d.len(), d.len()),
                    };
                    let (hit, miss) = ((s, e), (p, s));
                    let (stay, go) = if keep { (hit, miss) } else { (miss, hit) };
                    o[0].keep(stay.0, stay.1);
                    gone += lines(&d[go.0..go.1]).count() as u64;
                    if list {
                        o[1].keep(go.0, go.1);
                    }
                    p = e;
                }
            } else {
                for (s, c, e) in lines(d) {
                    let l = &d[s..c];
                    let hit = if all { ms.iter().all(|m| m.is_match(l)) } else { ms.iter().any(|m| m.is_match(l)) };
                    if hit == keep {
                        o[0].keep(s, e);
                    } else {
                        gone += 1;
                        if list {
                            o[1].keep(s, e);
                        }
                    }
                }
            }
            n.fetch_add(gone, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            let mut hit = all;
            for m in &ms {
                let x = range_matches(ctx, t, m, a, c)?;
                if x != all {
                    hit = x;
                    break;
                }
            }
            if hit == keep {
                s[0].copy(t, a, b)
            } else {
                n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if list {
                    s[1].copy(t, a, b)?;
                }
                Ok(())
            }
        },
    )?;
    let mut texts: Vec<_> = r.into_iter().map(|t| (String::new(), t)).collect();
    texts[0].1 = same_tail(t, std::mem::take(&mut texts[0].1))?;
    if list {
        texts[1].0 = "Removed lines".into();
    }
    let message = format!("{} removed", plural(n.into_inner(), "line", "lines"));
    Ok(Output { texts, message, ..Default::default() })
}

fn affix(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let (p, x, skip) = (o.text("prefix"), o.text("suffix"), o.bool("skip_empty"));
    ctx.phase("Adding", t.len());
    Ok(Output::one(transform_lines(
        ctx,
        t,
        |b, o| {
            for (s, c, e) in lines(b.data) {
                if skip && s == c {
                    o.keep(s, e);
                    continue;
                }
                let v = o.raw();
                v.extend_from_slice(&p);
                v.extend_from_slice(&b.data[s..c]);
                v.extend_from_slice(&x);
                v.extend_from_slice(&b.data[c..e]);
            }
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            s.write(&p)?;
            s.copy(t, a, c)?;
            s.write(&x)?;
            s.copy(t, c, b)
        },
    )?))
}

pub fn roman(mut n: u64) -> String {
    if n >= 4000 {
        // A bar over a numeral multiplies it by a thousand.
        let mut s = String::new();
        for c in roman(n / 1000).chars() {
            s.push(c);
            if c.is_ascii_alphabetic() {
                s.push('\u{305}');
            }
        }
        return s + &if n % 1000 > 0 { roman(n % 1000) } else { String::new() };
    }
    const T: [(u64, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"),
        (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut s = String::new();
    for (v, r) in T {
        while n >= v {
            s += r;
            n -= v;
        }
    }
    s
}
fn from_roman(s: &str) -> Option<i64> {
    let v = |c| Some(match c { 'I' => 1, 'V' => 5, 'X' => 10, 'L' => 50, 'C' => 100, 'D' => 500, 'M' => 1000, _ => return None });
    let d: Vec<i64> = s.to_uppercase().chars().map(v).collect::<Option<_>>()?;
    let t = (0..d.len()).map(|i| if d.get(i + 1).is_some_and(|n| *n > d[i]) { -d[i] } else { d[i] }).sum::<i64>();
    (t > 0 && roman(t as u64) == s.to_uppercase()).then_some(t)
}
pub fn letters(mut n: u64) -> String {
    let mut v = Vec::new();
    while n > 0 {
        n -= 1;
        v.push(b'A' + (n % 26) as u8);
        n /= 26;
    }
    v.reverse();
    String::from_utf8(v).unwrap()
}
fn from_letters(s: &str) -> Option<i64> {
    if s.is_empty() || s.len() > 12 || !s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    Some(s.bytes().fold(0, |a, b| a * 26 + (b.to_ascii_uppercase() - b'A') as i64 + 1))
}

fn number(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let style = o.str("style").to_string();
    let st = o.str("start").trim();
    let st = if st.is_empty() { "1" } else { st };
    let start = st
        .parse::<i64>()
        .ok()
        .or_else(|| match style.as_str() {
            "roman" => from_roman(st),
            "letters" => from_letters(st),
            _ => None,
        })
        .ok_or_else(|| Error::Msg(format!("\"{st}\" isn't a number to start at.")))?;
    if style != "number" && start < 1 {
        return Err(Error::Msg("Letters and roman numerals start at 1 or higher.".into()));
    }
    let nl = ensure_index(ctx, t)?;
    let last = start + line_total(t, nl)?.saturating_sub(1) as i64;
    let width = if o.bool("pad") {
        start.unsigned_abs().max(last.unsigned_abs()).to_string().len()
    } else {
        0
    };
    let (p, x) = (o.text("prefix"), o.text("suffix"));
    let (upper, right) = (o.bool("upper"), o.str("side") == "right");
    let label = |n: i64, v: &mut Vec<u8>| {
        v.extend_from_slice(&p);
        match style.as_str() {
            "number" if width > 0 => {
                let s = n.unsigned_abs().to_string();
                if n < 0 {
                    v.push(b'-');
                }
                v.resize(v.len() + width.saturating_sub(s.len()), b'0');
                v.extend_from_slice(s.as_bytes());
            }
            "number" => {
                use std::io::Write;
                let _ = write!(v, "{n}");
            }
            k => {
                let s = if k == "roman" { roman(n as u64) } else { letters(n as u64) };
                v.extend_from_slice(if upper { s } else { s.to_lowercase() }.as_bytes());
            }
        }
        v.extend_from_slice(&x);
    };
    ctx.phase("Numbering", t.len());
    Ok(Output::one(transform_lines(
        ctx,
        t,
        |b, o| {
            let mut n = start + t.newlines_before(b.off).unwrap_or(0) as i64;
            let v = o.raw();
            v.reserve(b.data.len() * 3 / 2);
            for (s, c, e) in lines(b.data) {
                if right {
                    v.extend_from_slice(&b.data[s..c]);
                    label(n, v);
                    v.extend_from_slice(&b.data[c..e]);
                } else {
                    label(n, v);
                    v.extend_from_slice(&b.data[s..e]);
                }
                n += 1;
            }
            Ok(())
        },
        |s, _, a, b| {
            let mut v = Vec::new();
            label(start + t.newlines_before(a).unwrap_or(0) as i64, &mut v);
            let c = giant_ends(t, a, b)?.0;
            if right {
                s.copy(t, a, c)?;
                s.write(&v)?;
                s.copy(t, c, b)
            } else {
                s.write(&v)?;
                s.copy(t, a, b)
            }
        },
    )?))
}

fn pick(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let nl = ensure_index(ctx, t)?;
    let total = line_total(t, nl)?;
    if total == 0 {
        return Err(Error::Msg("There are no lines to pick from.".into()));
    }
    let k = (o.int("count") as u64).min(total);
    let mut rng = rand::rng();
    // Draw distinct line numbers, then put them in random order.
    let mut set = HashSet::new();
    let mut v = Vec::new();
    for j in total - k..total {
        let x = rng.random_range(0..=j);
        let x = if set.insert(x) { x } else { set.insert(j); j };
        v.push(x);
    }
    for i in (1..v.len()).rev() {
        v.swap(i, rng.random_range(0..=i));
    }
    ctx.phase("Picking", k);
    let picks = Mutex::new(Sink::new(ctx, 0, 1 << 20));
    let mut ranges = Vec::new();
    for (i, l) in v.iter().enumerate() {
        ctx.check()?;
        let a = t.line_start(*l).unwrap_or(0);
        let b = t.find_nl(a, u64::MAX)?.map_or(t.len(), |p| p + 1);
        let c = giant_ends(t, a, b)?.0;
        let mut s = picks.lock().unwrap();
        if o.bool("number") {
            s.write(format!("{}. ", i + 1).as_bytes())?;
        }
        s.copy(t, a, c)?;
        if i + 1 < v.len() {
            s.write(b"\n")?;
        }
        ranges.push((a, b));
        ctx.add(1);
    }
    let mut out = Output::msg(
        picks.into_inner().unwrap().finish()?,
        format!("Picked {} of {}", group(k), plural(total, "line", "lines")),
    );
    if o.bool("remaining") {
        ranges.sort_unstable();
        let mut rest = t.clone();
        for (a, b) in ranges.into_iter().rev() {
            rest = rest.splice(a, b, &Tree::default());
        }
        out.texts[0].0 = "Picked lines".into();
        out.texts.push(("Remaining lines".into(), rest));
    }
    Ok(out)
}
