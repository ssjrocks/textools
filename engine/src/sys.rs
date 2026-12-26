//! The few things that differ between Linux and Windows.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// Memory that can be used without pushing the system into swap.
#[cfg(target_os = "linux")]
pub fn available_memory() -> u64 {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let field = |name: &str| {
        info.lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_ascii_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .map(|k| k * 1024)
    };
    let mut avail = field("MemAvailable:").or_else(|| field("MemFree:")).unwrap_or(256 << 20);
    // Respect a container or systemd memory cap: exceeding it gets the process killed.
    if let Ok(cg) = std::fs::read_to_string("/proc/self/cgroup") {
        if let Some(rel) = cg.lines().find_map(|l| l.strip_prefix("0::")) {
            let mut dir = PathBuf::from("/sys/fs/cgroup").join(rel.trim_start_matches('/'));
            while dir.starts_with("/sys/fs/cgroup") {
                let num = |f: &str| {
                    std::fs::read_to_string(dir.join(f)).ok()?.trim().parse::<u64>().ok()
                };
                if let Some(max) = num("memory.max") {
                    let used = num("memory.current").unwrap_or(0);
                    // Page cache counts as used but is given back under pressure.
                    let cache = std::fs::read_to_string(dir.join("memory.stat"))
                        .ok()
                        .and_then(|s| {
                            s.lines()
                                .find_map(|l| l.strip_prefix("file "))
                                .and_then(|v| v.trim().parse::<u64>().ok())
                        })
                        .unwrap_or(0);
                    avail = avail.min(max.saturating_sub(used.saturating_sub(cache)));
                }
                if !dir.pop() {
                    break;
                }
            }
        }
    }
    avail
}

#[cfg(windows)]
pub fn available_memory() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain struct filled in by the call; dwLength is set as documented.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) != 0 {
            m.ullAvailPhys
        } else {
            256 << 20
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn available_memory() -> u64 {
    1 << 30
}

#[cfg(unix)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: valid C string and an out-struct of the right type.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut s) == 0 {
            #[allow(clippy::unnecessary_cast)]
            Some(s.f_bavail as u64 * s.f_frsize as u64)
        } else {
            None
        }
    }
}

#[cfg(windows)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let w: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: nul-terminated path and one valid out pointer; the others may be null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
    };
    (ok != 0).then_some(free)
}

/// True for RAM-backed folders, where "spill to disk" would eat memory instead.
#[cfg(target_os = "linux")]
fn is_ram_fs(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    // SAFETY: as above.
    unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        libc::statfs(c.as_ptr(), &mut s) == 0
            && matches!(s.f_type as u64, 0x0102_1994 | 0x8584_58f6)
    }
}
#[cfg(not(target_os = "linux"))]
fn is_ram_fs(_: &Path) -> bool {
    false
}

fn cache_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(d) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(d).join("Textools").join("Temp");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(d) = std::env::var_os("XDG_CACHE_HOME").filter(|d| !d.is_empty()) {
            return PathBuf::from(d).join("textools");
        }
        if let Some(h) = std::env::var_os("HOME") {
            return PathBuf::from(h).join(".cache").join("textools");
        }
    }
    std::env::temp_dir().join("textools")
}

/// Folder for working files: the configured one, else a disk-backed cache folder.
pub fn temp_dir() -> io::Result<PathBuf> {
    let set = crate::ctx::config().temp_dir;
    let mut last = None;
    let candidates =
        set.into_iter().chain([cache_dir(), std::env::temp_dir().join("textools")]);
    let mut ram = None;
    for d in candidates {
        match std::fs::create_dir_all(&d) {
            Ok(()) if is_ram_fs(&d) => ram = ram.or(Some(d)),
            Ok(()) => return Ok(d),
            Err(e) => last = Some(e),
        }
    }
    match ram {
        Some(d) => Ok(d),
        None => Err(last.unwrap_or_else(|| io::Error::other("no temporary folder"))),
    }
}

/// Create a working file that the system deletes by itself, even after a crash.
pub fn temp_file() -> io::Result<File> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = temp_dir()?;
    for _ in 0..100 {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let name = format!(
            "work-{}-{}-{:x}.tmp",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            t
        );
        let p = dir.join(name);
        let mut o = std::fs::OpenOptions::new();
        o.read(true).write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_FLAG_DELETE_ON_CLOSE, FILE_ATTRIBUTE_TEMPORARY
            o.custom_flags(0x0400_0000).attributes(0x100).share_mode(0x7);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        match o.open(&p) {
            Ok(f) => {
                #[cfg(unix)]
                let _ = std::fs::remove_file(&p);
                return Ok(f);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("could not create a working file"))
}

/// Read exactly `buf.len()` bytes at `off` without moving a shared file position.
pub fn read_exact_at(f: &File, mut buf: &mut [u8], mut off: u64) -> io::Result<()> {
    while !buf.is_empty() {
        #[cfg(unix)]
        let r = std::os::unix::fs::FileExt::read_at(f, buf, off);
        #[cfg(windows)]
        let r = std::os::windows::fs::FileExt::seek_read(f, buf, off);
        match r {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the file got shorter while it was open",
                ))
            }
            Ok(n) => {
                buf = &mut buf[n..];
                off += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub fn write_all_at(f: &File, mut buf: &[u8], mut off: u64) -> io::Result<()> {
    while !buf.is_empty() {
        #[cfg(unix)]
        let r = std::os::unix::fs::FileExt::write_at(f, buf, off);
        #[cfg(windows)]
        let r = std::os::windows::fs::FileExt::seek_write(f, buf, off);
        match r {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "write failed")),
            Ok(n) => {
                buf = &buf[n..];
                off += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

static GENTLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Let jobs give way to the window and to other programs.
pub fn be_gentle() {
    GENTLE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Called at the start of every thread that does work for a job.
pub fn worker() {
    if !GENTLE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    // SAFETY: only changes the priority of the calling thread.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 10);
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::*;
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// Call once when the program starts.
pub fn start() {
    // glibc keeps freed blocks for later use, up to twice what a job was allowed to take.
    // Give anything large straight back to the system instead.
    // SAFETY: plain setting of the C library's allocator.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 << 10);
        libc::mallopt(libc::M_TRIM_THRESHOLD, 1 << 20);
    }
}
