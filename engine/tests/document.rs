//! Editing, encodings and saving.

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::path::PathBuf;
use textools_engine::doc::{part_at, Doc, Edit, PART};
use textools_engine::save::{self, Plan};
use textools_engine::store::Source;
use textools_engine::{encoding, Ctx, Tree};

fn small() -> Ctx {
    let mut c = Ctx::with(16 << 20, 4);
    c.block = 100;
    c.giant = 300;
    c
}

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bytes(r: &mut StdRng, n: usize) -> Vec<u8> {
    (0..n).map(|_| if r.random_bool(0.05) { b'\n' } else { r.random_range(b'a'..=b'z') }).collect()
}

/// Edit a file at random, save it both ways, and compare with doing the same in memory.
#[test]
fn saving_both_ways() {
    let d = Dir::new("save");
    for seed in 0..300 {
        let mut r = StdRng::seed_from_u64(seed);
        let n = r.random_range(1..30_000);
        let mut want = bytes(&mut r, n);
        let path = d.0.join(format!("f{seed}.txt"));
        std::fs::write(&path, &want).unwrap();
        let mut t = Tree::from_source(Source::open(&path).unwrap());
        for _ in 0..r.random_range(0..12) {
            let a = r.random_range(0..=want.len());
            let b = r.random_range(a..=want.len()).min(a + r.random_range(0..3000));
            let new = if r.random_bool(0.3) && !want.is_empty() {
                // Text from elsewhere in the same file.
                let c = r.random_range(0..want.len());
                let e = r.random_range(c..=want.len()).min(c + 5000);
                let m = t.slice(c as u64, e as u64);
                let v = want[c..e].to_vec();
                t = t.splice(a as u64, b as u64, &m);
                v
            } else {
                let n = r.random_range(0..2000);
                let v = bytes(&mut r, n);
                t = t.splice(a as u64, b as u64, &Tree::from_bytes(v.clone()));
                v
            };
            want.splice(a..b, new);
        }
        assert_eq!(t.to_vec().unwrap(), want);
        assert_eq!(save::plan(&t, &path).unwrap(), Plan::Replace);
        let how = if seed % 3 == 0 { Plan::Replace } else { Plan::InPlace { moved: 0, written: 0 } };
        let now = save::save(&small(), &t, &path, &how).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), want, "seed {seed} {how:?}");
        assert_eq!(now.to_vec().unwrap(), want);
        now.sources().iter().for_each(|s| s.build_index(&small()).unwrap());
        assert_eq!(now.newlines(), Some(want.iter().filter(|c| **c == b'\n').count() as u64));
        if matches!(how, Plan::Replace) {
            // Older versions still read the file as it was.
            assert_eq!(t.to_vec().unwrap(), want);
        }
    }
    assert!(std::fs::read_dir(&d.0).unwrap().all(|f| f.unwrap().file_name().to_string_lossy().starts_with('f')), "left something behind");
}

#[test]
fn cancelled_save_changes_nothing() {
    let d = Dir::new("cancel");
    let path = d.0.join("a.txt");
    std::fs::write(&path, "before").unwrap();
    let c = small();
    c.cancel();
    assert!(save::save(&c, &Tree::from_bytes(b"after".to_vec()), &path, &Plan::Replace).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"before");
    assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn saving_keeps_permissions_and_links() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new("perm");
    let path = d.0.join("run.sh");
    std::fs::write(&path, "x").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o751)).unwrap();
    let link = d.0.join("link");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    save::save(&small(), &Tree::from_bytes(b"new".to_vec()), &link, &Plan::Replace).unwrap();
    assert!(link.symlink_metadata().unwrap().is_symlink());
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o751);
}

#[test]
fn encodings_there_and_back() {
    let c = small();
    let west = "Grüße, café €5 – “quoted”\r\nnaïve\n".repeat(40);
    let greek = "Καλημέρα κόσμε\n".repeat(60);
    let russian = "Привет, мир\n".repeat(60);
    let japanese = "日本語のテキスト、カタカナ\nabc\n".repeat(60);
    let any = "a😀b👨‍👩‍👧 é日本\n".repeat(80);
    for (name, s) in [
        ("windows-1252", &west), ("UTF-8", &any), ("UTF-16LE", &any), ("UTF-16BE", &any), ("windows-1253", &greek),
        ("KOI8-R", &russian), ("windows-1251", &russian), ("Shift_JIS", &japanese), ("EUC-JP", &japanese), ("gb18030", &any),
    ] {
        for bom in [false, true] {
            let t = Tree::from_bytes(s.clone().into_bytes());
            let (e, lost) = encoding::encode(&c, &t, name, bom).unwrap();
            assert_eq!(lost, 0, "{name}");
            let v = e.to_vec().unwrap();
            let skip = if bom { match name { "UTF-8" => 3, "UTF-16LE" | "UTF-16BE" => 2, _ => 0 } } else { 0 };
            if !name.starts_with("UTF") {
                assert_eq!(v, encoding_rs::Encoding::for_label(name.as_bytes()).unwrap().encode(s).0.into_owned(), "{name}");
            }
            let back = encoding::decode(&c, &Tree::from_bytes(v[skip..].to_vec()), name).unwrap();
            assert_eq!(String::from_utf8(back.to_vec().unwrap()).unwrap(), *s, "{name}");
            let g = encoding::guess(&e).unwrap();
            if name.starts_with("UTF-8") || (name.starts_with("UTF") && bom) || name == "windows-1252" {
                assert_eq!((g.name, g.bom), (name, skip as u64), "guess for {name}");
            }
        }
    }
    let (e, lost) = encoding::encode(&c, &Tree::from_bytes("a日b本".into()), "windows-1252", false).unwrap();
    assert_eq!((e.to_vec().unwrap(), lost), (b"a?b?".to_vec(), 2));
    // Broken pairs and a stray last byte must not be fatal.
    let bad = encoding::decode(&c, &Tree::from_bytes(vec![0x00, 0xD8, 0x41, 0x00, 0x42]), "UTF-16LE").unwrap();
    assert_eq!(bad.to_vec().unwrap(), "\u{FFFD}A\u{FFFD}".as_bytes());
    let g = encoding::guess(&Tree::from_bytes(vec![0, 159, 146, 150, 0, 7, 200, 0, 0, 1])).unwrap();
    assert!(g.binary);
}

