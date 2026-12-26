//! Operations that need the whole text at once, done with bounded memory: sort, shuffle,
//! duplicate detection. Data is split into parts on disk that each fit in memory.

use crate::ctx::{Ctx, Error, Result};
use crate::order::{count_chars, Order, Stream};
use crate::pipe::*;
use crate::store::Spill;
use crate::tree::Tree;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{Arc, Condvar, Mutex};

pub enum How {
    Sorted(Order),
    Shuffled,
}

/// Line ending used by a text, judged by its first line.
pub fn eol_of(t: &Tree) -> Result<&'static [u8]> {
    Ok(match t.find_nl(0, 1 << 20)? {
        Some(p) if p > 0 && t.byte(p - 1)? == b'\r' => b"\r\n",
        _ => b"\n",
    })
}

const GIANT: u32 = 1 << 31;
const GIANT_REC: usize = 40;

struct Rec {
    prefix: u64,
    off: u64,
    /// Length, or with the top bit set an index into the giant table.
    len: u64,
}
const BIG: u64 = 1 << 63;
impl Rec {
    fn giant<'a>(&self, g: &'a [Giant]) -> Option<&'a Giant> {
        (self.len & BIG != 0).then(|| &g[(self.len & !BIG) as usize])
    }
    fn text<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.off as usize..(self.off + self.len) as usize]
    }
}
const REC: u64 = std::mem::size_of::<Rec>() as u64;

/// A line that stays in the input: its text range and the range of its sort key.
#[derive(Clone, Copy)]
struct Giant {
    a: u64,
    b: u64,
    ka: u64,
    kb: u64,
    prefix: u64,
}
impl Giant {
    fn bytes(&self) -> [u8; GIANT_REC] {
        let mut o = [0; GIANT_REC];
        for (i, v) in [self.a, self.b, self.ka, self.kb, self.prefix].into_iter().enumerate() {
            o[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
        }
        o
    }
    fn parse(b: &[u8]) -> Giant {
        let g = |i: usize| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
        Giant { a: g(0), b: g(1), ka: g(2), kb: g(3), prefix: g(4) }
    }
}

struct Bucket {
    buf: Vec<u8>,
    data: Spill,
    recs: u64,
    /// All lines in here compare equal, so they are already in their final order.
    same: bool,
}

/// Sort or shuffle the lines of a text.
pub fn arrange(ctx: &Ctx, input: &Tree, how: &How) -> Result<Tree> {
    if input.is_empty() {
        return Ok(Tree::default());
    }
    let eol = eol_of(input)?;
    let ends_nl = input.byte(input.len() - 1)? == b'\n';
    let seed: u64 = rand::rng().random();

    // Everything in memory when it fits: text, one record per line, output buffers.
    let est_lines = match input.newlines() {
        Some(n) => n + 1,
        None => {
            let s = input.read(0, 1 << 20)?;
            (nl_count(&s) + 1) * (input.len() / s.len() as u64 + 1) * 3 / 2
        }
    };
    let mut sink = Sink::new(ctx, input.len(), 4096);
    if input.len() + est_lines * REC <= ctx.mem / 2 {
        ctx.phase("Reading", input.len());
        let data = load(ctx, input)?;
        ctx.phase(if matches!(how, How::Shuffled) { "Shuffling" } else { "Sorting" }, 0);
        let mut recs = split_records(&data, eol, how);
        arrange_recs(ctx, input, &data, &[], &mut recs, how, seed)?;
        ctx.phase("Writing", input.len());
        emit(ctx, input, &data, &[], &recs, eol, &mut sink)?;
    } else {
        let buckets = partition(ctx, input, how, eol, seed)?;
        ctx.phase("Sorting parts", input.len());
        finish_buckets(ctx, input, buckets, how, eol, seed, &mut sink)?;
    }
    let t = sink.finish()?;
    // The result ends with a newline only if the input did.
    Ok(if ends_nl { t } else { t.slice(0, t.len() - eol.len() as u64) })
}

fn load(ctx: &Ctx, t: &Tree) -> Result<Vec<u8>> {
    let mut v = vec![0u8; t.len() as usize];
    let step = 4 << 20;
    v.par_chunks_mut(step).enumerate().try_for_each(|(i, c)| {
        ctx.check()?;
        t.read_at((i * step) as u64, c)?;
        ctx.add(c.len() as u64);
        Ok::<_, Error>(())
    })?;
    Ok(v)
}

fn strip_eol<'a>(l: &'a [u8], eol: &[u8]) -> &'a [u8] {
    if eol.len() == 2 && l.last() == Some(&b'\r') {
        &l[..l.len() - 1]
    } else {
        l
    }
}

