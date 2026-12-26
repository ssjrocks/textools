//! Searching and replacing in texts of any size, plain or with regular expressions.

use crate::ctx::{Ctx, Error, Result, MIB};
use crate::pipe::*;
use crate::tree::Tree;
use memchr::memmem;
use regex::bytes::{Regex, RegexBuilder};
use regex_syntax::hir::{Class, Hir, HirKind, Look};

/// First occurrence of a plain needle in `[a, b)`.
pub fn find_literal(t: &Tree, a: u64, b: u64, needle: &[u8]) -> Result<Option<u64>> {
    if needle.is_empty() {
        return Ok(Some(a));
    }
    let f = memmem::Finder::new(needle);
    let step = MIB.max(needle.len() as u64 * 4);
    let mut p = a;
    while p + needle.len() as u64 <= b {
        let w = t.read(p, (p + step).min(b))?;
        if let Some(i) = f.find(&w) {
            return Ok(Some(p + i as u64));
        }
        if p + w.len() as u64 >= b {
            break;
        }
        p += (w.len() - (needle.len() - 1)) as u64;
    }
    Ok(None)
}

#[derive(Clone, Default, Debug)]
pub struct Query {
    pub text: String,
    pub regex: bool,
    pub case: bool,
    pub word: bool,
    /// Treat `\r\n` as one line ending in `^`, `$` and `.`.
    pub crlf: bool,
}

pub enum Engine {
    Plain(memmem::Finder<'static>, usize),
    Re(Regex),
}

pub struct Matcher {
    engine: Engine,
    /// A match can contain a newline.
    pub multiline: bool,
    /// Longest possible match, if there is a limit.
    max_len: Option<usize>,
    /// Uses `\A` or `\z`.
    pub text_anchor: bool,
    pub regex: Option<Regex>,
}

fn can_match_nl(h: &Hir) -> bool {
    match h.kind() {
        HirKind::Literal(l) => l.0.contains(&b'\n'),
        HirKind::Class(Class::Unicode(c)) => {
            c.ranges().iter().any(|r| r.start() <= '\n' && '\n' <= r.end())
        }
        HirKind::Class(Class::Bytes(c)) => {
            c.ranges().iter().any(|r| r.start() <= b'\n' && b'\n' <= r.end())
        }
        HirKind::Repetition(r) => can_match_nl(&r.sub),
        HirKind::Capture(c) => can_match_nl(&c.sub),
        HirKind::Concat(v) | HirKind::Alternation(v) => v.iter().any(can_match_nl),
        _ => false,
    }
}

impl Matcher {
    pub fn new(q: &Query) -> Result<Matcher> {
        if q.text.is_empty() {
            return Err(Error::Msg("Enter something to search for.".into()));
        }
        if !q.regex && q.case && !q.word {
            let b = q.text.as_bytes().to_vec();
            return Ok(Matcher {
                multiline: b.contains(&b'\n'),
                max_len: Some(b.len()),
                text_anchor: false,
                engine: Engine::Plain(memmem::Finder::new(&b).into_owned(), b.len()),
                regex: None,
            });
        }
        let mut p = if q.regex { format!("(?:{})", q.text) } else { regex::escape(&q.text) };
        if q.word {
            p = format!(r"\b{{start-half}}{p}\b{{end-half}}");
        }
        let bad = |e: String| {
            let line = e.lines().rev().find(|l| l.starts_with("error:")).unwrap_or(&e).to_string();
            Error::Msg(format!("Can't use this regular expression: {}", line.trim_start_matches("error: ")))
        };
        let re = RegexBuilder::new(&p)
            .case_insensitive(!q.case)
            .multi_line(true)
            .crlf(q.crlf)
            .size_limit(64 << 20)
            .dfa_size_limit(16 << 20)
            .build()
            .map_err(|e| bad(e.to_string()))?;
        let hir = regex_syntax::ParserBuilder::new()
            .case_insensitive(!q.case)
            .multi_line(true)
            .crlf(q.crlf)
            .utf8(false)
            .build()
            .parse(&p)
            .map_err(|e| bad(e.to_string()))?;
        let pr = hir.properties();
        Ok(Matcher {
            multiline: can_match_nl(&hir),
            max_len: pr.maximum_len(),
            text_anchor: pr.look_set().contains(Look::Start) || pr.look_set().contains(Look::End),
            engine: Engine::Re(re.clone()),
            regex: Some(re),
        })
    }

