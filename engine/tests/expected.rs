//! What each tool should give, written out by hand.

use serde_json::{json, Value};
use textools_engine::{tools, Ctx, Tree};

fn run(id: &str, o: Value, t: &[&str]) -> tools::Output {
    let c = Ctx::with(64 << 20, 4);
    let t: Vec<Tree> = t.iter().map(|s| Tree::from_bytes(s.as_bytes().to_vec())).collect();
    tools::run(&c, id, &o, &t).unwrap_or_else(|e| panic!("{id} {o}: {e}"))
}
fn text(o: &tools::Output, i: usize) -> String {
    String::from_utf8(o.texts[i].1.to_vec().unwrap()).unwrap()
}

#[test]
fn one_text() {
    let mut bad = Vec::new();
    let mut n = 0;
    let mut is = |id: &str, o: Value, from: &str, want: &str| {
        n += 1;
        let got = text(&run(id, o.clone(), &[from]), 0);
        if got != want {
            bad.push(format!("{id} {o}\n   from {from:?}\n   got  {got:?}\n   want {want:?}"));
        }
    };
    // Lines
    is("sort-lines", json!({}), "pear\nApple\nfig\n", "Apple\nfig\npear\n");
    is("sort-lines", json!({"case": true}), "pear\nApple\nfig\nZoo", "Apple\nZoo\nfig\npear");
    is("sort-lines", json!({"order": "natural"}), "a10\na9\na1\n", "a1\na9\na10\n");
    is("sort-lines", json!({"order": "number"}), "10\n9\n-2\n1.5\nx\n", "-2\n1.5\n9\n10\nx\n");
    is("sort-lines", json!({"order": "length-desc"}), "a\nccc\nbb", "ccc\nbb\na");
    is("sort-lines", json!({"order": "reverse"}), "a\nb\nc", "c\nb\na");
    is("sort-lines", json!({"unique": true}), "b\nB\na\nb\n", "a\nb\n");
    is("sort-lines", json!({"delimiter": ",", "column": 2}), "x,c\ny,a\nz,b\n", "y,a\nz,b\nx,c\n");
    is("reverse-list", json!({}), "1\n2\n3", "3\n2\n1");
    is("reverse-list", json!({}), "1\r\n2\r\n", "2\r\n1\r\n");
    is("remove-duplicate-lines", json!({}), "a\nb\na\nA\n", "a\nb\nA\n");
    is("remove-duplicate-lines", json!({}), "a\nb\na", "a\nb");
    is("remove-duplicate-lines", json!({"case": false}), "a\nb\nA\n", "a\nb\n");
    is("remove-duplicate-lines", json!({"trim": true, "remove_empty": true}), " a\n\na \n\nb", "a\nb");
    is("remove-empty-lines", json!({}), "a\n\n \t\nb\n\n", "a\nb\n");
    is("remove-empty-lines", json!({"whitespace": false}), "a\n\n \nb", "a\n \nb");
    is("remove-lines-containing", json!({"terms": "foo\nbar"}), "a foo\nok\nBAR\n", "ok\n");
    is("remove-lines-containing", json!({"terms": "foo\nbar", "combine": "all"}), "foo\nfoo bar\n", "foo\n");
    is("remove-lines-containing", json!({"terms": "^\\d+$", "regex": true, "action": "keep"}), "1\nx1\n22\n", "1\n22\n");
    is("remove-lines-containing", json!({"terms": "a.c"}), "abc\na.c\n", "abc\n");
    is("add-prefix-suffix", json!({"prefix": "<", "suffix": ">"}), "a\n\nb", "<a>\n\n<b>");
    is("add-prefix-suffix", json!({"prefix": "<", "suffix": ">", "skip_empty": false}), "a\n\nb\n", "<a>\n<>\n<b>\n");
    is("add-prefix-suffix", json!({"suffix": "\\t;"}), "a\r\nb", "a\t;\r\nb\t;");
    is("number-lines", json!({}), "a\nb\n", "1. a\n2. b\n");
    is("number-lines", json!({"start": "9", "pad": true, "suffix": ") "}), "a\nb\n", "09) a\n10) b\n");
    is("number-lines", json!({"style": "roman", "start": "4", "upper": false}), "a\nb", "iv. a\nv. b");
    is("number-lines", json!({"style": "letters", "start": "Z", "suffix": " "}), "a\nb", "Z a\nAA b");
    is("number-lines", json!({"side": "right", "prefix": " #", "suffix": ""}), "a\nb", "a #1\nb #2");
    // Clean up
    is("remove-extra-spaces", json!({}), "  a   b  \n\n c\u{a0}\u{2003}d ", "a b\n\nc d");
    is("remove-extra-spaces", json!({"inside": "none"}), " a  b \n", "ab\n");
    is("remove-extra-spaces", json!({"inside": "keep", "leading": false}), " a  b \n", " a  b\n");
    is("add-spaces", json!({"every": 2}), "abcde", "ab cd e");
    is("add-spaces", json!({"every": 0, "after": ","}), "a,b,c", "a, b, c");
    is("remove-accents", json!({}), "Crème brûlée, Ångström, naïve ñ", "Creme brulee, Angstrom, naive n");
    is("remove-characters", json!({"list": "abc"}), "aXbYc", "XY");
    is("remove-characters", json!({"kind": "digits"}), "a1b22", "ab");
    is("remove-characters", json!({"kind": "letters"}), "a1é2\n", "1é2\n");
    is("remove-characters", json!({"kind": "non-alnum"}), "a-b c_1!\n", "ab c1\n");
    is("remove-punctuation", json!({}), "Hello, world! It’s “ok”.", "Hello world Its ok");
    is("remove-vowels", json!({}), "Hello World", "Hll Wrld");
    is("restore-vowels", json!({}), "hll wrld", "hall world");
    is("remove-emojis", json!({}), "a😀b👨‍👩‍👧c 1 ©", "abc 1 ©");
    is("strip-html", json!({}), "<p>Hi <b>you</b></p>", "Hi you");
    is("strip-html", json!({"decode": true}), "<p>a &amp; b</p>", "a & b");
    is("add-commas", json!({}), "1234567 and 1234.5678 and 999", "1,234,567 and 1,234.5678 and 999");
    is("add-commas", json!({"style": "period"}), "1234567,89", "1.234.567,89");
    is("smart-quotes", json!({}), "“a” ‘b’ it’s", "\"a\" 'b' it's");
    is("smart-quotes", json!({"to": "smart"}), "\"a\" 'b' it's", "“a” ‘b’ it’s");
    is("tabs-to-spaces", json!({}), "\ta\tb", "    a    b");
    is("tabs-to-spaces", json!({"leading": true, "width": 2}), "\t\ta\tb", "    a\tb");
    is("spaces-to-tabs", json!({}), "        a", "\t\ta");
    is("line-endings", json!({"to": "dos"}), "a\nb\r\nc", "a\r\nb\r\nc");
    is("line-endings", json!({}), "a\r\nb\rc\n", "a\nb\nc\n");
    is("line-endings", json!({"to": "mac"}), "a\r\nb\n", "a\rb\r");
    // Words
    is("find-replace", json!({"find": "cat", "replace": "dog"}), "Cat scat cat", "dog sdog dog");
    is("find-replace", json!({"find": "cat", "replace": "dog", "word": true, "case": true}), "Cat scat cat", "Cat scat dog");
    is("find-replace", json!({"find": "a.c", "replace": "$1", "all": false}), "abc a.c a.c", "abc $1 a.c");
    is("find-replace", json!({"find": "(\\w+)@(\\w+)", "replace": "$2 at $1", "regex": true}), "me@here", "here at me");
    is("find-replace", json!({"find": "a\nb", "replace": "x"}), "1a\nb2", "1x2");
    is("find-replace", json!({"find": "\\n", "replace": ", ", "regex": true}), "a\nb\nc", "a, b, c");
    is("find-replace", json!({"find": "^", "replace": "> ", "regex": true}), "a\nb", "> a\n> b");
    is("find-replace", json!({"find": "x*", "replace": "-", "regex": true}), "axb", "-a-b-");
    is("convert-case", json!({}), "straße é", "STRASSE É");
    is("convert-case", json!({"style": "lower"}), "ÀB C", "àb c");
    is("convert-case", json!({"style": "sentence"}), "HELLO THERE. HOW ARE YOU? FINE", "Hello there. How are you? Fine");
    is("convert-case", json!({"style": "title"}), "the lord of the rings", "The Lord of the Rings");
    is("convert-case", json!({"style": "title"}), "what is it for", "What Is It For");
    is("convert-case", json!({"style": "words"}), "hello wORLD, it's me", "Hello World, It's Me");
    is("convert-case", json!({"style": "invert"}), "Hello", "hELLO");
    is("convert-case", json!({"style": "snake"}), "Hello World fooBar\n", "hello_world_foo_bar\n");
    is("convert-case", json!({"style": "kebab"}), "Hello World", "hello-world");
    is("convert-case", json!({"style": "camel"}), "hello big world", "helloBigWorld");
    is("convert-case", json!({"style": "studly"}), "hello big world", "HelloBigWorld");
    is("reverse-letters", json!({}), "abc\ndéf", "cba\nféd");
    is("reverse-letters", json!({"scope": "all"}), "abc\nde", "ed\ncba");
    is("reverse-words", json!({}), "one two three\na b", "three two one\nb a");
    is("reverse-word-letters", json!({}), "abc def\n", "cba fed\n");
    is("remove-duplicate-words", json!({}), "the cat the dog Cat\nthe", "the cat dog\nthe");
    is("remove-duplicate-words", json!({"scope": "all"}), "a b a\nb c", "a b\nc");
    is("descramble-words", json!({}), "ehllo", "hello");
    is("word-frequency", json!({}), "b a B c a b", "Word\tCount\tShare\nb\t3\t50.00%\na\t2\t33.33%\nc\t1\t16.67%\n");
    // Columns
    is("split-text", json!({"mode": "lines"}), "a,b,c", "a\nb\nc");
    is("extract-column", json!({"column": 2}), "a,b,c\n1,2,3\n", "b\n2\n");
    is("extract-column", json!({"column": 2, "quotes": true}), "a,\"b,x\",c\n", "b,x\n");
    is("swap-columns", json!({}), "a,b,c\n1,2,3", "b,a,c\n2,1,3");
    is("repeat-text", json!({"times": 3, "between": "-"}), "ab", "ab-ab-ab");
    is("repeat-text", json!({"times": 2, "rows": 2}), "ab", "abab\nabab");
    is("combinations", json!({"size": 2, "kind": "combinations"}), "a\nb\nc", "a b\na c\nb c\n");
    is("combinations", json!({"size": 2}), "a\nb", "a a\na b\nb a\nb b\n");
    is("combinations", json!({"size": 2, "kind": "multisets"}), "a\nb", "a a\na b\nb b\n");
    is("combinations", json!({"size": 2, "kind": "arrangements"}), "a\nb\nc", "a b\na c\nb a\nb c\nc a\nc b\n");
    is("permutations", json!({"delimiter": ""}), "a\nb\nc", "abc\nacb\nbac\nbca\ncab\ncba\n");
    // Layout
    is("add-line-breaks", json!({}), "a, b, c", "a, \nb, \nc");
    is("add-line-breaks", json!({"place": "instead"}), "a, b, c", "a\nb\nc");
    is("add-line-breaks", json!({"mode": "every", "every": 3}), "abcdefgh", "abc\ndef\ngh");
    is("remove-line-breaks", json!({}), "a\nb\r\nc", "abc");
    is("remove-line-breaks", json!({"mode": "replace"}), "a\nb\nc", "a b c");
    is("remove-line-breaks", json!({"mode": "paragraphs"}), "a\nb\n\nc\nd", "a b\n\nc d");
    is("word-wrap", json!({"width": 10}), "the quick brown fox", "the quick\nbrown fox");
    is("word-wrap", json!({"width": 4}), "abcdefghij", "abcd\nefgh\nij");
    is("justify-text", json!({"width": 11}), "aa bb cc dd ee", "aa bb cc dd\nee");
    is("justify-text", json!({"width": 9}), "aa bb cc dd", "aa  bb cc\ndd");
    is("center-text", json!({"width": 7, "fill": "-"}), "abc\n", "--abc--\n");
    is("pad-text", json!({"width": 5, "fill": "0"}), "42\n123456\n", "00042\n123456\n");
    is("pad-text", json!({"width": 5, "side": "right", "fill": "."}), "42", "42...");
    // Letter styles
    is("bold-text", json!({}), "Ab1", "𝗔𝗯𝟭");
    is("normalize-unicode", json!({}), "𝗔𝗯𝟭", "Ab1");
    is("upside-down-text", json!({}), "abc", "ɔqɐ");
    is("rot13", json!({}), "Hello 123", "Uryyb 123");
    is("rot13", json!({"shift": 3, "digits": true}), "xyz 789", "abc 012");
    // Codes
    is("html-encode", json!({}), "<é> & \"€\"", "&lt;&eacute;&gt; &amp; &quot;&euro;&quot;");
    is("html-encode", json!({"direction": "decode"}), "&lt;&eacute;&#8364;&#x41;&amp;amp;&nope;", "<é€A&amp;&nope;");
    is("html-escape", json!({}), "<a href=\"x\">&é", "&lt;a href=\"x\"&gt;&amp;é");
    is("html-escape", json!({"quotes": true}), "\"it's\"", "&quot;it&#39;s&quot;");
    is("html-escape", json!({"direction": "decode"}), "&lt;a&gt; &amp;", "<a> &");
    is("url-encode", json!({}), "a b&c=é/~", "a%20b%26c%3D%C3%A9%2F~");
    is("url-encode", json!({"plus": true}), "a b", "a+b");
    is("url-encode", json!({"part": "whole"}), "http://x.y/a b?q=é&r=1", "http://x.y/a%20b?q=%C3%A9&r=1");
    is("url-encode", json!({"direction": "decode"}), "a%20b%26%C3%A9%zz", "a b&é%zz");
    is("character-codes", json!({}), "Aé", "&#65;&#233;");
    is("character-codes", json!({"format": "html-hex"}), "é😀", "&#xe9;&#x1f600;");
    is("character-codes", json!({"format": "utf16-hex"}), "A😀", "0x00410xd83d0xde00");
    is("character-codes", json!({"format": "utf16-hex", "direction": "decode"}), "\\u0041\\uD83D\\uDE00!", "A😀!");
    is("binary-code", json!({}), "Hi", "01001000 01101001");
    is("binary-code", json!({"direction": "decode"}), "01001000 01101001", "Hi");
    is("binary-code", json!({"direction": "decode"}), "0100100001101001", "Hi");
    // Finding things
    is("extract-emails", json!({}), "Me@X.org, <you@y.co.uk>; me@x.org.", "me@x.org\nyou@y.co.uk\n");
    is("extract-urls", json!({}), "see https://a.b/c?d=1. And (www.x.org/y) http://a.b", "https://a.b/c?d=1\nwww.x.org/y\nhttp://a.b\n");
    is("convert-timestamps", json!({"format": "iso"}), "0\n86400", "1970-01-01 00:00:00\n1970-01-02 00:00:00");
    is("convert-timestamps", json!({"to": "unix"}), "1970-01-02 00:00:00\n2000-01-01", "86400\n946684800");
    println!("{n} cases");
    assert!(bad.is_empty(), "{} wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn several_texts() {
    let m = |id: &str, o: Value, t: &[&str]| text(&run(id, o, t), 0);
    assert_eq!(m("merge-lines", json!({"delimiter": ","}), &["a\nb\n", "1\n2\n3\n"]), "a,1\nb,2\n,3\n");
    assert_eq!(m("line-combinations", json!({"delimiter": "-"}), &["a\nb", "1\n2"]), "a-1\na-2\nb-1\nb-2\n");
    let o = run("compare-lists", json!({}), &["a\nb\nc", "b\nd"]);
    let all: Vec<(String, String)> = (0..o.texts.len()).map(|i| (o.texts[i].0.clone(), text(&o, i).trim_end().to_string())).collect();
    println!("{all:?} {:?}", o.stats);
    assert!(all.iter().any(|t| t.1 == "a\nc") && all.iter().any(|t| t.1 == "d") && all.iter().any(|t| t.1 == "b"), "{all:?}");
    let o = run("compare-texts", json!({"patch": true}), &["a\nb\nc\n", "a\nx\nc\n"]);
    assert_eq!(text(&o, 0), "--- old\n+++ new\n@@ -1,3 +1,3 @@\n a\n-b\n+x\n c\n");
}

#[test]
fn counting() {
    let s = "Hello there. It's me!\n\nBye, now\n";
    let o = run("count-text", json!({"custom": "e"}), &[s]);
    println!("{:?}", o.stats);
    let g = |k: &str| o.stats.iter().find(|x| x.0.to_lowercase().contains(k)).map(|x| x.1.clone()).unwrap_or_default();
    assert_eq!((g("words"), g("sentences"), g("lines"), g("paragraphs")), ("6".into(), "3".into(), "3".into(), "2".into()));
}

#[test]
fn secrets_come_back() {
    for method in ["strong", "tea"] {
        let e = run("encrypt-text", json!({"password": "pä ss", "method": method}), &["héllo\nworld"]);
        let e = text(&e, 0);
        assert!(!e.contains("world"));
        let d = run("encrypt-text", json!({"password": "pä ss", "method": method, "direction": "decode"}), &[&e]);
        assert_eq!(text(&d, 0), "héllo\nworld");
        let c = Ctx::with(64 << 20, 4);
        let wrong = tools::run(&c, "encrypt-text", &json!({"password": "x", "method": method, "direction": "decode"}), &[Tree::from_bytes(e.into_bytes())]);
        assert!(method == "tea" || wrong.is_err());
    }
}

#[test]
fn generated() {
    let g = |id: &str, o: Value| text(&run(id, o, &[]), 0);
    assert_eq!(g("number-list", json!({"to": 5, "step": 2})), "1\n3\n5\n");
    assert_eq!(g("number-list", json!({"to": 10, "from": 8, "pad": true, "order": "reverse", "join": " "})), "10 09 08");
    let v: Vec<i64> = g("random-numbers", json!({"count": 100, "sort": true})).lines().map(|l| l.parse().unwrap()).collect();
    assert_eq!(v, (1..=100).collect::<Vec<_>>());
    let p = g("password", json!({"count": 50, "length": 20}));
    for l in p.lines() {
        assert_eq!(l.chars().count(), 20);
        assert!(l.chars().any(|c| c.is_ascii_digit()) && l.chars().any(|c| c.is_ascii_uppercase()) && l.chars().any(|c| c.is_ascii_lowercase()));
    }
    assert_eq!(p.lines().collect::<std::collections::HashSet<_>>().len(), 50);
    assert!(g("random-emails", json!({})).lines().all(|l| l.ends_with("@example.com")));
    assert_eq!(g("random-words", json!({"count": 7})).split(", ").count(), 7);
    assert_eq!(g("filler-text", json!({"count": 3})).split("\n\n").count(), 3);
    assert!(g("filler-text", json!({})).ends_with(".\n"));
    assert_eq!(g("usernames", json!({"start": "ab"})).lines().filter(|l| l.starts_with("ab")).count(), 20);
    let s = g("random-strings", json!({"length": 30, "count": 3, "lower": false}));
    assert!(s.lines().count() == 3 && s.lines().all(|l| l.len() == 30 && l.bytes().all(|c| c.is_ascii_uppercase())), "{s}");
}