fn prefix_of(how: &How, line: &[u8]) -> u64 {
    match how {
        How::Sorted(o) => o.prefix(o.key(line)),
        How::Shuffled => 0,
    }
}

fn split_records(data: &[u8], eol: &[u8], how: &How) -> Vec<Rec> {
    // Cut into chunks at line ends, then parse the chunks at the same time.
    let n = (data.len() / (1 << 20)).clamp(1, 4096);
    let mut cuts = vec![0];
    for i in 1..n {
        let p = data.len() / n * i;
        let p = memchr::memchr(b'\n', &data[p..]).map_or(data.len(), |x| p + x + 1);
        if p > *cuts.last().unwrap() {
            cuts.push(p);
        }
    }
    if *cuts.last().unwrap() < data.len() {
        cuts.push(data.len());
    }
    let parts: Vec<Vec<Rec>> = cuts
        .par_windows(2)
        .map(|w| {
            let d = &data[w[0]..w[1]];
            let mut v = Vec::new();
            let mut p = 0;
            while p < d.len() {
                let e = memchr::memchr(b'\n', &d[p..]).map_or(d.len(), |i| p + i);
                let l = strip_eol(&d[p..e], eol);
                v.push(Rec {
                    prefix: prefix_of(how, l),
                    off: (w[0] + p) as u64,
                    len: l.len() as u64,
                });
                p = e + 1;
            }
            v
        })
        .collect();
    let mut out = Vec::with_capacity(parts.iter().map(Vec::len).sum());
    for p in parts {
        out.extend(p);
    }
    out
}

fn cmp_recs(input: &Tree, data: &[u8], giants: &[Giant], o: &Order, a: &Rec, b: &Rec) -> Ordering {
    a.prefix.cmp(&b.prefix).then_with(|| {
        if o.prefix_only() {
            return Ordering::Equal;
        }
        let key = |r: &Rec| o.key(r.text(data));
        let st = |g: &Giant| Stream::new(input, g.ka, g.kb);
        match (a.giant(giants), b.giant(giants)) {
            (None, None) => o.cmp(key(a), key(b)),
            (Some(x), None) => o.cmp_streams(st(x), crate::order::Slice(key(b))),
            (None, Some(y)) => o.cmp_streams(crate::order::Slice(key(a)), st(y)),
            (Some(x), Some(y)) => o.cmp_streams(st(x), st(y)),
        }
    })
}

fn arrange_recs(
    ctx: &Ctx,
    input: &Tree,
    data: &[u8],
    giants: &[Giant],
    recs: &mut [Rec],
    how: &How,
    seed: u64,
) -> Result<()> {
    ctx.check()?;
    match how {
        How::Sorted(o) => {
            // Equal lines keep their order: the offset breaks ties.
            recs.par_sort_unstable_by(|a, b| {
                if ctx.cancelled() {
                    return a.off.cmp(&b.off); // finish quickly, the result is thrown away
                }
                cmp_recs(input, data, giants, o, a, b).then(a.off.cmp(&b.off))
            });
        }
        How::Shuffled => {
            let mut r = StdRng::seed_from_u64(seed);
            for i in (1..recs.len()).rev() {
                let j = r.random_range(0..=i);
                recs.swap(i, j);
            }
        }
    }
    ctx.check()
}

fn emit(
    ctx: &Ctx,
    input: &Tree,
    data: &[u8],
    giants: &[Giant],
    recs: &[Rec],
    eol: &[u8],
    sink: &mut Sink,
) -> Result<()> {
    // Runs of normal lines are assembled in parallel, giants are passed on by reference.
    let mut at = 0;
    while at < recs.len() {
        ctx.check()?;
        if let Some(g) = recs[at].giant(giants) {
            sink.copy(input, g.a, g.b)?;
            sink.write(eol)?;
            ctx.add(g.b - g.a);
            at += 1;
            continue;
        }
        let long = 4 * ctx.block;
        if recs[at].len > long {
            for c in recs[at].text(data).chunks(4 << 20) {
                ctx.check()?;
                sink.write(c)?;
                ctx.add(c.len() as u64);
            }
            sink.write(eol)?;
            at += 1;
            continue;
        }
        // Take up to `threads` chunks of about `block` bytes each.
        let mut chunks: Vec<(usize, usize, usize)> = Vec::new();
        let mut p = at;
        while chunks.len() < ctx.threads * 2 && p < recs.len() && recs[p].len <= long {
            let (s, mut n) = (p, 0usize);
            while p < recs.len() && recs[p].len <= long && n < ctx.block as usize {
                n += recs[p].len as usize + eol.len();
                p += 1;
            }
            chunks.push((s, p, n));
        }
        at = p;
        let bufs: Vec<Vec<u8>> = chunks
            .par_iter()
            .map(|&(s, e, n)| {
                let mut v = Vec::with_capacity(n);
                for r in &recs[s..e] {
                    v.extend_from_slice(r.text(data));
                    v.extend_from_slice(eol);
                }
                v
            })
            .collect();
        ctx.add(bufs.iter().map(|b| b.len() as u64).sum());
        sink.append_many(bufs)?;
    }
    Ok(())
}

