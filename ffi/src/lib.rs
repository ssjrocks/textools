//! C interface to the engine. Every function catches panics, so a fault in a tool shows up as
//! an error message and never takes the window down.
#![allow(clippy::missing_safety_doc)]

use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use textools_engine::diff::{Diff, Row};
use textools_engine::doc::{part_at, Doc, Edit};
use textools_engine::find::{count_all, matches_in, search, search_back, Matcher, Query, Template};
use textools_engine::pipe::{ensure_index, guard};
use textools_engine::save::{self, Plan};
use textools_engine::store::Source;
use textools_engine::{encoding, sys, tools, Config, Ctx, Error, Result, Tree};

fn safe<T>(other: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(other)
}

unsafe fn bytes<'a>(p: *const u8, n: usize) -> &'a [u8] {
    if p.is_null() || n == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(p, n)
    }
}
unsafe fn string(p: *const u8, n: usize) -> String {
    String::from_utf8_lossy(bytes(p, n)).into_owned()
}
unsafe fn value(p: *const u8, n: usize) -> Value {
    serde_json::from_slice(bytes(p, n)).unwrap_or(Value::Null)
}
fn boxed<T>(t: T) -> *mut T {
    Box::into_raw(Box::new(t))
}

// ------------------------------------------------------------------ plain data

#[repr(C)]
pub struct TtBuf {
    data: *mut u8,
    len: usize,
    cap: usize,
}
impl From<Vec<u8>> for TtBuf {
    fn from(v: Vec<u8>) -> TtBuf {
        let mut v = std::mem::ManuallyDrop::new(v);
        TtBuf { data: v.as_mut_ptr(), len: v.len(), cap: v.capacity() }
    }
}
fn empty() -> TtBuf {
    Vec::new().into()
}

#[no_mangle]
pub unsafe extern "C" fn tt_buf_free(b: TtBuf) {
    drop(Vec::from_raw_parts(b.data, b.len, b.cap));
}

#[no_mangle]
pub extern "C" fn tt_version() -> TtBuf {
    env!("CARGO_PKG_VERSION").as_bytes().to_vec().into()
}
#[no_mangle]
pub extern "C" fn tt_catalog() -> TtBuf {
    safe(empty(), || serde_json::to_vec(tools::catalog()).unwrap_or_default().into())
}
#[no_mangle]
pub extern "C" fn tt_encodings() -> TtBuf {
    encoding::NAMES.join("\n").into_bytes().into()
}

/// `{"temp": folder, "memory": bytes, "threads": n}`, all optional.
#[no_mangle]
pub unsafe extern "C" fn tt_config(p: *const u8, n: usize) {
    let v = value(p, n);
    sys::start();
    sys::be_gentle();
    textools_engine::ctx::set_config(Config {
        temp_dir: v["temp"].as_str().filter(|s| !s.is_empty()).map(PathBuf::from),
        mem_limit: v["memory"].as_u64().filter(|n| *n > 0),
        threads: v["threads"].as_u64().filter(|n| *n > 0).map(|n| n as usize),
    });
}
/// Folder in use for working files, and how much room it has.
#[no_mangle]
pub extern "C" fn tt_temp_info() -> TtBuf {
    safe(empty(), || {
        let d = sys::temp_dir().unwrap_or_default();
        json!({"folder": d.to_string_lossy(), "free": sys::free_space(&d), "memory": Ctx::new().mem}).to_string().into_bytes().into()
    })
}

// ------------------------------------------------------------------ texts

pub struct TtText(Tree);

