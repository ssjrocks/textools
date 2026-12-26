//! Finding things in a text, and dates.

use super::lines::{sort_natural, unique};
use super::util::*;
use super::words::by_line;
use super::*;
use crate::find::{extract_all, Matcher, Query};
use jiff::civil::DateTime;
use jiff::fmt::strtime;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub fn tools() -> Vec<Tool> {
    const C: &str = "Find and extract";
    let list = |first: Vec<Opt>| {
        let mut v = first;
        v.extend([check("unique", "Remove duplicates", true), check("sort", "Sort", false)]);
        v.extend(separator_opts());
        v
    };
    vec![
        tool("extract-emails", "Extract email addresses", C, "List every email address in a text or web page.", emails)
            .also("email extractor find addresses scrape")
            .button("Extract")
            .fresh()
            .opts(list(vec![check("lower", "Make them lower case", true)])),
        tool("extract-urls", "Extract web addresses", C, "List every link in a text or web page.", urls)
            .also("url extractor find links scrape https")
            .button("Extract")
            .fresh()
            .opts(list(vec![check("www", "Also addresses that start with www.", true)])),
        tool("convert-timestamps", "Convert timestamps", "Convert", "Unix timestamps to dates and back, one on each line.", timestamps)
            .also("unix epoch time date converter human readable")
            .button("Convert")
            .opts(vec![
                choice("to", "Convert to", &[("date", "Dates"), ("unix", "Unix timestamps")]),
                choice("zone", "Time zone", &[("utc", "GMT / UTC"), ("local", "Local time")]),
                choice("format", "Write dates as", &[
                    ("long", "Fri, 02 Jan 2015 22:04:05 GMT"),
                    ("iso", "2015-01-02 22:04:05"),
                    ("rfc3339", "2015-01-02T22:04:05Z"),
                    ("us", "01/02/2015 10:04:05 PM"),
                ]).when("to", &["date"]),
            ]),
    ]
}

fn finish(ctx: &Ctx, o: &Opts, mut r: Tree, mut n: u64, one: &str, many: &str) -> Result<Output> {
    let found = n;
    if o.bool("unique") && n > 1 {
        let (t, gone) = unique(ctx, &r, false, false, false)?;
        r = t;
        n -= gone;
    }
    if o.bool("sort") && n > 1 {
        r = sort_natural(ctx, &r)?;
    }
    let sep = separator(o);
    if sep != b"\n" {
        ctx.phase("Joining", r.len());
        r = join_lines(ctx, &r, &sep)?;
    }
    let mut m = format!("{} found", plural(found, one, many));
    if n < found {
        m += &format!(", {} different", group(n));
    }
    Ok(Output::msg(r, m))
}

fn emails(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    const LOCAL: &str = r"[A-Za-z0-9!#$%&'*+/=?^_`{|}~-]";
    let q = Query {
        text: format!(r"{LOCAL}+(?:\.{LOCAL}+)*@(?:[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?\.)+[A-Za-z]{{2,63}}"),
        regex: true,
        case: true,
        ..Default::default()
    };
    ctx.phase("Looking for addresses", t[0].len());
    let (mut r, n) = extract_all(ctx, &t[0], &Matcher::new(&q)?)?;
    if o.bool("lower") {
        r = super::run(ctx, "convert-case", &json!({"style": "lower"}), &[r])?.texts.remove(0).1;
    }
    finish(ctx, o, r, n, "address", "addresses")
}

fn urls(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    // Brackets belong to an address only when they close again.
    const BODY: &str = r#"(?:[^\s()<>"`{}|\\^\[\]]|\([^\s()<>"]*\))+"#;
    let start = if o.bool("www") { r"(?:(?:https?|ftps?|wss?)://|www\.)" } else { r"(?:https?|ftps?|wss?)://" };
    let q = Query { text: format!(r"\b{start}{BODY}"), regex: true, ..Default::default() };
    ctx.phase("Looking for links", t[0].len());
    let (r, n) = extract_all(ctx, &t[0], &Matcher::new(&q)?)?;
    // Punctuation after a link belongs to the sentence around it.
    let strip = |l: &[u8], v: &mut Vec<u8>| {
        let e = l.iter().rposition(|c| !matches!(c, b'.' | b',' | b';' | b':' | b'!' | b'?' | b'\'')).map_or(0, |i| i + 1);
        v.extend_from_slice(&l[..e]);
    };
    let r = by_line(ctx, &r, strip, |l| Ok(l.clone()))?;
    finish(ctx, o, r, n, "link", "links")
}

// ---------------------------------------------------------------------------------- dates

