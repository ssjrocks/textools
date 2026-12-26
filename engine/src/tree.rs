//! Persistent piece tree. Every version of a document is one of these; making a copy is
//! free, and cutting or joining documents of any size takes microseconds.

use crate::ctx::Result;
use crate::store::Source;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

const UNKNOWN: u64 = u64::MAX;
const LEAF: usize = 64;

#[derive(Clone, Debug)]
pub struct Piece {
    pub src: Arc<Source>,
    pub off: u64,
    pub len: u64,
    /// Newlines in the piece, or `u64::MAX` if not counted yet.
    pub nl: u64,
}

impl Piece {
    pub fn new(src: Arc<Source>, off: u64, len: u64, nl: Option<u64>) -> Self {
        Piece { src, off, len, nl: nl.unwrap_or(UNKNOWN) }
    }
    fn count(&self) -> Option<u64> {
        if self.nl != UNKNOWN {
            Some(self.nl)
        } else {
            self.src.count_nl(self.off, self.len).ok().flatten()
        }
    }
    fn slice(&self, a: u64, b: u64) -> Piece {
        if a == 0 && b == self.len {
            return self.clone();
        }
        let mut p = Piece { src: self.src.clone(), off: self.off + a, len: b - a, nl: UNKNOWN };
        if self.nl == 0 {
            p.nl = 0;
        } else {
            p.nl = p.count().unwrap_or(UNKNOWN);
        }
        p
    }
}

enum Body {
    Leaf(Vec<Piece>),
    Branch(Arc<Node>, Arc<Node>),
}
struct Node {
    body: Body,
    height: u8,
    len: u64,
    pieces: u64,
    nl: AtomicU64,
}

impl Node {
    fn leaf(v: Vec<Piece>) -> Arc<Node> {
        Arc::new(Node {
            height: 0,
            len: v.iter().map(|p| p.len).sum(),
            pieces: v.len() as u64,
            nl: AtomicU64::new(UNKNOWN),
            body: Body::Leaf(v),
        })
    }
    fn branch(l: Arc<Node>, r: Arc<Node>) -> Arc<Node> {
        Arc::new(Node {
            height: 1 + l.height.max(r.height),
            len: l.len + r.len,
            pieces: l.pieces + r.pieces,
            nl: AtomicU64::new(UNKNOWN),
            body: Body::Branch(l, r),
        })
    }
    fn newlines(&self) -> Option<u64> {
        let c = self.nl.load(Relaxed);
        if c != UNKNOWN {
            return Some(c);
        }
        let n = match &self.body {
            Body::Leaf(v) => v.iter().map(|p| p.count()).sum::<Option<u64>>()?,
            Body::Branch(l, r) => l.newlines()? + r.newlines()?,
        };
        self.nl.store(n, Relaxed);
        Some(n)
    }
}

fn balance(l: Arc<Node>, r: Arc<Node>) -> Arc<Node> {
    // Heights differ by at most 2 here.
    if l.height > r.height + 1 {
        let Body::Branch(ll, lr) = &l.body else { unreachable!() };
        if ll.height >= lr.height {
            return Node::branch(ll.clone(), Node::branch(lr.clone(), r));
        }
        let Body::Branch(a, b) = &lr.body else { unreachable!() };
        return Node::branch(Node::branch(ll.clone(), a.clone()), Node::branch(b.clone(), r));
    }
    if r.height > l.height + 1 {
        let Body::Branch(rl, rr) = &r.body else { unreachable!() };
        if rr.height >= rl.height {
            return Node::branch(Node::branch(l, rl.clone()), rr.clone());
        }
        let Body::Branch(a, b) = &rl.body else { unreachable!() };
        return Node::branch(Node::branch(l, a.clone()), Node::branch(b.clone(), rr.clone()));
    }
    Node::branch(l, r)
}

fn join(l: Arc<Node>, r: Arc<Node>) -> Arc<Node> {
    if let (Body::Leaf(a), Body::Leaf(b)) = (&l.body, &r.body) {
        if a.len() + b.len() <= LEAF {
            let mut v = a.clone();
            push_merge(&mut v, b.iter().cloned());
            return Node::leaf(v);
        }
    }
    if l.height > r.height + 1 {
        let Body::Branch(a, b) = &l.body else { unreachable!() };
        return balance(a.clone(), join(b.clone(), r));
    }
    if r.height > l.height + 1 {
        let Body::Branch(a, b) = &r.body else { unreachable!() };
        return balance(join(l, a.clone()), b.clone());
    }
    Node::branch(l, r)
}