fn partition(ctx: &Ctx, input: &Tree, how: &How, eol: &[u8], seed: u64) -> Result<Vec<Bucket>> {
    let (max_k, flush) = fanout(ctx);
    let need = input.len() * 2 / (ctx.mem / 8).max(1) + 1;
    let k = (need as usize).clamp(2, max_k);
    let split = match how {
        How::Shuffled => Splitters::default(),
        How::Sorted(o) => {
            ctx.phase("Sampling", 0);
            Splitters::sample(ctx, input, o, k, eol)?
        }
    };
    let n = if matches!(how, How::Shuffled) { k } else { split.buckets() };
    let mut buckets = split.make_buckets(n, flush);
    ctx.phase("Splitting into parts", input.len());
    par_blocks(
        ctx,
        input,
        Cut::Line,
        false,
        || vec![Vec::<u8>::new(); n],
        |out, b| {
            let mut rng = StdRng::seed_from_u64(seed ^ (b.idx.wrapping_mul(0x9E37_79B9_7F4A_7C15)));
            let mut p = 0;
            while p < b.data.len() {
                let e = memchr::memchr(b'\n', &b.data[p..]).map_or(b.data.len(), |i| p + i);
                let l = strip_eol(&b.data[p..e], eol);
                let i = match how {
                    How::Shuffled => rng.random_range(0..n),
                    How::Sorted(o) => split.find(o, o.key(l)),
                };
                out[i].extend_from_slice(&(l.len() as u32).to_le_bytes());
                out[i].extend_from_slice(l);
                p = e + 1;
            }
            Ok(out
                .iter_mut()
                .enumerate()
                .filter(|(_, v)| !v.is_empty())
                .map(|(i, v)| (i, std::mem::take(v)))
                .collect::<Vec<_>>())
        },
        |_, item| {
            match item {
                Item::Block(v) => {
                    for (i, d) in v {
                        let mut p = 0;
                        while p < d.len() {
                            p += 4 + u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize;
                            buckets[i].recs += 1;
                        }
                        push_bucket(&mut buckets[i], &d, flush)?;
                    }
                }
                Item::Giant(a, b) => {
                    let g = describe_giant(input, a, b, how, eol)?;
                    let i = match how {
                        How::Shuffled => rand::rng().random_range(0..n),
                        How::Sorted(o) => split.find_giant(o, input, &g),
                    };
                    let mut d = GIANT.to_le_bytes().to_vec();
                    d.extend_from_slice(&g.bytes());
                    buckets[i].recs += 1;
                    push_bucket(&mut buckets[i], &d, flush)?;
                }
            }
            Ok(())
        },
        |_| Ok(()),
    )?;
    seal(&mut buckets)?;
    Ok(buckets)
}

/// How many parts can be written at once, and the size of each write.
fn fanout(ctx: &Ctx) -> (usize, usize) {
    let flush = (ctx.mem / 8 / 512).clamp(32 << 10, 1 << 20);
    (((ctx.mem / 8 / flush) as usize).clamp(4, 512), flush as usize)
}

fn push_bucket(b: &mut Bucket, d: &[u8], flush: usize) -> Result<()> {
    b.buf.extend_from_slice(d);
    if b.buf.len() >= flush {
        b.data.write(&b.buf)?;
        b.buf.clear();
    }
    Ok(())
}
fn seal(v: &mut [Bucket]) -> Result<()> {
    for b in v {
        let buf = std::mem::take(&mut b.buf);
        b.data.write(&buf)?;
    }
    Ok(())
}

fn describe_giant(input: &Tree, a: u64, b: u64, how: &How, eol: &[u8]) -> Result<Giant> {
    let (mut c, _) = giant_ends(input, a, b)?;
    if eol.len() == 1 && b > c && input.byte(b - 1)? == b'\n' {
        c = b - 1; // a stray carriage return is part of the text in a Unix file
    }
    let mut g = Giant { a, b: c, ka: a, kb: c, prefix: 0 };
    if let How::Sorted(o) = how {
        (g.ka, g.kb) = o.key_range(input, a, c)?;
        g.prefix = if o.by == crate::order::By::Length {
            let n = count_chars(input, g.ka, g.kb)?;
            if o.desc { !n } else { n }
        } else {
            // The first few hundred bytes hold everything the prefix looks at, except for
            // absurdly long runs of digits or zeros, which only cost an extra comparison.
            o.prefix(&input.read(g.ka, g.kb.min(g.ka + 4096))?)
        };
    }
    Ok(g)
}

