//! Tools that make text from nothing.

use super::lines::sort_by;
use super::util::*;
use super::*;
use crate::order::By;
use crate::pipe::*;
use rand::rngs::StdRng;
use rand::seq::{IndexedRandom, SliceRandom};
use rand::{Rng, SeedableRng};
use std::sync::OnceLock;

pub fn tools() -> Vec<Tool> {
    const C: &str = "Generate";
    const MANY: i64 = 1_000_000_000_000;
    let make = |id, name, summary, run, also, mut o: Vec<Opt>, sep: Option<&str>| {
        if let Some(d) = sep {
            let mut s = separator_opts();
            s[0].default = json!(d);
            o.extend(s);
        }
        tool(id, name, C, summary, run).also(also).inputs(0, 0, &[]).button("Generate").fresh().opts(o)
    };
    let how_many = |d| int("count", "How many", d, 1, MANY);
    vec![
        make("number-list", "Number list", "Count from one number to another.", number_list,
            "generate list of numbers sequence count range", vec![
                int("from", "From", 1, i64::MIN / 4, i64::MAX / 4),
                int("to", "To", 100, i64::MIN / 4, i64::MAX / 4),
                int("step", "Step", 1, 1, i64::MAX / 4),
                choice("order", "Order", &[("up", "In order"), ("reverse", "Reversed"), ("random", "Random")]),
                check("pad", "Pad with zeros (001 … 100)", false),
                text("prefix", "Before each number", ""),
                text("suffix", "After each number", ""),
                text("join", "Between the numbers", "\\n"),
            ], None),
        make("random-numbers", "Random numbers", "Random whole numbers from a range.", random_numbers,
            "random number generator lottery dice", vec![
                how_many(10),
                int("min", "From", 1, i64::MIN / 4, i64::MAX / 4),
                int("max", "To", 100, i64::MIN / 4, i64::MAX / 4),
                check("distinct", "No repeats", true),
                check("sort", "Sort", false),
                check("pad", "Pad with zeros", false),
                text("prefix", "Before each number", ""),
                text("suffix", "After each number", ""),
            ], Some("line")),
        make("random-strings", "Random strings", "Strings of random characters, or of your own pieces.", random_strings,
            "random string generator characters letters token", vec![
                how_many(5),
                int("length", "Length", 12, 1, 1_000_000),
                check("upper", "Capital letters", true),
                check("lower", "Small letters", true),
                check("digits", "Digits", false),
                check("symbols", "Symbols", false),
                area("objects", "Or use these pieces, one per line", "").help("Each string is then made of this many pieces."),
                text("between", "Between the pieces", ""),
                text("prefix", "Before each string", ""),
                text("suffix", "After each string", ""),
            ], Some("line")),
        make("random-words", "Random words", "Common English words picked at random.", random_words,
            "random word generator nouns verbs adjectives", vec![
                how_many(10),
                choice("kind", "Kind", &[("any", "Any"), ("nouns", "Nouns"), ("verbs", "Verbs"), ("adjectives", "Adjectives")]),
            ], Some("comma-space")),
        make("password", "Strong passwords", "Random passwords with every kind of character.", passwords,
            "strong password generator secure random", vec![
                how_many(1),
                int("length", "Length", 16, 4, 10_000),
                check("symbols", "Use symbols", true),
                check("clear", "Leave out characters that look alike (l 1 I O 0)", false),
            ], Some("line")),
        make("pronounceable-password", "Pronounceable passwords", "Passwords that can be said out loud and remembered.", speakable,
            "pronounceable password generator easy to remember", vec![
                how_many(10),
                int("length", "Length", 10, 6, 200),
            ], Some("line")),
        make("filler-text", "Filler text", "Lorem ipsum for layouts and tests.", filler_text,
            "lorem ipsum dummy placeholder text paragraphs", vec![
                int("count", "Paragraphs", 4, 1, MANY),
                check("classic", "Start with \"Lorem ipsum dolor sit amet\"", true),
                check("html", "Put paragraphs in <p> tags", false),
            ], None),
        make("random-emails", "Random email addresses", "Made-up addresses for tests and examples.", random_emails,
            "random email generator fake test addresses", vec![
                how_many(10),
                choice("kind", "Names", &[("pronounceable", "Pronounceable"), ("unique", "Random letters"), ("names", "First and last names")]),
                choice("domain", "Domain", &[
                    ("example.com", "example.com (never a real address)"), ("gmail.com", "gmail.com"), ("yahoo.com", "yahoo.com"),
                    ("outlook.com", "outlook.com"), ("aol.com", "aol.com"), ("protonmail.com", "protonmail.com"), ("random", "Random"), ("custom", "Custom"),
                ]),
                text("custom_domain", "Your domain", "mail.example").when("domain", &["custom"]),
            ], Some("line")),
        make("usernames", "Usernames", "Ideas for usernames.", usernames,
            "unique username generator nickname handle", vec![
                how_many(20),
                choice("kind", "Kind", &[("unique", "Made-up words"), ("compound", "Your word with another")]),
                text("start", "Starts with", "").when("kind", &["unique"]),
                int("length", "Length", 6, 2, 100).when("kind", &["unique"]),
                text("word", "Your word", "sky").when("kind", &["compound"]),
                choice("with", "Combine with", &[("nouns", "Nouns"), ("verbs", "Verbs"), ("adjectives", "Adjectives")]).when("kind", &["compound"]),
            ], Some("line")),
    ]
}

