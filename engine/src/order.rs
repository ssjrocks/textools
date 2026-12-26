//! Line orders for sorting. Each order can compare lines held in memory and, for lines too
//! long for memory, streams of bytes. Both ways go through the same code.

use crate::ctx::Result;
use crate::tree::{Reader, Tree};
use std::cmp::Ordering;

pub trait ByteIter {
    fn next(&mut self) -> Option<u8>;
}
pub struct Slice<'a>(pub &'a [u8]);
impl ByteIter for Slice<'_> {
    #[inline]
    fn next(&mut self) -> Option<u8> {
        let (f, r) = self.0.split_first()?;
        self.0 = r;
        Some(*f)
    }
}
/// Bytes of a stretch of text read on demand. A read error ends the stream and is kept.
pub struct Stream<'a> {
    r: Reader<'a>,
    pub err: Option<crate::ctx::Error>,
}
impl<'a> Stream<'a> {
    pub fn new(t: &'a Tree, a: u64, b: u64) -> Self {
        Stream { r: Reader::new(t, a, b, 16 << 10), err: None }
    }
}
impl ByteIter for Stream<'_> {
    fn next(&mut self) -> Option<u8> {
        match self.r.next_byte() {
            Ok(b) => b,
            Err(e) => {
                self.err = Some(e);
                None
            }
        }
    }
}

/// Lower-cases while streaming. Invalid UTF-8 passes through byte by byte.
pub struct Fold<I> {
    it: I,
    out: [u8; 16],
    len: u8,
    at: u8,
    back: [u8; 4],
    nback: u8,
}
impl<I: ByteIter> Fold<I> {
    pub fn new(it: I) -> Self {
        Fold { it, out: [0; 16], len: 0, at: 0, back: [0; 4], nback: 0 }
    }
    fn raw(&mut self) -> Option<u8> {
        if self.nback > 0 {
            let b = self.back[0];
            self.back.copy_within(1.., 0);
            self.nback -= 1;
            Some(b)
        } else {
            self.it.next()
        }
    }
}
impl<I: ByteIter> ByteIter for Fold<I> {
    #[inline]
    fn next(&mut self) -> Option<u8> {
        if self.at < self.len {
            self.at += 1;
            return Some(self.out[self.at as usize - 1]);
        }
        let b = self.raw()?;
        if b < 0x80 {
            return Some(b.to_ascii_lowercase());
        }
        let need = match b {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => return Some(b),
        };
        let mut c = [b, 0, 0, 0];
        let mut n = 1;
        while n < need {
            match self.raw() {
                Some(x) if x & 0xC0 == 0x80 => {
                    c[n] = x;
                    n += 1;
                }
                Some(x) => {
                    c[n] = x;
                    n += 1;
                    break;
                }
                None => break,
            }
        }
        if let Some(ch) = std::str::from_utf8(&c[..n]).ok().and_then(|s| {
            let mut i = s.chars();
            let c = i.next();
            if n == need && i.next().is_none() { c } else { None }
        }) {
            let mut l = 0;
            for x in ch.to_lowercase() {
                l += x.encode_utf8(&mut self.out[l..]).len();
            }
            self.len = l as u8;
            self.at = 1;
            return Some(self.out[0]);
        }
        // Not a character after all: give back everything after the first byte.
        let extra = n - 1;
        let keep = self.nback as usize;
        let mut nb = [0u8; 4];
        nb[..extra].copy_from_slice(&c[1..n]);
        nb[extra..extra + keep].copy_from_slice(&self.back[..keep]);
        self.back = nb;
        self.nback = (extra + keep) as u8;
        Some(b)
    }
}

fn cmp_bytes(a: &mut impl ByteIter, b: &mut impl ByteIter) -> Ordering {
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x != y => return x.cmp(&y),
            _ => {}
        }
    }
}