    /// First match in `h` starting at or after `at`.
    #[inline]
    pub fn find_at(&self, h: &[u8], at: usize) -> Option<(usize, usize)> {
        match &self.engine {
            Engine::Plain(f, n) => f.find(&h[at..]).map(|i| (at + i, at + i + n)),
            Engine::Re(r) => r.find_at(h, at).map(|m| (m.start(), m.end())),
        }
    }
    pub fn is_match(&self, h: &[u8]) -> bool {
        self.find_at(h, 0).is_some()
    }

    /// Text to look at past the end of a block so matches starting in the block are complete.
    fn ahead(&self, ctx: &Ctx) -> u64 {
        match self.max_len {
            Some(n) => n as u64 + 4,
            None => MIB.max(ctx.block / 4).min(ctx.giant.max(64)),
        }
    }
}

/// A stretch of text with enough around it to search `[start, end)`.
struct Window<'a> {
    t: &'a Tree,
    m: &'a Matcher,
    /// Offset of `buf` in the text.
    base: u64,
    buf: Vec<u8>,
    end: u64,
    max: u64,
}

impl<'a> Window<'a> {
    fn new(ctx: &Ctx, t: &'a Tree, m: &'a Matcher, start: u64, end: u64, whole_lines: bool) -> Result<Self> {
        let base = char_floor(t, start.saturating_sub(8))?;
        let ahead = if whole_lines && !m.multiline { 0 } else { m.ahead(ctx) };
        let to = (end + ahead).min(t.len());
        Ok(Window { t, m, base, buf: t.read(base, to)?, end, max: (ctx.giant * 8).max(ahead * 16) })
    }
    fn at_eof(&self) -> bool {
        self.base + self.buf.len() as u64 >= self.t.len()
    }
    /// Next match starting at or after `from` and before the end of the block.
    /// `no_empty`: position where an empty match isn't allowed (right after a match).
    fn next(&mut self, from: u64, no_empty: Option<u64>) -> Result<Option<(u64, u64)>> {
        let mut at = (from - self.base) as usize;
        loop {
            if at > self.buf.len() {
                return Ok(None);
            }
            let Some((s, e)) = self.m.find_at(&self.buf, at) else { return Ok(None) };
            let (ps, pe) = (self.base + s as u64, self.base + e as u64);
            // The very end of the text belongs to the last block.
            if ps > self.end || (ps == self.end && ps < self.t.len()) {
                return Ok(None);
            }
            if e == self.buf.len()
                && !self.at_eof()
                && self.m.max_len.is_none_or(|n| n > e - s)
                && (self.buf.len() as u64) < self.max
                && (self.m.multiline || pe > self.end)
            {
                // The match may go on past what was read: read more and look again.
                let have = self.base + self.buf.len() as u64;
                let more = self.t.read(have, have + (self.buf.len() as u64).max(MIB))?;
                self.buf.extend_from_slice(&more);
                continue;
            }
            if s == e && no_empty == Some(ps) {
                at = s + 1;
                while at < self.buf.len() && self.buf[at] & 0xC0 == 0x80 {
                    at += 1;
                }
                continue;
            }
            return Ok(Some((ps, pe)));
        }
    }
}

fn whole_text_check(ctx: &Ctx, t: &Tree, m: &Matcher) -> Result<bool> {
    if m.text_anchor && t.len() > ctx.giant.max(16 * MIB) {
        return Err(Error::Msg(
            "\\A and \\z only work on smaller texts. Use ^ and $ to match line starts and ends.".into(),
        ));
    }
    Ok(m.text_anchor)
}