fn to_date(l: &str, tz: &TimeZone, format: &str) -> Option<String> {
    let l = l.trim();
    let (whole, frac) = l.split_once('.').map_or((l, ""), |(a, b)| (a, b));
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i128 = whole.replace([',', '_'], "").parse().ok()?;
    // Milliseconds, microseconds and nanoseconds are recognised by their size.
    let nanos = match n.unsigned_abs() {
        0..=99_999_999_999 => {
            let f: i128 = format!("{frac:0<9}")[..9].parse().ok()?;
            n * 1_000_000_000 + if whole.starts_with('-') { -f } else { f }
        }
        100_000_000_000..=99_999_999_999_999 => n * 1_000_000,
        100_000_000_000_000..=99_999_999_999_999_999 => n * 1000,
        _ => n,
    };
    let z = Timestamp::from_nanosecond(nanos).ok()?.to_zoned(tz.clone());
    let utc = tz.is_unknown() || *tz == TimeZone::UTC;
    let f = match format {
        "iso" => "%Y-%m-%d %H:%M:%S",
        "rfc3339" if utc => "%Y-%m-%dT%H:%M:%SZ",
        "rfc3339" => "%Y-%m-%dT%H:%M:%S%:z",
        "us" => "%m/%d/%Y %I:%M:%S %p",
        _ if utc => "%a, %d %b %Y %H:%M:%S GMT",
        _ => "%a, %d %b %Y %H:%M:%S %z",
    };
    strtime::format(f, &z).ok()
}

fn to_unix(l: &str, tz: &TimeZone) -> Option<i64> {
    let l = l.trim();
    // JavaScript adds the name of the time zone in brackets.
    let l = l.split(" (").next()?.trim();
    if l.is_empty() {
        return None;
    }
    if let Ok(t) = l.parse::<Timestamp>() {
        return Some(t.as_second());
    }
    if let Ok(z) = jiff::fmt::rfc2822::parse(l) {
        return Some(z.timestamp().as_second());
    }
    let mut s = l.replace(',', " ").replace("GMT+", "+").replace("GMT-", "-").replace("UTC+", "+").replace("UTC-", "-");
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (body, fixed) = match ["GMT", "UTC", "Z"].iter().find_map(|z| s.strip_suffix(z)) {
        Some(b) if b.ends_with(|c: char| c == ' ' || c.is_ascii_digit()) => (b.trim().to_string(), true),
        _ => (s, false),
    };
    let day_name = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let low = body.to_lowercase();
    let body = match low.split_once(' ') {
        Some((d, _)) if day_name.iter().any(|n| d.starts_with(n)) => body[d.len()..].trim().to_string(),
        _ => body,
    };
    const DATES: &[&str] = &[
        "%Y-%m-%d", "%Y/%m/%d", "%Y.%m.%d", "%m/%d/%Y", "%d.%m.%Y", "%d-%m-%Y", "%d %b %Y", "%d %B %Y", "%b %d %Y", "%B %d %Y", "%Y%m%d",
    ];
    const TIMES: &[&str] = &["%H:%M:%S%.f", "%H:%M", "%I:%M:%S %p", "%I:%M %p", "%I:%M:%S%p", "%I:%M%p"];
    let zone = if fixed { TimeZone::UTC } else { tz.clone() };
    for d in DATES {
        for t in TIMES {
            for sep in [" ", "T"] {
                let f = format!("{d}{sep}{t}");
                if let Ok(x) = DateTime::strptime(&f, &body) {
                    return Some(x.to_zoned(zone).ok()?.timestamp().as_second());
                }
                if let Ok(x) = jiff::Zoned::strptime(format!("{f} %z"), &body) {
                    return Some(x.timestamp().as_second());
                }
            }
        }
        if let Ok(x) = jiff::civil::Date::strptime(d, &body) {
            return Some(x.to_zoned(zone).ok()?.timestamp().as_second());
        }
    }
    None
}

fn timestamps(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let tz = if o.str("zone") == "local" { TimeZone::system() } else { TimeZone::UTC };
    let unix = o.str("to") == "unix";
    let format = o.str("format");
    let (good, bad) = (AtomicU64::new(0), AtomicU64::new(0));
    ctx.phase("Converting", t[0].len());
    let r = by_line(
        ctx,
        &t[0],
        |l, v| {
            if blank(l) {
                return v.extend_from_slice(l);
            }
            let s = std::str::from_utf8(l).ok().filter(|s| s.len() < 200);
            let r = s.and_then(|s| if unix { to_unix(s, &tz).map(|n| n.to_string()) } else { to_date(s, &tz, format) });
            match r {
                Some(r) => {
                    good.fetch_add(1, Relaxed);
                    v.extend_from_slice(r.as_bytes());
                }
                None => {
                    bad.fetch_add(1, Relaxed);
                    v.extend_from_slice(l);
                }
            }
        },
        |l| {
            bad.fetch_add(1, Relaxed);
            Ok(l.clone())
        },
    )?;
    let (g, b) = (good.into_inner(), bad.into_inner());
    let mut m = format!("{} converted", plural(g, "line", "lines"));
    if b > 0 {
        m += &format!(", {} left alone because they weren't understood", group(b));
    }
    Ok(Output::msg(r, m))
}