#[no_mangle]
pub unsafe extern "C" fn tt_text_new(p: *const u8, n: usize) -> *mut TtText {
    boxed(TtText(if n == 0 { Tree::default() } else { Tree::from_bytes(bytes(p, n).to_vec()) }))
}
#[no_mangle]
pub unsafe extern "C" fn tt_text_clone(t: *const TtText) -> *mut TtText {
    boxed(TtText((*t).0.clone()))
}
#[no_mangle]
pub unsafe extern "C" fn tt_text_free(t: *mut TtText) {
    if !t.is_null() {
        drop(Box::from_raw(t));
    }
}
#[no_mangle]
pub unsafe extern "C" fn tt_text_len(t: *const TtText) -> u64 {
    (*t).0.len()
}
#[no_mangle]
pub unsafe extern "C" fn tt_text_same(a: *const TtText, b: *const TtText) -> bool {
    (*a).0.same_as(&(*b).0)
}
/// Copy `[a, a+n)` to `out`. False if the file couldn't be read.
#[no_mangle]
pub unsafe extern "C" fn tt_text_read(t: *const TtText, a: u64, n: usize, out: *mut u8) -> bool {
    if n == 0 {
        return true;
    }
    let t = &(*t).0;
    safe(false, || {
        a + n as u64 <= t.len() && t.read_at(a, std::slice::from_raw_parts_mut(out, n)).is_ok()
    })
}
#[no_mangle]
pub unsafe extern "C" fn tt_text_slice(t: *const TtText, a: u64, b: u64) -> *mut TtText {
    safe(std::ptr::null_mut(), || boxed(TtText((*t).0.slice(a, b))))
}
#[no_mangle]
pub unsafe extern "C" fn tt_text_concat(a: *const TtText, b: *const TtText) -> *mut TtText {
    safe(std::ptr::null_mut(), || boxed(TtText((*a).0.concat(&(*b).0))))
}
fn opt(v: Option<u64>) -> i64 {
    v.map_or(-1, |v| v as i64)
}
/// Line breaks in the text, or -1 while a file is still being counted.
#[no_mangle]
pub unsafe extern "C" fn tt_text_newlines(t: *const TtText) -> i64 {
    safe(-1, || opt((*t).0.newlines()))
}
#[no_mangle]
pub unsafe extern "C" fn tt_text_newlines_before(t: *const TtText, p: u64) -> i64 {
    safe(-1, || opt((*t).0.newlines_before(p)))
}
/// Where a line starts (counted from 0), or -1 if that isn't known (yet).
#[no_mangle]
pub unsafe extern "C" fn tt_text_line_start(t: *const TtText, line: u64) -> i64 {
    safe(-1, || opt((*t).0.line_start(line)))
}
/// Next line break at or after `p`, looking at `limit` bytes at most; -1 if there is none.
#[no_mangle]
pub unsafe extern "C" fn tt_text_find_nl(t: *const TtText, p: u64, limit: u64) -> i64 {
    safe(-1, || opt((*t).0.find_nl(p, limit).ok().flatten()))
}
#[no_mangle]
pub unsafe extern "C" fn tt_text_rfind_nl(t: *const TtText, p: u64, limit: u64) -> i64 {
    safe(-1, || opt((*t).0.rfind_nl(p, limit).ok().flatten()))
}

#[repr(C)]
pub struct TtPart {
    start: u64,
    end: u64,
    first: bool,
    last: bool,
}
#[no_mangle]
pub unsafe extern "C" fn tt_text_part(t: *const TtText, p: u64, out: *mut TtPart) -> bool {
    safe(false, || match part_at(&(*t).0, p) {
        Ok(x) => {
            *out = TtPart { start: x.start, end: x.end, first: x.first, last: x.last };
            true
        }
        Err(_) => false,
    })
}
/// Does the text take anything from this file?
#[no_mangle]
pub unsafe extern "C" fn tt_text_uses(t: *const TtText, p: *const u8, n: usize) -> bool {
    safe(true, || save::uses(&(*t).0, Path::new(&string(p, n))))
}
/// Has an opened file been changed by another program?
#[no_mangle]
pub unsafe extern "C" fn tt_text_changed_on_disk(t: *const TtText) -> bool {
    safe(false, || (*t).0.sources().iter().any(|s| s.changed_on_disk()))
}

// ------------------------------------------------------------------ documents

pub struct TtDoc(Doc);

