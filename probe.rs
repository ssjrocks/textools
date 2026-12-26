// How long small reads take while other threads read big blocks of the same sparse file:
// through the same handle, and through one of their own.
use std::fs::{File, OpenOptions};
use std::os::windows::fs::FileExt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Instant;
fn main() {
    let p = "probe.bin";
    let size = 1u64 << 40;
    {
        let f = OpenOptions::new().create(true).read(true).write(true).open(p).unwrap();
        assert!(std::process::Command::new("fsutil").args(["sparse", "setflag", p]).status().unwrap().success());
        f.set_len(size).unwrap();
        f.seek_write(b"half", size / 2).unwrap();
    }
    let shared = File::open(p).unwrap();
    let own = File::open(p).unwrap();
    let measure = |name: &str, f: &File| {
        let mut t: Vec<u128> = (0..200)
            .map(|i| {
                let mut b = [0u8; 8200];
                let s = Instant::now();
                f.seek_read(&mut b, size / 2 + i * 100).unwrap();
                s.elapsed().as_micros()
            })
            .collect();
        t.sort();
        println!("{name:34} median {:>6} us, 90 % {:>6} us, worst {:>6} us", t[100], t[180], t[199]);
    };
    println!("{} cores", std::thread::available_parallelism().unwrap());
    measure("quiet", &shared);
    for (what, big) in [("4 threads, 1 MB blocks", 1usize << 20), ("4 threads, 4 MB blocks", 4 << 20)] {
        for split in [false, true] {
            let (stop, bytes, next) = (AtomicBool::new(false), AtomicU64::new(0), AtomicU64::new(0));
            std::thread::scope(|s| {
                for _ in 0..4 {
                    s.spawn(|| {
                        let mine = File::open(p).unwrap();
                        let f = if split { &mine } else { &shared };
                        let mut b = vec![0u8; big];
                        while !stop.load(Relaxed) {
                            let at = next.fetch_add(big as u64, Relaxed);
                            f.seek_read(&mut b, at).unwrap();
                            bytes.fetch_add(big as u64, Relaxed);
                        }
                    });
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
                println!("{what}, {}", if split { "a handle each" } else { "one handle" });
                measure("  small read, the shared handle", &shared);
                measure("  small read, its own handle", &own);
                let (b0, t) = (bytes.load(Relaxed), Instant::now());
                std::thread::sleep(std::time::Duration::from_secs(1));
                println!("  background: {:.1} GB/s", (bytes.load(Relaxed) - b0) as f64 / 1e9 / t.elapsed().as_secs_f64());
                stop.store(true, Relaxed);
            });
        }
    }
}
