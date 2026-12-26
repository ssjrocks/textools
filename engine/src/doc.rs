//! A document being edited: the current text, its history and where it is stored.

use crate::ctx::Result;
use crate::store::Source;
use crate::tree::{Piece, Tree};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Selection as (anchor, cursor).
pub type Sel = (u64, u64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edit {
    Typing,
    Deleting,
    Other,
}

struct Step {
    /// The text on the other side of this step.
    text: Tree,
    before: Sel,
    after: Sel,
    kind: Edit,
    /// Where the next keystroke has to be to count as part of this step.
    next: u64,
    at: Instant,
}

pub struct Doc {
    pub text: Tree,
    add: Arc<Source>,
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    pub path: Option<PathBuf>,
    pub encoding: String,
    pub bom: bool,
    saved: Option<Tree>,
    /// Goes up with every change.
    pub version: u64,
}

const STEPS: usize = 5000;

impl Doc {
    pub fn new(text: Tree) -> Self {
        Doc {
            saved: Some(text.clone()),
            text,
            add: Source::add_buffer(),
            undo: VecDeque::new(),
            redo: Vec::new(),
            path: None,
            encoding: "UTF-8".into(),
            bom: false,
            version: 0,
        }
    }

    pub fn modified(&self) -> bool {
        self.saved.as_ref().is_none_or(|s| !s.same_as(&self.text))
    }
    /// Never saved in this form (a result in a new tab, for example).
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }

    /// Replace `[a, b)` with typed or pasted bytes.
    pub fn edit(&mut self, a: u64, b: u64, new: &[u8], kind: Edit, before: Sel) {
        let mid = if new.is_empty() {
            Tree::default()
        } else if new.len() > 64 << 10 {
            Tree::from_bytes(new.to_vec())
        } else {
            let off = self.add.append(new);
            Tree::from_pieces(vec![Piece::new(self.add.clone(), off, new.len() as u64, Some(crate::store::count_nl(new)))])
        };
        let end = a + new.len() as u64;
        self.put(self.text.splice(a, b, &mid), kind, before, (end, end), (a, b));
    }

    /// Replace `[a, b)` with another text of any size.
    pub fn insert(&mut self, a: u64, b: u64, t: &Tree, before: Sel, after: Sel) {
        self.put(self.text.splice(a, b, t), Edit::Other, before, after, (a, b));
    }

    fn put(&mut self, text: Tree, kind: Edit, before: Sel, after: Sel, at: (u64, u64)) {
        self.version += 1;
        self.redo.clear();
        let old = std::mem::replace(&mut self.text, text);
        // Keystrokes that follow each other become one step.
        if let Some(l) = self.undo.back_mut() {
            let goes_on = match kind {
                Edit::Typing => at.0 == at.1 && l.next == at.0,
                Edit::Deleting => l.next == at.0 || l.next == at.1,
                Edit::Other => false,
            };
            if goes_on && l.kind == kind && l.at.elapsed() < Duration::from_secs(2) {
                l.after = after;
                l.next = after.1;
                l.at = Instant::now();
                return;
            }
        }
        self.undo.push_back(Step { text: old, before, after, kind, next: after.1, at: Instant::now() });
        if self.undo.len() > STEPS {
            self.undo.pop_front();
        }
    }

    /// Returns the selection to restore.
    pub fn undo(&mut self) -> Option<Sel> {
        let mut s = self.undo.pop_back()?;
        std::mem::swap(&mut s.text, &mut self.text);
        s.kind = Edit::Other;
        let sel = s.before;
        self.redo.push(s);
        self.version += 1;
        Some(sel)
    }
    pub fn redo(&mut self) -> Option<Sel> {
        let mut s = self.redo.pop()?;
        std::mem::swap(&mut s.text, &mut self.text);
        let sel = s.after;
        self.undo.push_back(s);
        self.version += 1;
        Some(sel)
    }
    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }
    pub fn forget_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// The text was saved: `text` is what was saved, `now` the same text read from the file.
    pub fn saved_as(&mut self, text: &Tree, now: Option<Tree>, path: PathBuf) {
        let same = self.text.same_as(text);
        if let (true, Some(n)) = (same, &now) {
            // Read from the file from now on, so working files can go.
            self.text = n.clone();
        }
        self.saved = Some(match now {
            Some(n) if same => n,
            _ => text.clone(),
        });
        self.path = Some(path);
    }

    /// All versions of the text that are still kept.
    pub fn versions(&self) -> impl Iterator<Item = &Tree> {
        std::iter::once(&self.text)
            .chain(self.undo.iter().map(|s| &s.text))
            .chain(self.redo.iter().map(|s| &s.text))
            .chain(self.saved.iter())
    }
    /// Disk space used only to be able to undo.
    pub fn history_bytes(&self) -> u64 {
        let now = self.text.sources();
        let mut seen: Vec<Arc<Source>> = Vec::new();
        for t in self.undo.iter().chain(&self.redo).map(|s| &s.text) {
            for s in t.sources() {
                if s.temp_bytes() > 0 && !now.iter().chain(&seen).any(|x| Arc::ptr_eq(x, &s)) {
                    seen.push(s);
                }
            }
        }
        seen.iter().map(|s| s.temp_bytes()).sum()
    }
}

