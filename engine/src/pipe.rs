//! Parallel block pipeline. The input is cut into blocks at safe places (line ends, spaces
//! or character edges), workers transform blocks at the same time, and results are put
//! back in order. Unchanged stretches are passed on as references, not copied.

use crate::ctx::{Ctx, Error, Result};
use crate::store::{count_nl, IndexBuilder, Spill};
use crate::tree::{push_merge, Piece, Reader, Tree};
use memchr::{memchr, memrchr};
use std::sync::{Condvar, Mutex};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cut {
    /// Blocks hold whole lines. Lines too long for memory arrive as "giant" items.
    Line,
    /// Blocks end after white space (or at a character edge inside an endless word).
    Word,
    /// Like `Word`, but words and runs of spaces are never split; endless ones arrive as
    /// "giant" items.
    Token,
    /// Blocks end before a plain ASCII character where possible, never inside a character.
    Char,
}

pub struct Blk<'a> {
    pub idx: u64,
    /// Where the block starts in the input.
    pub off: u64,
    pub data: &'a [u8],
}

fn is_cont(b: u8) -> bool {
    b & 0xC0 == 0x80
}

/// Move `p` back so it doesn't fall inside a UTF-8 character.
pub fn char_floor(t: &Tree, p: u64) -> Result<u64> {
    if p == 0 || p >= t.len() {
        return Ok(p.min(t.len()));
    }
    let a = p.saturating_sub(3);
    let w = t.read(a, p + 1)?;
    let i = w.len() - 1;
    for back in 0..=i.min(3) {
        if !is_cont(w[i - back]) {
            return Ok(p - back as u64);
        }
    }
    Ok(p) // not valid UTF-8: any place is as good as another
}

/// A place at or before `p` (but after `lo`) that suits the cut mode. Going backwards, `lo` is
/// the start of the text and fine too.
fn soft_cut(t: &Tree, lo: u64, p: u64, cut: Cut, back: bool) -> Result<u64> {
    let a = lo.max(p.saturating_sub(16 << 10));
    let w = t.read(a, (p + 1).min(t.len()))?;
    let hi = (p - a) as usize;
    let mut second = None;
    for i in (1..=hi.min(w.len().saturating_sub(1))).rev() {
        let (x, y) = (w[i - 1], w[i]);
        let ok = match cut {
            Cut::Word => {
                // Without spaces, at least don't cut through a word.
                if second.is_none() && x.is_ascii_punctuation() && x != b'\'' && y < 0x80 {
                    second = Some(i);
                }
                x.is_ascii_whitespace() && !y.is_ascii_whitespace() && y < 0x80
            }
            // Nothing before a plain character ever belongs to it, so accents and joined
            // emoji stay whole.
            _ => y < 0x80 && !(x == b'\r' && y == b'\n'),
        };
        if ok {
            return Ok(a + i as u64);
        }
    }
    if let Some(i) = second {
        return Ok(a + i as u64);
    }
    let c = cluster_floor(t, lo, p)?;
    Ok(if c > lo || back { c } else { p })
}

/// Move `p` back so it falls between two characters as people see them (an accent stays with
/// its letter, a family emoji stays one picture).
fn cluster_floor(t: &Tree, lo: u64, p: u64) -> Result<u64> {
    let a = char_floor(t, p.saturating_sub(256).max(lo))?;
    let w = t.read(a, char_floor(t, (p + 32).min(t.len()))?)?;
    if let Ok(s) = std::str::from_utf8(&w) {
        let hit = s.grapheme_indices(true).map(|(i, _)| a + i as u64).take_while(|i| *i <= p).last();
        // The start of the window needn't be the start of a character.
        if let Some(c) = hit.filter(|c| *c > a || a == lo) {
            return Ok(c);
        }
    }
    char_floor(t, p)
}

