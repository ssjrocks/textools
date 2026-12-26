//! Every tool must give the same result whether a text is handled in one piece or cut into
//! tiny blocks, with every line "too long for memory".

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use textools_engine::tools::{self, Kind, Tool};
use textools_engine::{Ctx, Tree};

fn ctx(block: u64, giant: u64) -> Ctx {
    let mut c = Ctx::with(64 << 20, 4);
    if block > 0 {
        c.block = block;
        c.giant = giant;
    }
    c
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn corpus() -> Vec<(&'static str, String)> {
    const W: &[&str] = &[
        "the", "The", "apple", "Apple,", "banana", "x", "I", "don't", "it’s", "“quoted”", "\"straight\"", "'tis", "café", "CAFE\u{301}",
        "naïve", "ÅNGSTRÖM", "straße", "1234567", "12.5", "3,14159", "-42", "0x005a", "\\u0041", "\\ud83d\\ude00", "&amp;", "&copy;", "&#90;",
        "&eacute", "<b>", "</b>", "<a href=\"x>y\">", "a<b", "%20", "%C3%A9", "+", "👍🏽", "👨‍👩‍👧", "🇳🇱", "1️⃣", "❤️", "日本語", "𝗕𝗼𝗹𝗱", "ⓐ", "ﬁ",
        "foo@bar.com", "Foo.Bar+x@Mail.Example.org,", "https://example.com/a_(b)?q=1.", "www.test.org/x,", "helloWorld", "HTMLPage", "snake_case", "end.", "What?!",
        "1420236245", "2015-01-02 22:04:05", "a,b,c", "k:v,w", "01010101", "!10!",
    ];
    let mut out = vec![
        ("empty", String::new()),
        ("newline", "\n".into()),
        ("spaces", "   \n\t \n  ".into()),
        ("one", "hello world".into()),
        ("short", "b\na\n\nb\nA\n a \n".into()),
        ("blank tail", "a\n\n\n".into()),
    ];
    let mut r = Rng(0x9E3779B97F4A7C15);
    for (name, eol, words, lines, tail) in [
        ("lf", "\n", 6, 60, true),
        ("crlf", "\r\n", 6, 60, true),
        ("no tail", "\n", 5, 40, false),
        ("crlf no tail", "\r\n", 5, 30, false),
        ("long lines", "\n", 150, 5, true),
        ("single line", "\n", 300, 1, false),
        ("dups", "\n", 1, 150, true),
    ] {
        let mut s = String::new();
        for l in 0..lines {
            let n = r.next(words * 2);
            if r.next(4) == 0 {
                s.push_str(["  ", "\t", " \t ", "\u{a0}"][r.next(4)]);
            }
            for i in 0..n {
                if i > 0 {
                    s.push_str([" ", " ", " ", "  ", "\t", ", ", ",", "    ", "\u{2003}"][r.next(9)]);
                }
                s.push_str(W[r.next(W.len())]);
            }
            if r.next(4) == 0 {
                s.push_str(["  ", "\t", " \t ", ""][r.next(4)]);
            }
            if l + 1 < lines || tail {
                s.push_str(eol);
            }
        }
        out.push((name, s));
    }
    let mut s = "wordwithoutanyspaces".repeat(40);
    s.push_str(&" ".repeat(300));
    s.push_str(&"é,".repeat(200));
    s.push_str(&"&eacute;&#x1F600;%41".repeat(30));
    out.push(("endless", s.clone()));
    out.push(("endless lines", format!("{s}\n\n{s}\n{}\n", "z".repeat(500))));
    out
}

/// The defaults, then every option changed one at a time.
fn variants(t: &Tool) -> Vec<Map<String, Value>> {
    let mut base = Map::new();
    for o in &t.options {
        let v = match (t.id, o.key) {
            ("find-replace", "find") => json!("a"),
            ("find-replace", "replace") => json!("<$0>"),
            ("remove-characters", "list") => json!("aé👍"),
            ("remove-lines-containing", "text") => json!("apple"),
            (_, "password") => json!("secret"),
            (_, "width") => json!(30),
            (_, "count") => json!(20),
            _ => continue,
        };
        base.insert(o.key.into(), v);
    }
    let mut out = vec![base.clone()];
    let mut with = |set: &[(&str, Value)]| {
        let mut m = base.clone();
        for (k, v) in set {
            m.insert(k.to_string(), v.clone());
        }
        out.push(m);
    };
    for o in &t.options {
        let gate = o.show_if.as_ref().map(|(k, v)| (*k, v[0].clone()));
        let vals: Vec<Value> = match &o.kind {
            Kind::Bool => vec![json!(!o.default.as_bool().unwrap())],
            Kind::Choice { items } => items.iter().skip(1).map(|i| json!(i.0)).collect(),
            Kind::Int { min, max } => [1, 2, 3, 7, 40].into_iter().filter(|v| v >= min && v <= max).map(|v| json!(v)).collect(),
            Kind::Text | Kind::Raw => ["", " ", ",", "é", "ab"].into_iter().map(|v| json!(v)).collect(),
            Kind::Lines => vec![json!("a"), json!("x\ny"), json!("apple banana")],
            Kind::Password => vec![json!("pässword that is longer than sixteen")],
        };
        for v in vals {
            match &gate {
                Some((k, g)) => {
                    let first = t.options.iter().find(|x| x.key == *k).and_then(|x| x.show_if.as_ref()).map(|(k, v)| (*k, v[0].clone()));
                    let mut s = vec![(*k, g.clone()), (o.key, v)];
                    s.extend(first);
                    with(&s)
                }
                None => with(&[(o.key, v)]),
            }
        }
    }
    if t.id == "find-replace" {
        for (f, r, w) in [
            ("[a-z]+", "[$0]", false), ("^", ">", false), ("$", "<", false), (r"(\w)(\w)", "$2$1", false), (r"\n", "|", false),
            (r"a\s+b", "_", false), ("(?m)^the", "THE", false), ("e", "", true), (r"\bthe\b", "$0$0", false), (r"x*", "-", false), ("\\s+", " ", false),
            (r"\A", "S", false), (r"\z", "E", false), (r"<[^<>\s]*>", "", false),
        ] {
            with(&[("find", json!(f)), ("replace", json!(r)), ("regex", json!(true)), ("word", json!(w))]);
        }
        with(&[("find", json!("the")), ("word", json!(true))]);
        with(&[("find", json!("\n")), ("replace", json!("\n\n"))]);
        with(&[("find", json!("a\nb")), ("replace", json!("-"))]);
        with(&[("find", json!("CAFÉ"))]);
        with(&[("find", json!("STRASSE"))]);
    }
    out
}

fn text(t: &Tree) -> String {
    String::from_utf8_lossy(&t.to_vec().unwrap()).into_owned()
}

fn run(c: &Ctx, t: &Tool, o: &Map<String, Value>, input: &[Tree]) -> Result<BTreeMap<String, String>, String> {
    match tools::run(c, t.id, &Value::Object(o.clone()), input) {
        Ok(r) => {
            let mut m: BTreeMap<String, String> = r.texts.iter().map(|(n, t)| (format!("text {n}"), text(t))).collect();
            // The tree's own bookkeeping has to agree with its contents.
            for (n, t) in &r.texts {
                let s = t.to_vec().unwrap();
                assert_eq!(s.len() as u64, t.len());
                if let Some(k) = t.newlines() {
                    assert_eq!(k, s.iter().filter(|b| **b == b'\n').count() as u64, "newline count of {n:?}");
                }
            }
            m.insert("message".into(), r.message);
            m.insert("stats".into(), format!("{:?}", r.stats));
            if let Some(d) = r.diff {
                let n = d.rows(false);
                m.insert("diff".into(), (0..n).map(|i| format!("{:?}\n", d.row(i, false).unwrap())).collect());
                let n = d.rows(true);
                m.insert("diff inline".into(), (0..n).map(|i| format!("{:?}\n", d.row(i, true).unwrap())).collect());
            }
            Ok(m)
        }
        Err(e) => Err(e.to_string()),
    }
}

const RANDOM: &[&str] = &["scramble-words", "shuffle-line-parts", "random-lines"];

fn is_random(t: &Tool, o: &Map<String, Value>) -> bool {
    let is = |k: &str, v: &str| o.get(k).and_then(|x| x.as_str()) == Some(v);
    t.inputs.1 == 0
        || RANDOM.contains(&t.id)
        || is("style", "random")
        || is("by", "random")
        || is("order", "random")
        || is("order", "shuffle")
        || (t.id == "encrypt-text" && !is("method", "tea") && !is("direction", "decode"))
}

#[test]
fn same_result_for_any_block_size() {
    const N: usize = 6;
    std::thread::scope(|s| {
        let all: Vec<_> = (0..N).map(|k| s.spawn(move || share(k, N))).collect();
        let bad: usize = all.into_iter().map(|h| h.join().unwrap()).sum();
        assert_eq!(bad, 0, "tools depend on the block size");
    });
}

fn share(k: usize, n: usize) -> usize {
    let texts = corpus();
    let mut bad: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let only = std::env::var("TOOL").ok();
    let mut runs = 0;
    for t in tools::catalog().iter().skip(k).step_by(n).filter(|t| only.as_ref().is_none_or(|o| o == t.id)) {
        for o in variants(t) {
            let inputs: Vec<Vec<usize>> = match t.inputs {
                (0, _) => vec![vec![]],
                (1, _) => (0..texts.len()).map(|i| vec![i]).collect(),
                _ => (0..texts.len()).map(|i| vec![i, (i + 1) % texts.len(), (i * 7 + 3) % texts.len()]).map(|v| v[..(t.inputs.1 as usize).min(3)].to_vec()).collect(),
            };
            for idx in inputs {
                let small = |i: usize| match t.id {
                    // These make far more text than they get.
                    "permutations" => "a\nbé\nc\nd\ne\n",
                    "combinations" => "a\nbé\nc\nd\n",
                    "line-combinations" => ["a\nb\n", "1\n2\n3", "x\ny\nz\nw\n"][i % 3],
                    _ => &texts[i].1,
                };
                let input: Vec<Tree> = idx.iter().map(|i| Tree::from_bytes(small(*i).as_bytes().to_vec())).collect();
                let whole = run(&ctx(0, 0), t, &o, &input);
                if is_random(t, &o) {
                    // Only the shape can be compared.
                    for (b, g) in [(64, 64), (50, 150)] {
                        let r = run(&ctx(b, g), t, &o, &input);
                        assert_eq!(whole.is_ok(), r.is_ok(), "{} {o:?}: {whole:?} {r:?}", t.id);
                    }
                    continue;
                }
                // Words longer than a block (64 KB or more in real life) may be cut in these tools.
                let words = matches!(t.id, "descramble-words" | "restore-vowels" | "word-frequency" | "remove-duplicate-words");
                if words && idx.iter().any(|i| texts[*i].0.starts_with("endless")) {
                    continue;
                }
                let sizes = if words { [(250, 250), (260, 900), (400, 400), (300, 100_000)] } else { [(64, 64), (50, 150), (40, 40), (300, 100_000)] };
                for (b, g) in sizes {
                    runs += 1;
                    let r = run(&ctx(b, g), t, &o, &input);
                    if r != whole {
                        let names: Vec<_> = idx.iter().map(|i| texts[*i].0).collect();
                        let why = match (&whole, &r) {
                            (Ok(a), Ok(b)) => a
                                .iter()
                                .find(|(k, v)| b.get(*k) != Some(v))
                                .map(|(k, v)| {
                                    let w = b.get(k).cloned().unwrap_or_default();
                                    let i = v.bytes().zip(w.bytes()).take_while(|(a, b)| a == b).count();
                                    let cut = |s: &str| {
                                        String::from_utf8_lossy(&s.as_bytes()[i.saturating_sub(30).min(s.len())..(i + 50).min(s.len())]).into_owned()
                                    };
                                    format!("{k} differs at {i}:\n      whole {:?}\n      small {:?}", cut(v), cut(&w))
                                })
                                .unwrap_or_default(),
                            _ => format!("{whole:?} / {r:?}").chars().take(300).collect(),
                        };
                        bad.entry(t.id.into()).or_default().push(format!("{} on {names:?} block {b} giant {g}: {why}", Value::Object(o.clone())));
                    }
                }
            }
        }
    }
    for (t, v) in &bad {
        println!("{t}: {} differences", v.len());
        for x in v.iter().take(4) {
            println!("   {x}");
        }
    }
    println!("{runs} runs");
    bad.len()
}

#[test]
fn catalogue_is_sound() {
    let mut ids = std::collections::HashSet::new();
    for t in tools::catalog() {
        assert!(ids.insert(t.id), "{} is there twice", t.id);
        let mut keys = std::collections::HashSet::new();
        for o in &t.options {
            assert!(keys.insert(o.key), "{}: {} is there twice", t.id, o.key);
            if let Some((k, _)) = &o.show_if {
                assert!(t.options.iter().any(|x| x.key == *k), "{}: {} depends on {k}", t.id, o.key);
            }
        }
    }
    println!("{} tools", ids.len());
}

/// Words that are the same but for capitals or leading zeros come out in one order every time.
#[test]
fn frequency_is_the_same_every_time() {
    let mut s = String::new();
    for i in 0..400 {
        s.push_str(&format!("word{i} Word{i} WORD{i} {i} 0{i}\n"));
    }
    let t = [Tree::from_bytes(s.into_bytes())];
    let tool = tools::find("word-frequency").unwrap();
    for sort in ["count", "word"] {
        let o = json!({"case": true, "sort": sort}).as_object().unwrap().clone();
        let first = run(&Ctx::with(16 << 20, 1), tool, &o, &t).unwrap();
        for i in 0..40 {
            let mut c = Ctx::with(16 << 20, 1 + (i % 8) as usize);
            c.block = 100 + 37 * i;
            assert_eq!(first, run(&c, tool, &o, &t).unwrap(), "{sort} {i}");
        }
    }
}