#[no_mangle]
pub unsafe extern "C" fn tt_doc_new(t: *const TtText) -> *mut TtDoc {
    boxed(TtDoc(Doc::new((*t).0.clone())))
}
#[no_mangle]
pub unsafe extern "C" fn tt_doc_free(d: *mut TtDoc) {
    if !d.is_null() {
        drop(Box::from_raw(d));
    }
}
#[no_mangle]
pub unsafe extern "C" fn tt_doc_text(d: *const TtDoc) -> *mut TtText {
    boxed(TtText((*d).0.text.clone()))
}
/// kind: 0 typing, 1 deleting, 2 anything else.
#[no_mangle]
pub unsafe extern "C" fn tt_doc_edit(d: *mut TtDoc, a: u64, b: u64, p: *const u8, n: usize, kind: i32, anchor: u64, cursor: u64) {
    let k = match kind {
        0 => Edit::Typing,
        1 => Edit::Deleting,
        _ => Edit::Other,
    };
    safe((), || (*d).0.edit(a, b, bytes(p, n), k, (anchor, cursor)))
}
#[no_mangle]
pub unsafe extern "C" fn tt_doc_insert(d: *mut TtDoc, a: u64, b: u64, t: *const TtText, before: *const u64, after: *const u64) {
    safe((), || (*d).0.insert(a, b, &(*t).0, (*before, *before.add(1)), (*after, *after.add(1))))
}
#[no_mangle]
pub unsafe extern "C" fn tt_doc_undo(d: *mut TtDoc, redo: bool, sel: *mut u64) -> bool {
    safe(false, || match if redo { (*d).0.redo() } else { (*d).0.undo() } {
        Some(s) => {
            *sel = s.0;
            *sel.add(1) = s.1;
            true
        }
        None => false,
    })
}
/// 1: changed since saving, 2: can undo, 4: can redo.
#[no_mangle]
pub unsafe extern "C" fn tt_doc_flags(d: *const TtDoc) -> i32 {
    let (u, r) = (*d).0.can();
    (*d).0.modified() as i32 | (u as i32) << 1 | (r as i32) << 2
}
#[no_mangle]
pub unsafe extern "C" fn tt_doc_mark_unsaved(d: *mut TtDoc) {
    (*d).0.mark_unsaved();
}
/// `text` was saved; `now` (may be null) is the same text read from the file.
#[no_mangle]
pub unsafe extern "C" fn tt_doc_saved(d: *mut TtDoc, text: *const TtText, now: *const TtText) {
    let now = if now.is_null() { None } else { Some((*now).0.clone()) };
    safe((), || (*d).0.saved_as(&(*text).0, now, PathBuf::new()))
}
#[no_mangle]
pub unsafe extern "C" fn tt_doc_forget(d: *mut TtDoc) {
    (*d).0.forget_history();
}
#[no_mangle]
pub unsafe extern "C" fn tt_doc_history_bytes(d: *const TtDoc) -> u64 {
    safe(0, || (*d).0.history_bytes())
}

// ------------------------------------------------------------------ searching on screen

pub struct TtMatcher(Matcher, Ctx);

fn query(v: &Value) -> Query {
    let b = |k: &str| v[k].as_bool().unwrap_or(false);
    Query { text: v["text"].as_str().unwrap_or("").into(), regex: b("regex"), case: b("case"), word: b("word"), crlf: b("crlf") }
}
/// Null if the expression is wrong; `err` then says why.
#[no_mangle]
pub unsafe extern "C" fn tt_matcher_new(p: *const u8, n: usize, err: *mut TtBuf) -> *mut TtMatcher {
    *err = empty();
    safe(std::ptr::null_mut(), || match Matcher::new(&query(&value(p, n))) {
        Ok(m) => boxed(TtMatcher(m, Ctx::with(16 << 20, 1))),
        Err(e) => {
            *err = e.to_string().into_bytes().into();
            std::ptr::null_mut()
        }
    })
}
#[no_mangle]
pub unsafe extern "C" fn tt_matcher_free(m: *mut TtMatcher) {
    if !m.is_null() {
        drop(Box::from_raw(m));
    }
}
/// Matches in `[a, b)` as pairs of positions; returns how many pairs were written.
#[no_mangle]
pub unsafe extern "C" fn tt_matcher_in(m: *const TtMatcher, t: *const TtText, a: u64, b: u64, out: *mut u64, max: usize) -> usize {
    safe(0, || {
        let v = matches_in(&(*m).1, &(*t).0, &(*m).0, a, b, max).unwrap_or_default();
        for (i, (s, e)) in v.iter().enumerate() {
            *out.add(i * 2) = *s;
            *out.add(i * 2 + 1) = *e;
        }
        v.len()
    })
}

// ------------------------------------------------------------------ jobs

#[derive(Default)]
struct Done {
    info: Value,
    texts: Vec<Tree>,
    diff: Option<Diff>,
}
struct Shared {
    ctx: Ctx,
    done: Mutex<Option<Done>>,
    cv: Condvar,
}
pub struct TtJob(Arc<Shared>);

fn open(ctx: &Ctx, v: &Value) -> Result<Done> {
    let path = PathBuf::from(v["path"].as_str().unwrap_or(""));
    let raw = Tree::from_source(Source::open(&path)?);
    let g = encoding::guess(&raw)?;
    let name = v["encoding"].as_str().filter(|s| !s.is_empty()).unwrap_or(g.name).to_string();
    let bom = name == g.name && g.bom > 0;
    let body = raw.slice(if bom { g.bom } else { 0 }, raw.len());
    let t = encoding::decode(ctx, &body, &name)?;
    Ok(Done {
        info: json!({"encoding": name, "bom": bom, "binary": g.binary, "size": raw.len()}),
        texts: vec![t],
        diff: None,
    })
}

