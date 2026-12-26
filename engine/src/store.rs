//! Byte sources: the opened file, text typed by the user, and results of tools.
//! Sources are read by position and are never loaded whole.

use crate::ctx::{io_err, Ctx, Error, Result, GIB, MIB};
use crate::sys;
use memchr::{memchr_iter, memrchr_iter};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, RwLock};

pub fn count_nl(b: &[u8]) -> u64 {
    memchr_iter(b'\n', b).count() as u64
}

/// Running newline totals per block. Grows while a file is being scanned in the background.
pub struct LineIndex {
    pub shift: u32,
    /// `cum[i]` = newlines in blocks `0..=i`.
    cum: RwLock<Vec<u64>>,
    pub complete: AtomicBool,
    building: AtomicBool,
}

impl LineIndex {
    fn new(len: u64) -> Self {
        // About a million entries at most: 8 MB for a 1 TB file.
        let mut shift = 16;
        while (len >> shift) > (1 << 20) {
            shift += 1;
        }
        LineIndex {
            shift,
            cum: RwLock::new(Vec::new()),
            complete: AtomicBool::new(false),
            building: AtomicBool::new(false),
        }
    }
    /// Newlines before the start of the block holding `off`, if already scanned.
    fn before_block(&self, off: u64) -> Option<(u64, u64)> {
        let b = (off >> self.shift) as usize;
        if b == 0 {
            return Some((0, 0));
        }
        let c = self.cum.read().unwrap();
        c.get(b - 1).map(|n| (*n, (b as u64) << self.shift))
    }
    fn push(&self, n: u64) {
        let mut c = self.cum.write().unwrap();
        let last = c.last().copied().unwrap_or(0);
        c.push(last + n);
    }
    /// Bytes covered so far.
    pub fn covered(&self) -> u64 {
        (self.cum.read().unwrap().len() as u64) << self.shift
    }
}

enum Kind {
    Mem(Vec<u8>),
    /// Text typed into the editor: only ever appended to.
    Add(RwLock<Vec<u8>>),
    File(sys::Shared),
}

pub struct Source {
    kind: Kind,
    len: u64,
    pub index: LineIndex,
    pub path: Option<PathBuf>,
    stamp: Option<(u64, Option<std::time::SystemTime>)>,
}

/// RAM held by all in-memory results together, so many small results can't add up to a lot.
static MEM_HELD: AtomicU64 = AtomicU64::new(0);

impl Drop for Source {
    fn drop(&mut self) {
        if let Kind::Mem(v) = &self.kind {
            MEM_HELD.fetch_sub(v.capacity() as u64, Relaxed);
        }
    }
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Source({:?}, {} bytes)", self.path, self.len)
    }
}

impl Source {
    pub fn open(path: &Path) -> Result<Arc<Source>> {
        let name = path.display().to_string();
        let f = File::open(path).map_err(|e| io_err(&name, &e))?;
        let m = f.metadata().map_err(|e| io_err(&name, &e))?;
        if !m.is_file() {
            return Err(Error::Msg(format!("{name} is not a regular file")));
        }
        Ok(Arc::new(Source {
            kind: Kind::File(sys::Shared::new(f)),
            len: m.len(),
            index: LineIndex::new(m.len()),
            path: Some(path.to_path_buf()),
            stamp: Some((m.len(), m.modified().ok())),
        }))
    }

    /// A file that was just written, with its lines already counted.
    pub fn saved(f: File, path: &Path, index: LineIndex) -> Arc<Source> {
        index.complete.store(true, Release);
        let m = f.metadata().ok();
        let len = m.as_ref().map_or(0, |m| m.len());
        Arc::new(Source {
            kind: Kind::File(sys::Shared::new(f)),
            len,
            index,
            path: Some(path.to_path_buf()),
            stamp: Some((len, m.and_then(|m| m.modified().ok()))),
        })
    }

    pub fn mem(v: Vec<u8>) -> Arc<Source> {
        MEM_HELD.fetch_add(v.capacity() as u64, Relaxed);
        let index = LineIndex::new(v.len() as u64);
        for b in v.chunks(1 << index.shift) {
            index.push(count_nl(b));
        }
        index.complete.store(true, Release);
        Arc::new(Source { len: v.len() as u64, kind: Kind::Mem(v), index, path: None, stamp: None })
    }

