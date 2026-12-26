//! Job context: cancellation, progress, memory budget and error type.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, RwLock};

#[derive(Debug)]
pub enum Error {
    Cancelled,
    /// Not a failure: a search found what it was looking for and stops the pipeline.
    Stop,
    NoSpace(String),
    Io(String),
    Msg(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Cancelled => write!(f, "Cancelled"),
            Error::Stop => write!(f, "Stopped"),
            Error::NoSpace(s) | Error::Io(s) | Error::Msg(s) => write!(f, "{s}"),
        }
    }
}
impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        io_err("", &e)
    }
}

/// Turn an I/O error into a readable message, keeping "disk full" separate.
pub fn io_err(what: &str, e: &std::io::Error) -> Error {
    let full = matches!(e.kind(), std::io::ErrorKind::StorageFull)
        || e.raw_os_error() == Some(if cfg!(windows) { 112 } else { 28 });
    if full {
        return Error::NoSpace("The disk ran out of space. Nothing was changed.".into());
    }
    if what.is_empty() {
        Error::Io(e.to_string())
    } else {
        Error::Io(format!("{what}: {e}"))
    }
}

pub fn msg<T>(s: impl Into<String>) -> Result<T> {
    Err(Error::Msg(s.into()))
}

#[derive(Clone, Default, Debug)]
pub struct Config {
    /// Where working files go. `None` picks a disk-backed cache folder.
    pub temp_dir: Option<PathBuf>,
    /// Most memory one job may use, in bytes. `None` = half of what is free.
    pub mem_limit: Option<u64>,
    pub threads: Option<usize>,
}

static CONFIG: RwLock<Config> =
    RwLock::new(Config { temp_dir: None, mem_limit: None, threads: None });

pub fn set_config(c: Config) {
    *CONFIG.write().unwrap() = c;
}
pub fn config() -> Config {
    CONFIG.read().unwrap().clone()
}

pub const MIB: u64 = 1 << 20;
pub const GIB: u64 = 1 << 30;

pub struct Ctx {
    cancel: AtomicBool,
    pub done: AtomicU64,
    pub total: AtomicU64,
    phase: Mutex<String>,
    /// Memory budget for the whole job.
    pub mem: u64,
    pub threads: usize,
    /// Preferred block size. Tests shrink it to exercise block boundaries.
    pub block: u64,
    /// Lines longer than this are streamed instead of being held in memory.
    pub giant: u64,
}

impl Ctx {
    pub fn new() -> Self {
        let c = config();
        let threads = c
            .threads
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()))
            .clamp(1, 256);
        let free = crate::sys::available_memory();
        crate::sys::pace_for(free);
        let mem = c
            .mem_limit
            .unwrap_or_else(|| (free / 2).min(64 * GIB))
            .max(16 * MIB);
        Self::with(mem, threads)
    }

    pub fn with(mem: u64, threads: usize) -> Self {
        // Every worker holds an input block, an output buffer (often larger than the input)
        // and scratch space, so keep the blocks to about an eighth of the budget.
        let t = threads as u64;
        let block = (mem / 8 / (t * 4)).clamp(64 << 10, 4 * MIB);
        // On very small budgets fewer workers beat tiny blocks.
        let threads = if block == 64 << 10 {
            ((mem / 8 / (4 * (64 << 10))) as usize).clamp(1, threads)
        } else {
            threads
        };
        let giant = (mem / 8 / (threads as u64 * 4)).clamp(block, 64 * MIB);
        Ctx {
            cancel: AtomicBool::new(false),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
            phase: Mutex::new(String::new()),
            mem,
            threads,
            block,
            giant,
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Relaxed);
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }
    pub fn check(&self) -> Result<()> {
        if self.cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
    /// Start a new phase; the progress bar restarts at zero for each one.
    pub fn phase(&self, name: &str, total: u64) {
        *self.phase.lock().unwrap() = name.to_string();
        self.done.store(0, Relaxed);
        self.total.store(total, Relaxed);
    }
    pub fn phase_name(&self) -> String {
        self.phase.lock().unwrap().clone()
    }
    pub fn add(&self, n: u64) {
        self.done.fetch_add(n, Relaxed);
    }
}

impl Default for Ctx {
    fn default() -> Self {
        Self::new()
    }
}