/// Next match at or after `from`.
pub fn search(ctx: &Ctx, t: &Tree, m: &Matcher, from: u64) -> Result<Option<(u64, u64)>> {
    if whole_text_check(ctx, t, m)? || t.is_empty() {
        let v = t.to_vec()?;
        return Ok(m.find_at(&v, from as usize).map(|(a, b)| (a as u64, b as u64)));
    }
    let ls = t.rfind_nl(from, ctx.giant)?.map_or(from.saturating_sub(ctx.giant), |p| p + 1);
    let sub = t.slice(ls, t.len());
    if sub.is_empty() {
        return Window::new(ctx, t, m, from, t.len(), false)?.next(from, None);
    }
    let mut found = None;
    let one = |a: u64, b: u64, lines: bool| -> Result<Option<(u64, u64)>> {
        let (a, b) = ((a + ls).max(from), b + ls);
        if a > b {
            return Ok(None);
        }
        Window::new(ctx, t, m, a, b, lines)?.next(a, None)
    };
    let r = par_blocks(
        ctx,
        &sub,
        Cut::Line,
        false,
        || (),
        |_, b| one(b.off, b.off + b.data.len() as u64, true),
        |_, item| {
            let f = match item {
                Item::Block(f) => f,
                Item::Giant(a, b) => {
                    let mut p = a;
                    let mut f = None;
                    while p < b && f.is_none() {
                        ctx.check()?;
                        let e = char_floor(&sub, (p + ctx.block).min(b))?.max(p + 1);
                        f = one(p, e, false)?;
                        p = e;
                    }
                    f
                }
            };
            if f.is_some() {
                found = f;
                return Err(Error::Stop);
            }
            Ok(())
        },
        |_| Ok(()),
    );
    match r {
        Ok(()) | Err(Error::Stop) => Ok(found),
        Err(e) => Err(e),
    }
}

/// Last match that starts before `before`.
pub fn search_back(ctx: &Ctx, t: &Tree, m: &Matcher, before: u64) -> Result<Option<(u64, u64)>> {
    let last_in = |a: u64, b: u64| -> Result<Option<(u64, u64)>> {
        let mut w = Window::new(ctx, t, m, a, b, false)?;
        let (mut p, mut no, mut last) = (a, None, None);
        while let Some((s, e)) = w.next(p, no)? {
            if s >= before {
                break;
            }
            last = Some((s, e));
            p = e;
            no = Some(e);
        }
        Ok(last)
    };
    if whole_text_check(ctx, t, m)? {
        return last_in(0, t.len());
    }
    let sub = t.slice(0, before);
    let mut found = None;
    let r = par_blocks(
        ctx,
        &sub,
        Cut::Line,
        true,
        || (),
        |_, b| last_in(b.off, b.off + b.data.len() as u64),
        |_, item| {
            let f = match item {
                Item::Block(f) => f,
                Item::Giant(a, b) => {
                    let mut e = b;
                    let mut f = None;
                    while e > a && f.is_none() {
                        ctx.check()?;
                        let p = char_floor(&sub, e.saturating_sub(ctx.block).max(a))?;
                        let p = if p >= e { a } else { p };
                        f = last_in(p, e)?;
                        e = p;
                    }
                    f
                }
            };
            if f.is_some() {
                found = f;
                return Err(Error::Stop);
            }
            Ok(())
        },
        |_| Ok(()),
    );
    match r {
        Ok(()) | Err(Error::Stop) => Ok(found),
        Err(e) => Err(e),
    }
}

/// Is there a match inside one line that isn't in memory?
pub fn range_matches(ctx: &Ctx, t: &Tree, m: &Matcher, a: u64, b: u64) -> Result<bool> {
    let line = t.slice(a, b);
    let mut p = 0;
    while p < line.len() {
        ctx.check()?;
        let e = char_floor(&line, (p + ctx.block).min(line.len()))?.max(p + 1);
        if Window::new(ctx, &line, m, p, e, false)?.next(p, None)?.is_some() {
            return Ok(true);
        }
        p = e;
    }
    Ok(false)
}

/// Replacement text, possibly with references to groups.
pub enum Template {
    Plain(Vec<u8>),
    Parts(Vec<Part>),
}
pub enum Part {
    Lit(Vec<u8>),
    Group(usize),
}

