//! Tools that arrange text on the page: line breaks, wrapping, padding.

use super::clean::insert_every;
use super::combine::{zip_rows, Zip};
use super::util::*;
use super::*;
use crate::ext::eol_of;
use crate::find::{replace_all, Matcher, Part, Query, Template};
use crate::order::count_chars as chars_in;
use crate::pipe::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub fn tools() -> Vec<Tool> {
    const C: &str = "Layout";
    vec![
        tool("add-line-breaks", "Add line breaks", C, "Break lines at certain text or after a number of characters, or double the spacing.", add_breaks)
            .also("add/remove line breaks newline split insert double space")
            .button("Add")
            .opts(vec![
                choice("mode", "Add a line break", &[("text", "At this text"), ("every", "Every … characters"), ("one", "After every line (double spacing)")]),
                text("text", "Text", ", ").when("mode", &["text"]),
                choice("place", "Put it", &[("after", "After the text"), ("before", "Before the text"), ("instead", "Instead of the text")]).when("mode", &["text"]),
                check("case", "Match case", false).when("mode", &["text"]),
                int("every", "Characters in a line", 80, 1, 1_000_000).when("mode", &["every"]),
                check("wrap", "Only break between words", false).when("mode", &["every"]),
                choice("existing", "Line breaks already there", &[("keep", "Keep"), ("remove", "Remove first"), ("escape", "Write as \\n")]).when("mode", &["text", "every"]),
            ]),
        tool("remove-line-breaks", "Remove line breaks", C, "Join lines, with or without something in between.", remove_breaks)
            .also("add/remove line breaks newline join unwrap")
            .button("Remove")
            .opts(vec![
                choice("mode", "Line breaks", &[
                    ("all", "Remove all"),
                    ("replace", "Replace with"),
                    ("one", "Remove one from each group"),
                    ("paragraphs", "Join lines, keep paragraphs"),
                ]),
                text("with", "Replace with", " ").when("mode", &["replace"]),
            ]),
        tool("word-wrap", "Wrap text", C, "Break long lines at a width, in one or more columns.", word_wrap)
            .also("word wrap columns newspaper fold width")
            .button("Wrap")
            .opts(vec![
                int("width", "Characters in a line", 80, 1, 1_000_000),
                check("break_words", "Break words that are too long", true),
                check("trim", "Trim spaces at the ends of lines", true),
                int("columns", "Columns", 1, 1, 50),
                int("gap", "Spaces between columns", 5, 0, 1000),
            ]),
        tool("justify-text", "Justify text", C, "Wrap text and stretch the lines so both edges are straight.", justify)
            .also("align both sides block")
            .button("Justify")
            .opts(vec![
                int("width", "Characters in a line", 60, 1, 1_000_000),
                check("break_words", "Break words that are too long", true),
            ]),
        tool("center-text", "Center text", C, "Center each line within a width.", center)
            .also("align middle")
            .button("Center")
            .opts(vec![int("width", "Characters in a line", 80, 1, 1_000_000), raw("fill", "Fill with", " ")]),
        tool("pad-text", "Pad text", C, "Fill lines up to a width on the left or right.", pad)
            .also("align right left fill zeros")
            .button("Pad")
            .opts(vec![
                int("width", "Characters in a line", 20, 1, 1_000_000),
                choice("side", "Pad on the", &[("left", "Left"), ("right", "Right")]),
                raw("fill", "Fill with", " "),
            ]),
    ]
}

// ---------------------------------------------------------------------------- line breaks

fn existing(ctx: &Ctx, t: &Tree, how: &str) -> Result<Tree> {
    let rep: &[u8] = match how {
        "remove" => b"",
        "escape" => b"\\n",
        _ => return Ok(t.clone()),
    };
    replace_breaks(ctx, t, rep).map(|r| r.0)
}

/// Replace every line break; also returns how many there were.
fn replace_breaks(ctx: &Ctx, t: &Tree, rep: &[u8]) -> Result<(Tree, u64)> {
    let n = AtomicU64::new(0);
    ctx.phase("Replacing line breaks", t.len());
    let r = transform(ctx, t, Cut::Char, |b, o| {
        let d = b.data;
        let (mut p, mut hits) = (0, 0);
        for i in memchr::memchr_iter(b'\n', d) {
            let e = if i > p && d[i - 1] == b'\r' { i - 1 } else { i };
            o.keep(p, e);
            o.push(rep);
            p = i + 1;
            hits += 1;
        }
        o.keep(p, d.len());
        n.fetch_add(hits, Relaxed);
        Ok(())
    })?;
    Ok((r, n.into_inner()))
}

