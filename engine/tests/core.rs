//! The parts everything else rests on, checked against simple versions of themselves.

use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};
use serde_json::json;
use textools_engine::find::{count_all, search, search_back, Matcher, Query};
use textools_engine::{tools, Ctx, Tree};

fn small() -> Ctx {
    let mut c = Ctx::with(16 << 20, 4);
    c.block = 100;
    c.giant = 300;
    c
}

#[test]
fn tree_behaves_like_a_string() {
    for seed in 0..60 {
        let mut r = StdRng::seed_from_u64(seed);
        let mut s: Vec<u8> = (0..r.random_range(0..5000)).map(|_| *b"ab\n".choose(&mut r).unwrap()).collect();
        let mut t = Tree::from_bytes(s.clone());
        let mut old: Vec<(Tree, Vec<u8>)> = Vec::new();
        for step in 0..150 {
            let a = r.random_range(0..=s.len());
            let b = (a + r.random_range(0..200)).min(s.len());
            let new: Vec<u8> = (0..r.random_range(0..60)).map(|_| *b"xy\n".choose(&mut r).unwrap()).collect();
            t = t.splice(a as u64, b as u64, &Tree::from_bytes(new.clone()));
            s.splice(a..b, new);
            if r.random_bool(0.2) && !s.is_empty() {
                // Move a stretch around, sharing its pieces.
                let c = r.random_range(0..=s.len());
                let d = r.random_range(c..=s.len()).min(c + 500);
                let m = t.slice(c as u64, d as u64);
                assert_eq!(m.to_vec().unwrap(), &s[c..d]);
                t = m.concat(&t);
                s.splice(0..0, s[c..d].to_vec());
            }
            if step % 40 == 0 {
                old.push((t.clone(), s.clone()));
            }
            assert_eq!(t.len(), s.len() as u64);
            let p = r.random_range(0..=s.len());
            let lines = s[..p].iter().filter(|c| **c == b'\n').count() as u64;
            assert_eq!(t.newlines_before(p as u64), Some(lines));
            assert_eq!(t.line_start(lines), Some(s[..p].iter().rposition(|c| *c == b'\n').map_or(0, |i| i as u64 + 1)));
            assert_eq!(t.find_nl(p as u64, u64::MAX).unwrap(), s[p..].iter().position(|c| *c == b'\n').map(|i| (i + p) as u64));
            assert_eq!(t.rfind_nl(p as u64, u64::MAX).unwrap(), s[..p].iter().rposition(|c| *c == b'\n').map(|i| i as u64));
            let q = r.random_range(p..=s.len());
            assert_eq!(t.read(p as u64, q as u64).unwrap(), &s[p..q]);
        }
        assert_eq!(t.to_vec().unwrap(), s);
        for (t, s) in old {
            assert_eq!(t.to_vec().unwrap(), s, "an older version changed");
        }
    }
}

#[test]
fn repeat_and_sources() {
    let t = Tree::from_bytes(b"ab\n".to_vec());
    for n in [0, 1, 2, 3, 7, 100] {
        assert_eq!(t.repeat(n).to_vec().unwrap(), b"ab\n".repeat(n as usize));
    }
    let big = t.repeat(1 << 40);
    assert_eq!(big.len(), 3 << 40);
    assert_eq!(big.newlines(), Some(1 << 40));
    assert_eq!(big.line_start(1 << 39), Some(3 << 39));
    assert_eq!(big.sources().len(), 1);
    assert_eq!(big.read((3 << 39) + 1, (3 << 39) + 4).unwrap(), b"b\na");
}

fn text(r: &mut StdRng, n: usize) -> String {
    const W: &[&str] = &["a", "B", "é", "10", "9", "-3.5", " ", "x", "ab", "Z", "ß", "\n", "\n", "00", "file"];
    (0..n).map(|_| *W.choose(r).unwrap()).collect()
}

