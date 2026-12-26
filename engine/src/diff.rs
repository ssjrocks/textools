//! Line-by-line comparison of two texts of any size.
//!
//! Lines are compared by their hashes. Texts whose hashes fit in memory go straight to the
//! diff algorithm. Bigger ones are first cut into pieces at lines that occur exactly once in
//! both texts and in the same order.

use crate::ctx::{Ctx, Error, Result};
use crate::pipe::*;
use crate::store::Spill;
use crate::tools::util::{hash, hash_range, trim_end};
use crate::tree::Tree;
use imara_diff::intern::{InternedInput, Interner};
use std::collections::HashMap;
use std::ops::Range;

/// What counts as the same line.
#[derive(Clone, Default)]
pub struct Same {
    pub fold: bool,
    /// "all", "ends" or "any"
    pub spaces: String,
    /// Line ends count too: needed for patches, only confusing on screen.
    pub exact: bool,
}

/// A place where the texts differ: `a0..a1` was replaced by `b0..b1` (line numbers from 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub a0: u64,
    pub a1: u64,
    pub b0: u64,
    pub b1: u64,
    /// Rows shown before this hunk, side by side and inline.
    pub side: u64,
    pub inline: u64,
}
const REC: u64 = 48;

impl Hunk {
    fn rows(&self, inline: bool) -> u64 {
        let (a, b) = (self.a1 - self.a0, self.b1 - self.b0);
        if inline { a + b } else { a.max(b) }
    }
    fn at(&self, inline: bool) -> u64 {
        if inline { self.inline } else { self.side }
    }
}

pub struct Diff {
    pub a: Tree,
    pub b: Tree,
    pub lines: (u64, u64),
    list: Spill,
    count: u64,
    pub added: u64,
    pub removed: u64,
    pub changed: u64,
    pub same: u64,
    side: u64,
    inline: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    Same,
    Added,
    Removed,
    Changed,
}

impl Diff {
    pub fn new(ctx: &Ctx, a: &Tree, b: &Tree, same: &Same) -> Result<Diff> {
        let na = line_total(a, ensure_index(ctx, a)?)?;
        let nb = line_total(b, ensure_index(ctx, b)?)?;
        let mut d = Diff {
            a: a.clone(),
            b: b.clone(),
            lines: (na, nb),
            list: Spill::new(ctx.mem / 16),
            count: 0,
            added: 0,
            removed: 0,
            changed: 0,
            same: 0,
            side: 0,
            inline: 0,
        };
        let ha = hashes(ctx, a, same)?;
        let hb = hashes(ctx, b, same)?;
        let mut w = Work { ctx, a: ha, b: hb, cap: (ctx.mem / 4 / 48).max(64), out: Vec::new(), last: None, d: &mut d };
        ctx.phase("Comparing", na + nb);
        w.segment(0..na, 0..nb, 0)?;
        w.close(true)?;
        d.same = na - d.removed - d.changed;
        // Both row counts include the lines after the last difference.
        let tail = match d.count {
            0 => na,
            n => na - d.hunk(n - 1)?.a1,
        };
        d.side += tail;
        d.inline += tail;
        Ok(d)
    }
    pub fn hunks(&self) -> u64 {
        self.count
    }
    pub fn rows(&self, inline: bool) -> u64 {
        if inline { self.inline } else { self.side }
    }
    pub fn hunk(&self, i: u64) -> Result<Hunk> {
        let mut r = [0; REC as usize];
        self.list.read_at(i * REC, &mut r)?;
        let f = |k: usize| u64::from_le_bytes(r[k * 8..k * 8 + 8].try_into().unwrap());
        Ok(Hunk { a0: f(0), a1: f(1), b0: f(2), b1: f(3), side: f(4), inline: f(5) })
    }
    /// Number of hunks that start before `row`.
    pub fn hunks_before(&self, row: u64, inline: bool) -> Result<u64> {
        let (mut lo, mut hi) = (0, self.count);
        while lo < hi {
            let m = (lo + hi) / 2;
            if self.hunk(m)?.at(inline) < row {
                lo = m + 1;
            } else {
                hi = m;
            }
        }
        Ok(lo)
    }
    /// What to show in display row `row`: its kind and the line numbers on both sides.
    pub fn row(&self, row: u64, inline: bool) -> Result<(Row, Option<u64>, Option<u64>)> {
        let i = self.hunks_before(row + 1, inline)?;
        if i == 0 {
            return Ok((Row::Same, Some(row), Some(row)));
        }
        let h = self.hunk(i - 1)?;
        let k = row - h.at(inline);
        let (da, db) = (h.a1 - h.a0, h.b1 - h.b0);
        if k >= h.rows(inline) {
            let k = k - h.rows(inline);
            return Ok((Row::Same, Some(h.a1 + k), Some(h.b1 + k)));
        }
        Ok(if inline {
            if k < da { (Row::Removed, Some(h.a0 + k), None) } else { (Row::Added, None, Some(h.b0 + k - da)) }
        } else {
            match (k < da, k < db) {
                (true, true) => (Row::Changed, Some(h.a0 + k), Some(h.b0 + k)),
                (true, false) => (Row::Removed, Some(h.a0 + k), None),
                _ => (Row::Added, None, Some(h.b0 + k)),
            }
        })
    }