/// First place in `(a, b)` where a word starts after white space.
fn token_fwd(t: &Tree, a: u64, b: u64) -> Result<Option<u64>> {
    let mut p = a;
    let mut step = 4 << 10;
    while p + 1 < b {
        let w = t.read(p, (p + step).min(b))?;
        if let Some(i) = (1..w.len()).find(|&i| w[i - 1].is_ascii_whitespace() && !w[i].is_ascii_whitespace()) {
            return Ok(Some(p + i as u64));
        }
        p += w.len() as u64 - 1;
        step = (step * 4).min(1 << 20);
    }
    Ok(None)
}
/// Last such place in `(lo, p]`.
fn token_back(t: &Tree, p: u64, lo: u64) -> Result<Option<u64>> {
    let mut e = (p + 1).min(t.len());
    let mut step = 4 << 10;
    while e > lo + 1 {
        let s = e.saturating_sub(step).max(lo);
        let w = t.read(s, e)?;
        if let Some(i) =
            (1..w.len()).rev().find(|&i| w[i - 1].is_ascii_whitespace() && !w[i].is_ascii_whitespace())
        {
            return Ok(Some(s + i as u64));
        }
        e = s + 1;
        step = (step * 4).min(1 << 20);
    }
    Ok(None)
}

struct Cutter<'a> {
    t: &'a Tree,
    cut: Cut,
    back: bool,
    block: u64,
    giant: u64,
    /// Forward: next block start. Backward: next block end.
    pos: u64,
}

impl Cutter<'_> {
    fn finished(&self) -> bool {
        if self.back {
            self.pos == 0
        } else {
            self.pos >= self.t.len()
        }
    }
    /// Next block as (start, end, is a giant line).
    fn next(&mut self) -> Result<(u64, u64, bool)> {
        let r = if self.back { self.next_back()? } else { self.next_fwd()? };
        self.pos = if self.back { r.0 } else { r.1 };
        Ok(r)
    }
    fn next_fwd(&self) -> Result<(u64, u64, bool)> {
        let (s, len) = (self.pos, self.t.len());
        if len - s <= self.block {
            return Ok((s, len, false));
        }
        let target = s + self.block;
        if self.cut == Cut::Token {
            let look = self.giant.max(self.block * 2);
            if let Some(p) = token_back(self.t, target, s)? {
                return Ok((s, p, false));
            }
            if let Some(p) = token_fwd(self.t, target, (s + look).min(len))? {
                return Ok((s, p, false));
            }
            if len - s <= look {
                return Ok((s, len, false));
            }
            return Ok((s, token_fwd(self.t, target, len)?.unwrap_or(len), true));
        }
        if self.cut != Cut::Line {
            return Ok((s, soft_cut(self.t, s, target, self.cut, false)?, false));
        }
        if let Some(p) = self.t.rfind_nl(target, target - s)? {
            return Ok((s, p + 1, false));
        }
        if let Some(p) = self.t.find_nl(target, self.giant.saturating_sub(self.block))? {
            return Ok((s, p + 1, false));
        }
        if len - s <= self.giant {
            return Ok((s, len, false));
        }
        let end = self.t.find_nl(target, u64::MAX)?.map_or(len, |p| p + 1);
        Ok((s, end, true))
    }
    fn next_back(&self) -> Result<(u64, u64, bool)> {
        let e = self.pos;
        if e <= self.block {
            // Whole lines may still be giant relative to a tiny limit, never here: it fits a block.
            return Ok((0, e, false));
        }
        let target = e - self.block;
        if self.cut == Cut::Token {
            let look = self.giant.max(self.block * 2);
            if let Some(p) = token_fwd(self.t, target, e)? {
                return Ok((p, e, false));
            }
            if let Some(p) = token_back(self.t, target, e.saturating_sub(look))? {
                return Ok((p, e, false));
            }
            if e <= look {
                return Ok((0, e, false));
            }
            return Ok((token_back(self.t, target, 0)?.unwrap_or(0), e, true));
        }
        if self.cut != Cut::Line {
            let c = soft_cut(self.t, 0, target, self.cut, true)?;
            return Ok((c, e, false));
        }
        // A newline inside (excluding the one that ends the block) gives the start.
        if let Some(p) = self.t.find_nl(target, self.block - 1)? {
            return Ok((p + 1, e, false));
        }
        if let Some(p) = self.t.rfind_nl(target, self.giant.saturating_sub(self.block))? {
            return Ok((p + 1, e, false));
        }
        if e <= self.giant {
            return Ok((0, e, false));
        }
        let s = self.t.rfind_nl(target, u64::MAX)?.map_or(0, |p| p + 1);
        Ok((s, e, true))
    }
}