/// Lines of a text. Only a line break that ended the input ends the last line.
fn split(s: &str, input: &str) -> Vec<String> {
    if input.is_empty() {
        return Vec::new();
    }
    let s = if input.ends_with('\n') { s.strip_suffix('\n').unwrap() } else { s };
    s.split('\n').map(String::from).collect()
}

/// What sorting should give, done the obvious way.
fn naive(s: &str, by: &str, fold: bool, desc: bool) -> Vec<String> {
    let mut v = split(s, s);
    let low = |x: &str| if fold { x.to_lowercase() } else { x.to_string() };
    let num = |x: &str| textools_engine::order::leading_number(x.as_bytes());
    v.sort_by(|a, b| {
        let o = match by {
            "length" => a.chars().count().cmp(&b.chars().count()),
            "number" => num(a).total_cmp(&num(b)),
            _ => low(a).cmp(&low(b)),
        };
        // Lines without a number come last either way.
        let none = by == "number" && (num(a).is_infinite() || num(b).is_infinite());
        if desc && !none { o.reverse() } else { o }
    });
    v
}

#[test]
fn sorting_matches_the_obvious_way() {
    for seed in 0..40 {
        let mut r = StdRng::seed_from_u64(seed);
        let n = [0, 3, 50, 2000, 20000][seed as usize % 5];
        let s = text(&mut r, n);
        for by in ["alpha", "length", "number"] {
            for desc in [false, true] {
                let o = json!({"order": format!("{by}{}", if desc { "-desc" } else { "" }), "case": true});
                for c in [small(), Ctx::with(16 << 20, 8)] {
                    let g = tools::run(&c, "sort-lines", &o, &[Tree::from_bytes(s.clone().into_bytes())]).unwrap();
                    let got = String::from_utf8(g.texts[0].1.to_vec().unwrap()).unwrap();
                    let want = naive(&s, by, false, desc);
                    let got = split(&got, &s);
                    if let Some(i) = (0..got.len().max(want.len())).find(|i| got.get(*i) != want.get(*i)) {
                        panic!("seed {seed} {by} desc {desc} block {}: line {i} of {} / {}: {:?} but expected {:?}", c.block, got.len(), want.len(), &got[i.saturating_sub(2)..(i + 3).min(got.len())], &want[i.saturating_sub(2)..(i + 3).min(want.len())]);
                    }
                }
            }
        }
    }
}

#[test]
fn search_matches_the_regex_crate() {
    for seed in 0..200 {
        let mut r = StdRng::seed_from_u64(seed);
        let s = text(&mut r, 700);
        let p = *["a", "ab", "é", "[0-9]+", "x|ab", "\\bfile", "^a", "0$", "a.b", "\\d\\D"].choose(&mut r).unwrap();
        let q = Query { text: p.into(), regex: true, case: true, ..Default::default() };
        let m = Matcher::new(&q).unwrap();
        let re = regex::RegexBuilder::new(p).multi_line(true).build().unwrap();
        let t = Tree::from_bytes(s.clone().into_bytes());
        let c = small();
        let all: Vec<(u64, u64)> = re.find_iter(&s).map(|m| (m.start() as u64, m.end() as u64)).collect();
        assert_eq!(count_all(&c, &t, &m).unwrap(), all.len() as u64, "{p} seed {seed}");
        let mut at = r.random_range(0..=s.len());
        while !s.is_char_boundary(at) {
            at -= 1;
        }
        let want = re.find_at(&s, at).map(|m| (m.start() as u64, m.end() as u64));
        assert_eq!(search(&c, &t, &m, at as u64).unwrap(), want, "{p} from {at}");
        let want = all.iter().rev().find(|x| x.0 < at as u64).copied();
        assert_eq!(search_back(&c, &t, &m, at as u64).unwrap(), want, "{p} back from {at} seed {seed}");
    }
}