impl Template {
    /// Understands `$1`, `${1}`, `${name}`, `$&`, `$$`, `\1` and `\n \t \r \\`.
    pub fn parse(s: &str, re: &Regex) -> Template {
        let b: Vec<char> = s.chars().collect();
        let groups = re.captures_len();
        let mut v: Vec<Part> = Vec::new();
        let mut lit = String::new();
        let mut i = 0;
        let number = |from: usize| -> Option<(usize, usize)> {
            // Two digits only if such a group exists, as in JavaScript.
            let d = |k: usize| b.get(k).and_then(|c| c.to_digit(10)).map(|x| x as usize);
            let a = d(from)?;
            if let Some(c) = d(from + 1) {
                if a * 10 + c < groups && a * 10 + c > 0 {
                    return Some((a * 10 + c, 2));
                }
            }
            (a < groups).then_some((a, 1))
        };
        while i < b.len() {
            let mut group = None;
            match (b[i], b.get(i + 1)) {
                ('$', Some('$')) => {
                    lit.push('$');
                    i += 2;
                    continue;
                }
                ('$', Some('&')) => group = Some((0, 2)),
                ('$', Some('{')) => {
                    if let Some(e) = b[i..].iter().position(|c| *c == '}') {
                        let name: String = b[i + 2..i + e].iter().collect();
                        let g = name.parse().ok().filter(|n| *n < groups).or_else(|| {
                            re.capture_names().position(|n| n == Some(name.as_str()))
                        });
                        group = g.map(|g| (g, e + 1));
                    }
                }
                ('$', Some(_)) => group = number(i + 1).map(|(g, n)| (g, n + 1)),
                ('\\', Some(c)) => {
                    let r = match c {
                        'n' => Some('\n'),
                        't' => Some('\t'),
                        'r' => Some('\r'),
                        '\\' => Some('\\'),
                        _ => None,
                    };
                    if let Some(r) = r {
                        lit.push(r);
                        i += 2;
                        continue;
                    }
                    group = number(i + 1).map(|(g, n)| (g, n + 1));
                }
                _ => {}
            }
            match group {
                Some((g, n)) => {
                    if !lit.is_empty() {
                        v.push(Part::Lit(std::mem::take(&mut lit).into_bytes()));
                    }
                    v.push(Part::Group(g));
                    i += n;
                }
                None => {
                    lit.push(b[i]);
                    i += 1;
                }
            }
        }
        if v.is_empty() {
            return Template::Plain(lit.into_bytes());
        }
        if !lit.is_empty() {
            v.push(Part::Lit(lit.into_bytes()));
        }
        Template::Parts(v)
    }