/// Append pieces, gluing neighbours that continue each other in the same source.
pub fn push_merge(v: &mut Vec<Piece>, add: impl IntoIterator<Item = Piece>) {
    for p in add {
        if p.len == 0 {
            continue;
        }
        if let Some(l) = v.last_mut() {
            if Arc::ptr_eq(&l.src, &p.src) && l.off + l.len == p.off {
                l.len += p.len;
                l.nl = if l.nl == UNKNOWN || p.nl == UNKNOWN { UNKNOWN } else { l.nl + p.nl };
                continue;
            }
        }
        v.push(p);
    }
}

fn split(n: &Arc<Node>, off: u64) -> (Option<Arc<Node>>, Option<Arc<Node>>) {
    if off == 0 {
        return (None, Some(n.clone()));
    }
    if off >= n.len {
        return (Some(n.clone()), None);
    }
    match &n.body {
        Body::Leaf(v) => {
            let (mut a, mut b) = (Vec::new(), Vec::new());
            let mut p = 0;
            for x in v {
                if p + x.len <= off {
                    a.push(x.clone());
                } else if p >= off {
                    b.push(x.clone());
                } else {
                    a.push(x.slice(0, off - p));
                    b.push(x.slice(off - p, x.len));
                }
                p += x.len;
            }
            (Some(Node::leaf(a)), Some(Node::leaf(b)))
        }
        Body::Branch(l, r) => {
            if off < l.len {
                let (a, b) = split(l, off);
                (a, opt_join(b, Some(r.clone())))
            } else {
                let (a, b) = split(r, off - l.len);
                (opt_join(Some(l.clone()), a), b)
            }
        }
    }
}

fn opt_join(a: Option<Arc<Node>>, b: Option<Arc<Node>>) -> Option<Arc<Node>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(join(a, b)),
        (a, b) => a.or(b),
    }
}

/// An immutable version of a text.
#[derive(Clone, Default)]
pub struct Tree(Option<Arc<Node>>);

impl Tree {
    pub fn from_source(src: Arc<Source>) -> Tree {
        let len = src.len();
        Tree::from_pieces(vec![Piece::new(src, 0, len, None)])
    }
    pub fn from_bytes(v: Vec<u8>) -> Tree {
        Tree::from_source(Source::mem(v))
    }
    pub fn from_pieces(v: Vec<Piece>) -> Tree {
        let mut level: Vec<Arc<Node>> = Vec::with_capacity(v.len() / LEAF + 1);
        let mut it = v.into_iter().filter(|p| p.len > 0).peekable();
        while it.peek().is_some() {
            level.push(Node::leaf(it.by_ref().take(LEAF).collect()));
        }
        while level.len() > 1 {
            let mut up = Vec::with_capacity(level.len().div_ceil(2));
            let mut it = level.into_iter();
            while let Some(a) = it.next() {
                match it.next() {
                    Some(b) => up.push(join(a, b)),
                    None => {
                        // Join the odd one onto its neighbour to keep the tree balanced.
                        let prev = up.pop();
                        up.push(match prev {
                            Some(p) => join(p, a),
                            None => a,
                        });
                    }
                }
            }
            level = up;
        }
        Tree(level.pop())
    }