pub enum Item<T> {
    Block(T),
    /// One line (with its newline, if any) that is too long to hold in memory.
    Giant(u64, u64),
}

struct Turn {
    next: u64,
    err: Option<Error>,
}

/// Smallest block that keeps the number of result pieces within bounds for huge inputs.
pub fn block_size(ctx: &Ctx, input: &Tree) -> u64 {
    ctx.block.max(input.len() / 1_000_000)
}

/// A bug in a tool must end that job with a message, never the program or a hang.
pub fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|p| {
        let m = p
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        Err(Error::Msg(format!("Internal error in this tool: {m}")))
    })
}

/// Run `work` on blocks in parallel and `commit` on the results in order.
/// `after` runs outside the lock (used for disk writes).
pub fn par_blocks<T, D, S>(
    ctx: &Ctx,
    input: &Tree,
    cut: Cut,
    backward: bool,
    scratch: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, &Blk) -> Result<T> + Sync,
    commit: impl FnMut(u64, Item<T>) -> Result<D> + Send,
    after: impl Fn(D) -> Result<()> + Sync,
) -> Result<()> {
    if input.is_empty() {
        return Ok(());
    }
    let block = block_size(ctx, input);
    let cutter = Mutex::new((
        0u64,
        Cutter {
            t: input,
            cut,
            back: backward,
            block,
            giant: ctx.giant.max(block),
            pos: if backward { input.len() } else { 0 },
        },
    ));
    let turn = Mutex::new((Turn { next: 0, err: None }, commit));
    let cv = Condvar::new();
    let run = || {
        let mut buf: Vec<u8> = Vec::new();
        let mut sc = scratch();
        loop {
            let (idx, r) = {
                let mut c = cutter.lock().unwrap();
                if c.1.finished() {
                    return;
                }
                let idx = c.0;
                c.0 += 1;
                let r = ctx.check().and_then(|_| c.1.next());
                if r.is_err() {
                    c.1.pos = if backward { 0 } else { u64::MAX };
                }
                (idx, r)
            };
            let res: Result<(u64, Item<T>)> = r.and_then(|(s, e, giant)| {
                if giant {
                    return Ok((e - s, Item::Giant(s, e)));
                }
                buf.resize((e - s) as usize, 0);
                input.read_at(s, &mut buf)?;
                let t = guard(|| work(&mut sc, &Blk { idx, off: s, data: &buf }))?;
                Ok((e - s, Item::Block(t)))
            });
            let mut g = turn.lock().unwrap();
            while g.0.next != idx && g.0.err.is_none() {
                g = cv.wait(g).unwrap();
            }
            if g.0.err.is_some() {
                return;
            }
            let d = res.and_then(|(n, item)| {
                let d = guard(|| (g.1)(idx, item))?;
                ctx.add(n);
                Ok(d)
            });
            match d {
                Ok(d) => {
                    g.0.next += 1;
                    cv.notify_all();
                    drop(g);
                    if let Err(e) = after(d) {
                        turn.lock().unwrap().0.err.get_or_insert(e);
                        cv.notify_all();
                        return;
                    }
                }
                Err(e) => {
                    g.0.err = Some(e);
                    cv.notify_all();
                    return;
                }
            }
        }
    };
    let workers = (input.len().div_ceil(block) as usize).min(ctx.threads);
    if workers <= 1 {
        run();
    } else {
        // Workers sometimes wait for their turn, so start a few more than there are cores.
        let n = if ctx.threads >= 4 { workers + workers / 4 } else { workers };
        std::thread::scope(|s| {
            for _ in 0..n {
                s.spawn(|| {
                crate::sys::worker();
                run()
            });
            }
        });
    }
    match turn.into_inner().unwrap().0.err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Shortest unchanged stretch worth passing on by reference.
pub fn copy_threshold(ctx: &Ctx, input: &Tree) -> u64 {
    let max_pieces = (ctx.mem / 512).clamp(50_000, 500_000);
    (input.len() / max_pieces).max(4096)
}

struct Seg {
    /// Input range to pass on, or `None` for bytes `buf[prev_end..end]`.
    copy: Option<(u64, u64)>,
    end: usize,
}

/// Output of one block for one result.
pub struct Out<'a> {
    data: &'a [u8],
    base: u64,
    min_copy: usize,
    pub buf: Vec<u8>,
    segs: Vec<Seg>,
    keep: (usize, usize),
}