fn store(ctx: &Ctx, v: &Value, t: &Tree) -> Result<Done> {
    let b = |k: &str| v[k].as_bool().unwrap_or(false);
    let path = PathBuf::from(v["path"].as_str().unwrap_or(""));
    let name = v["encoding"].as_str().unwrap_or("UTF-8");
    let (raw, lost) = encoding::encode(ctx, t, name, b("bom"))?;
    if lost > 0 && !b("allow_lost") {
        return Ok(Done { info: json!({"need": "lost", "lost": lost}), ..Default::default() });
    }
    let plan = save::plan(&raw, &path)?;
    if let (Plan::InPlace { moved, written }, false) = (&plan, b("allow_in_place")) {
        return Ok(Done { info: json!({"need": "in-place", "moved": moved, "written": written}), ..Default::default() });
    }
    let now = save::save(ctx, &raw, &path, &plan)?;
    let texts = match name {
        "UTF-8" if b("bom") => vec![now.slice(3, now.len())],
        "UTF-8" => vec![now],
        _ => vec![],
    };
    Ok(Done { info: json!({"saved": raw.len(), "in_place": plan != Plan::Replace}), texts, diff: None })
}

fn work(ctx: &Ctx, v: &Value, t: Vec<Tree>) -> Result<Done> {
    let info = |i: Value| Ok(Done { info: i, ..Default::default() });
    match v["job"].as_str().unwrap_or("") {
        "tool" => {
            let o = tools::run(ctx, v["id"].as_str().unwrap_or(""), &v["options"], &t)?;
            let names: Vec<&String> = o.texts.iter().map(|t| &t.0).collect();
            let d = o.diff.as_ref().map(|d| {
                json!({"added": d.added, "removed": d.removed, "changed": d.changed, "same": d.same, "hunks": d.hunks()})
            });
            Ok(Done {
                info: json!({"message": o.message, "stats": o.stats, "names": names, "diff": d}),
                texts: o.texts.into_iter().map(|t| t.1).collect(),
                diff: o.diff,
            })
        }
        "open" => open(ctx, v),
        "save" => store(ctx, v, &t[0]),
        "index" => {
            ensure_index(ctx, &t[0])?;
            info(json!({"lines": t[0].newlines()}))
        }
        "count" => info(json!({"count": count_all(ctx, &t[0], &Matcher::new(&query(&v["query"]))?)?})),
        "search" => {
            let (m, t) = (Matcher::new(&query(&v["query"]))?, &t[0]);
            let from = v["from"].as_u64().unwrap_or(0).min(t.len());
            let back = v["back"].as_bool().unwrap_or(false);
            ctx.phase("Searching", 0);
            let go = |p: u64| if back { search_back(ctx, t, &m, p) } else { search(ctx, t, &m, p) };
            let mut r = go(from)?;
            let wrapped = r.is_none();
            if wrapped {
                r = go(if back { t.len() + 1 } else { 0 })?;
            }
            info(match r {
                Some((a, b)) => json!({"found": true, "a": a, "b": b, "wrapped": wrapped}),
                None => json!({"found": false}),
            })
        }
        "replace-one" => {
            // Write the replacement for one match, with a look at the text around it.
            let (q, t) = (query(&v["query"]), &t[0]);
            let m = Matcher::new(&q)?;
            let with = v["with"].as_str().unwrap_or("");
            let rep = match &m.regex {
                Some(re) if q.regex => Template::parse(with, re),
                _ => Template::Plain(with.as_bytes().to_vec()),
            };
            let (a, b) = (v["a"].as_u64().unwrap_or(0), v["b"].as_u64().unwrap_or(0));
            let from = t.rfind_nl(a, 1 << 20)?.map_or(a.saturating_sub(1 << 20), |p| p + 1);
            let hay = t.read(from, b + 4096)?;
            let mut out = Vec::new();
            rep.expand(&m, &hay, (a - from) as usize, &mut out);
            Ok(Done { info: json!({}), texts: vec![Tree::from_bytes(out)], diff: None })
        }
        x => Err(Error::Msg(format!("Unknown job {x}"))),
    }
}