fn add_breaks(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let eol = eol_of(&t[0])?;
    match o.str("mode") {
        "every" => {
            let t = existing(ctx, &t[0], o.str("existing"))?;
            let w = o.int("every") as u64;
            if o.bool("wrap") {
                return Ok(Output::one(wrapped(ctx, &t, eol, w as usize, true, true, false)?));
            }
            ctx.phase("Adding line breaks", t.len());
            Ok(Output::one(insert_every(ctx, &t, w, eol)?))
        }
        "one" => {
            let n = AtomicU64::new(0);
            ctx.phase("Adding line breaks", t[0].len());
            let r = breaks(ctx, &t[0], |_, last, end| {
                n.fetch_add((last && !end) as u64, Relaxed);
                if last && !end { Act::Double } else { Act::Keep }
            }, eol)?;
            Ok(Output::msg(r, format!("{} added", plural(n.into_inner(), "line break", "line breaks"))))
        }
        _ => {
            let find = o.text("text");
            let t = existing(ctx, &t[0], o.str("existing"))?;
            let q = Query { text: String::from_utf8_lossy(&find).into(), case: o.bool("case"), ..Default::default() };
            let m = Matcher::new(&q)?;
            let nl = Part::Lit(eol.to_vec());
            let rep = Template::Parts(match o.str("place") {
                "before" => vec![nl, Part::Group(0)],
                "instead" => vec![nl],
                _ => vec![Part::Group(0), nl],
            });
            ctx.phase("Adding line breaks", t.len());
            let (r, n) = replace_all(ctx, &t, &m, &rep)?;
            Ok(Output::msg(r, format!("{} added", plural(n, "line break", "line breaks"))))
        }
    }
}

enum Act {
    Keep,
    Drop,
    Space,
    Double,
}

/// Decide about every line break from its neighbours: is it the first of its group, the
/// last of its group, and is it at the very end of the text?
fn breaks(ctx: &Ctx, t: &Tree, act: impl Fn(bool, bool, bool) -> Act + Sync, eol: &[u8]) -> Result<Tree> {
    transform(ctx, t, Cut::Char, |b, o| {
        let d = b.data;
        let end = b.off + d.len() as u64;
        let after = t.read(end, end + 2)?;
        let before = t.read(b.off.saturating_sub(1), b.off)?;
        let mut p = 0;
        for i in memchr::memchr_iter(b'\n', d) {
            let s = if i > 0 && d[i - 1] == b'\r' { i - 1 } else { i };
            let prev = if s > 0 { Some(d[s - 1]) } else { before.last().copied() };
            let at = |k: usize| d.get(k).copied().or_else(|| k.checked_sub(d.len()).and_then(|k| after.get(k).copied()));
            let next = at(i + 1);
            let last = next != Some(b'\n') && !(next == Some(b'\r') && at(i + 2) == Some(b'\n'));
            let first = prev != Some(b'\n') && prev.is_some();
            match act(first, last, next.is_none()) {
                Act::Keep => continue,
                a => {
                    o.keep(p, s);
                    match a {
                        Act::Space => o.push(b" "),
                        Act::Double => {
                            o.push(eol);
                            o.push(eol);
                        }
                        _ => {}
                    }
                }
            }
            p = i + 1;
        }
        o.keep(p, d.len());
        Ok(())
    })
}

fn remove_breaks(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let n = AtomicU64::new(0);
    let hit = |a: Act| {
        n.fetch_add(1, Relaxed);
        a
    };
    let r = match o.str("mode") {
        "one" => {
            ctx.phase("Removing line breaks", t.len());
            breaks(ctx, t, |_, last, end| if last && !end { hit(Act::Drop) } else { Act::Keep }, b"\n")?
        }
        "paragraphs" => {
            ctx.phase("Joining lines", t.len());
            breaks(ctx, t, |first, last, end| if first && last && !end { hit(Act::Space) } else { Act::Keep }, b"\n")?
        }
        m => {
            let with = if m == "replace" { o.text("with") } else { Vec::new() };
            // The line break that ends the text separates nothing, so nothing is put there.
            let end = t.len();
            let cut = if m == "replace" && end > 0 && t.byte(end - 1)? == b'\n' {
                giant_ends(t, 0, end)?.0
            } else {
                end
            };
            let (r, k) = replace_breaks(ctx, &t.slice(0, cut), &with)?;
            n.store(k + (cut < end) as u64, Relaxed);
            r
        }
    };
    Ok(Output::msg(r, format!("{} removed", plural(n.into_inner(), "line break", "line breaks"))))
}

// ------------------------------------------------------------------------------- wrapping