    pub fn len(&self) -> u64 {
        self.0.as_ref().map_or(0, |n| n.len)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn piece_count(&self) -> u64 {
        self.0.as_ref().map_or(0, |n| n.pieces)
    }
    pub fn same_as(&self, o: &Tree) -> bool {
        match (&self.0, &o.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }

    pub fn split(&self, off: u64) -> (Tree, Tree) {
        match &self.0 {
            None => (Tree(None), Tree(None)),
            Some(n) => {
                let (a, b) = split(n, off);
                (Tree(a), Tree(b))
            }
        }
    }
    pub fn concat(&self, o: &Tree) -> Tree {
        Tree(opt_join(self.0.clone(), o.0.clone()))
    }
    pub fn slice(&self, a: u64, b: u64) -> Tree {
        if a == 0 && b >= self.len() {
            return self.clone();
        }
        if a >= b {
            return Tree(None);
        }
        self.split(b).0.split(a).1
    }
    /// Replace `[a, b)` with another text.
    pub fn splice(&self, a: u64, b: u64, mid: &Tree) -> Tree {
        let (l, rest) = self.split(a);
        let (_, r) = rest.split(b - a);
        l.concat(mid).concat(&r)
    }

    /// Visit the pieces covering `[a, b)`; each is already cut to the range.
    pub fn pieces(&self, a: u64, b: u64, f: &mut dyn FnMut(&Arc<Source>, u64, u64, &Piece) -> bool) {
        fn go(
            n: &Node,
            a: u64,
            b: u64,
            f: &mut dyn FnMut(&Arc<Source>, u64, u64, &Piece) -> bool,
        ) -> bool {
            match &n.body {
                Body::Leaf(v) => {
                    let mut p = 0;
                    for x in v {
                        let (s, e) = (a.max(p), b.min(p + x.len));
                        if s < e && !f(&x.src, x.off + s - p, e - s, x) {
                            return false;
                        }
                        p += x.len;
                        if p >= b {
                            break;
                        }
                    }
                    true
                }
                Body::Branch(l, r) => {
                    (a >= l.len || go(l, a, b.min(l.len), f))
                        && (b <= l.len || go(r, a.saturating_sub(l.len), b - l.len, f))
                }
            }
        }
        if let Some(n) = &self.0 {
            let b = b.min(n.len);
            if a < b {
                go(n, a, b, f);
            }
        }
    }

    pub fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<()> {
        let mut at = 0;
        let mut res = Ok(());
        let end = off + buf.len() as u64;
        assert!(end <= self.len(), "read past the end of the text");
        self.pieces(off, end, &mut |s, o, n, _| {
            res = s.read_at(o, &mut buf[at..at + n as usize]);
            at += n as usize;
            res.is_ok()
        });
        res
    }
    pub fn read(&self, a: u64, b: u64) -> Result<Vec<u8>> {
        let b = b.min(self.len());
        let mut v = vec![0; b.saturating_sub(a) as usize];
        if !v.is_empty() {
            self.read_at(a, &mut v)?;
        }
        Ok(v)
    }
    pub fn to_vec(&self) -> Result<Vec<u8>> {
        self.read(0, self.len())
    }
    pub fn byte(&self, off: u64) -> Result<u8> {
        let mut b = [0];
        self.read_at(off, &mut b)?;
        Ok(b[0])
    }

    /// Total newlines, or `None` while the opened file is still being scanned.
    pub fn newlines(&self) -> Option<u64> {
        self.0.as_ref().map_or(Some(0), |n| n.newlines())
    }
    /// Newlines before `off`.
    pub fn newlines_before(&self, off: u64) -> Option<u64> {
        let Some(mut n) = self.0.as_deref() else { return Some(0) };
        let mut off = off.min(n.len);
        let mut c = 0;
        loop {
            if off == n.len {
                if let Some(x) = n.newlines() {
                    return Some(c + x);
                }
            }
            match &n.body {
                Body::Branch(l, r) => {
                    if off < l.len {
                        n = l;
                    } else {
                        c += l.newlines()?;
                        off -= l.len;
                        n = r;
                    }
                }
                Body::Leaf(v) => {
                    for x in v {
                        if off >= x.len {
                            c += x.count()?;
                            off -= x.len;
                        } else {
                            return Some(c + x.src.count_nl(x.off, off).ok()??);
                        }
                    }
                    return Some(c);
                }
            }
        }
    }
    /// Start of the given 0-based line. `None` if unknown yet or past the end.
    pub fn line_start(&self, line: u64) -> Option<u64> {
        if line == 0 {
            return Some(0);
        }
        let mut n = self.0.as_deref()?;
        let mut left = line;
        let mut base = 0;
        loop {
            match &n.body {
                Body::Branch(l, r) => match l.newlines() {
                    Some(c) if c < left => {
                        left -= c;
                        base += l.len;
                        n = r;
                    }
                    _ => n = l,
                },
                Body::Leaf(v) => {
                    for x in v {
                        match x.count() {
                            Some(c) if c < left => {
                                left -= c;
                                base += x.len;
                            }
                            _ => {
                                let p = x.src.after_nth_nl(x.off, x.off + x.len, left).ok()??;
                                return Some(base + p - x.off);
                            }
                        }
                    }
                    return None;
                }
            }
        }
    }

    /// Next newline at or after `off`, looking at most `limit` bytes ahead.
    pub fn find_nl(&self, off: u64, limit: u64) -> Result<Option<u64>> {
        let end = self.len().min(off.saturating_add(limit));
        let (mut p, mut step) = (off, 4 << 10);
        let mut buf = Vec::new();
        while p < end {
            let n = step.min(end - p);
            buf.resize(n as usize, 0);
            self.read_at(p, &mut buf)?;
            if let Some(i) = memchr::memchr(b'\n', &buf) {
                return Ok(Some(p + i as u64));
            }
            p += n;
            step = (step * 4).min(1 << 20);
        }
        Ok(None)
    }
    /// Next occurrence of a byte at or after `off`.
    pub fn find_literal_byte(&self, off: u64, b: u8) -> Result<Option<u64>> {
        crate::find::find_literal(self, off, self.len(), &[b])
    }
    /// Last newline before `off`, looking at most `limit` bytes back.
    pub fn rfind_nl(&self, off: u64, limit: u64) -> Result<Option<u64>> {
        let start = off.saturating_sub(limit);
        let (mut e, mut step) = (off, 4 << 10);
        let mut buf = Vec::new();
        while e > start {
            let n = step.min(e - start);
            buf.resize(n as usize, 0);
            self.read_at(e - n, &mut buf)?;
            if let Some(i) = memchr::memrchr(b'\n', &buf) {
                return Ok(Some(e - n + i as u64));
            }
            e -= n;
            step = (step * 4).min(1 << 20);
        }
        Ok(None)
    }

    /// Every distinct source this text refers to. Shared parts are looked at only once,
    /// so this is quick even for a text repeated a billion times.
    pub fn sources(&self) -> Vec<Arc<Source>> {
        fn go(n: &Arc<Node>, seen: &mut HashSet<usize>, v: &mut Vec<Arc<Source>>) {
            if !seen.insert(Arc::as_ptr(n) as usize) {
                return;
            }
            match &n.body {
                Body::Leaf(p) => {
                    for x in p {
                        if seen.insert(Arc::as_ptr(&x.src) as usize) {
                            v.push(x.src.clone());
                        }
                    }
                }
                Body::Branch(l, r) => {
                    go(l, seen, v);
                    go(r, seen, v);
                }
            }
        }
        let mut v = Vec::new();
        if let Some(n) = &self.0 {
            go(n, &mut HashSet::new(), &mut v);
        }
        v
    }

    /// The text `n` times in a row. Costs next to nothing: the copies share everything.
    pub fn repeat(&self, mut n: u64) -> Tree {
        let (mut out, mut p) = (Tree(None), self.clone());
        while n > 0 {
            if n & 1 == 1 {
                out = p.concat(&out);
            }
            n >>= 1;
            if n > 0 {
                p = p.concat(&p);
            }
        }
        out
    }
}

/// Sequential reader with its own buffer.
pub struct Reader<'a> {
    tree: &'a Tree,
    pub pos: u64,
    end: u64,
    buf: Vec<u8>,
    at: usize,
    step: usize,
}

impl<'a> Reader<'a> {
    pub fn new(tree: &'a Tree, a: u64, b: u64, step: usize) -> Self {
        Reader { tree, pos: a, end: b.min(tree.len()), buf: Vec::new(), at: 0, step: step.max(16) }
    }
    /// Unread bytes currently buffered; reads more if there are none. Empty at the end.
    pub fn chunk(&mut self) -> Result<&[u8]> {
        if self.at == self.buf.len() {
            let n = (self.end - self.pos).min(self.step as u64) as usize;
            self.buf.resize(n, 0);
            self.at = 0;
            if n > 0 {
                self.tree.read_at(self.pos, &mut self.buf)?;
                self.pos += n as u64;
            }
        }
        Ok(&self.buf[self.at..])
    }
    pub fn consume(&mut self, n: usize) {
        self.at += n;
    }
    pub fn next_byte(&mut self) -> Result<Option<u8>> {
        let b = self.chunk()?.first().copied();
        if b.is_some() {
            self.at += 1;
        }
        Ok(b)
    }
    /// Position of the next unread byte in the text.
    pub fn offset(&self) -> u64 {
        self.pos - (self.buf.len() - self.at) as u64
    }
    /// Read one line into `out` (without its newline). Returns false at the end of the text.
    pub fn line(&mut self, out: &mut Vec<u8>) -> Result<bool> {
        out.clear();
        let mut any = false;
        loop {
            let c = self.chunk()?;
            if c.is_empty() {
                return Ok(any);
            }
            any = true;
            match memchr::memchr(b'\n', c) {
                Some(i) => {
                    out.extend_from_slice(&c[..i]);
                    self.consume(i + 1);
                    return Ok(true);
                }
                None => {
                    out.extend_from_slice(c);
                    let n = c.len();
                    self.consume(n);
                }
            }
        }
    }
}