impl<'a> Out<'a> {
    /// Pass on `data[a..b]` unchanged.
    #[inline]
    pub fn keep(&mut self, a: usize, b: usize) {
        if a == self.keep.1 {
            self.keep.1 = b;
        } else {
            self.flush();
            self.keep = (a, b);
        }
    }
    #[inline]
    pub fn push(&mut self, b: &[u8]) {
        if !b.is_empty() {
            self.flush();
            self.buf.extend_from_slice(b);
        }
    }
    #[inline]
    pub fn push_char(&mut self, c: char) {
        self.push(c.encode_utf8(&mut [0; 4]).as_bytes());
    }
    /// Direct access to the byte buffer, for transforms that rewrite everything.
    #[inline]
    pub fn raw(&mut self) -> &mut Vec<u8> {
        self.flush();
        &mut self.buf
    }
    #[inline]
    fn flush(&mut self) {
        let (a, b) = self.keep;
        if a == b {
            return;
        }
        self.keep = (b, b);
        if b - a >= self.min_copy || b - a == self.data.len() {
            self.segs.push(Seg { copy: None, end: self.buf.len() });
            self.segs.push(Seg {
                copy: Some((self.base + a as u64, self.base + b as u64)),
                end: self.buf.len(),
            });
        } else {
            self.buf.extend_from_slice(&self.data[a..b]);
        }
    }
    fn finish(mut self) -> (Vec<u8>, Vec<Seg>) {
        self.flush();
        self.segs.push(Seg { copy: None, end: self.buf.len() });
        (self.buf, self.segs)
    }
}

/// Collects a result as references to the input plus newly written bytes.
pub struct Sink {
    spill: Spill,
    index: IndexBuilder,
    /// Pieces of new text are recorded as (offset, length, newlines) until the end.
    parts: Vec<Part>,
    small: Vec<u8>,
    min_copy: u64,
}
enum Part {
    New(u64, u64, u64),
    Old(Piece),
}

impl Sink {
    pub fn new(ctx: &Ctx, expected: u64, min_copy: u64) -> Self {
        Sink {
            spill: Spill::for_result(ctx),
            index: IndexBuilder::new(expected),
            parts: Vec::new(),
            small: Vec::new(),
            min_copy,
        }
    }
    fn append(&mut self, b: &[u8]) -> Result<crate::store::Deferred> {
        let nl = self.index.feed(b);
        let (off, d) = self.spill.append(b)?;
        match self.parts.last_mut() {
            Some(Part::New(o, l, n)) if *o + *l == off => {
                *l += b.len() as u64;
                *n += nl;
            }
            _ => self.parts.push(Part::New(off, b.len() as u64, nl)),
        }
        Ok(d)
    }
    fn flush_small(&mut self) -> Result<()> {
        if !self.small.is_empty() {
            let b = std::mem::take(&mut self.small);
            self.append(&b)?.run(&b)?;
            self.small = b;
            self.small.clear();
        }
        Ok(())
    }
    /// Append bytes now.
    pub fn write(&mut self, b: &[u8]) -> Result<()> {
        if self.small.len() + b.len() > 256 << 10 {
            self.flush_small()?;
            if b.len() > 64 << 10 {
                return self.append(b)?.run(b);
            }
        }
        self.small.extend_from_slice(b);
        Ok(())
    }
    /// Append several buffers in order, writing them to disk at the same time.
    pub fn append_many(&mut self, bufs: Vec<Vec<u8>>) -> Result<()> {
        use rayon::prelude::*;
        self.flush_small()?;
        let mut w = Vec::with_capacity(bufs.len());
        for b in &bufs {
            w.push(self.append(b)?);
        }
        w.into_par_iter().zip(bufs.par_iter()).try_for_each(|(d, b)| d.run(b))
    }
    /// Append a range of another text, by reference if it is long enough.
    pub fn copy(&mut self, t: &Tree, a: u64, b: u64) -> Result<()> {
        if b - a < self.min_copy {
            let v = t.read(a, b)?;
            return self.write(&v);
        }
        self.flush_small()?;
        self.copy_pieces(t, a, b)
    }
    fn copy_pieces(&mut self, t: &Tree, a: u64, b: u64) -> Result<()> {
        // A stretch made of many tiny pieces is cheaper to write out than to refer to.
        let (mut n, max) = (0, (b - a) / self.min_copy + 4);
        t.pieces(a, b, &mut |_, _, _, _| {
            n += 1;
            n <= max
        });
        if n > max {
            let mut p = a;
            while p < b {
                let e = (p + (1 << 20)).min(b);
                let v = t.read(p, e)?;
                self.append(&v)?.run(&v)?;
                p = e;
            }
            return Ok(());
        }
        let parts = &mut self.parts;
        t.pieces(a, b, &mut |s, o, n, whole| {
            let nl = if whole.len == n && whole.nl != u64::MAX {
                Some(whole.nl)
            } else if whole.nl == 0 {
                Some(0)
            } else {
                s.count_nl(o, n).ok().flatten()
            };
            let p = Piece::new(s.clone(), o, n, nl);
            if let Some(Part::Old(l)) = parts.last_mut() {
                let mut one = vec![l.clone()];
                push_merge(&mut one, [p.clone()]);
                if one.len() == 1 {
                    *l = one.pop().unwrap();
                    return true;
                }
            }
            parts.push(Part::Old(p));
            true
        });
        Ok(())
    }
    pub fn len(&self) -> u64 {
        self.small.len() as u64
            + self
                .parts
                .iter()
                .map(|p| match p {
                    Part::New(_, l, _) => *l,
                    Part::Old(p) => p.len,
                })
                .sum::<u64>()
    }
    pub fn is_empty(&self) -> bool {
        self.small.is_empty() && self.parts.is_empty()
    }