#[derive(Default)]
struct Splitters {
    /// Sorted distinct keys; `heavy` ones get a part of their own.
    keys: Vec<(u64, Vec<u8>, bool)>,
}

impl Splitters {
    fn sample(ctx: &Ctx, t: &Tree, o: &Order, k: usize, eol: &[u8]) -> Result<Self> {
        let n = k * 24;
        let len = t.len();
        let mut s: Vec<(u64, Vec<u8>)> = (0..n)
            .into_par_iter()
            .map(|_| {
                ctx.check()?;
                let p = rand::rng().random_range(0..len);
                // The line after a random place; a very long one is represented by its start.
                let a = match t.find_nl(p, 256 << 10)? {
                    Some(p) if p + 1 < len => p + 1,
                    _ => t.rfind_nl(p, 256 << 10)?.map_or(0, |p| p + 1),
                };
                let e = t.find_nl(a, 64 << 10)?.unwrap_or((a + (64 << 10)).min(len));
                let l = t.read(a, e)?;
                let key = o.key(strip_eol(&l, eol));
                Ok((o.prefix(key), key[..key.len().min(4096)].to_vec()))
            })
            .collect::<Result<_>>()?;
        Ok(Self::pick(&mut s, o, k))
    }
    fn pick(s: &mut [(u64, Vec<u8>)], o: &Order, k: usize) -> Self {
        let cmp = |a: &(u64, Vec<u8>), b: &(u64, Vec<u8>)| {
            a.0.cmp(&b.0).then_with(|| {
                if o.prefix_only() { Ordering::Equal } else { o.cmp(&a.1, &b.1) }
            })
        };
        s.sort_by(cmp);
        let mut keys: Vec<(u64, Vec<u8>, bool)> = Vec::new();
        if s.is_empty() {
            return Splitters { keys };
        }
        for i in 1..k {
            let c = &s[i * s.len() / k];
            match keys.last_mut() {
                Some(l) if cmp(&(l.0, l.1.clone()), c) == Ordering::Equal => l.2 = true,
                _ => keys.push((c.0, c.1.clone(), false)),
            }
        }
        Splitters { keys }
    }
    fn buckets(&self) -> usize {
        2 * self.keys.len() + 1
    }
    fn make_buckets(&self, n: usize, flush: usize) -> Vec<Bucket> {
        (0..n)
            .map(|i| Bucket {
                buf: Vec::new(),
                data: Spill::new(flush as u64),
                recs: 0,
                same: i % 2 == 1 && !self.keys.is_empty(),
            })
            .collect()
    }
    fn locate(&self, mut cmp: impl FnMut(&(u64, Vec<u8>, bool)) -> Ordering) -> usize {
        let (mut lo, mut hi) = (0, self.keys.len());
        while lo < hi {
            let m = (lo + hi) / 2;
            match cmp(&self.keys[m]) {
                Ordering::Less => lo = m + 1,
                Ordering::Greater => hi = m,
                Ordering::Equal if self.keys[m].2 => return 2 * m + 1,
                Ordering::Equal => return 2 * m + 2,
            }
        }
        2 * lo
    }
    fn find(&self, o: &Order, key: &[u8]) -> usize {
        let p = o.prefix(key);
        self.locate(|s| {
            s.0.cmp(&p).then_with(|| {
                if o.prefix_only() { Ordering::Equal } else { o.cmp(&s.1, key) }
            })
        })
    }
    fn find_giant(&self, o: &Order, t: &Tree, g: &Giant) -> usize {
        self.locate(|s| {
            s.0.cmp(&g.prefix).then_with(|| {
                if o.prefix_only() {
                    Ordering::Equal
                } else {
                    o.cmp_streams(crate::order::Slice(&s.1), Stream::new(t, g.ka, g.kb))
                }
            })
        })
    }
}

/// Lets parts be processed side by side as long as they fit in memory together.
struct Gate {
    state: Mutex<(u64, u64)>, // free memory, next ticket to admit
    cv: Condvar,
    size: u64,
}
impl Gate {
    fn enter(&self, ticket: u64, need: u64) -> u64 {
        let need = need.min(self.size);
        let mut s = self.state.lock().unwrap();
        while s.1 != ticket || s.0 < need {
            s = self.cv.wait(s).unwrap();
        }
        s.0 -= need;
        s.1 += 1;
        self.cv.notify_all();
        need
    }
    fn leave(&self, n: u64) {
        self.state.lock().unwrap().0 += n;
        self.cv.notify_all();
    }
}