    pub fn expand(&self, m: &Matcher, hay: &[u8], s: usize, out: &mut Vec<u8>) {
        match self {
            Template::Plain(b) => out.extend_from_slice(b),
            Template::Parts(v) => {
                let c = m.regex.as_ref().and_then(|r| r.captures_at(hay, s));
                for p in v {
                    match p {
                        Part::Lit(b) => out.extend_from_slice(b),
                        Part::Group(g) => {
                            if let Some(x) = c.as_ref().and_then(|c| c.get(*g)) {
                                out.extend_from_slice(x.as_bytes());
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Replace all matches. Returns the new text and how many matches there were.
pub fn replace_all(ctx: &Ctx, t: &Tree, m: &Matcher, rep: &Template) -> Result<(Tree, u64)> {
    rewrite(ctx, t, m, rep, false)
}

/// Collect all matches, each on a line of its own.
pub fn extract_all(ctx: &Ctx, t: &Tree, m: &Matcher) -> Result<(Tree, u64)> {
    rewrite(ctx, t, m, &Template::Parts(vec![Part::Group(0), Part::Lit(b"\n".to_vec())]), true)
}

fn rewrite(ctx: &Ctx, t: &Tree, m: &Matcher, rep: &Template, only: bool) -> Result<(Tree, u64)> {
    if whole_text_check(ctx, t, m)? || t.is_empty() {
        let v = t.to_vec()?;
        let (mut out, mut n, mut p, mut no) = (Vec::new(), 0, 0, None);
        let mut at = 0;
        while at <= v.len() {
            let Some((s, e)) = m.find_at(&v, at) else { break };
            if s == e && no == Some(s) {
                at = s + 1;
                continue;
            }
            if !only {
                out.extend_from_slice(&v[p..s]);
            }
            rep.expand(m, &v, s, &mut out);
            n += 1;
            p = e;
            at = e;
            no = Some(e);
        }
        if !only {
            out.extend_from_slice(&v[p..]);
        }
        return Ok((Tree::from_bytes(out), n));
    }

    struct Done {
        /// Replaced text of the block as (range kept from the input, new bytes) steps.
        keeps: Vec<(u64, u64, usize)>,
        new: Vec<u8>,
        count: u64,
        /// Where the block's output ends in the input.
        end: u64,
        empty_first: bool,
        /// The last thing in the block was a match, so no empty match may follow it.
        by_match: bool,
    }
    let thr = copy_threshold(ctx, t);
    let one = |start: u64, end: u64, lines: bool, no_empty: Option<u64>| -> Result<Done> {
        let mut w = Window::new(ctx, t, m, start, end, lines)?;
        let mut d = Done { keeps: Vec::new(), new: Vec::new(), count: 0, end, empty_first: false, by_match: false };
        let (mut p, mut at, mut no) = (start, start, no_empty);
        // Short unchanged stretches are copied into `new`, long ones are kept by reference.
        let keep = |d: &mut Done, w: &Window, a: u64, b: u64| {
            if only {
                return;
            }
            if b - a >= thr || (a == start && b == end && d.new.is_empty()) {
                d.keeps.push((a, b, d.new.len()));
            } else {
                d.new.extend_from_slice(&w.buf[(a - w.base) as usize..(b - w.base) as usize]);
            }
        };
        while let Some((s, e)) = w.next(at, no)? {
            if d.count == 0 && s == e && s == start {
                d.empty_first = true;
            }
            keep(&mut d, &w, p, s);
            rep.expand(m, &w.buf, (s - w.base) as usize, &mut d.new);
            d.count += 1;
            p = e;
            at = e;
            no = Some(e);
        }
        if p < end {
            keep(&mut d, &w, p, end);
        } else {
            d.end = p;
            d.by_match = true;
        }
        Ok(d)
    };

    let mut sink = Sink::new(ctx, t.len(), thr);
    let mut total = 0;
    let mut carry: (u64, bool) = (0, false); // input consumed so far, ended by a match
    {
        let mut put = |start: u64, end: u64, lines: bool, d: Option<Done>| -> Result<()> {
            if carry.0 > end || (carry.0 == end && carry.0 > start) {
                return Ok(());
            }
            let redo = carry.0 > start || (carry.0 == start && carry.1 && d.as_ref().is_none_or(|d| d.empty_first));
            let d = match d {
                Some(d) if !redo => d,
                _ => one(carry.0.max(start), end, lines, carry.1.then_some(carry.0))?,
            };
            let mut n = 0;
            for (a, b, at) in d.keeps {
                sink.write(&d.new[n..at])?;
                n = at;
                sink.copy(t, a, b)?;
            }
            sink.write(&d.new[n..])?;
            total += d.count;
            carry = (d.end, d.by_match);
            Ok(())
        };
        par_blocks(
            ctx,
            t,
            Cut::Line,
            false,
            || (),
            |_, b| one(b.off, b.off + b.data.len() as u64, true, None).map(|d| (b.off, b.off + b.data.len() as u64, d)),
            |_, item| match item {
                Item::Block((s, e, d)) => put(s, e, true, Some(d)),
                Item::Giant(a, b) => {
                    let mut p = a;
                    while p < b {
                        ctx.check()?;
                        let e = char_floor(t, (p + ctx.block).min(b))?.max(p + 1);
                        put(p, e, false, None)?;
                        p = e;
                    }
                    Ok(())
                }
            },
            |_| Ok(()),
        )?;
    }
    Ok((sink.finish()?, total))
}

/// Count all matches.
pub fn count_all(ctx: &Ctx, t: &Tree, m: &Matcher) -> Result<u64> {
    if !m.multiline && !m.text_anchor && matches!(m.engine, Engine::Plain(..)) {
        let n = std::sync::atomic::AtomicU64::new(0);
        par_blocks(
            ctx,
            t,
            Cut::Line,
            false,
            || (),
            |_, b| {
                let Engine::Plain(f, _) = &m.engine else { unreachable!() };
                Ok(f.find_iter(b.data).count() as u64)
            },
            |_, item| {
                let c = match item {
                    Item::Block(c) => c,
                    Item::Giant(a, b) => replace_all(ctx, &t.slice(a, b), m, &Template::Plain(Vec::new()))?.1,
                };
                n.fetch_add(c, std::sync::atomic::Ordering::Relaxed);
                Ok(())
            },
            |_| Ok(()),
        )?;
        return Ok(n.into_inner());
    }
    Ok(replace_all(ctx, t, m, &Template::Plain(Vec::new()))?.1)
}

/// Matches that touch `[a, b)`, for highlighting what is on screen.
pub fn matches_in(ctx: &Ctx, t: &Tree, m: &Matcher, a: u64, b: u64, max: usize) -> Result<Vec<(u64, u64)>> {
    let mut w = Window::new(ctx, t, m, a, b, false)?;
    let (mut p, mut no, mut v) = (a, None, Vec::new());
    while let Some((s, e)) = w.next(p, no)? {
        if e > s {
            v.push((s, e));
        }
        if v.len() >= max {
            break;
        }
        p = e;
        no = Some(e);
    }
    Ok(v)
}