/// Write `count` items made by `one` with a separator between them.
fn each(
    ctx: &Ctx,
    count: u64,
    size: u64,
    sep: &[u8],
    one: impl Fn(&mut StdRng, u64, &mut Vec<u8>) + Sync,
) -> Result<Tree> {
    let size = size + sep.len() as u64;
    let total = size as u128 * count as u128;
    check_space(ctx, total)?;
    let per = (ctx.block / size.max(1)).max(1);
    let chunks = count.div_ceil(per);
    ctx.phase("Generating", chunks);
    generate(
        ctx,
        chunks,
        total as u64,
        |i, v| {
            let mut r = StdRng::from_os_rng();
            for j in i * per..((i + 1) * per).min(count) {
                if j > 0 {
                    v.extend_from_slice(sep);
                }
                one(&mut r, j, v);
            }
            Ok(())
        },
        if sep.ends_with(b"\n") && count > 1 { sep } else { b"" },
    )
}

/// All numbers below `n` in a random order, computed on the spot instead of kept in memory.
struct Shuffle {
    n: u64,
    bits: u32,
    keys: [u64; 6],
}
impl Shuffle {
    fn new(n: u64) -> Self {
        let bits = (64 - n.saturating_sub(1).leading_zeros()).div_ceil(2).max(1);
        Shuffle { n, bits, keys: rand::rng().random() }
    }
    fn at(&self, i: u64) -> u64 {
        let mask = (1u64 << self.bits) - 1;
        let mut x = i;
        loop {
            let (mut l, mut r) = (x >> self.bits, x & mask);
            for k in self.keys {
                let f = xxhash_rust::xxh3::xxh3_64_with_seed(&r.to_le_bytes(), k);
                (l, r) = (r, l ^ (f & mask));
            }
            x = l << self.bits | r;
            // The scrambling works on a power of two; numbers outside go round again.
            if x < self.n {
                return x;
            }
        }
    }
}

fn put_number(x: i64, width: usize, v: &mut Vec<u8>) {
    use std::io::Write;
    let _ = if width > 0 { write!(v, "{x:0width$}") } else { write!(v, "{x}") };
}
fn digits(a: i64, b: i64, pad: bool) -> usize {
    if pad { a.to_string().len().max(b.to_string().len()) } else { 0 }
}

fn number_list(ctx: &Ctx, o: &Opts, _: &[Tree]) -> Result<Output> {
    let (a, b, step) = (o.int("from"), o.int("to"), o.int("step"));
    let n = (a.abs_diff(b) / step as u64) + 1;
    let dir = if b < a { -step } else { step };
    let width = digits(a, b, o.bool("pad"));
    let (pre, suf, order) = (o.text("prefix"), o.text("suffix"), o.str("order"));
    let sh = Shuffle::new(n);
    let size = a.to_string().len().max(b.to_string().len()) + pre.len() + suf.len();
    let r = each(ctx, n, size as u64, &o.text("join"), |_, i, v| {
        let k = match order {
            "reverse" => n - 1 - i,
            "random" => sh.at(i),
            _ => i,
        };
        v.extend_from_slice(&pre);
        put_number(a + k as i64 * dir, width, v);
        v.extend_from_slice(&suf);
    })?;
    Ok(Output::msg(r, plural(n, "number", "numbers")))
}