fn finish_buckets(
    ctx: &Ctx,
    input: &Tree,
    buckets: Vec<Bucket>,
    how: &How,
    eol: &[u8],
    seed: u64,
    sink: &mut Sink,
) -> Result<()> {
    let need = |b: &Bucket| b.data.len + b.recs * REC;
    let fits = ctx.mem / 2;
    let n = buckets.len();
    let gate = Gate { state: Mutex::new((fits, 0)), cv: Condvar::new(), size: fits };
    let queue = Mutex::new(buckets.into_iter().enumerate());
    let turn = Mutex::new((0usize, None::<Error>, sink));
    let cv = Condvar::new();
    let run = || loop {
        let Some((i, b)) = queue.lock().unwrap().next() else { return };
        let big = need(&b) > fits;
        let held = gate.enter(i as u64, if b.same || big { 0 } else { need(&b) });
        // Prepare in parallel, write in order.
        let failed = turn.lock().unwrap().1.is_some();
        let ready = guard(|| {
            ctx.check()?;
            if failed {
                return Ok(None);
            }
            if b.same || big || b.recs == 0 {
                return Ok(None);
            }
            let data = b.data.read_all()?;
            let (mut recs, giants) = parse_frames(&data, how, b.recs);
            arrange_recs(ctx, input, &data, &giants, &mut recs, how, seed ^ (i as u64 + 1))?;
            Ok(Some((data, recs, giants)))
        });
        let mut g = turn.lock().unwrap();
        while g.0 != i && g.1.is_none() {
            g = cv.wait(g).unwrap();
        }
        if g.1.is_none() {
            let r = ready.and_then(|r| {
                guard(|| match r {
                    Some((data, recs, giants)) => emit(ctx, input, &data, &giants, &recs, eol, g.2),
                    None if b.recs == 0 => Ok(()),
                    None if b.same => copy_frames(ctx, input, &b.data, eol, g.2),
                    None => resplit(ctx, input, &b, how, eol, seed.wrapping_add(i as u64 + 1), g.2),
                })
            });
            match r {
                Ok(()) => g.0 += 1,
                Err(e) => g.1 = Some(e),
            }
        }
        cv.notify_all();
        drop(g);
        drop(b);
        gate.leave(held);
    };
    let workers = ctx.threads.min(n).min(16);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                crate::sys::worker();
                run()
            });
        }
    });
    match turn.into_inner().unwrap().1 {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// A part came out too big (tiny memory, or an unlucky sample): split it again.
fn resplit(
    ctx: &Ctx,
    input: &Tree,
    b: &Bucket,
    how: &How,
    eol: &[u8],
    seed: u64,
    sink: &mut Sink,
) -> Result<()> {
    let (max_k, flush) = fanout(ctx);
    let k = ((b.data.len + b.recs * REC) / (ctx.mem / 8).max(1) + 2).min(max_k as u64) as usize;
    let mut rng = StdRng::seed_from_u64(seed);
    let split = match how {
        How::Shuffled => Splitters::default(),
        How::Sorted(o) => {
            let every = (b.recs / (k as u64 * 24)).max(1);
            let mut s = Vec::new();
            for_frames(ctx, &b.data, |f| {
                if rng.random_range(0..every) == 0 {
                    s.push(match f {
                        Ok(l) => {
                            let key = o.key(l);
                            (o.prefix(key), key[..key.len().min(4096)].to_vec())
                        }
                        Err(g) => (g.prefix, input.read(g.ka, g.kb.min(g.ka + 4096))?),
                    });
                }
                Ok(())
            })?;
            Splitters::pick(&mut s, o, k)
        }
    };
    let n = if matches!(how, How::Shuffled) { k } else { split.buckets() };
    let mut parts = split.make_buckets(n, flush);
    for_frames(ctx, &b.data, |f| {
        let i = match (how, &f) {
            (How::Shuffled, _) => rng.random_range(0..n),
            (How::Sorted(o), Ok(l)) => split.find(o, o.key(l)),
            (How::Sorted(o), Err(g)) => split.find_giant(o, input, g),
        };
        parts[i].recs += 1;
        match f {
            Ok(l) => {
                push_bucket(&mut parts[i], &(l.len() as u32).to_le_bytes(), usize::MAX)?;
                push_bucket(&mut parts[i], l, flush)
            }
            Err(g) => {
                push_bucket(&mut parts[i], &GIANT.to_le_bytes(), usize::MAX)?;
                push_bucket(&mut parts[i], &g.bytes(), flush)
            }
        }
    })?;
    seal(&mut parts)?;
    if parts.iter().any(|p| p.recs == b.recs && !p.same) && b.recs > 1 {
        return Err(Error::Msg("Not enough memory to sort this text.".into()));
    }
    finish_buckets(ctx, input, parts, how, eol, seed, sink)
}

fn for_frames(ctx: &Ctx, d: &Spill, mut f: impl FnMut(std::result::Result<&[u8], Giant>) -> Result<()>) -> Result<()> {
    let mut buf: Vec<u8> = Vec::new();
    let (mut pos, mut at) = (0u64, 0usize);
    let step = ctx.block.min(1 << 20);
    loop {
        // Parse whole frames, then refill keeping the unfinished tail.
        loop {
            let rest = &buf[at..];
            if rest.len() < 4 {
                break;
            }
            let h = u32::from_le_bytes(rest[..4].try_into().unwrap());
            let n = if h == GIANT { GIANT_REC } else { h as usize };
            if rest.len() < 4 + n {
                break;
            }
            let body = &rest[4..4 + n];
            f(if h == GIANT { Err(Giant::parse(body)) } else { Ok(body) })?;
            at += 4 + n;
        }
        ctx.check()?;
        if pos == d.len {
            return Ok(());
        }
        buf.drain(..at);
        at = 0;
        let want = if buf.len() >= 4 {
            let h = u32::from_le_bytes(buf[..4].try_into().unwrap());
            (if h == GIANT { GIANT_REC } else { h as usize }) as u64 + 4
        } else {
            0
        };
        let n = step.max(want).min(d.len - pos);
        let l = buf.len();
        buf.resize(l + n as usize, 0);
        d.read_at(pos, &mut buf[l..])?;
        pos += n;
    }
}

fn copy_frames(ctx: &Ctx, input: &Tree, d: &Spill, eol: &[u8], sink: &mut Sink) -> Result<()> {
    for_frames(ctx, d, |f| {
        match f {
            Ok(l) => {
                sink.write(l)?;
                ctx.add(l.len() as u64);
            }
            Err(g) => {
                sink.copy(input, g.a, g.b)?;
                ctx.add(g.b - g.a);
            }
        }
        sink.write(eol)
    })
}

fn parse_frames(data: &[u8], how: &How, n: u64) -> (Vec<Rec>, Vec<Giant>) {
    let mut v = Vec::with_capacity(n as usize);
    let mut giants = Vec::new();
    let mut p = 0;
    while p < data.len() {
        let h = u32::from_le_bytes(data[p..p + 4].try_into().unwrap());
        p += 4;
        if h == GIANT {
            let g = Giant::parse(&data[p..p + GIANT_REC]);
            v.push(Rec { prefix: g.prefix, off: p as u64, len: BIG | giants.len() as u64 });
            giants.push(g);
            p += GIANT_REC;
        } else {
            let l = &data[p..p + h as usize];
            v.push(Rec { prefix: prefix_of(how, l), off: p as u64, len: h as u64 });
            p += h as usize;
        }
    }
    (v, giants)
}

// ---------------------------------------------------------------------------------------
// Duplicate detection

/// The hashes are already random, so use them as they are.
#[derive(Default)]
pub struct PassHash(u64);
impl Hasher for PassHash {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, b: &[u8]) {
        for c in b.chunks(8) {
            let mut x = [0; 8];
            x[..c.len()].copy_from_slice(c);
            self.0 = self.0.rotate_left(5) ^ u64::from_le_bytes(x);
        }
    }
    fn write_u128(&mut self, v: u128) {
        self.0 = v as u64;
    }
}
pub type HashMap128<V> = HashMap<u128, V, BuildHasherDefault<PassHash>>;