/// Start something in the background. The request is JSON with the kind of job in `job`.
#[no_mangle]
pub unsafe extern "C" fn tt_job_start(p: *const u8, n: usize, texts: *const *const TtText, count: usize) -> *mut TtJob {
    let v = value(p, n);
    let t: Vec<Tree> = (0..count).map(|i| (**texts.add(i)).0.clone()).collect();
    let sh = Arc::new(Shared { ctx: Ctx::new(), done: Mutex::new(None), cv: Condvar::new() });
    let s = sh.clone();
    let body = move || {
        sys::worker();
        let r = guard(|| work(&s.ctx, &v, t));
        let d = r.unwrap_or_else(|e| Done {
            info: json!({"error": e.to_string(), "cancelled": matches!(e, Error::Cancelled), "disk_full": matches!(e, Error::NoSpace(_))}),
            ..Default::default()
        });
        *s.done.lock().unwrap() = Some(d);
        s.cv.notify_all();
    };
    if std::thread::Builder::new().name("job".into()).spawn(body).is_err() {
        *sh.done.lock().unwrap() =
            Some(Done { info: json!({"error": "The system can't start another thread right now."}), ..Default::default() });
    }
    boxed(TtJob(sh))
}
/// Wait up to `ms` for the job to end. True when it has.
#[no_mangle]
pub unsafe extern "C" fn tt_job_wait(j: *const TtJob, ms: u32) -> bool {
    let s = &(*j).0;
    let g = s.done.lock().unwrap();
    if g.is_some() || ms == 0 {
        return g.is_some();
    }
    s.cv.wait_timeout_while(g, Duration::from_millis(ms as u64), |d| d.is_none()).unwrap().0.is_some()
}
#[no_mangle]
pub unsafe extern "C" fn tt_job_progress(j: *const TtJob, done: *mut u64, total: *mut u64) -> TtBuf {
    let c = &(&(*j).0).ctx;
    *done = c.done.load(Relaxed);
    *total = c.total.load(Relaxed);
    c.phase_name().into_bytes().into()
}
#[no_mangle]
pub unsafe extern "C" fn tt_job_cancel(j: *const TtJob) {
    (&(*j).0).ctx.cancel();
}
/// Cancels the job if it is still running.
#[no_mangle]
pub unsafe extern "C" fn tt_job_free(j: *mut TtJob) {
    if !j.is_null() {
        let j = Box::from_raw(j);
        j.0.ctx.cancel();
    }
}
#[no_mangle]
pub unsafe extern "C" fn tt_job_info(j: *const TtJob) -> TtBuf {
    match &*(&(*j).0).done.lock().unwrap() {
        Some(d) => d.info.to_string().into_bytes().into(),
        None => empty(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn tt_job_text(j: *const TtJob, i: usize) -> *mut TtText {
    match &*(&(*j).0).done.lock().unwrap() {
        Some(d) if i < d.texts.len() => boxed(TtText(d.texts[i].clone())),
        _ => std::ptr::null_mut(),
    }
}

// ------------------------------------------------------------------ comparisons

pub struct TtDiff(Diff);

/// Take the comparison out of a finished job. Null if there is none.
#[no_mangle]
pub unsafe extern "C" fn tt_job_diff(j: *const TtJob) -> *mut TtDiff {
    match (&(*j).0).done.lock().unwrap().as_mut().and_then(|d| d.diff.take()) {
        Some(d) => boxed(TtDiff(d)),
        None => std::ptr::null_mut(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn tt_diff_free(d: *mut TtDiff) {
    if !d.is_null() {
        drop(Box::from_raw(d));
    }
}
#[no_mangle]
pub unsafe extern "C" fn tt_diff_rows(d: *const TtDiff, inline: bool) -> u64 {
    (*d).0.rows(inline)
}
/// Row kind: 0 same, 1 added, 2 removed, 3 changed, -1 error. Lines are -1 where a side is empty.
#[no_mangle]
pub unsafe extern "C" fn tt_diff_row(d: *const TtDiff, row: u64, inline: bool, a: *mut i64, b: *mut i64) -> i32 {
    safe(-1, || match (*d).0.row(row, inline) {
        Ok((k, x, y)) => {
            *a = opt(x);
            *b = opt(y);
            match k {
                Row::Same => 0,
                Row::Added => 1,
                Row::Removed => 2,
                Row::Changed => 3,
            }
        }
        Err(_) => -1,
    })
}
/// First row of the difference after (or before) `row`, or -1.
#[no_mangle]
pub unsafe extern "C" fn tt_diff_jump(d: *const TtDiff, row: u64, back: bool, inline: bool) -> i64 {
    safe(-1, || {
        let d = &(*d).0;
        let n = d.hunks_before(if back { row } else { row + 1 }, inline).unwrap_or(0);
        let i = if back { n.checked_sub(1) } else { Some(n) };
        match i.filter(|i| *i < d.hunks()).map(|i| d.hunk(i)) {
            Some(Ok(h)) => (if inline { h.inline } else { h.side }) as i64,
            _ => -1,
        }
    })
}