    fn commit(&mut self, t: &Tree, buf: Vec<u8>, segs: Vec<Seg>) -> Result<Pending> {
        self.flush_small()?;
        let mut writes = Vec::new();
        let mut p = 0;
        for s in segs {
            if s.end > p {
                writes.push((self.append(&buf[p..s.end])?, p, s.end));
                p = s.end;
            }
            if let Some((a, b)) = s.copy {
                self.copy_pieces(t, a, b)?;
            }
        }
        Ok(Pending { buf, writes })
    }

    pub fn finish(mut self) -> Result<Tree> {
        self.flush_small()?;
        let src = self.spill.finish(self.index.finish());
        let mut v = Vec::with_capacity(self.parts.len());
        for p in self.parts {
            push_merge(
                &mut v,
                [match p {
                    Part::New(o, l, n) => Piece::new(src.clone(), o, l, Some(n)),
                    Part::Old(p) => p,
                }],
            );
        }
        Ok(Tree::from_pieces(v))
    }
}

pub struct Pending {
    buf: Vec<u8>,
    writes: Vec<(crate::store::Deferred, usize, usize)>,
}
impl Pending {
    fn run(self) -> Result<()> {
        for (d, a, b) in self.writes {
            d.run(&self.buf[a..b])?;
        }
        Ok(())
    }
}

/// Transform a text block by block into `nout` results.
///
/// `giant` gets every line too long for memory (only with [`Cut::Line`]) as block number,
/// start and end, and must produce
/// the same result as `work` would, by streaming.
pub fn transform_n(
    ctx: &Ctx,
    input: &Tree,
    cut: Cut,
    backward: bool,
    nout: usize,
    work: impl Fn(&Blk, &mut [Out]) -> Result<()> + Sync,
    mut giant: impl FnMut(&mut [Sink], u64, u64, u64) -> Result<()> + Send,
) -> Result<Vec<Tree>> {
    let thr = copy_threshold(ctx, input);
    let mut sinks: Vec<Sink> = (0..nout).map(|_| Sink::new(ctx, input.len(), thr)).collect();
    {
        let sinks = &mut sinks;
        par_blocks(
            ctx,
            input,
            cut,
            backward,
            || (),
            |_, b| {
                let mut outs: Vec<Out> = (0..nout)
                    .map(|_| Out {
                        data: b.data,
                        base: b.off,
                        min_copy: thr as usize,
                        buf: Vec::new(),
                        segs: Vec::new(),
                        keep: (0, 0),
                    })
                    .collect();
                work(b, &mut outs)?;
                Ok(outs.into_iter().map(Out::finish).collect::<Vec<_>>())
            },
            |idx, item| match item {
                Item::Block(v) => v
                    .into_iter()
                    .zip(sinks.iter_mut())
                    .map(|((buf, segs), s)| s.commit(input, buf, segs))
                    .collect::<Result<Vec<_>>>(),
                Item::Giant(a, b) => {
                    giant(sinks, idx, a, b)?;
                    Ok(Vec::new())
                }
            },
            |p: Vec<Pending>| p.into_iter().try_for_each(Pending::run),
        )?;
    }
    sinks.into_iter().map(Sink::finish).collect()
}