/// Lines longer than this are shown in parts, so a line of any length can be on screen.
pub const PART: u64 = 4096;

/// One stretch of text laid out together on screen: a whole line, or part of a long one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub start: u64,
    pub end: u64,
    /// Begins at the start of a line / ends with a line break.
    pub first: bool,
    pub last: bool,
}

fn floor_char(w: &[u8], base: u64, p: u64) -> u64 {
    let mut q = p;
    while q > base && p - q < 3 && (q - base) < w.len() as u64 && w[(q - base) as usize] & 0xC0 == 0x80 {
        q -= 1;
    }
    if q > base && (q - base) < w.len() as u64 && w[(q - base) as usize] & 0xC0 == 0x80 { p } else { q }
}

/// The part that holds position `p`. Long lines are cut at multiples of [`PART`], which can be
/// found by looking at the neighbourhood only.
pub fn part_at(t: &Tree, p: u64) -> Result<Part> {
    let len = t.len();
    let p = p.min(len);
    let base = p.saturating_sub(2 * PART + 8);
    let w = t.read(base, (p + 2 * PART + 8).min(len))?;
    let at = |q: u64| w.get((q - base) as usize).copied();
    // Where the line starts, if that is near.
    let near = &w[..(p - base) as usize];
    let line = match memchr::memrchr(b'\n', near) {
        Some(i) => Some(base + i as u64 + 1),
        None if base == 0 => Some(0),
        None => None,
    };
    let cut = |k: u64| floor_char(&w, base, k * PART);
    let long = |k: u64| line.is_none_or(|l| k * PART >= l + PART);
    let mut k = p / PART;
    if cut(k + 1) <= p {
        k += 1;
    }
    // A line break right behind a cut stays with the text before it.
    let c = cut(k);
    if k > 0 && long(k) && (at(c) == Some(b'\n') || (at(c) == Some(b'\r') && at(c + 1) == Some(b'\n'))) && c <= p {
        k -= 1;
    }
    let (start, first) = match (long(k) && k > 0, line) {
        (true, _) => (cut(k), false),
        (false, Some(l)) => (l, true),
        (false, None) => (cut(k), false),
    };
    // Now the end: a line break, or the next place where a long line is cut.
    let mut next = if first { start.div_ceil(PART) + 1 } else { k + 1 };
    if first && start % PART == 0 {
        next = start / PART + 1;
    }
    let stop = if next * PART >= len { len } else { cut(next) };
    let from = (start.max(base) - base) as usize;
    if let Some(i) = memchr::memchr(b'\n', &w[from..((stop - base) as usize).min(w.len())]) {
        return Ok(Part { start, end: start.max(base) + i as u64 + 1, first, last: true });
    }
    // Keep the line break with the text it ends.
    if stop < len && at(stop) == Some(b'\n') {
        return Ok(Part { start, end: stop + 1, first, last: true });
    }
    if stop + 1 < len && at(stop) == Some(b'\r') && at(stop + 1) == Some(b'\n') {
        return Ok(Part { start, end: stop + 2, first, last: true });
    }
    Ok(Part { start, end: stop, first, last: false })
}