    pub fn add_buffer() -> Arc<Source> {
        Arc::new(Source {
            kind: Kind::Add(RwLock::new(Vec::new())),
            len: 0,
            index: LineIndex::new(0),
            path: None,
            stamp: None,
        })
    }

    /// Append to an add-buffer and return where the text went.
    pub fn append(&self, b: &[u8]) -> u64 {
        let Kind::Add(v) = &self.kind else { unreachable!("append on a fixed source") };
        let mut v = v.write().unwrap();
        let off = v.len() as u64;
        v.extend_from_slice(b);
        off
    }

    pub fn len(&self) -> u64 {
        match &self.kind {
            Kind::Add(v) => v.read().unwrap().len() as u64,
            _ => self.len,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn is_add(&self) -> bool {
        matches!(self.kind, Kind::Add(_))
    }
    /// Disk space a working file keeps occupied (opened files don't count).
    pub fn temp_bytes(&self) -> u64 {
        if matches!(self.kind, Kind::File(_)) && self.path.is_none() {
            self.len
        } else {
            0
        }
    }

    /// Has the file on disk been changed by another program since it was opened?
    pub fn changed_on_disk(&self) -> bool {
        match (&self.kind, &self.stamp) {
            (Kind::File(f), Some((len, time))) => match f.file().metadata() {
                Ok(m) => m.len() != *len || m.modified().ok() != *time,
                Err(_) => true,
            },
            _ => false,
        }
    }

    pub fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<()> {
        match &self.kind {
            Kind::Mem(v) => {
                buf.copy_from_slice(&v[off as usize..off as usize + buf.len()]);
                Ok(())
            }
            Kind::Add(v) => {
                let v = v.read().unwrap();
                buf.copy_from_slice(&v[off as usize..off as usize + buf.len()]);
                Ok(())
            }
            Kind::File(f) => f.read_exact_at(buf, off).map_err(|e| {
                let what = self.path.as_ref().map_or("working file".into(), |p| p.display().to_string());
                io_err(&format!("Can't read {what}"), &e)
            }),
        }
    }

    /// Visit `[off, off+len)` in pieces; the callback returns false to stop.
    pub fn scan(&self, off: u64, len: u64, mut f: impl FnMut(u64, &[u8]) -> bool) -> Result<()> {
        if let Kind::Mem(v) = &self.kind {
            f(off, &v[off as usize..(off + len) as usize]);
            return Ok(());
        }
        let mut buf = vec![0u8; len.min(256 << 10) as usize];
        let (mut p, end) = (off, off + len);
        while p < end {
            let n = (end - p).min(buf.len() as u64) as usize;
            self.read_at(p, &mut buf[..n])?;
            if !f(p, &buf[..n]) {
                break;
            }
            p += n as u64;
        }
        Ok(())
    }

    /// Newlines in a range, or `None` while the file is still being scanned.
    pub fn count_nl(&self, off: u64, len: u64) -> Result<Option<u64>> {
        let direct = |a: u64, n: u64| -> Result<u64> {
            let mut c = 0;
            self.scan(a, n, |_, b| {
                c += count_nl(b);
                true
            })?;
            Ok(c)
        };
        if len <= 2 << self.index.shift || self.is_add() {
            return direct(off, len).map(Some);
        }
        let (Some((a, ap)), Some((b, bp))) =
            (self.index.before_block(off), self.index.before_block(off + len))
        else {
            return Ok(None);
        };
        Ok(Some(b + direct(bp, off + len - bp)? - a - direct(ap, off - ap)?))
    }

    /// Position just after the `n`th newline (1-based) at or after `off`.
    /// The caller guarantees it exists before `end`.
    pub fn after_nth_nl(&self, off: u64, end: u64, mut n: u64) -> Result<Option<u64>> {
        let mut start = off;
        if end - off > 2 << self.index.shift && !self.is_add() {
            let Some((c0, p0)) = self.index.before_block(off) else { return Ok(None) };
            let mut into = 0;
            self.scan(p0, off - p0, |_, b| {
                into += count_nl(b);
                true
            })?;
            let target = c0 + into + n; // the target-th newline of the source
            let cum = self.index.cum.read().unwrap();
            let b = cum.partition_point(|c| *c < target);
            if b >= cum.len() && !self.index.complete.load(Acquire) {
                return Ok(None);
            }
            let bs = (b as u64) << self.index.shift;
            if bs > off {
                start = bs;
                n = target - if b == 0 { 0 } else { cum[b - 1] };
            }
        }
        let mut found = None;
        self.scan(start, end - start, |p, b| {
            for i in memchr_iter(b'\n', b) {
                n -= 1;
                if n == 0 {
                    found = Some(p + i as u64 + 1);
                    return false;
                }
            }
            true
        })?;
        Ok(found)
    }

    /// Scan the whole file for newlines, several blocks at a time. Does nothing if another
    /// thread is already at it.
    pub fn build_index(&self, ctx: &Ctx) -> Result<()> {
        if self.index.complete.load(Acquire)
            || self.is_add()
            || self.index.building.swap(true, AcqRel)
        {
            return Ok(());
        }
        let shift = self.index.shift;
        let blocks = self.len.div_ceil(1 << shift);
        let per = ((ctx.block >> shift).max(1)).min(64);
        let next = AtomicU64::new(0);
        let turn = (Mutex::new(0u64), std::sync::Condvar::new());
        let fail = Mutex::new(None);
        std::thread::scope(|s| {
            for _ in 0..ctx.threads {
                s.spawn(|| {
                    crate::sys::worker();
                    let mut buf = vec![0u8; (per << shift) as usize];
                    loop {
                        let g = next.fetch_add(1, Relaxed);
                        let first = g * per;
                        if first >= blocks {
                            return;
                        }
                        let off = first << shift;
                        let n = ((per << shift).min(self.len - off)) as usize;
                        let r = ctx.check().and_then(|_| self.read_at(off, &mut buf[..n]));
                        let counts: Vec<u64> = buf[..n].chunks(1 << shift).map(count_nl).collect();
                        let mut t = turn.0.lock().unwrap();
                        while *t != g && fail.lock().unwrap().is_none() {
                            t = turn.1.wait(t).unwrap();
                        }
                        if let Err(e) = r {
                            fail.lock().unwrap().get_or_insert(e);
                        }
                        if fail.lock().unwrap().is_some() {
                            turn.1.notify_all();
                            return;
                        }
                        for c in counts {
                            self.index.push(c);
                        }
                        ctx.add(n as u64);
                        *t += 1;
                        turn.1.notify_all();
                    }
                });
            }
        });
        match fail.into_inner().unwrap() {
            Some(e) => {
                // Let a later job start over.
                self.index.cum.write().unwrap().clear();
                self.index.building.store(false, Release);
                Err(e)
            }
            None => {
                self.index.complete.store(true, Release);
                Ok(())
            }
        }
    }

    pub fn find_last_nl(&self, off: u64, len: u64) -> Result<Option<u64>> {
        let mut end = off + len;
        let mut buf = vec![0u8; len.min(64 << 10) as usize];
        while end > off {
            let n = (end - off).min(buf.len() as u64);
            self.read_at(end - n, &mut buf[..n as usize])?;
            if let Some(i) = memrchr_iter(b'\n', &buf[..n as usize]).next() {
                return Ok(Some(end - n + i as u64));
            }
            end -= n;
        }
        Ok(None)
    }
}

/// Bytes that still have to be written to a working file. Done outside any lock.
#[must_use]
pub struct Deferred(Option<(Arc<File>, u64)>);

impl Deferred {
    pub fn run(self, data: &[u8]) -> Result<()> {
        match self.0 {
            Some((f, off)) => {
                sys::write_all_at(&f, data, off).map_err(|e| io_err("Can't write the working file", &e))
            }
            None => Ok(()),
        }
    }
}

/// Append-only buffer that lives in memory while small and moves to disk when it grows.
pub struct Spill {
    mem: Vec<u8>,
    file: Option<Arc<File>>,
    pub len: u64,
    limit: u64,
    next_space_check: u64,
}

/// Always leave some room on the disk: filling it completely can take the system down.
fn check_space(need: u64) -> Result<()> {
    let dir = sys::temp_dir()?;
    if let Some(free) = sys::free_space(&dir) {
        if free < need.saturating_add(512 * MIB) {
            return Err(Error::NoSpace(format!(
                "Not enough free disk space for this result (working folder {}, {} free). Nothing was changed. \
                 Free some space or choose another working folder in Settings.",
                dir.display(),
                human(free)
            )));
        }
    }
    Ok(())
}

pub fn human(n: u64) -> String {
    const U: [&str; 6] = ["bytes", "KB", "MB", "GB", "TB", "PB"];
    if n < 1000 {
        return format!("{n} {}", if n == 1 { "byte" } else { "bytes" });
    }
    let (mut v, mut i) = (n as f64, 0);
    while v >= 999.5 && i < 5 {
        v /= 1000.0;
        i += 1;
    }
    if v < 10.0 {
        format!("{v:.2} {}", U[i])
    } else {
        format!("{v:.1} {}", U[i])
    }
}

impl Spill {
    pub fn new(limit: u64) -> Self {
        Spill { mem: Vec::new(), file: None, len: 0, limit, next_space_check: 0 }
    }
    /// Buffer for a tool result: small results stay in memory.
    pub fn for_result(ctx: &Ctx) -> Self {
        let held = MEM_HELD.load(Relaxed);
        let room = (ctx.mem / 4).saturating_sub(held);
        Self::new((ctx.mem / 16).min(64 * MIB).min(room))
    }
    pub fn on_disk(&self) -> bool {
        self.file.is_some()
    }

    pub fn append(&mut self, data: &[u8]) -> Result<(u64, Deferred)> {
        let off = self.len;
        self.len += data.len() as u64;
        if self.file.is_none() {
            if self.len <= self.limit {
                self.mem.extend_from_slice(data);
                return Ok((off, Deferred(None)));
            }
            check_space(self.len)?;
            let f = sys::temp_file().map_err(|e| io_err("Can't create a working file", &e))?;
            sys::write_all_at(&f, &self.mem, 0).map_err(|e| io_err("Can't write the working file", &e))?;
            self.mem = Vec::new();
            self.file = Some(Arc::new(f));
        }
        if self.len >= self.next_space_check {
            check_space(0)?;
            self.next_space_check = self.len + GIB / 4;
        }
        Ok((off, Deferred(Some((self.file.clone().unwrap(), off)))))
    }

    /// Append and write at once.
    pub fn write(&mut self, data: &[u8]) -> Result<u64> {
        let (off, d) = self.append(data)?;
        d.run(data)?;
        Ok(off)
    }

    pub fn read_at(&self, off: u64, buf: &mut [u8]) -> Result<()> {
        match &self.file {
            Some(f) => sys::read_exact_at(f, buf, off).map_err(|e| io_err("Can't read the working file", &e)),
            None => {
                buf.copy_from_slice(&self.mem[off as usize..off as usize + buf.len()]);
                Ok(())
            }
        }
    }
    pub fn read_all(&self) -> Result<Vec<u8>> {
        let mut v = vec![0; self.len as usize];
        self.read_at(0, &mut v)?;
        Ok(v)
    }
    pub fn clear(&mut self) {
        *self = Spill::new(self.limit);
    }

    pub fn finish(self, index: LineIndex) -> Arc<Source> {
        index.complete.store(true, Release);
        let kind = match self.file {
            Some(f) => Kind::File(sys::Shared::new(Arc::try_unwrap(f).unwrap_or_else(|f| {
                f.try_clone().expect("duplicate the working file handle")
            }))),
            None => {
                let mut m = self.mem;
                m.shrink_to_fit();
                MEM_HELD.fetch_add(m.capacity() as u64, Relaxed);
                Kind::Mem(m)
            }
        };
        Arc::new(Source { kind, len: self.len, index, path: None, stamp: None })
    }
}

/// Builds a [`LineIndex`] for data that is appended in arbitrary pieces.
pub struct IndexBuilder {
    index: LineIndex,
    fill: u64,
    cur: u64,
}

impl IndexBuilder {
    pub fn new(expected_len: u64) -> Self {
        IndexBuilder { index: LineIndex::new(expected_len), fill: 0, cur: 0 }
    }
    pub fn shift(&self) -> u32 {
        self.index.shift
    }
    /// Add a whole block that has been counted elsewhere.
    pub fn count(&mut self, n: u64) {
        self.index.push(n);
    }
    /// Feed appended bytes and return how many newlines they held.
    pub fn feed(&mut self, mut b: &[u8]) -> u64 {
        let bs = 1u64 << self.index.shift;
        let mut total = 0;
        while !b.is_empty() {
            let n = ((bs - self.fill) as usize).min(b.len());
            let c = count_nl(&b[..n]);
            total += c;
            self.cur += c;
            self.fill += n as u64;
            if self.fill == bs {
                self.index.push(self.cur);
                self.fill = 0;
                self.cur = 0;
            }
            b = &b[n..];
        }
        total
    }
    pub fn finish(self) -> LineIndex {
        if self.fill > 0 {
            self.index.push(self.cur);
        }
        self.index
    }
}