    /// The differences as a unified diff with three lines of context.
    pub fn patch(&self, ctx: &Ctx) -> Result<Tree> {
        const AROUND: u64 = 3;
        let mut s = Sink::new(ctx, 0, 4096);
        if self.count == 0 {
            return s.finish();
        }
        ctx.phase("Writing the patch", self.count);
        s.write(b"--- old\n+++ new\n")?;
        let put = |s: &mut Sink, t: &Tree, n: u64, mark: &[u8], from: u64, to: u64| -> Result<()> {
            if from == to {
                return Ok(());
            }
            let a = t.line_start(from).unwrap_or(t.len());
            let b = if to < n { t.line_start(to).unwrap_or(t.len()) } else { t.len() };
            if b - a <= ctx.block {
                for l in t.read(a, b)?.split_inclusive(|c| *c == b'\n') {
                    s.write(mark)?;
                    s.write(l)?;
                }
            } else {
                let part = t.slice(a, b);
                let marked = transform_lines(
                    ctx,
                    &part,
                    |k, o| {
                        for (s, _, e) in lines(k.data) {
                            o.push(mark);
                            o.keep(s, e);
                        }
                        Ok(())
                    },
                    |s, _, a, b| {
                        s.write(mark)?;
                        s.copy(&part, a, b)
                    },
                )?;
                s.copy(&marked, 0, marked.len())?;
            }
            if to == n && (b == a || t.byte(b - 1)? != b'\n') {
                s.write(b"\n\\ No newline at end of file\n")?;
            }
            Ok(())
        };
        let mut i = 0;
        while i < self.count {
            // Differences close together share one section.
            let mut group = vec![self.hunk(i)?];
            while i + (group.len() as u64) < self.count && group.len() < 100_000 {
                let h = self.hunk(i + group.len() as u64)?;
                if h.a0 - group.last().unwrap().a1 > 2 * AROUND {
                    break;
                }
                group.push(h);
            }
            ctx.check()?;
            ctx.add(group.len() as u64);
            i += group.len() as u64;
            let (f, l) = (group[0], *group.last().unwrap());
            let before = AROUND.min(f.a0).min(f.b0);
            let after = AROUND.min(self.lines.0 - l.a1).min(self.lines.1 - l.b1);
            let (a0, a1, b0, b1) = (f.a0 - before, l.a1 + after, f.b0 - before, l.b1 + after);
            let num = |x: u64, n: u64| if n == 0 { x } else { x + 1 };
            s.write(format!("@@ -{},{} +{},{} @@\n", num(a0, a1 - a0), a1 - a0, num(b0, b1 - b0), b1 - b0).as_bytes())?;
            let mut p = a0;
            for h in &group {
                put(&mut s, &self.a, self.lines.0, b" ", p, h.a0)?;
                put(&mut s, &self.a, self.lines.0, b"-", h.a0, h.a1)?;
                put(&mut s, &self.b, self.lines.1, b"+", h.b0, h.b1)?;
                p = h.a1;
            }
            put(&mut s, &self.a, self.lines.0, b" ", p, a1)?;
        }
        s.finish()
    }
}