/// What was found out about one occurrence of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// Where the item starts in the text.
    pub seq: u64,
    pub value: u64,
}

/// Marks sorted by position, kept on disk when there are many.
pub struct Marks {
    per: u64,
    parts: Vec<Spill>,
    cache: Mutex<Vec<(usize, Arc<Vec<Mark>>)>>,
    pub count: u64,
}

impl Marks {
    /// Marks for the items starting in `[a, b)`, in order.
    pub fn range(&self, a: u64, b: u64) -> Result<Vec<Mark>> {
        let mut out = Vec::new();
        if a >= b || self.count == 0 {
            return Ok(out);
        }
        let last = (((b - 1) / self.per) as usize).min(self.parts.len() - 1);
        for p in (a / self.per) as usize..=last {
            if self.parts[p].len == 0 {
                continue;
            }
            let v = self.load(p)?;
            let i = v.partition_point(|m| m.seq < a);
            let j = v.partition_point(|m| m.seq < b);
            out.extend_from_slice(&v[i..j]);
        }
        Ok(out)
    }
    fn load(&self, p: usize) -> Result<Arc<Vec<Mark>>> {
        let mut c = self.cache.lock().unwrap();
        if let Some(x) = c.iter().find(|x| x.0 == p) {
            return Ok(x.1.clone());
        }
        let raw = self.parts[p].read_all()?;
        let mut v: Vec<Mark> = raw
            .chunks_exact(16)
            .map(|c| Mark {
                seq: u64::from_le_bytes(c[..8].try_into().unwrap()),
                value: u64::from_le_bytes(c[8..].try_into().unwrap()),
            })
            .collect();
        v.par_sort_unstable_by_key(|m| m.seq);
        let v = Arc::new(v);
        if c.len() >= 2 {
            c.remove(0);
        }
        c.push((p, v.clone()));
        Ok(v)
    }
}