fn random_numbers(ctx: &Ctx, o: &Opts, _: &[Tree]) -> Result<Output> {
    let (a, b, n) = (o.int("min"), o.int("max"), o.int("count") as u64);
    if a > b {
        return Err(Error::Msg("The first number must be smaller than the second.".into()));
    }
    let range = a.abs_diff(b) + 1;
    let distinct = o.bool("distinct");
    if distinct && n > range {
        return Err(Error::Msg(format!(
            "There are only {} different numbers from {a} to {b}. Ask for fewer or allow repeats.",
            group(range)
        )));
    }
    let width = digits(a, b, o.bool("pad"));
    let sh = Shuffle::new(range);
    let (pre, suf, sep) = (o.text("prefix"), o.text("suffix"), separator(o));
    let size = a.to_string().len().max(b.to_string().len()) as u64;
    let pick = |r: &mut StdRng, i: u64| if distinct { a + sh.at(i) as i64 } else { r.random_range(a..=b) };
    let r = if o.bool("sort") {
        let raw = each(ctx, n, size, b"\n", |r, i, v| put_number(pick(r, i), 0, v))?;
        let s = sort_by(ctx, &raw, By::Number, false)?;
        ctx.phase("Writing", s.len());
        let len = s.len();
        transform_lines(ctx, &s, |b, o| {
            let v = o.raw();
            for (x, c, _) in lines(b.data) {
                if b.off + x as u64 > 0 {
                    v.extend_from_slice(&sep);
                }
                v.extend_from_slice(&pre);
                put_number(std::str::from_utf8(&b.data[x..c]).ok().and_then(|s| s.parse().ok()).unwrap_or(0), width, v);
                v.extend_from_slice(&suf);
            }
            if b.off + b.data.len() as u64 == len && sep.ends_with(b"\n") && n > 1 {
                v.extend_from_slice(&sep);
            }
            Ok(())
        }, |_, _, _, _| Err(Error::Msg("A number was too long.".into())))?
    } else {
        each(ctx, n, size + (pre.len() + suf.len()) as u64, &sep, |r, i, v| {
            v.extend_from_slice(&pre);
            put_number(pick(r, i), width, v);
            v.extend_from_slice(&suf);
        })?
    };
    Ok(Output::msg(r, plural(n, "number", "numbers")))
}

const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!#$%&()*+,-./:;<=>?@[]^_{|}~";

fn random_strings(ctx: &Ctx, o: &Opts, _: &[Tree]) -> Result<Output> {
    let mut set: Vec<String> = o.lines("objects").iter().map(|s| s.to_string()).collect();
    if set.is_empty() {
        for (k, s) in [("upper", UPPER), ("lower", LOWER), ("digits", DIGITS), ("symbols", SYMBOLS)] {
            if o.bool(k) {
                set.extend(s.chars().map(String::from));
            }
        }
    }
    if set.is_empty() {
        return Err(Error::Msg("Choose at least one kind of character.".into()));
    }
    let (n, len) = (o.int("count") as u64, o.int("length") as usize);
    let (between, pre, suf) = (o.text("between"), o.text("prefix"), o.text("suffix"));
    let avg = set.iter().map(|s| s.len()).sum::<usize>().div_ceil(set.len()) + between.len();
    let r = each(ctx, n, (avg * len + pre.len() + suf.len()) as u64, &separator(o), |r, _, v| {
        v.extend_from_slice(&pre);
        for i in 0..len {
            if i > 0 {
                v.extend_from_slice(&between);
            }
            v.extend_from_slice(set[r.random_range(0..set.len())].as_bytes());
        }
        v.extend_from_slice(&suf);
    })?;
    Ok(Output::msg(r, plural(n, "string", "strings")))
}