/// Wraps text as it streams by. Holds at most about one row.
struct Wrap<'a> {
    width: usize,
    cut: bool,
    trim: bool,
    justify: bool,
    eol: &'a [u8],
    /// Characters in the current row, including spaces already written.
    col: usize,
    row: Vec<u8>,
    word: Vec<u8>,
    word_chars: usize,
    /// Spaces waiting for the next word (only when trimming).
    gap: Vec<u8>,
    gap_chars: usize,
    /// Inside a word that is too long and is passed on as it comes.
    through: bool,
    /// The last row was broken in the middle of a word, exactly at the edge.
    split: bool,
}

impl<'a> Wrap<'a> {
    fn new(eol: &'a [u8], width: usize, cut: bool, trim: bool, justify: bool) -> Self {
        Wrap {
            width,
            cut,
            trim,
            justify,
            eol,
            col: 0,
            row: Vec::new(),
            word: Vec::new(),
            word_chars: 0,
            gap: Vec::new(),
            gap_chars: 0,
            through: false,
            split: false,
        }
    }
    /// Finish the current row because the next word doesn't fit.
    fn new_row(&mut self, v: &mut Vec<u8>) {
        if self.justify {
            stretch(&self.row, self.col, self.width, v);
        } else {
            v.extend_from_slice(&self.row);
        }
        v.extend_from_slice(self.eol);
        self.row.clear();
        self.col = 0;
        self.gap.clear();
        self.gap_chars = 0;
    }
    fn place_word(&mut self, v: &mut Vec<u8>) {
        if self.word_chars == 0 {
            return;
        }
        if self.split || self.col > 0 && self.col + self.gap_chars + self.word_chars > self.width {
            self.new_row(v);
        }
        if !(self.trim && self.col == 0) {
            self.row.extend_from_slice(&self.gap);
            self.col += self.gap_chars;
        }
        self.gap.clear();
        self.gap_chars = 0;
        self.split = false;
        self.row.extend_from_slice(&self.word);
        self.col += self.word_chars;
        self.word.clear();
        self.word_chars = 0;
    }
    /// The word is longer than a row.
    fn long_word(&mut self, v: &mut Vec<u8>) {
        if self.split || self.col > 0 {
            self.new_row(v);
        }
        self.gap.clear();
        self.gap_chars = 0;
        if self.cut {
            v.extend_from_slice(&self.word);
            self.split = true;
        } else {
            v.extend_from_slice(&self.word);
            self.through = true;
            self.col = self.width + 1;
        }
        self.word.clear();
        self.word_chars = 0;
    }
    /// Part of a word. It may continue in the next call.
    fn word_part(&mut self, mut d: &[u8], v: &mut Vec<u8>) {
        while !d.is_empty() {
            if self.through {
                v.extend_from_slice(d);
                return;
            }
            let room = self.width - self.word_chars;
            let n = count_chars(d);
            if n <= room {
                self.word.extend_from_slice(d);
                self.word_chars += n;
                return;
            }
            // More comes after a full row's worth, so this word is too long.
            let mut e = 0;
            for _ in 0..room {
                e += 1;
                while e < d.len() && d[e] & 0xC0 == 0x80 {
                    e += 1;
                }
            }
            self.word.extend_from_slice(&d[..e]);
            self.word_chars = self.width;
            d = &d[e..];
            self.long_word(v);
        }
    }
    fn spaces(&mut self, d: &[u8], v: &mut Vec<u8>) {
        self.place_word(v);
        self.through = false;
        if self.trim {
            // More spaces than fit in a row only ever end one.
            let n = d.len().min((self.width + 1).saturating_sub(self.gap_chars));
            self.gap.extend_from_slice(&d[..n]);
            self.gap_chars += n;
        } else {
            if self.split {
                self.split = false;
                self.col = self.width;
            }
            self.row.extend_from_slice(d);
            self.col = self.col.saturating_add(d.len());
            if self.row.len() > self.width * 4 + 4096 {
                v.append(&mut self.row);
            }
        }
    }
    fn feed(&mut self, d: &[u8], v: &mut Vec<u8>) {
        let mut p = 0;
        while p < d.len() {
            let sp = d[p].is_ascii_whitespace();
            let e = p + d[p..].iter().position(|c| c.is_ascii_whitespace() != sp).unwrap_or(d.len() - p);
            if sp {
                self.spaces(&d[p..e], v);
            } else {
                self.word_part(&d[p..e], v);
            }
            p = e;
        }
    }
    fn end_line(&mut self, v: &mut Vec<u8>) {
        self.place_word(v);
        v.extend_from_slice(&self.row);
        *self = Wrap::new(self.eol, self.width, self.cut, self.trim, self.justify);
    }
}