#[test]
fn undo_and_redo() {
    let mut d = Doc::new(Tree::from_bytes(b"hello world".to_vec()));
    let text = |d: &Doc| String::from_utf8(d.text.to_vec().unwrap()).unwrap();
    for (i, c) in "big ".bytes().enumerate() {
        let p = 6 + i as u64;
        d.edit(p, p, &[c], Edit::Typing, (p, p));
    }
    assert_eq!(text(&d), "hello big world");
    assert!(d.modified());
    for p in [15u64, 14] {
        d.edit(p - 1, p, b"", Edit::Deleting, (p, p));
    }
    assert_eq!(text(&d), "hello big wor");
    // Typing is one step, deleting another.
    assert_eq!(d.undo(), Some((15, 15)));
    assert_eq!(text(&d), "hello big world");
    assert_eq!(d.undo(), Some((6, 6)));
    assert_eq!(text(&d), "hello world");
    assert!(!d.modified());
    assert_eq!(d.undo(), None);
    assert_eq!(d.redo(), Some((10, 10)));
    assert_eq!(text(&d), "hello big world");
    d.insert(0, 5, &Tree::from_bytes(b"BYE".to_vec()), (0, 5), (0, 3));
    assert_eq!(d.redo(), None);
    assert_eq!(text(&d), "BYE big world");
    d.undo();
    d.undo();
    assert_eq!(text(&d), "hello world");
}

/// Walking through the parts must cover the text exactly, whichever position is asked for.
#[test]
fn parts_of_long_lines() {
    let p = PART as usize;
    let mut texts = vec![
        String::new(), "a".into(), "\n".into(), "a\n".into(), "\n\n".into(), "é".repeat(p), "日".repeat(p * 2) + "\n" + &"x".repeat(p * 3),
        "x".repeat(p) + "\n" + &"y".repeat(p - 1) + "\n", "x".repeat(p * 2 - 1) + "\r\n" + &"z".repeat(p * 5) + "\n\n",
    ];
    for seed in 0..40 {
        let mut r = StdRng::seed_from_u64(seed);
        let mut s = String::new();
        for _ in 0..r.random_range(1..12) {
            let n = r.random_range(0..p * 3);
            let c = ['a', 'é', '日', '😀'][r.random_range(0..4)];
            s.extend((0..n / c.len_utf8()).map(|_| c));
            s.push_str(["\n", "\r\n", "\n\n", ""][r.random_range(0..4)]);
        }
        texts.push(s);
    }
    for s in texts {
        let t = Tree::from_bytes(s.clone().into_bytes());
        let mut at = 0;
        let mut parts = Vec::new();
        while at < t.len() {
            let x = part_at(&t, at).unwrap();
            assert_eq!(x.start, at, "gap or overlap in a text of {} bytes: {x:?}", s.len());
            assert!(x.end > x.start && x.end - x.start <= 2 * PART + 8, "{x:?}");
            assert!(s.is_char_boundary(x.start as usize) && s.is_char_boundary(x.end as usize), "{x:?}");
            assert_eq!(x.last, s.as_bytes()[x.end as usize - 1] == b'\n', "{x:?}");
            assert_eq!(x.first, x.start == 0 || s.as_bytes()[x.start as usize - 1] == b'\n', "{x:?}");
            assert!(!s.as_bytes()[x.start as usize..x.end as usize - 1].contains(&b'\n'), "{x:?}");
            parts.push(x);
            at = x.end;
        }
        for x in &parts {
            for q in [x.start, x.start + 1, (x.start + x.end) / 2, x.end - 1] {
                if q < x.end && s.is_char_boundary(q as usize) {
                    assert_eq!(part_at(&t, q).unwrap(), *x, "asked for {q}");
                }
            }
        }
        // The end of the text: an empty line after a final line break, else the last part.
        let e = part_at(&t, t.len()).unwrap();
        assert!(e.end == t.len(), "{e:?} of {}", t.len());
    }
}

/// Small reads must not queue behind a scan of the same file, or the window stalls while lines are counted.
#[test]
fn small_reads_during_a_scan() {
    let dir = Dir::new("scan");
    let p = dir.0.join("big.txt");
    std::fs::write(&p, b"some words on a line\n".repeat(400_000)).unwrap();
    let s = Source::open(&p).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut took: Vec<u128> = Vec::new();
    std::thread::scope(|t| {
        for _ in 0..4 {
            t.spawn(|| {
                let mut b = vec![0; 4 << 20];
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    s.read_at(0, &mut b).unwrap();
                }
            });
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        for i in 0..300 {
            let mut b = [0; 21];
            let from = std::time::Instant::now();
            s.read_at(i * 21, &mut b).unwrap();
            took.push(from.elapsed().as_micros());
            assert_eq!(&b, b"some words on a line\n");
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    took.sort();
    println!("median {} us, 90 % {} us", took[150], took[270]);
    assert!(took[150] < 300, "small reads wait for the scan: {} us", took[150]);
}
