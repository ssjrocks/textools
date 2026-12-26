//! Saving. Normally a new file is written next to the old one and takes its place at the end,
//! so a crash or a full disk never damages anything. When there is no room for a second copy,
//! only the changed parts are written into the existing file.

use crate::ctx::{io_err, Ctx, Error, Result, MIB};
use crate::pipe::{block_size, guard};
use crate::store::{count_nl, human, IndexBuilder, Source, Spill};
use crate::sys;
use crate::tree::Tree;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Write a new file and swap it in.
    Replace,
    /// Change the file itself: bytes that have to be moved, and bytes that are new.
    InPlace { moved: u64, written: u64 },
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
fn folder(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

fn beside(path: &Path) -> std::io::Result<(File, PathBuf)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let short: String = name.chars().take(60).collect();
    let mut last = None;
    for i in 0..100 {
        let p = folder(path).join(format!(".{short}.{}-{i}.saving", std::process::id()));
        match OpenOptions::new().read(true).write(true).create_new(true).open(&p) {
            Ok(f) => return Ok((f, p)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap())
}

/// Find out how a text can be saved without changing anything yet.
pub fn plan(t: &Tree, path: &Path) -> Result<Plan> {
    let path = &real(path);
    let exists = path.exists();
    let room = sys::free_space(folder(path)).unwrap_or(u64::MAX);
    let why = match beside(path) {
        Ok((f, p)) => {
            drop(f);
            let _ = std::fs::remove_file(p);
            if room >= t.len().saturating_add(64 * MIB.min(t.len() + MIB)) {
                return Ok(Plan::Replace);
            }
            Error::NoSpace(format!(
                "There isn't enough room to save: {} needed, {} free. Nothing was changed.",
                human(t.len()),
                human(room)
            ))
        }
        Err(e) => io_err(&format!("Can't save in {}", folder(path).display()), &e),
    };
    if !exists || OpenOptions::new().write(true).open(path).is_err() {
        return Err(why);
    }
    let old = std::fs::metadata(path)?.len();
    if t.len().saturating_sub(old) > room.saturating_sub(16 * MIB) {
        return Err(why);
    }
    let l = layout(t, path);
    Ok(Plan::InPlace { moved: l.moves.iter().map(|m| m.len).sum(), written: l.new })
}

/// Save to `path` and return the same text, now read from the saved file.
pub fn save(ctx: &Ctx, t: &Tree, path: &Path, how: &Plan) -> Result<Tree> {
    let path = real(path);
    match how {
        Plan::Replace => replace(ctx, t, &path),
        Plan::InPlace { .. } => in_place(ctx, t, &path),
    }
}

/// Write a text to a file from several threads. Returns the newline counts.
fn write_out(ctx: &Ctx, t: &Tree, f: &File) -> Result<IndexBuilder> {
    let mut index = IndexBuilder::new(t.len());
    let unit = 1u64 << index.shift();
    let step = block_size(ctx, t).div_ceil(unit) * unit;
    let n = t.len().div_ceil(step);
    ctx.phase("Saving", t.len());
    let next = AtomicU64::new(0);
    let fail = Mutex::new(None);
    let counts = Mutex::new(vec![0u32; t.len().div_ceil(unit) as usize]);
    std::thread::scope(|s| {
        for _ in 0..(n.min(ctx.threads.min(8) as u64)) {
            s.spawn(|| {
                crate::sys::worker();
                let mut buf = Vec::new();
                loop {
                    let i = next.fetch_add(1, Relaxed);
                    if i >= n || fail.lock().unwrap().is_some() {
                        return;
                    }
                    let a = i * step;
                    let r = guard(|| {
                        ctx.check()?;
                        buf.resize((t.len() - a).min(step) as usize, 0);
                        t.read_at(a, &mut buf)?;
                        sys::write_all_at(f, &buf, a).map_err(|e| io_err("Can't write the file", &e))?;
                        let c: Vec<u32> = buf.chunks(unit as usize).map(|b| count_nl(b) as u32).collect();
                        let k = (a / unit) as usize;
                        counts.lock().unwrap()[k..k + c.len()].copy_from_slice(&c);
                        ctx.add(buf.len() as u64);
                        Ok(())
                    });
                    if let Err(e) = r {
                        fail.lock().unwrap().get_or_insert(e);
                    }
                }
            });
        }
    });
    if let Some(e) = fail.into_inner().unwrap() {
        return Err(e);
    }
    for c in counts.into_inner().unwrap() {
        index.count(c as u64);
    }
    Ok(index)
}

fn replace(ctx: &Ctx, t: &Tree, path: &Path) -> Result<Tree> {
    let what = || format!("Can't save {}", path.display());
    let (f, tmp) = beside(path).map_err(|e| io_err(&what(), &e))?;
    let done = (|| {
        let index = write_out(ctx, t, &f)?;
        keep_attributes(path, &f);
        ctx.phase("Finishing", 0);
        f.sync_all().map_err(|e| io_err(&what(), &e))?;
        ctx.check()?;
        swap_in(&tmp, path).map_err(|e| io_err(&what(), &e))?;
        #[cfg(unix)]
        if let Ok(d) = File::open(folder(path)) {
            let _ = d.sync_all();
        }
        Ok(index)
    })();
    match done {
        Ok(index) => {
            let f = File::open(path).unwrap_or(f);
            Ok(Tree::from_source(Source::saved(f, path, index.finish())))
        }
        Err(e) => {
            drop(f);
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(unix)]
fn keep_attributes(path: &Path, f: &File) {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::os::fd::AsRawFd;
    match std::fs::metadata(path) {
        Ok(m) => {
            // SAFETY: a valid descriptor. Only root may give files away, so failing is fine.
            unsafe {
                if libc::fchown(f.as_raw_fd(), m.uid(), m.gid()) != 0 {
                    libc::fchown(f.as_raw_fd(), u32::MAX, m.gid());
                }
            }
            let _ = f.set_permissions(std::fs::Permissions::from_mode(m.permissions().mode()));
        }
        // New files get the usual permissions already.
        Err(_) => {}
    }
}
#[cfg(not(unix))]
fn keep_attributes(path: &Path, f: &File) {
    if let Ok(m) = std::fs::metadata(path) {
        let _ = f.set_permissions(m.permissions());
    }
}

fn swap_in(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let r = std::fs::rename(tmp, path);
    if cfg!(windows) && r.is_err() && path.exists() {
        // Some file systems don't let an open file be replaced, but do let it be renamed.
        let aside = folder(path).join(format!(
            ".{}.{}.old",
            path.file_name().unwrap_or_default().to_string_lossy(),
            std::process::id()
        ));
        std::fs::rename(path, &aside)?;
        if let Err(e) = std::fs::rename(tmp, path) {
            std::fs::rename(&aside, path)?;
            return Err(e);
        }
        let _ = std::fs::remove_file(&aside);
        return Ok(());
    }
    r
}

// ---------------------------------------------------------------------------- in place

#[derive(Clone, Copy, Debug)]
struct Move {
    from: u64,
    to: u64,
    len: u64,
}
struct Layout {
    /// Parts of the old file that are only shifted, in order on both sides.
    moves: Vec<Move>,
    /// Everything else, by position in the new text.
    rest: Vec<(u64, u64)>,
    new: u64,
}

/// Decide which parts of the text can come straight from the file being overwritten.
fn layout(t: &Tree, path: &Path) -> Layout {
    let mut all: Vec<Move> = Vec::new();
    let mut to = 0;
    t.pieces(0, t.len(), &mut |s, off, len, _| {
        if s.path.as_deref().is_some_and(|p| real(p) == path) && !s.changed_on_disk() {
            match all.last_mut() {
                Some(m) if m.from + m.len == off && m.to + m.len == to => m.len += len,
                _ => all.push(Move { from: off, to, len }),
            }
        }
        to += len;
        true
    });
    // The heaviest chain of parts that are in the same order in the file. `best[k]` holds
    // the heaviest chain ending at or before the k-th smallest end (a Fenwick tree).
    let mut ends: Vec<u64> = all.iter().map(|m| m.from + m.len).collect();
    ends.sort_unstable();
    ends.dedup();
    let mut best: Vec<(u64, usize)> = vec![(0, usize::MAX); ends.len() + 1];
    let mut prev = vec![usize::MAX; all.len()];
    let mut top = (0, usize::MAX);
    for (i, m) in all.iter().enumerate() {
        let mut k = ends.partition_point(|e| *e <= m.from);
        let mut b = (0, usize::MAX);
        while k > 0 {
            if best[k].0 > b.0 {
                b = best[k];
            }
            k &= k - 1;
        }
        prev[i] = b.1;
        let w = (b.0 + m.len, i);
        if w.0 > top.0 {
            top = w;
        }
        let mut k = ends.partition_point(|e| *e < m.from + m.len) + 1;
        while k <= ends.len() {
            if w.0 > best[k].0 {
                best[k] = w;
            }
            k += k & k.wrapping_neg();
        }
    }
    let mut moves = Vec::new();
    let mut i = top.1;
    while i != usize::MAX {
        moves.push(all[i]);
        i = prev[i];
    }
    moves.reverse();
    let (mut rest, mut p, mut new) = (Vec::new(), 0, 0);
    for m in &moves {
        if m.to > p {
            rest.push((p, m.to));
            new += m.to - p;
        }
        p = m.to + m.len;
    }
    if p < t.len() {
        rest.push((p, t.len()));
        new += t.len() - p;
    }
    moves.retain(|m| m.from != m.to);
    Layout { moves, rest, new }
}

fn in_place(ctx: &Ctx, t: &Tree, path: &Path) -> Result<Tree> {
    let l = layout(t, path);
    // Parts that also come from this file but not in order must be set aside before their
    // place is written over.
    let mut aside = Spill::new(ctx.mem / 8);
    ctx.phase("Preparing", l.new);
    let mut parts: Vec<(u64, u64, Option<u64>)> = Vec::new();
    for &(a, b) in &l.rest {
        let mut own = Vec::new();
        let mut p = a;
        t.pieces(a, b, &mut |s, _, len, _| {
            own.push((p, p + len, s.path.as_deref().is_some_and(|x| real(x) == path)));
            p += len;
            true
        });
        for (a, b, mine) in own {
            if !mine {
                parts.push((a, b, None));
                continue;
            }
            parts.push((a, b, Some(aside.len)));
            let mut p = a;
            while p < b {
                ctx.check()?;
                let w = t.read(p, (p + 4 * MIB).min(b))?;
                aside.write(&w)?;
                p += w.len() as u64;
                ctx.add(w.len() as u64);
            }
        }
    }
    ctx.check()?;
    // From here on the file is being changed, so there is no way back and no cancelling.
    let hurt = |e: Error| Error::Io(format!("{} is now only partly saved and may be damaged: {e}", path.display()));
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| io_err(&format!("Can't save {}", path.display()), &e))?;
    let old = f.metadata()?.len();
    if t.len() > old {
        f.set_len(t.len()).map_err(|e| io_err("Can't make the file longer", &e))?;
    }
    ctx.phase("Moving text in the file", l.moves.iter().map(|m| m.len).sum());
    let mut buf = vec![0u8; ctx.block.max(MIB) as usize];
    let io = |r: std::io::Result<()>| r.map_err(|e| hurt(io_err("", &e)));
    for m in l.moves.iter().filter(|m| m.to < m.from) {
        let mut p = 0;
        while p < m.len {
            let n = (m.len - p).min(buf.len() as u64);
            io(sys::read_exact_at(&f, &mut buf[..n as usize], m.from + p))?;
            io(sys::write_all_at(&f, &buf[..n as usize], m.to + p))?;
            p += n;
            ctx.add(n);
        }
    }
    for m in l.moves.iter().rev().filter(|m| m.to > m.from) {
        let mut p = m.len;
        while p > 0 {
            let n = p.min(buf.len() as u64);
            p -= n;
            io(sys::read_exact_at(&f, &mut buf[..n as usize], m.from + p))?;
            io(sys::write_all_at(&f, &buf[..n as usize], m.to + p))?;
            ctx.add(n);
        }
    }
    ctx.phase("Saving", l.new);
    for (a, b, kept) in parts {
        let mut p = a;
        while p < b {
            let n = (b - p).min(buf.len() as u64);
            let w = &mut buf[..n as usize];
            match kept {
                Some(k) => aside.read_at(k + p - a, w).map_err(hurt)?,
                None => t.read_at(p, w).map_err(hurt)?,
            }
            io(sys::write_all_at(&f, w, p))?;
            p += n;
            ctx.add(n);
        }
    }
    if t.len() < old {
        io(f.set_len(t.len()))?;
    }
    io(f.sync_all())?;
    drop(f);
    Ok(Tree::from_source(Source::open(path)?))
}

/// Does any part of this text come from the given file?
pub fn uses(t: &Tree, path: &Path) -> bool {
    let path = real(path);
    t.sources().iter().any(|s: &Arc<Source>| s.path.as_deref().is_some_and(|p| real(p) == path))
}