/// Spread the missing characters over the gaps between words.
fn stretch(row: &[u8], col: usize, width: usize, v: &mut Vec<u8>) {
    let words: Vec<&[u8]> = row.split(|c| c.is_ascii_whitespace()).filter(|w| !w.is_empty()).collect();
    let gaps = words.len().saturating_sub(1);
    if gaps == 0 || col > width {
        return v.extend_from_slice(row);
    }
    let blank = width - words.iter().map(|w| count_chars(w)).sum::<usize>();
    for (i, w) in words.iter().enumerate() {
        v.extend_from_slice(w);
        if i < gaps {
            v.resize(v.len() + blank / gaps + usize::from(i < blank % gaps), b' ');
        }
    }
}

fn wrapped(ctx: &Ctx, t: &Tree, eol: &[u8], width: usize, cut: bool, trim: bool, just: bool) -> Result<Tree> {
    ctx.phase("Wrapping", t.len());
    transform_lines(
        ctx,
        t,
        |b, o| {
            let v = o.raw();
            v.reserve(b.data.len() + b.data.len() / 16);
            let mut w = Wrap::new(eol, width, cut, trim, just);
            for (s, c, e) in lines(b.data) {
                w.feed(&b.data[s..c], v);
                w.end_line(v);
                v.extend_from_slice(&b.data[c..e]);
            }
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            let mut w = Wrap::new(eol, width, cut, trim, just);
            let mut v = Vec::new();
            sub_blocks(ctx, t, a, c, Cut::Char, |_, d, last| {
                w.feed(d, &mut v);
                if last {
                    w.end_line(&mut v);
                }
                s.write(&v)?;
                v.clear();
                Ok(())
            })?;
            s.copy(t, c, b)
        },
    )
}

fn word_wrap(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let eol = eol_of(&t[0])?;
    let (width, n) = (o.int("width") as usize, o.int("columns") as u64);
    let r = wrapped(ctx, &t[0], eol, width, o.bool("break_words"), o.bool("trim"), false)?;
    let rows = line_total(&r, ensure_index(ctx, &r)?)?;
    if n == 1 || rows == 0 {
        return Ok(Output::msg(r, plural(rows, "line", "lines")));
    }
    // Read down the first column, then the next one, like a newspaper.
    let high = rows.div_ceil(n);
    let start = |row: u64| r.line_start(row.min(rows)).unwrap_or(r.len());
    let cols: Vec<Tree> = (0..n).map(|i| r.slice(start(i * high), start((i + 1) * high))).filter(|c| !c.is_empty()).collect();
    let gap = " ".repeat(o.int("gap") as usize);
    let z = Zip {
        delims: vec![gap.into_bytes()],
        join: eol.to_vec(),
        pad_to: Some(width),
        ..Default::default()
    };
    let r = zip_rows(ctx, &cols, &z)?;
    Ok(Output::msg(r.concat(&Tree::from_bytes(eol.to_vec())), plural(high, "line", "lines")))
}

fn justify(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let eol = eol_of(&t[0])?;
    Ok(Output::one(wrapped(ctx, &t[0], eol, o.int("width") as usize, o.bool("break_words"), true, true)?))
}

// -------------------------------------------------------------------------------- padding

fn filler(fill: &str, n: usize, v: &mut Vec<u8>) {
    if fill.len() == 1 {
        v.resize(v.len() + n, fill.as_bytes()[0]);
    } else {
        for c in fill.chars().cycle().take(n) {
            v.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
}

fn padded(ctx: &Ctx, t: &Tree, width: usize, fill: &str, split: impl Fn(usize) -> (usize, usize) + Sync) -> Result<Tree> {
    if fill.is_empty() {
        return Err(Error::Msg("Enter something to fill the lines with.".into()));
    }
    ctx.phase("Padding", t.len());
    transform_lines(
        ctx,
        t,
        |b, o| {
            let v = o.raw();
            for (s, c, e) in lines(b.data) {
                let l = &b.data[s..c];
                let (x, y) = split(width.saturating_sub(count_chars(l)));
                filler(fill, x, v);
                v.extend_from_slice(l);
                filler(fill, y, v);
                v.extend_from_slice(&b.data[c..e]);
            }
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            let n = chars_in(t, a, c)?;
            let (x, y) = split((width as u64).saturating_sub(n) as usize);
            let mut v = Vec::new();
            filler(fill, x, &mut v);
            s.write(&v)?;
            s.copy(t, a, c)?;
            v.clear();
            filler(fill, y, &mut v);
            s.write(&v)?;
            s.copy(t, c, b)
        },
    )
}

fn center(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    Ok(Output::one(padded(ctx, &t[0], o.int("width") as usize, o.str("fill"), |n| (n / 2, n - n / 2))?))
}
fn pad(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let left = o.str("side") == "left";
    Ok(Output::one(padded(ctx, &t[0], o.int("width") as usize, o.str("fill"), |n| if left { (n, 0) } else { (0, n) })?))
}