/// One-result transform for tools that don't care about lines.
pub fn transform(
    ctx: &Ctx,
    input: &Tree,
    cut: Cut,
    work: impl Fn(&Blk, &mut Out) -> Result<()> + Sync,
) -> Result<Tree> {
    debug_assert!(!matches!(cut, Cut::Line | Cut::Token));
    Ok(transform_n(ctx, input, cut, false, 1, |b, o| work(b, &mut o[0]), |_, _, _, _| unreachable!())?
        .pop()
        .unwrap())
}

/// One-result transform on whole lines, with a streaming fallback for giant lines.
pub fn transform_lines(
    ctx: &Ctx,
    input: &Tree,
    work: impl Fn(&Blk, &mut Out) -> Result<()> + Sync,
    mut giant: impl FnMut(&mut Sink, u64, u64, u64) -> Result<()> + Send,
) -> Result<Tree> {
    Ok(transform_n(
        ctx,
        input,
        Cut::Line,
        false,
        1,
        |b, o| work(b, &mut o[0]),
        |s, i, a, b| giant(&mut s[0], i, a, b),
    )?
    .pop()
    .unwrap())
}

/// Walk through a range in order, block by block, for work that carries state along.
/// The callback gets the position, the bytes and whether it is the last block.
pub fn sub_blocks(
    ctx: &Ctx,
    t: &Tree,
    a: u64,
    b: u64,
    cut: Cut,
    mut f: impl FnMut(u64, &[u8], bool) -> Result<()>,
) -> Result<()> {
    let mut p = a;
    while p < b {
        ctx.check()?;
        let e = if b - p <= ctx.block { b } else { soft_cut(t, p, p + ctx.block, cut, false)? };
        f(p, &t.read(p, e)?, e == b)?;
        p = e;
    }
    Ok(())
}

/// Produce generated output in parallel: `make(i, buf)` fills in the text of chunk `i`.
pub fn generate(
    ctx: &Ctx,
    chunks: u64,
    expected: u64,
    make: impl Fn(u64, &mut Vec<u8>) -> Result<()> + Sync,
    tail: &[u8],
) -> Result<Tree> {
    generate_or(ctx, chunks, expected, |i, v| make(i, v).map(|_| true), |_, _| unreachable!(), tail)
}