/// Collects (hash, position) pairs and later answers questions about equal hashes.
pub struct Seen {
    parts: Vec<(Vec<u8>, Spill)>,
    flush: usize,
    pub items: u64,
    len: u64,
}

const SEEN_REC: usize = 24;

impl Seen {
    /// `len` is the length of the text the positions refer to.
    pub fn new(ctx: &Ctx, len: u64, expected_items: u64) -> Self {
        let (max_k, flush) = fanout(ctx);
        let need = expected_items * 64 / (ctx.mem / 8 / ctx.threads.min(8) as u64).max(1) + 1;
        // Several parts even for small inputs, so they can be resolved in parallel.
        let k = (need as usize).clamp(ctx.threads.min(max_k), max_k);
        // Parts may stay in memory while they are small.
        let keep = ctx.mem / 4 / k as u64;
        Seen {
            parts: (0..k).map(|_| (Vec::new(), Spill::new(keep))).collect(),
            flush,
            items: 0,
            len,
        }
    }
    pub fn part_count(&self) -> usize {
        self.parts.len()
    }
    /// Group hashes and positions by part. Runs in the workers.
    pub fn group(parts: usize, items: impl Iterator<Item = (u128, u64)>) -> Vec<Vec<u8>> {
        let mut v = vec![Vec::new(); parts];
        for (h, at) in items {
            let p = ((h >> 64) as u64 % parts as u64) as usize;
            v[p].extend_from_slice(&h.to_le_bytes());
            v[p].extend_from_slice(&at.to_le_bytes());
        }
        v
    }
    /// Take in one block's groups. Must be called in the order of the text.
    pub fn add(&mut self, g: Vec<Vec<u8>>) -> Result<()> {
        for (p, d) in g.into_iter().enumerate() {
            self.items += (d.len() / SEEN_REC) as u64;
            let (buf, sp) = &mut self.parts[p];
            buf.extend_from_slice(&d);
            if buf.len() >= self.flush {
                sp.write(buf)?;
                buf.clear();
            }
        }
        Ok(())
    }