/// One 8-byte hash per line.
fn hashes(ctx: &Ctx, t: &Tree, same: &Same) -> Result<Spill> {
    let mut sp = Spill::new(ctx.mem / 8);
    ctx.phase("Reading", t.len());
    let any = same.spaces == "any";
    let ends = same.spaces == "ends";
    let squash = |l: &[u8], v: &mut Vec<u8>| {
        v.clear();
        v.extend(l.iter().filter(|c| !c.is_ascii_whitespace()));
    };
    par_blocks(
        ctx,
        t,
        Cut::Line,
        false,
        || (Vec::new(), Vec::new()),
        |(tmp, sq), b| {
            let mut v = Vec::new();
            for (s, c, e) in lines(b.data) {
                let mut l = &b.data[s..if same.exact { e } else { c }];
                if any {
                    squash(l, sq);
                    l = sq;
                } else if ends {
                    l = trim_end(l);
                }
                v.extend_from_slice(&(hash(l, same.fold, tmp) as u64).to_le_bytes());
            }
            Ok(v)
        },
        |_, item| {
            let v = match item {
                Item::Block(v) => v,
                Item::Giant(a, b) => {
                    let mut c = if same.exact { b } else { giant_ends(t, a, b)?.0 };
                    let h = if any {
                        let l = t.slice(a, c);
                        let r = transform(&Ctx::with(ctx.mem / 4, ctx.threads), &l, Cut::Char, |b, o| {
                            let mut v = Vec::new();
                            squash(b.data, &mut v);
                            o.push(&v);
                            Ok(())
                        })?;
                        hash_range(ctx, &r, 0, r.len(), same.fold)?
                    } else {
                        if ends {
                            c = crate::tools::util::trim_range(ctx, t, a, c)?.1;
                        }
                        hash_range(ctx, t, a, c, same.fold)?
                    };
                    (h as u64).to_le_bytes().to_vec()
                }
            };
            sp.write(&v)?;
            Ok(())
        },
        |_| Ok(()),
    )?;
    Ok(sp)
}

struct Work<'a> {
    ctx: &'a Ctx,
    a: Spill,
    b: Spill,
    /// Lines that can be compared in memory at once.
    cap: u64,
    out: Vec<u8>,
    last: Option<(u64, u64, u64, u64)>,
    d: &'a mut Diff,
}

fn load(s: &Spill, r: Range<u64>) -> Result<Vec<u64>> {
    let mut v = vec![0u8; ((r.end - r.start) * 8) as usize];
    s.read_at(r.start * 8, &mut v)?;
    Ok(v.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect())
}