#[test]
fn diff_rebuilds_the_new_text() {
    use textools_engine::diff::{Diff, Row, Same};
    for seed in 0..120 {
        let mut r = StdRng::seed_from_u64(seed);
        let n = [5, 60, 400, 3000][seed as usize % 4];
        let distinct = [3, 1000][seed as usize / 4 % 2];
        let a: Vec<String> = (0..r.random_range(0..n)).map(|_| format!("line {}", r.random_range(0..distinct))).collect();
        let mut b = a.clone();
        for _ in 0..r.random_range(0..n / 5 + 1) {
            let i = r.random_range(0..=b.len());
            match r.random_range(0..3) {
                0 => b.insert(i, format!("new {}", r.random_range(0..9))),
                1 if i < b.len() => {
                    b.remove(i);
                }
                _ if i < b.len() => b[i] = "changed".into(),
                _ => {}
            }
        }
        let t = |v: &[String]| Tree::from_bytes(v.iter().map(|l| format!("{l}\n")).collect::<String>().into_bytes());
        // The smallest budget forces the comparison to be split up.
        let mut c = small();
        if seed % 3 == 0 {
            c.mem = 48 * 4 * 100;
        }
        let d = Diff::new(&c, &t(&a), &t(&b), &Same::default()).unwrap();
        for inline in [false, true] {
            let (mut x, mut y) = (Vec::new(), Vec::new());
            for i in 0..d.rows(inline) {
                let (k, l, m) = d.row(i, inline).unwrap();
                if let Some(l) = l {
                    x.push(a[l as usize].clone());
                }
                if let Some(m) = m {
                    y.push(b[m as usize].clone());
                }
                if k == Row::Same {
                    assert_eq!(a[l.unwrap() as usize], b[m.unwrap() as usize]);
                }
            }
            assert_eq!(x, a, "seed {seed}");
            assert_eq!(y, b, "seed {seed}");
        }
        assert_eq!(d.same + d.changed + d.removed, a.len() as u64);
        assert_eq!(d.same + d.changed + d.added, b.len() as u64);
        // With hardly any different lines there are many equally good answers.
        if seed % 3 != 0 && distinct == 1000 {
            assert!(d.added + d.removed + d.changed <= (n as u64 / 5 + 1) * 2, "seed {seed}: too many differences");
        }
    }
}

/// The patches have to work with the standard `patch` program.
#[cfg(target_os = "linux")]
#[test]
fn patches_apply() {
    use textools_engine::diff::{Diff, Same};
    if std::process::Command::new("patch").arg("--version").output().is_err() {
        return;
    }
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("patch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for seed in 0..60 {
        let mut r = StdRng::seed_from_u64(seed);
        let n = [3, 40, 900][seed as usize % 3];
        let a: Vec<String> = (0..r.random_range(1..n)).map(|i| format!("line {i} {}\n", "x".repeat(r.random_range(0..9)))).collect();
        let mut b = a.clone();
        for _ in 0..r.random_range(1..6) {
            let i = r.random_range(0..=b.len());
            let e = r.random_range(i..=b.len()).min(i + n / 4);
            b.splice(i..e, (0..r.random_range(0..n / 3 + 1)).map(|i| format!("new {i}\n")));
        }
        let (mut a, mut b) = (a.concat(), b.concat());
        for t in [&mut a, &mut b] {
            if r.random_bool(0.3) {
                t.pop();
            }
        }
        if a == b {
            continue;
        }
        let c = small();
        let d = Diff::new(&c, &Tree::from_bytes(a.clone().into()), &Tree::from_bytes(b.clone().into()), &Same { spaces: "all".into(), fold: false, exact: true }).unwrap();
        let (f, p) = (dir.join("f"), dir.join("p"));
        std::fs::write(&f, &a).unwrap();
        std::fs::write(&p, d.patch(&c).unwrap().to_vec().unwrap()).unwrap();
        let o = std::process::Command::new("patch").arg("-s").arg(&f).arg(&p).output().unwrap();
        let got = std::fs::read_to_string(&f).unwrap_or_default();
        assert!(o.status.success() && got == b, "seed {seed}: {}{}\n{}\nwant end {:?} got end {:?}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr), std::fs::read_to_string(&p).unwrap().lines().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"), &b[b.len().saturating_sub(30)..], &got[got.len().saturating_sub(30)..]);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