    /// For every occurrence after the first, report (its position, value of the first).
    pub fn duplicates(self, ctx: &Ctx) -> Result<Marks> {
        self.resolve(ctx, |recs, out| {
            let mut first: HashMap128<u64> = HashMap::default();
            recs(&mut |h, seq| {
                match first.entry(h) {
                    std::collections::hash_map::Entry::Occupied(e) => out(seq, *e.get()),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        e.insert(seq);
                    }
                }
                first.len()
            })
        })
    }

    /// For the first occurrence of every item, report which sets it occurs in.
    /// `set_of` tells which set (0..64) a position belongs to.
    pub fn membership(self, ctx: &Ctx, set_of: impl Fn(u64) -> u32 + Sync) -> Result<Marks> {
        self.resolve(ctx, |recs, out| {
            let mut m: HashMap128<(u64, u64)> = HashMap::default();
            recs(&mut |h, seq| {
                let bit = 1u64 << set_of(seq);
                m.entry(h).or_insert((seq, 0)).1 |= bit;
                m.len()
            })?;
            for (seq, mask) in m.into_values() {
                out(seq, mask);
            }
            Ok(())
        })
    }

    #[allow(clippy::type_complexity)]
    fn resolve(
        mut self,
        ctx: &Ctx,
        f: impl Fn(
                &mut dyn FnMut(&mut dyn FnMut(u128, u64) -> usize) -> Result<()>,
                &mut dyn FnMut(u64, u64),
            ) -> Result<()>
            + Sync,
    ) -> Result<Marks> {
        for (buf, sp) in &mut self.parts {
            let b = std::mem::take(buf);
            sp.write(&b)?;
        }
        let total: u64 = self.parts.iter().map(|p| p.1.len).sum();
        ctx.phase("Comparing", total);
        // Marks go into stretches of the text small enough to load one at a time.
        let worst = self.items * 16;
        let ranges = (worst / (ctx.mem / 16).max(1) + 1).min(4096);
        let per = self.len.max(1).div_ceil(ranges);
        let keep = ctx.mem / 8 / ranges;
        let out: Vec<Mutex<Spill>> =
            (0..ranges).map(|_| Mutex::new(Spill::new(keep))).collect();
        let count = std::sync::atomic::AtomicU64::new(0);
        // Entries one table may hold: its share of the memory at about 48 bytes each.
        let tables = ctx.threads.min(8).min(self.parts.len());
        let cap = (ctx.mem / 4 / tables as u64 / 48).max(1000) as usize;

        let one = |sp: &Spill| -> Result<()> {
            let mut pend: Vec<Vec<u8>> = vec![Vec::new(); ranges as usize];
            let mut err = None;
            let mut stack: Vec<(Option<Spill>, u32)> = vec![(None, 0)];
            while let Some((own, depth)) = stack.pop() {
                let sp = own.as_ref().unwrap_or(sp);
                let mut full = false;
                let mut n = 0u64;
                // Too many distinct items for one table is noticed before anything is reported
                // only if we count first; so probe cheaply by size.
                if sp.len / SEEN_REC as u64 > cap as u64 && depth < 8 {
                    let mut probe: HashMap128<()> = HashMap::default();
                    each_rec(ctx, sp, |h, _| {
                        probe.insert(h, ());
                        full = probe.len() > cap;
                        !full
                    })?;
                }
                if full {
                    let mut sub: Vec<(Vec<u8>, Spill)> =
                        (0..16).map(|_| (Vec::new(), Spill::new(64 << 10))).collect();
                    each_rec(ctx, sp, |h, seq| {
                        let p = (h as u64 >> (60 - depth * 4)) as usize & 15;
                        let (b, s) = &mut sub[p];
                        b.extend_from_slice(&h.to_le_bytes());
                        b.extend_from_slice(&seq.to_le_bytes());
                        if b.len() >= 32 << 10 {
                            if let Err(e) = s.write(b) {
                                err = Some(e);
                                return false;
                            }
                            b.clear();
                        }
                        true
                    })?;
                    if let Some(e) = err.take() {
                        return Err(e);
                    }
                    for (b, mut s) in sub {
                        s.write(&b)?;
                        stack.push((Some(s), depth + 1));
                    }
                    continue;
                }
                f(
                    &mut |cb| {
                        each_rec(ctx, sp, |h, seq| {
                            cb(h, seq);
                            true
                        })
                    },
                    &mut |seq, val| {
                        n += 1;
                        let r = (seq / per) as usize;
                        pend[r].extend_from_slice(&seq.to_le_bytes());
                        pend[r].extend_from_slice(&val.to_le_bytes());
                        if pend[r].len() >= 16 << 10 {
                            if let Err(e) = out[r].lock().unwrap().write(&pend[r]) {
                                err.get_or_insert(e);
                            }
                            pend[r].clear();
                        }
                    },
                )?;
                count.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                if let Some(e) = err.take() {
                    return Err(e);
                }
            }
            for (r, p) in pend.iter().enumerate().filter(|p| !p.1.is_empty()) {
                out[r].lock().unwrap().write(p)?;
            }
            Ok(())
        };

        let queue = Mutex::new(self.parts.into_iter());
        let fail = Mutex::new(None);
        std::thread::scope(|s| {
            for _ in 0..tables {
                s.spawn(|| loop {
                    let Some((_, sp)) = queue.lock().unwrap().next() else { return };
                    if fail.lock().unwrap().is_some() {
                        return;
                    }
                    if let Err(e) = guard(|| one(&sp)) {
                        fail.lock().unwrap().get_or_insert(e);
                    }
                    ctx.add(sp.len);
                });
            }
        });
        if let Some(e) = fail.into_inner().unwrap() {
            return Err(e);
        }
        Ok(Marks {
            per,
            parts: out.into_iter().map(|m| m.into_inner().unwrap()).collect(),
            cache: Mutex::new(Vec::new()),
            count: count.into_inner(),
        })
    }
}

fn each_rec(ctx: &Ctx, sp: &Spill, mut f: impl FnMut(u128, u64) -> bool) -> Result<()> {
    let step = SEEN_REC as u64 * 8192;
    let mut buf = vec![0u8; step.min(sp.len) as usize];
    let mut p = 0;
    while p < sp.len {
        ctx.check()?;
        let n = step.min(sp.len - p) as usize;
        sp.read_at(p, &mut buf[..n])?;
        for r in buf[..n].chunks_exact(SEEN_REC) {
            let h = u128::from_le_bytes(r[..16].try_into().unwrap());
            if !f(h, u64::from_le_bytes(r[16..].try_into().unwrap())) {
                return Ok(());
            }
        }
        p += n as u64;
    }
    Ok(())
}