/// Like [`generate`], but a chunk too big for memory (`make` returns false) is written by
/// `stream` instead, when it is its turn.
pub fn generate_or(
    ctx: &Ctx,
    chunks: u64,
    expected: u64,
    make: impl Fn(u64, &mut Vec<u8>) -> Result<bool> + Sync,
    stream: impl FnMut(u64, &mut Sink) -> Result<()> + Send,
    tail: &[u8],
) -> Result<Tree> {
    struct Turn<F> {
        next: u64,
        err: Option<Error>,
        sink: Sink,
        stream: F,
    }
    let turn = Mutex::new(Turn { next: 0, err: None, sink: Sink::new(ctx, expected, 4096), stream });
    let next = std::sync::atomic::AtomicU64::new(0);
    let cv = Condvar::new();
    let run = || {
        let mut buf = Vec::new();
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if i >= chunks {
                return;
            }
            buf.clear();
            let r = ctx.check().and_then(|_| guard(|| make(i, &mut buf)));
            let mut g = turn.lock().unwrap();
            while g.next != i && g.err.is_none() {
                g = cv.wait(g).unwrap();
            }
            if g.err.is_some() {
                return;
            }
            let g1 = &mut *g;
            let r = r.and_then(|small| {
                if small {
                    g1.sink.flush_small()?;
                    return g1.sink.append(&buf).map(Some);
                }
                guard(|| (g1.stream)(i, &mut g1.sink))?;
                Ok(None)
            });
            match r {
                Ok(d) => {
                    g.next += 1;
                    ctx.add(1);
                    cv.notify_all();
                    drop(g);
                    if let Some(Err(e)) = d.map(|d| d.run(&buf)) {
                        turn.lock().unwrap().err.get_or_insert(e);
                        cv.notify_all();
                        return;
                    }
                }
                Err(e) => {
                    g.err = Some(e);
                    cv.notify_all();
                    return;
                }
            }
        }
    };
    let n = (chunks.min(ctx.threads as u64)) as usize;
    if n <= 1 {
        run();
    } else {
        std::thread::scope(|s| {
            for _ in 0..n {
                s.spawn(|| {
                crate::sys::worker();
                run()
            });
            }
        });
    }
    let mut t = turn.into_inner().unwrap();
    if let Some(e) = t.err {
        return Err(e);
    }
    t.sink.write(tail)?;
    t.sink.finish()
}

/// Lines of a block as (start, end of text, end including the line ending).
/// A carriage return before the newline belongs to the line ending.
pub struct Lines<'a> {
    d: &'a [u8],
    p: usize,
}
pub fn lines(d: &[u8]) -> Lines<'_> {
    Lines { d, p: 0 }
}
impl Iterator for Lines<'_> {
    type Item = (usize, usize, usize);
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let s = self.p;
        if s >= self.d.len() {
            return None;
        }
        let (mut c, e) = match memchr(b'\n', &self.d[s..]) {
            Some(i) => (s + i, s + i + 1),
            None => (self.d.len(), self.d.len()),
        };
        if e > c && c > s && self.d[c - 1] == b'\r' {
            c -= 1;
        }
        self.p = e;
        Some((s, c, e))
    }
}

/// Split a giant line range into (text end, line end).
pub fn giant_ends(t: &Tree, a: u64, b: u64) -> Result<(u64, u64)> {
    let tail = t.read(b.saturating_sub(2).max(a), b)?;
    let c = if tail.ends_with(b"\r\n") {
        b - 2
    } else if tail.ends_with(b"\n") {
        b - 1
    } else {
        b
    };
    Ok((c, b))
}

pub fn reader<'a>(ctx: &Ctx, t: &'a Tree, a: u64, b: u64) -> Reader<'a> {
    Reader::new(t, a, b, ctx.block.min(1 << 20) as usize)
}

/// Make sure every newline in `t` has been counted (needed for real line numbers).
pub fn ensure_index(ctx: &Ctx, t: &Tree) -> Result<u64> {
    loop {
        if let Some(n) = t.newlines() {
            return Ok(n);
        }
        ctx.check()?;
        let s = t.sources();
        for x in &s {
            if !x.index.complete.load(std::sync::atomic::Ordering::Acquire) {
                ctx.phase("Counting lines", x.len());
                x.build_index(ctx)?;
            }
        }
        // Another thread may still be at it: wait for that one.
        let (mut cov, mut tot) = (0, 0);
        for x in &s {
            if !x.index.complete.load(std::sync::atomic::Ordering::Acquire) && !x.is_add() {
                cov += x.index.covered().min(x.len());
                tot += x.len();
            }
        }
        ctx.phase("Counting lines", tot);
        ctx.add(cov);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Number of lines as an editor shows them: a trailing newline doesn't start another one.
pub fn line_total(t: &Tree, newlines: u64) -> Result<u64> {
    Ok(if t.is_empty() {
        0
    } else if t.byte(t.len() - 1)? == b'\n' {
        newlines
    } else {
        newlines + 1
    })
}

pub fn last_nl(b: &[u8]) -> Option<usize> {
    memrchr(b'\n', b)
}
pub fn nl_count(b: &[u8]) -> u64 {
    count_nl(b)
}