impl Work<'_> {
    /// Note a difference. Neighbouring ones are joined.
    fn hunk(&mut self, a0: u64, a1: u64, b0: u64, b1: u64) -> Result<()> {
        if a0 == a1 && b0 == b1 {
            return Ok(());
        }
        if let Some(l) = &mut self.last {
            if l.1 == a0 && l.3 == b0 {
                l.1 = a1;
                l.3 = b1;
                return Ok(());
            }
            self.close(false)?;
        }
        self.last = Some((a0, a1, b0, b1));
        Ok(())
    }
    fn close(&mut self, end: bool) -> Result<()> {
        if let Some((a0, a1, b0, b1)) = self.last.take() {
            let d = &mut *self.d;
            // Lines shown since the previous difference.
            let prev = if d.count == 0 { 0 } else { d.same };
            let gap = a0 - prev;
            let h = Hunk { a0, a1, b0, b1, side: d.side + gap, inline: d.inline + gap };
            for x in [h.a0, h.a1, h.b0, h.b1, h.side, h.inline] {
                self.out.extend_from_slice(&x.to_le_bytes());
            }
            let (x, y) = (a1 - a0, b1 - b0);
            d.changed += x.min(y);
            d.removed += x - x.min(y);
            d.added += y - x.min(y);
            d.side = h.side + h.rows(false);
            d.inline = h.inline + h.rows(true);
            d.same = a1; // end of the last difference, until everything is done
            d.count += 1;
        }
        if end || self.out.len() > 256 << 10 {
            self.d.list.write(&self.out)?;
            self.out.clear();
        }
        Ok(())
    }

    /// Length of the common start (or end) of two ranges.
    fn common(&self, a: &Range<u64>, b: &Range<u64>, back: bool) -> Result<u64> {
        let max = (a.end - a.start).min(b.end - b.start);
        let mut n = 0;
        while n < max {
            self.ctx.check()?;
            let k = (max - n).min(64 << 10);
            let at = |r: &Range<u64>| if back { r.end - n - k..r.end - n } else { r.start + n..r.start + n + k };
            let (x, y) = (load(&self.a, at(a))?, load(&self.b, at(b))?);
            let same = if back {
                x.iter().rev().zip(y.iter().rev()).position(|(x, y)| x != y)
            } else {
                x.iter().zip(&y).position(|(x, y)| x != y)
            };
            match same {
                Some(i) => return Ok(n + i as u64),
                None => n += k,
            }
        }
        Ok(n)
    }

    fn segment(&mut self, mut a: Range<u64>, mut b: Range<u64>, depth: u32) -> Result<()> {
        let n = self.common(&a, &b, false)?;
        a.start += n;
        b.start += n;
        let m = self.common(&a, &b, true)?;
        a.end -= m;
        b.end -= m;
        self.ctx.add((n + m) * 2);
        let (na, nb) = (a.end - a.start, b.end - b.start);
        if na == 0 || nb == 0 {
            self.ctx.add(na + nb);
            return self.hunk(a.start, a.end, b.start, b.end);
        }
        if na + nb <= self.cap && na.max(nb) < u32::MAX as u64 / 2 {
            self.small(a, b)?;
            self.ctx.add(na + nb);
            return Ok(());
        }
        let anchors = if depth < 8 { self.anchors(&a, &b)? } else { Vec::new() };
        if anchors.is_empty() {
            // Nothing to hold on to: show everything as replaced.
            self.ctx.add(na + nb);
            return self.hunk(a.start, a.end, b.start, b.end);
        }
        // Join small stretches so few splits are made.
        let (mut pa, mut pb) = (a.start, b.start);
        let half = self.cap / 2;
        for (i, &(x, y)) in anchors.iter().enumerate() {
            let next = anchors.get(i + 1).copied().unwrap_or((a.end, b.end));
            if (next.0 - pa) + (next.1 - pb) > half {
                self.segment(pa..x, pb..y, depth + 1)?;
                (pa, pb) = (x, y);
            }
        }
        self.segment(pa..a.end, pb..b.end, depth + 1)
    }

    /// Lines found exactly once on both sides, in the same order. Only a share of the lines
    /// is looked at when there are too many to keep track of.
    fn anchors(&self, a: &Range<u64>, b: &Range<u64>) -> Result<Vec<(u64, u64)>> {
        let total = (a.end - a.start) + (b.end - b.start);
        let thin = (total / self.cap + 1).next_power_of_two();
        for round in 0..4u64.min(thin) {
            let mut m: HashMap<u64, (u32, u64, u32, u64)> = HashMap::new();
            for (s, r, second) in [(&self.a, a, false), (&self.b, b, true)] {
                let mut p = r.start;
                while p < r.end {
                    self.ctx.check()?;
                    let e = (p + (64 << 10)).min(r.end);
                    for (i, h) in load(s, p..e)?.into_iter().enumerate() {
                        if (h >> 40) & (thin - 1) != round {
                            continue;
                        }
                        let at = p + i as u64;
                        if second {
                            if let Some(x) = m.get_mut(&h) {
                                x.2 += 1;
                                x.3 = at;
                            }
                        } else {
                            let x = m.entry(h).or_insert((0, at, 0, 0));
                            x.0 += 1;
                        }
                    }
                    p = e;
                }
                if !second {
                    m.retain(|_, x| x.0 == 1);
                }
            }
            let mut v: Vec<(u64, u64)> = m.into_values().filter(|x| x.0 == 1 && x.2 == 1).map(|x| (x.1, x.3)).collect();
            if v.is_empty() {
                continue;
            }
            v.sort_unstable();
            return Ok(longest_rising(&v));
        }
        Ok(Vec::new())
    }

    fn small(&mut self, a: Range<u64>, b: Range<u64>) -> Result<()> {
        let mut interner: Interner<u64> = Interner::new((a.end - a.start) as usize);
        let before = load(&self.a, a.clone())?.into_iter().map(|h| interner.intern(h)).collect();
        let after = load(&self.b, b.clone())?.into_iter().map(|h| interner.intern(h)).collect();
        let input = InternedInput { before, after, interner };
        let mut v: Vec<(Range<u32>, Range<u32>)> = Vec::new();
        guard(|| {
            imara_diff::diff(imara_diff::Algorithm::Histogram, &input, |x: Range<u32>, y: Range<u32>| v.push((x, y)));
            Ok(())
        })?;
        if self.ctx.cancelled() {
            return Err(Error::Cancelled);
        }
        for (x, y) in v {
            self.hunk(a.start + x.start as u64, a.start + x.end as u64, b.start + y.start as u64, b.start + y.end as u64)?;
        }
        Ok(())
    }
}

/// Longest run of pairs whose second numbers rise too.
fn longest_rising(v: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![usize::MAX; v.len()];
    for (i, x) in v.iter().enumerate() {
        let k = tails.partition_point(|t| v[*t].1 < x.1);
        if k > 0 {
            prev[i] = tails[k - 1];
        }
        if k == tails.len() {
            tails.push(i);
        } else {
            tails[k] = i;
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut p = tails.last().copied().unwrap_or(usize::MAX);
    while p != usize::MAX {
        out.push(v[p]);
        p = prev[p];
    }
    out.reverse();
    out
}