fn words(kind: &str) -> &'static [&'static str] {
    static W: OnceLock<[Vec<&'static str>; 4]> = OnceLock::new();
    let w = W.get_or_init(|| {
        let n: Vec<_> = include_str!("../../data/nouns.txt").lines().collect();
        let v: Vec<_> = include_str!("../../data/verbs.txt").lines().collect();
        let a: Vec<_> = include_str!("../../data/adjectives.txt").lines().collect();
        let mut all = [&n[..], &v, &a].concat();
        all.sort_unstable();
        all.dedup();
        [all, n, v, a]
    });
    match kind {
        "nouns" => &w[1],
        "verbs" => &w[2],
        "adjectives" => &w[3],
        _ => &w[0],
    }
}

fn random_words(ctx: &Ctx, o: &Opts, _: &[Tree]) -> Result<Output> {
    let w = words(o.str("kind"));
    let n = o.int("count") as u64;
    let r = each(ctx, n, 8, &separator(o), |r, _, v| v.extend_from_slice(w.choose(r).unwrap().as_bytes()))?;
    Ok(Output::msg(r, plural(n, "word", "words")))
}

fn passwords(ctx: &Ctx, o: &Opts, _: &[Tree]) -> Result<Output> {
    let clear = |s: &str| -> Vec<u8> { s.bytes().filter(|c| !o.bool("clear") || !b"l1IO0|".contains(c)).collect() };
    let mut sets = vec![clear(LOWER), clear(UPPER), clear(DIGITS)];
    if o.bool("symbols") {
        sets.push(clear(SYMBOLS));
    }
    let all = sets.concat();
    let (n, len) = (o.int("count") as u64, o.int("length") as usize);
    let r = each(ctx, n, len as u64, &separator(o), |r, _, v| {
        // One of each kind first, then anything, then mixed.
        let mut p: Vec<u8> = sets.iter().map(|s| *s.choose(r).unwrap()).collect();
        while p.len() < len {
            p.push(*all.choose(r).unwrap());
        }
        p.truncate(len);
        p.shuffle(r);
        v.extend_from_slice(&p);
    })?;
    let bits = len as f64 * (all.len() as f64).log2();
    Ok(Output::msg(r, format!("{}, about {bits:.0} bits each", plural(n, "password", "passwords"))))
}

const CONSONANTS: &[&str] = &[
    "b", "c", "d", "f", "g", "h", "j", "k", "l", "m", "n", "p", "r", "s", "t", "v", "w", "z", "sh", "th", "ch", "br", "tr", "st",
];
const VOWELS: &[&str] = &["a", "e", "i", "o", "u", "a", "e", "i", "o", "u", "ee", "oo", "ie", "ai"];

/// `len` letters that can be read aloud, going on from `start`.
fn speak(r: &mut StdRng, start: &str, len: usize, v: &mut Vec<u8>) {
    let s = v.len();
    v.extend_from_slice(start.as_bytes());
    let last = start.chars().last().map(|c| c.to_ascii_lowercase());
    let mut vowel = match last {
        Some(c) => !"aeiouy".contains(c),
        None => r.random_bool(0.2),
    };
    while v.len() - s < len {
        let left = len - (v.len() - s);
        let set = if vowel { VOWELS } else { CONSONANTS };
        let x = set.choose(r).unwrap();
        if x.len() > left {
            continue;
        }
        v.extend_from_slice(x.as_bytes());
        vowel = !vowel;
    }
}

fn speakable(ctx: &Ctx, o: &Opts, _: &[Tree]) -> Result<Output> {
    let (n, len) = (o.int("count") as u64, o.int("length") as usize);
    let r = each(ctx, n, len as u64, &separator(o), |r, _, v| {
        let s = v.len();
        let nums = if len >= 9 { 2 } else { 1 };
        speak(r, "", len - nums - 1, v);
        // One capital, at the start of a syllable or anywhere.
        let c = s + r.random_range(0..len - nums - 1);
        v[c] = v[c].to_ascii_uppercase();
        let sign = *b"#?!@$%^&*-".choose(r).unwrap();
        let mut tail: Vec<u8> = (0..nums).map(|_| b'0' + r.random_range(0..10)).collect();
        if r.random() { tail.push(sign) } else { tail.insert(0, sign) }
        v.extend_from_slice(&tail);
    })?;
    Ok(Output::msg(r, plural(n, "password", "passwords")))
}

const LOREM: &str = "a ac accumsan ad adipiscing aenean aliquam aliquet amet ante aptent arcu at auctor augue bibendum blandit class commodo condimentum congue consectetur consequat conubia convallis cras cubilia curabitur cursus dapibus diam dictum dictumst dignissim dis dolor donec dui duis efficitur egestas eget eleifend elementum elit enim erat eros est et etiam eu euismod ex facilisi facilisis fames faucibus felis fermentum feugiat finibus fringilla fusce gravida habitant habitasse hac hendrerit himenaeos iaculis id imperdiet in inceptos integer interdum ipsum justo lacinia lacus laoreet lectus leo libero ligula litora lobortis lorem luctus maecenas magna magnis malesuada massa mattis mauris maximus metus mi molestie mollis montes morbi mus nam nascetur natoque nec neque netus nibh nisi nisl non nostra nulla nullam nunc odio orci ornare parturient pellentesque penatibus per pharetra phasellus placerat platea porta porttitor posuere potenti praesent pretium primis proin pulvinar purus quam quis quisque rhoncus ridiculus risus rutrum sagittis sapien scelerisque sed sem semper senectus sit sociosqu sodales sollicitudin suscipit suspendisse taciti tellus tempor tempus tincidunt torquent tortor tristique turpis ullamcorper ultrices ultricies urna ut varius vehicula vel velit venenatis vestibulum vitae vivamus viverra volutpat vulputate";

fn filler_text(ctx: &Ctx, o: &Opts, _: &[Tree]) -> Result<Output> {
    let w: Vec<&str> = LOREM.split(' ').collect();
    let (n, html, classic) = (o.int("count") as u64, o.bool("html"), o.bool("classic"));
    let r = each(ctx, n, 500, if html { b"\n" } else { b"\n\n" }, |r, i, v| {
        if html {
            v.extend_from_slice(b"<p>");
        }
        for s in 0..r.random_range(4..=8) {
            if s > 0 {
                v.push(b' ');
            }
            if i == 0 && s == 0 && classic {
                v.extend_from_slice(b"Lorem ipsum dolor sit amet, consectetur adipiscing elit.");
                continue;
            }
            let len = r.random_range(5..=16);
            let comma = if len > 7 { r.random_range(2..len - 2) } else { usize::MAX };
            let mut last = "";
            for k in 0..len {
                let x = loop {
                    let x = *w.choose(r).unwrap();
                    if x != last {
                        break x;
                    }
                };
                last = x;
                if k > 0 {
                    v.push(b' ');
                }
                let at = v.len();
                v.extend_from_slice(x.as_bytes());
                if k == 0 {
                    v[at] = v[at].to_ascii_uppercase();
                }
                if k == comma {
                    v.push(b',');
                }
            }
            v.push(b'.');
        }
        if html {
            v.extend_from_slice(b"</p>");
        }
    })?;
    let r = if html { r } else { r.slice(0, r.len() - 1) };
    Ok(Output::msg(r, plural(n, "paragraph", "paragraphs")))
}

const FIRST: &str = "james mary robert patricia john jennifer michael linda david elizabeth william barbara richard susan joseph jessica thomas sarah charles karen christopher lisa daniel nancy matthew betty anthony sandra mark margaret donald ashley steven kimberly andrew emily paul donna joshua michelle kenneth carol kevin amanda brian melissa george deborah timothy stephanie ronald dorothy jason rebecca edward sharon jeffrey laura ryan cynthia jacob amy gary kathleen nicholas angela eric shirley jonathan brenda stephen emma larry anna justin pamela scott nicole brandon samantha benjamin katherine samuel christine gregory helen alexander debra patrick rachel frank carolyn raymond janet jack maria dennis catherine jerry heather tyler diane aaron olivia jose julie adam joyce nathan victoria henry ruth zachary virginia douglas lauren peter kelly kyle christina noah joan ethan evelyn jeremy judith walter andrea christian hannah keith megan austin cheryl roger jacqueline terry martha sean madison gerald teresa carl gloria dylan sara harold janice jordan ann jesse kathryn bryan abigail lawrence sophia arthur frances gabriel jean bruce alice logan judy billy isabella joe julia alan grace juan amber elijah denise willie danielle albert marilyn wayne beverly randy charlotte mason natalie vincent theresa liam diana roy brittany bobby doris caleb kayla bradley alexis russell lori lucas marie";
const LAST: &str = "smith johnson williams brown jones garcia miller davis rodriguez martinez hernandez lopez gonzalez wilson anderson thomas taylor moore jackson martin lee perez thompson white harris sanchez clark ramirez lewis robinson walker young allen king wright scott torres nguyen hill flores green adams nelson baker hall rivera campbell mitchell carter roberts gomez phillips evans turner diaz parker cruz edwards collins reyes stewart morris morales murphy cook rogers gutierrez ortiz morgan cooper peterson bailey reed kelly howard ramos kim cox ward richardson watson brooks chavez wood james bennett gray mendoza ruiz hughes price alvarez castillo sanders patel myers long ross foster jimenez powell jenkins perry russell sullivan bell coleman butler henderson barnes gonzales fisher vasquez simmons romero jordan patterson alexander hamilton graham reynolds griffin wallace moreno west cole hayes bryant herrera gibson ellis tran medina aguilar stevens murray ford castro marshall owens harrison fernandez mcdonald woods washington kennedy wells vargas henry chen freeman webb tucker guzman burns crawford olson simpson porter hunter gordon mendez silva shaw snyder mason dixon munoz hunt hicks holmes palmer wagner black robertson boyd rose stone salazar fox warren mills meyer rice schmidt garza daniels ferguson nichols stephens soto weaver ryan gardner payne grant dunn kelley spencer hawkins";

fn random_emails(ctx: &Ctx, o: &Opts, _: &[Tree]) -> Result<Output> {
    const DOMAINS: &[&str] = &["gmail.com", "yahoo.com", "outlook.com", "aol.com", "protonmail.com", "hotmail.com", "icloud.com", "mail.com"];
    let (first, last): (Vec<_>, Vec<_>) = (FIRST.split(' ').collect(), LAST.split(' ').collect());
    let n = o.int("count") as u64;
    let kind = o.str("kind");
    let custom = o.str("custom_domain").trim().trim_start_matches('@').to_string();
    let domain = o.str("domain");
    if domain == "custom" && custom.is_empty() {
        return Err(Error::Msg("Enter your domain.".into()));
    }
    let r = each(ctx, n, 24, &separator(o), |r, _, v| {
        match kind {
            "names" => {
                v.extend_from_slice(first.choose(r).unwrap().as_bytes());
                v.extend_from_slice([&b"."[..], b"", b"_"].choose(r).unwrap());
                v.extend_from_slice(last.choose(r).unwrap().as_bytes());
                if r.random_bool(0.6) {
                    v.extend_from_slice(r.random_range(1..1000).to_string().as_bytes());
                }
            }
            k => {
                if k == "unique" {
                    v.extend((0..8).map(|_| r.random_range(b'a'..=b'z')));
                } else {
                    speak(r, "", 10, v);
                }
                v.extend_from_slice(format!("{:02}", r.random_range(0..100)).as_bytes());
            }
        }
        v.push(b'@');
        v.extend_from_slice(match domain {
            "random" => DOMAINS.choose(r).unwrap().as_bytes(),
            "custom" => custom.as_bytes(),
            d => d.as_bytes(),
        });
    })?;
    Ok(Output::msg(r, plural(n, "address", "addresses")))
}

fn usernames(ctx: &Ctx, o: &Opts, _: &[Tree]) -> Result<Output> {
    let n = o.int("count") as u64;
    let start = o.str("start").to_string();
    let len = (o.int("length") as usize).max(start.len());
    let word = o.str("word").to_string();
    let short: Vec<&str> = words(o.str("with")).iter().copied().filter(|w| (3..=6).contains(&w.len())).collect();
    let kind = o.str("kind");
    if kind == "compound" && word.trim().is_empty() {
        return Err(Error::Msg("Enter your word.".into()));
    }
    let r = each(ctx, n, len as u64 + 4, &separator(o), |r, _, v| {
        if kind == "unique" {
            return speak(r, &start, len, v);
        }
        let w = short.choose(r).unwrap();
        if r.random() {
            v.extend_from_slice(word.as_bytes());
            v.extend_from_slice(w.as_bytes());
        } else {
            v.extend_from_slice(w.as_bytes());
            v.extend_from_slice(word.as_bytes());
        }
    })?;
    Ok(Output::msg(r, plural(n, "username", "usernames")))
}