/// Numbers inside text compare by value: "a2" before "a10".
fn cmp_natural(a: &mut impl ByteIter, b: &mut impl ByteIter) -> Ordering {
    let (mut x, mut y) = (a.next(), b.next());
    loop {
        let (Some(p), Some(q)) = (x, y) else { return x.is_some().cmp(&y.is_some()) };
        if p.is_ascii_digit() && q.is_ascii_digit() {
            while x == Some(b'0') {
                x = a.next();
            }
            while y == Some(b'0') {
                y = b.next();
            }
            let mut diff = Ordering::Equal;
            loop {
                let dx = x.filter(u8::is_ascii_digit);
                let dy = y.filter(u8::is_ascii_digit);
                match (dx, dy) {
                    (Some(p), Some(q)) => {
                        diff = diff.then(p.cmp(&q));
                        x = a.next();
                        y = b.next();
                    }
                    (Some(_), None) => return Ordering::Greater,
                    (None, Some(_)) => return Ordering::Less,
                    (None, None) => break,
                }
            }
            if diff != Ordering::Equal {
                return diff;
            }
        } else if p != q {
            return p.cmp(&q);
        } else {
            x = a.next();
            y = b.next();
        }
    }
}

fn prefix_bytes(it: &mut impl ByteIter) -> u64 {
    let mut v = 0u64;
    for i in 0..8 {
        match it.next() {
            Some(b) => v |= (b as u64) << (56 - 8 * i),
            None => break,
        }
    }
    v
}
fn prefix_natural(it: &mut impl ByteIter) -> u64 {
    let mut out = [0u8; 8];
    let mut n = 0;
    let mut c = it.next();
    while n < 8 {
        let Some(b) = c else { break };
        if !b.is_ascii_digit() {
            out[n] = b;
            n += 1;
            c = it.next();
            continue;
        }
        while c == Some(b'0') {
            c = it.next();
        }
        let (mut digits, mut head) = (0usize, [0u8; 8]);
        while let Some(d) = c.filter(u8::is_ascii_digit) {
            if digits < 8 {
                head[digits] = d;
            }
            digits += 1;
            if digits == 255 {
                break;
            }
            c = it.next();
        }
        out[n] = b'0';
        n += 1;
        if n < 8 {
            out[n] = digits as u8;
            n += 1;
        }
        for d in head.iter().take(digits.min(8)) {
            if n < 8 {
                out[n] = *d;
                n += 1;
            }
        }
        if digits > 8 {
            break;
        }
    }
    u64::from_be_bytes(out)
}

/// Value of the first number in the text; lines without one sort after all numbers.
pub fn leading_number(s: &[u8]) -> f64 {
    let t = &s[..s.len().min(400)];
    let Some(mut i) = t.iter().position(u8::is_ascii_digit) else { return f64::INFINITY };
    if i > 0 && t[i - 1] == b'.' {
        i -= 1;
    }
    let neg = i > 0 && t[i - 1] == b'-';
    let mut clean = String::with_capacity(24);
    let (mut dot, mut exp) = (false, false);
    let mut k = i;
    while k < t.len() {
        match t[k] {
            d @ b'0'..=b'9' => clean.push(d as char),
            b',' if !dot && !exp && t.get(k + 1).is_some_and(u8::is_ascii_digit) => {}
            b'.' if !dot && !exp => {
                dot = true;
                clean.push('.');
            }
            b'e' | b'E'
                if !exp
                    && (t.get(k + 1).is_some_and(u8::is_ascii_digit)
                        || matches!(t.get(k + 1), Some(b'-' | b'+'))
                            && t.get(k + 2).is_some_and(u8::is_ascii_digit)) =>
            {
                exp = true;
                clean.push('e');
                if matches!(t.get(k + 1), Some(b'-' | b'+')) {
                    k += 1;
                    clean.push(t[k] as char);
                }
            }
            _ => break,
        }
        k += 1;
    }
    let v: f64 = clean.trim_end_matches('.').parse().unwrap_or(f64::INFINITY);
    if neg {
        -v
    } else {
        v
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By {
    Alpha,
    Natural,
    Number,
    Length,
}

/// How to order lines: by what, in which direction, and on which part of the line.
#[derive(Clone, Debug)]
pub struct Order {
    pub by: By,
    pub fold: bool,
    pub desc: bool,
    /// Compare from this 1-based column on; an empty delimiter counts characters.
    pub column: Option<(Vec<u8>, usize)>,
}

fn char_starts(b: &[u8]) -> u64 {
    b.iter().filter(|c| **c & 0xC0 != 0x80).count() as u64
}

impl Order {
    /// The part of a line that is compared.
    pub fn key<'a>(&self, line: &'a [u8]) -> &'a [u8] {
        let Some((delim, n)) = &self.column else { return line };
        let skip = n.saturating_sub(1);
        if skip == 0 {
            return line;
        }
        if delim.is_empty() {
            let mut seen = 0;
            for (i, b) in line.iter().enumerate() {
                if b & 0xC0 != 0x80 {
                    if seen == skip {
                        return &line[i..];
                    }
                    seen += 1;
                }
            }
            return &[];
        }
        let mut p = 0;
        for _ in 0..skip {
            match memchr::memmem::find(&line[p..], delim) {
                Some(i) => p += i + delim.len(),
                None => return &[],
            }
        }
        &line[p..]
    }

    /// The same for a line that isn't in memory: the range of its key.
    pub fn key_range(&self, t: &Tree, a: u64, b: u64) -> Result<(u64, u64)> {
        let Some((delim, n)) = &self.column else { return Ok((a, b)) };
        let mut skip = n.saturating_sub(1);
        if skip == 0 {
            return Ok((a, b));
        }
        if delim.is_empty() {
            let mut r = Reader::new(t, a, b, 1 << 20);
            loop {
                let at = r.offset();
                let c = r.chunk()?;
                if c.is_empty() {
                    return Ok((b, b));
                }
                for (i, x) in c.iter().enumerate() {
                    if x & 0xC0 != 0x80 {
                        if skip == 0 {
                            return Ok((at + i as u64, b));
                        }
                        skip -= 1;
                    }
                }
                let n = c.len();
                r.consume(n);
            }
        }
        let mut p = a;
        while skip > 0 {
            match crate::find::find_literal(t, p, b, delim)? {
                Some(i) => p = i + delim.len() as u64,
                None => return Ok((b, b)),
            }
            skip -= 1;
        }
        Ok((p, b))
    }

    /// Eight bytes that already decide most comparisons.
    pub fn prefix(&self, key: &[u8]) -> u64 {
        let v = match self.by {
            By::Alpha if self.fold => prefix_bytes(&mut Fold::new(Slice(key))),
            By::Alpha => prefix_bytes(&mut Slice(key)),
            By::Natural if self.fold => prefix_natural(&mut Fold::new(Slice(key))),
            By::Natural => prefix_natural(&mut Slice(key)),
            By::Number => {
                let bits = (leading_number(key) + 0.0).to_bits();
                if bits >> 63 == 1 {
                    !bits
                } else {
                    bits | 1 << 63
                }
            }
            By::Length => char_starts(key),
        };
        if self.desc && !(self.by == By::Number && leading_number(key).is_infinite()) {
            !v
        } else {
            v
        }
    }
    /// Is the prefix everything there is to compare?
    pub fn prefix_only(&self) -> bool {
        matches!(self.by, By::Number | By::Length)
    }

    fn cmp_iter(&self, mut a: impl ByteIter, mut b: impl ByteIter) -> Ordering {
        let o = match (self.by, self.fold) {
            (By::Alpha, false) => cmp_bytes(&mut a, &mut b),
            (By::Alpha, true) => cmp_bytes(&mut Fold::new(a), &mut Fold::new(b)),
            (By::Natural, false) => cmp_natural(&mut a, &mut b),
            (By::Natural, true) => cmp_natural(&mut Fold::new(a), &mut Fold::new(b)),
            _ => Ordering::Equal,
        };
        if self.desc {
            o.reverse()
        } else {
            o
        }
    }
    pub fn cmp(&self, a: &[u8], b: &[u8]) -> Ordering {
        if self.by == By::Alpha && !self.fold {
            return if self.desc { b.cmp(a) } else { a.cmp(b) };
        }
        self.cmp_iter(Slice(a), Slice(b))
    }
    pub fn cmp_streams(&self, a: impl ByteIter, b: impl ByteIter) -> Ordering {
        self.cmp_iter(a, b)
    }
}

/// Characters in a stretch of text.
pub fn count_chars(t: &Tree, a: u64, b: u64) -> Result<u64> {
    let mut r = Reader::new(t, a, b, 1 << 20);
    let mut n = 0;
    loop {
        let c = r.chunk()?;
        if c.is_empty() {
            return Ok(n);
        }
        n += char_starts(c);
        let l = c.len();
        r.consume(l);
    }
}
