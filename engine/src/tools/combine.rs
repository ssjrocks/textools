//! Tools for columns and lists: merge, split, swap, compare, combine.

use super::util::*;
use super::*;
use crate::ext::{eol_of, Marks, Seen};
use crate::find::{find_literal, replace_all, Matcher, Query, Template};
use crate::pipe::*;
use memchr::memmem::Finder;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub fn tools() -> Vec<Tool> {
    const C: &str = "Columns and lists";
    let sets = |v: Vec<Opt>| {
        let mut o = v;
        o.extend([
            text("delimiter", "Between the items", " "),
            text("prefix", "Before each set", ""),
            text("suffix", "After each set", ""),
            text("join", "Between the sets", "\\n"),
        ]);
        o
    };
    vec![
        tool("merge-lines", "Merge texts line by line", C, "Put line 1 of every text side by side, then line 2, and so on.", merge)
            .also("join merge text concatenate columns side by side paste")
            .inputs(2, 26, &["Text 1", "Text 2"])
            .button("Merge")
            .fresh()
            .opts(vec![
                text("delimiter", "Between the texts", " "),
                area("delimiters", "Or a different one for each gap, one per line", ""),
                text("prefix", "Before each line", ""),
                text("suffix", "After each line", ""),
                text("fill", "Fill gaps with", "").help("Used where one text has no line or an empty one."),
                text("join", "Between the results", "\\n"),
                check("skip_empty", "Leave rows alone where every text is empty", false),
            ]),
        tool("split-text", "Split text", C, "Split lines into columns, or put every part on its own line.", split_text)
            .also("split columns delimited column extractor csv tsv new line")
            .button("Split")
            .fresh()
            .opts(vec![
                choice("mode", "Split into", &[("columns", "Columns, each in its own tab"), ("lines", "New lines")]),
                text("delimiter", "Columns are separated by", ","),
                int("columns", "Number of columns", 4, 1, 64).when("mode", &["columns"]),
                text("row_delimiter", "Rows are separated by", "\\n").when("mode", &["columns"]),
                check("quotes", "Cells may be in quotes (CSV)", false).when("mode", &["columns"]),
                check("trim", "Trim spaces around each cell", false),
                check("keep_delimiter", "Keep the separator in the result", false),
                check("titles", "The first column starts with a title", false).when("mode", &["columns"]),
                text("title_delimiter", "Which ends with", ":").when_on("titles"),
                check("remove_empty", "Remove empty lines", false),
            ]),
        tool("extract-column", "Extract a column", C, "Keep one column of a table and drop the rest.", extract_column)
            .also("csv tsv delimited cut")
            .button("Extract")
            .opts(vec![
                int("column", "Column number", 1, 1, 1_000_000),
                text("delimiter", "Separated by", ","),
                check("quotes", "Cells may be in quotes (CSV)", false),
                check("trim", "Trim spaces around each cell", false),
            ]),
        tool("swap-columns", "Swap columns", C, "Exchange two columns of a table.", swap_columns)
            .also("csv tsv reorder exchange")
            .button("Swap")
            .opts(vec![
                int("first", "Swap column", 1, 1, 1_000_000),
                int("second", "With column", 2, 1, 1_000_000),
                text("delimiter", "Separated by", ","),
                check("quotes", "Cells may be in quotes (CSV)", false),
            ]),
        tool("repeat-text", "Repeat text", C, "Write the text many times, side by side and in rows.", repeat)
            .also("add repeats duplicate copies multiply")
            .button("Repeat")
            .opts(vec![
                int("times", "Times in a row", 10, 1, 1_000_000_000_000),
                int("rows", "Rows", 1, 1, 1_000_000_000_000),
                text("between", "Between the copies", ""),
            ]),
        tool("compare-lists", "Compare lists", C, "Find what lists have in common and what is only in one of them.", compare_lists)
            .also("lists comparison unique common intersection difference union")
            .inputs(2, 8, &["List 1", "List 2"])
            .button("Compare")
            .fresh()
            .opts(vec![
                check("uniques", "Items only in one list", true),
                check("common", "Items in every list", true),
                check("all", "All different items", false),
                check("combinations", "Items shared by some of the lists", false),
                check("case", "Case sensitive", true),
                check("trim", "Ignore spaces around items", true),
                check("show_empty", "Show results without any items", false),
            ]),
        tool("compare-texts", "Compare texts", C, "See what was added, removed or changed between two texts.", compare_texts)
            .also("difference checker diff changes side by side inline patch")
            .inputs(2, 2, &["Old text", "New text"])
            .button("Compare")
            .report()
            .opts(vec![
                check("case", "Case sensitive", true),
                choice("spaces", "Spaces", &[("all", "Compare all"), ("ends", "Ignore at the ends of lines"), ("any", "Ignore all")]),
                check("patch", "Also create a patch (unified diff)", false),
            ]),
        tool("combinations", "Combinations", C, "Every way to pick a number of items from a list.", combinations)
            .also("combination generator permutations sets choose")
            .button("Generate")
            .fresh()
            .opts(sets(vec![
                int("size", "Items in each set", 3, 1, 1000),
                choice("kind", "Sets", &[
                    ("tuples", "Items may repeat, order matters"),
                    ("arrangements", "No repeats, order matters"),
                    ("multisets", "Items may repeat, order doesn't matter"),
                    ("combinations", "No repeats, order doesn't matter"),
                ]),
            ])),
        tool("permutations", "Permutations", C, "Every order the lines can be put in.", permutations)
            .also("permutation generator arrangements orders")
            .button("Generate")
            .fresh()
            .opts(sets(vec![])),
        tool("line-combinations", "Combine lists", C, "Every line of one list with every line of the others.", line_combinations)
            .also("line combination generator cartesian product mix")
            .inputs(2, 26, &["List 1", "List 2"])
            .button("Combine")
            .fresh()
            .opts(vec![
                text("delimiter", "Between the items", " "),
                area("delimiters", "Or a different one for each gap, one per line", ""),
                text("prefix", "Before each result", ""),
                text("suffix", "After each result", ""),
                text("join", "Between the results", "\\n"),
            ]),
    ]
}

// --------------------------------------------------------------------------- side by side

#[derive(Default)]
pub struct Zip {
    pub prefix: Vec<u8>,
    /// One for each gap; the last one is used for the remaining gaps.
    pub delims: Vec<Vec<u8>>,
    pub suffix: Vec<u8>,
    pub fill: Vec<u8>,
    pub join: Vec<u8>,
    pub skip_empty: bool,
    /// Pad every cell but the last to this many characters.
    pub pad_to: Option<usize>,
}

impl Zip {
    fn delim(&self, i: usize) -> &[u8] {
        self.delims.get(i).or(self.delims.last()).map_or(&[], |d| d)
    }
    /// How wide the gap after a cell of `n` characters has to be filled.
    fn padding(&self, n: u64, v: &mut Vec<u8>) {
        if let Some(w) = self.pad_to {
            v.resize(v.len() + (w as u64).saturating_sub(n) as usize, b' ');
        }
    }
}

/// Put texts next to each other. No line break is added after the last row.
pub fn zip_rows(ctx: &Ctx, t: &[Tree], z: &Zip) -> Result<Tree> {
    let mut rows = Vec::new();
    for x in t {
        rows.push(line_total(x, ensure_index(ctx, x)?)?);
    }
    let total = rows.iter().copied().max().unwrap_or(0);
    let bytes: u64 = t.iter().map(|x| x.len()).sum();
    if total == 0 {
        return Ok(Tree::default());
    }
    let block = ctx.block.max(bytes / 1_000_000);
    let per = ((block as u128 * total as u128 / bytes.max(1) as u128) as u64).clamp(1, 1 << 20);
    let chunks = total.div_ceil(per);
    ctx.phase("Merging", chunks);
    let range = |j: usize, i: u64| {
        let at = |r: u64| t[j].line_start(r.min(rows[j])).unwrap_or(t[j].len());
        (at(i * per), at((i + 1) * per))
    };
    let max = ctx.giant.max(block * 4);
    generate_or(
        ctx,
        chunks,
        bytes,
        |i, v| {
            let r: Vec<_> = (0..t.len()).map(|j| range(j, i)).collect();
            if r.iter().map(|r| r.1 - r.0).sum::<u64>() > max {
                return Ok(false);
            }
            let d: Vec<Vec<u8>> = r.iter().zip(t).map(|(r, t)| t.read(r.0, r.1)).collect::<Result<_>>()?;
            let mut it: Vec<_> = d.iter().map(|d| lines(d)).collect();
            let mut cells: Vec<&[u8]> = vec![&[]; t.len()];
            for row in i * per..((i + 1) * per).min(total) {
                if row > 0 {
                    v.extend_from_slice(&z.join);
                }
                for (j, l) in it.iter_mut().enumerate() {
                    cells[j] = l.next().map_or(&[], |(s, c, _)| &d[j][s..c]);
                }
                if z.skip_empty && cells.iter().all(|c| c.is_empty()) {
                    continue;
                }
                let n = match z.pad_to {
                    Some(_) => cells.iter().rposition(|c| !c.is_empty()).map_or(0, |p| p + 1),
                    None => cells.len(),
                };
                v.extend_from_slice(&z.prefix);
                for (j, c) in cells[..n].iter().enumerate() {
                    let c = if c.is_empty() { &z.fill[..] } else { c };
                    v.extend_from_slice(c);
                    if j + 1 < n {
                        z.padding(count_chars(c) as u64, v);
                        v.extend_from_slice(z.delim(j));
                    }
                }
                v.extend_from_slice(&z.suffix);
            }
            Ok(true)
        },
        |i, s| {
            let mut p: Vec<_> = (0..t.len()).map(|j| range(j, i)).collect();
            for row in i * per..((i + 1) * per).min(total) {
                ctx.check()?;
                if row > 0 {
                    s.write(&z.join)?;
                }
                let mut cells = Vec::new();
                for (j, r) in p.iter_mut().enumerate() {
                    if r.0 >= r.1 {
                        cells.push((0, 0));
                        continue;
                    }
                    let e = t[j].find_nl(r.0, u64::MAX)?.map_or(t[j].len(), |p| p + 1);
                    cells.push((r.0, giant_ends(&t[j], r.0, e)?.0));
                    r.0 = e;
                }
                if z.skip_empty && cells.iter().all(|c| c.0 == c.1) {
                    continue;
                }
                let n = match z.pad_to {
                    Some(_) => cells.iter().rposition(|c| c.0 < c.1).map_or(0, |p| p + 1),
                    None => cells.len(),
                };
                s.write(&z.prefix)?;
                for (j, c) in cells[..n].iter().enumerate() {
                    if c.0 == c.1 {
                        s.write(&z.fill)?;
                    } else {
                        s.copy(&t[j], c.0, c.1)?;
                    }
                    if j + 1 < n {
                        if z.pad_to.is_some() {
                            let w = if c.0 == c.1 { count_chars(&z.fill) as u64 } else { crate::order::count_chars(&t[j], c.0, c.1)? };
                            let mut v = Vec::new();
                            z.padding(w, &mut v);
                            s.write(&v)?;
                        }
                        s.write(z.delim(j))?;
                    }
                }
                s.write(&z.suffix)?;
            }
            Ok(())
        },
        b"",
    )
}

fn delims(o: &Opts) -> Vec<Vec<u8>> {
    let many = o.str("delimiters");
    if many.is_empty() {
        vec![o.text("delimiter")]
    } else {
        many.lines().map(|l| unescape(l).into_bytes()).collect()
    }
}

/// The text between results. A plain line break follows the style of the input.
fn joiner(o: &Opts, t: &Tree) -> Result<Vec<u8>> {
    let j = o.text("join");
    Ok(if j == b"\n" { eol_of(t)?.to_vec() } else { j })
}

/// End the result with a line break if the input did.
fn end_like(input: &Tree, out: Tree, join: &[u8]) -> Result<Tree> {
    let nl = !input.is_empty() && input.byte(input.len() - 1)? == b'\n';
    Ok(if nl && !out.is_empty() && join.ends_with(b"\n") { out.concat(&Tree::from_bytes(join.to_vec())) } else { out })
}

fn merge(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let z = Zip {
        prefix: o.text("prefix"),
        delims: delims(o),
        suffix: o.text("suffix"),
        fill: o.text("fill"),
        join: joiner(o, &t[0])?,
        skip_empty: o.bool("skip_empty"),
        pad_to: None,
    };
    let r = zip_rows(ctx, t, &z)?;
    Ok(Output::one(end_like(&t[0], r, &z.join)?))
}

// -------------------------------------------------------------------------------- columns

struct Cells<'a> {
    find: Finder<'a>,
    delim: &'a [u8],
    quotes: bool,
}

impl<'a> Cells<'a> {
    fn new(delim: &'a [u8], quotes: bool) -> Result<Self> {
        if delim.is_empty() {
            return Err(Error::Msg("Enter what separates the columns.".into()));
        }
        Ok(Cells { find: Finder::new(delim), delim, quotes })
    }
    /// End of the cell that starts at `p`, and where the next one starts.
    #[inline]
    fn next(&self, l: &[u8], p: usize) -> (usize, Option<usize>) {
        let mut q = p;
        if self.quotes && l.get(p) == Some(&b'"') {
            q = p + 1;
            loop {
                match memchr::memchr(b'"', &l[q..]) {
                    Some(i) if l.get(q + i + 1) == Some(&b'"') => q += i + 2,
                    Some(i) => {
                        q += i + 1;
                        break;
                    }
                    // The quote is never closed, so it is just a character.
                    None => {
                        q = p;
                        break;
                    }
                }
            }
        }
        match self.find.find(&l[q..]) {
            Some(i) => (q + i, Some(q + i + self.delim.len())),
            None => (l.len(), None),
        }
    }
    /// The same for a line that isn't in memory and ends at `c`.
    fn next_far(&self, t: &Tree, p: u64, c: u64) -> Result<(u64, Option<u64>)> {
        let mut q = p;
        if self.quotes && p < c && t.byte(p)? == b'"' {
            q = p + 1;
            loop {
                match find_literal(t, q, c, b"\"")? {
                    Some(i) if i + 1 < c && t.byte(i + 1)? == b'"' => q = i + 2,
                    Some(i) => {
                        q = i + 1;
                        break;
                    }
                    None => {
                        q = p;
                        break;
                    }
                }
            }
        }
        Ok(match find_literal(t, q, c, self.delim)? {
            Some(i) => (i, Some(i + self.delim.len() as u64)),
            None => (c, None),
        })
    }
}

/// Clean-up for a cell before it is written.
struct Tidy {
    trim: bool,
    quotes: bool,
}
impl Tidy {
    fn put(&self, d: &[u8], s: usize, e: usize, o: &mut Out) {
        let mut c = &d[s..e];
        if self.trim {
            c = trim(c);
        }
        if self.quotes && c.len() >= 2 && c[0] == b'"' && c[c.len() - 1] == b'"' {
            c = &c[1..c.len() - 1];
            let mut p = 0;
            while let Some(i) = memchr::memmem::find(&c[p..], b"\"\"") {
                o.push(&c[p..p + i + 1]);
                p += i + 2;
            }
            return o.push(&c[p..]);
        }
        let a = c.as_ptr() as usize - d.as_ptr() as usize;
        o.keep(a, a + c.len());
    }
    fn put_far(&self, ctx: &Ctx, t: &Tree, mut s: u64, mut e: u64, o: &mut Sink) -> Result<()> {
        if self.trim {
            (s, e) = trim_range(ctx, t, s, e)?;
        }
        if self.quotes && e - s >= 2 && t.byte(s)? == b'"' && t.byte(e - 1)? == b'"' {
            let q = Query { text: "\"\"".into(), case: true, ..Default::default() };
            let r = replace_all(ctx, &t.slice(s + 1, e - 1), &Matcher::new(&q)?, &Template::Plain(b"\"".to_vec()))?.0;
            return o.copy(&r, 0, r.len());
        }
        o.copy(t, s, e)
    }
}

fn plain_replace(ctx: &Ctx, t: &Tree, find: &[u8], with: &[u8]) -> Result<(Tree, u64)> {
    let q = Query { text: String::from_utf8_lossy(find).into(), case: true, ..Default::default() };
    replace_all(ctx, t, &Matcher::new(&q)?, &Template::Plain(with.to_vec()))
}

fn split_text(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let delim = o.text("delimiter");
    if delim.is_empty() {
        return Err(Error::Msg("Enter what separates the parts.".into()));
    }
    let eol = eol_of(&t[0])?;
    let keep = if o.bool("keep_delimiter") { delim.clone() } else { Vec::new() };
    let (trim_, drop_empty) = (o.bool("trim"), o.bool("remove_empty"));
    let mut t = t[0].clone();
    if o.str("mode") == "lines" {
        ctx.phase("Splitting", t.len());
        let (mut r, n) = plain_replace(ctx, &t, &delim, &[&keep[..], eol].concat())?;
        if drop_empty {
            r = super::run(ctx, "remove-empty-lines", &json!({ "trim": trim_ }), &[r])?.texts.remove(0).1;
        } else if trim_ {
            r = super::run(ctx, "remove-extra-spaces", &json!({ "inside": "keep", "ends": false }), &[r])?.texts.remove(0).1;
        }
        return Ok(Output::msg(r, format!("Split at {}", plural(n, "place", "places"))));
    }
    let rows = o.text("row_delimiter");
    if rows.is_empty() {
        return Err(Error::Msg("Enter what separates the rows.".into()));
    }
    if rows != b"\n" && rows != b"\r\n" {
        ctx.phase("Splitting rows", t.len());
        t = plain_replace(ctx, &t, &rows, eol)?.0;
    }
    let cells = Cells::new(&delim, o.bool("quotes"))?;
    let tidy = Tidy { trim: trim_, quotes: o.bool("quotes") };
    let title = if o.bool("titles") { Some(o.text("title_delimiter")).filter(|t| !t.is_empty()) } else { None };
    let n = o.int("columns") as usize;
    let first = usize::from(title.is_some());
    ctx.phase("Splitting", t.len());
    let v = transform_n(
        ctx,
        &t,
        Cut::Line,
        false,
        n + first,
        |b, o| {
            for (s, c, e) in lines(b.data) {
                let mut from = s;
                if let Some(d) = &title {
                    if let Some(i) = memchr::memmem::find(&b.data[s..c], d) {
                        tidy.put(b.data, s, s + i, &mut o[0]);
                        from = s + i + d.len();
                    }
                    o[0].push(eol);
                }
                let mut at = Some(from);
                for out in &mut o[first..] {
                    let (mut some, mut more) = (false, false);
                    if let Some(p) = at {
                        let (x, next) = cells.next(&b.data[..c], p);
                        tidy.put(b.data, p, x, out);
                        some = x > p && !(trim_ && blank(&b.data[p..x]));
                        more = next.is_some();
                        at = next;
                    }
                    if more {
                        out.push(&keep);
                    }
                    if some || !drop_empty {
                        out.push(eol);
                    }
                }
                let _ = e;
            }
            Ok(())
        },
        |o, _, a, b| {
            let c = giant_ends(&t, a, b)?.0;
            let mut from = a;
            if let Some(d) = &title {
                if let Some(i) = find_literal(&t, a, c, d)? {
                    tidy.put_far(ctx, &t, a, i, &mut o[0])?;
                    from = i + d.len() as u64;
                }
                o[0].write(eol)?;
            }
            let mut at = Some(from);
            for out in &mut o[first..] {
                let (mut some, mut more) = (false, false);
                if let Some(p) = at {
                    let (x, next) = cells.next_far(&t, p, c)?;
                    tidy.put_far(ctx, &t, p, x, out)?;
                    some = x > p;
                    if some && trim_ {
                        let (f, g) = trim_range(ctx, &t, p, x)?;
                        some = f < g;
                    }
                    more = next.is_some();
                    at = next;
                }
                if more {
                    out.write(&keep)?;
                }
                if some || !drop_empty {
                    out.write(eol)?;
                }
            }
            Ok(())
        },
    )?;
    let texts = v
        .into_iter()
        .enumerate()
        .map(|(i, t)| (if i < first { "Titles".into() } else { format!("Column {}", i + 1 - first) }, t))
        .collect();
    Ok(Output { texts, ..Default::default() })
}

fn extract_column(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let delim = o.text("delimiter");
    let cells = Cells::new(&delim, o.bool("quotes"))?;
    let tidy = Tidy { trim: o.bool("trim"), quotes: o.bool("quotes") };
    let n = o.int("column");
    let missing = AtomicU64::new(0);
    ctx.phase("Extracting", t.len());
    let r = transform_lines(
        ctx,
        t,
        |b, o| {
            let mut miss = 0;
            for (s, c, e) in lines(b.data) {
                let l = &b.data[..c];
                let mut p = Some(s);
                for _ in 1..n {
                    let Some(x) = p else { break };
                    p = cells.next(l, x).1;
                }
                match p {
                    Some(x) => tidy.put(b.data, x, cells.next(l, x).0, o),
                    None => miss += 1,
                }
                o.keep(c, e);
            }
            missing.fetch_add(miss, Relaxed);
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            let mut p = Some(a);
            for _ in 1..n {
                let Some(x) = p else { break };
                ctx.check()?;
                p = cells.next_far(t, x, c)?.1;
            }
            match p {
                Some(x) => {
                    let e = cells.next_far(t, x, c)?.0;
                    tidy.put_far(ctx, t, x, e, s)?;
                }
                None => {
                    missing.fetch_add(1, Relaxed);
                }
            }
            s.copy(t, c, b)
        },
    )?;
    let m = missing.into_inner();
    let note = if m > 0 { format!("{} had no column {n}", plural(m, "line", "lines")) } else { String::new() };
    Ok(Output::msg(r, note))
}

fn swap_columns(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    let delim = o.text("delimiter");
    let cells = Cells::new(&delim, o.bool("quotes"))?;
    let (x, y) = (o.int("first").min(o.int("second")), o.int("first").max(o.int("second")));
    let n = AtomicU64::new(0);
    ctx.phase("Swapping", t.len());
    let r = transform_lines(
        ctx,
        t,
        |b, o| {
            let mut hits = 0;
            for (s, c, e) in lines(b.data) {
                let l = &b.data[..c];
                let (mut p, mut i, mut first) = (Some(s), 1, None);
                while let Some(q) = p {
                    let (end, next) = cells.next(l, q);
                    if i == x {
                        first = Some((q, end));
                    }
                    if let (true, Some((fa, fb))) = (i == y && x != y, first) {
                        o.keep(s, fa);
                        o.keep(q, end);
                        o.keep(fb, q);
                        o.keep(fa, fb);
                        o.keep(end, e);
                        hits += 1;
                        i = 0;
                        break;
                    }
                    p = next;
                    i += 1;
                }
                if i != 0 {
                    o.keep(s, e);
                }
            }
            n.fetch_add(hits, Relaxed);
            Ok(())
        },
        |s, _, a, b| {
            let c = giant_ends(t, a, b)?.0;
            let (mut p, mut i, mut first) = (Some(a), 1, None);
            while let Some(q) = p {
                ctx.check()?;
                let (end, next) = cells.next_far(t, q, c)?;
                if i == x {
                    first = Some((q, end));
                }
                if let (true, Some((fa, fb))) = (i == y && x != y, first) {
                    n.fetch_add(1, Relaxed);
                    for (f, g) in [(a, fa), (q, end), (fb, q), (fa, fb), (end, b)] {
                        s.copy(t, f, g)?;
                    }
                    return Ok(());
                }
                p = next;
                i += 1;
            }
            s.copy(t, a, b)
        },
    )?;
    Ok(Output::msg(r, format!("{} changed", plural(n.into_inner(), "line", "lines"))))
}

// -------------------------------------------------------------------------------- repeats

fn repeat(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let t = &t[0];
    if t.is_empty() {
        return Ok(Output::one(t.clone()));
    }
    let eol = eol_of(t)?;
    let ends = t.byte(t.len() - 1)? == b'\n';
    // A single line is repeated without its line break; several lines are repeated whole.
    let single = !ends || t.find_nl(0, u64::MAX)? == Some(t.len() - 1);
    let one = if ends && single { t.slice(0, giant_ends(t, 0, t.len())?.0) } else { t.clone() };
    let (times, rows) = (o.int("times") as u64, o.int("rows") as u64);
    let between = Tree::from_bytes(o.text("between"));
    let gap = Tree::from_bytes(if single { eol.to_vec() } else { Vec::new() });
    let line = (one.len() as u128 + between.len() as u128) * times as u128;
    let total = (line + gap.len() as u128) * rows as u128;
    if total > 1 << 60 {
        return Err(Error::Msg("That would be more than an exabyte of text.".into()));
    }
    let row = many(ctx, &one.concat(&between), times - 1)?.concat(&one);
    let mut r = many(ctx, &row.concat(&gap), rows - 1)?.concat(&row);
    if ends && single {
        r = r.concat(&gap);
    }
    Ok(Output::msg(r.clone(), crate::store::human(r.len())))
}

/// `n` copies. Short texts are written out a few times first, so reading stays fast.
fn many(ctx: &Ctx, t: &Tree, n: u64) -> Result<Tree> {
    let want = (1 << 20).min(ctx.mem / 16);
    if t.is_empty() || t.len() >= want || n < 2 {
        return Ok(t.repeat(n));
    }
    let k = (want / t.len()).min(n);
    let big = Tree::from_bytes(t.to_vec()?.repeat(k as usize));
    Ok(big.repeat(n / k).concat(&big.slice(0, t.len() * (n % k))))
}

// ----------------------------------------------------------------------------------- lists

fn names(mask: u32) -> String {
    let v: Vec<String> = (0..32).filter(|i| mask >> i & 1 == 1).map(|i| (i + 1).to_string()).collect();
    let (last, rest) = v.split_last().unwrap();
    if rest.is_empty() { last.clone() } else { format!("{} and {last}", rest.join(", ")) }
}

fn compare_lists(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let n = t.len() as u32;
    let (fold, trim_) = (!o.bool("case"), o.bool("trim"));
    // One text with all lists; a position tells which list it belongs to.
    let mut all = Tree::default();
    let mut starts = Vec::new();
    for x in t {
        starts.push(all.len());
        all = all.concat(x);
        if !x.is_empty() && x.byte(x.len() - 1)? != b'\n' {
            all = all.concat(&Tree::from_bytes(b"\n".to_vec()));
        }
    }
    let list_of = |at: u64| starts.partition_point(|s| *s <= at) as u32 - 1;
    let marks = find_sets(ctx, &all, fold, trim_, &list_of)?;

    let full = (1u32 << n) - 1;
    // Name, which lists, and whether other lists are ruled out.
    let mut want: Vec<(String, u32, bool)> = Vec::new();
    if o.bool("uniques") {
        want.extend((0..n).map(|i| (format!("Only in list {}", i + 1), 1 << i, true)));
    }
    if o.bool("common") {
        want.push((if n == 2 { "In both lists".into() } else { "In every list".into() }, full, false));
    }
    if o.bool("combinations") {
        let mut m: Vec<u32> = (1..full).filter(|m| m.count_ones() == 2 || (n <= 4 && m.count_ones() > 2)).collect();
        m.sort_by_key(|m| (m.count_ones(), m.reverse_bits()));
        m.sort_by_key(|m| m.count_ones());
        want.extend(m.into_iter().map(|m| (format!("In lists {}", names(m)), m, false)));
    }
    if o.bool("all") {
        want.push(("All different items".into(), 0, false));
    }
    if want.is_empty() {
        return Err(Error::Msg("Choose at least one kind of result.".into()));
    }
    let hits: Vec<AtomicU64> = want.iter().map(|_| AtomicU64::new(0)).collect();
    let fits = |w: &(String, u32, bool), m: u32| m & w.1 == w.1 && (!w.2 || m == w.1);
    ctx.phase("Sorting out", all.len());
    let v = transform_n(
        ctx,
        &all,
        Cut::Line,
        false,
        want.len(),
        |b, o| {
            let m = marks.range(b.off, b.off + b.data.len() as u64)?;
            let mut m = m.iter().peekable();
            let mut n = vec![0u64; want.len()];
            for (s, c, _) in lines(b.data) {
                let Some(k) = m.next_if(|m| m.seq == b.off + s as u64) else { continue };
                let l = &b.data[s..c];
                let l = if trim_ { trim(l) } else { l };
                let a = l.as_ptr() as usize - b.data.as_ptr() as usize;
                for (j, w) in want.iter().enumerate() {
                    if fits(w, k.value as u32) {
                        o[j].keep(a, a + l.len());
                        o[j].push(b"\n");
                        n[j] += 1;
                    }
                }
            }
            for (h, n) in hits.iter().zip(n) {
                h.fetch_add(n, Relaxed);
            }
            Ok(())
        },
        |o, _, a, b| {
            let Some(k) = marks.range(a, a + 1)?.first().copied() else { return Ok(()) };
            let (mut x, mut y) = (a, giant_ends(&all, a, b)?.0);
            if trim_ {
                (x, y) = trim_range(ctx, &all, x, y)?;
            }
            for (j, w) in want.iter().enumerate() {
                if fits(w, k.value as u32) {
                    o[j].copy(&all, x, y)?;
                    o[j].write(b"\n")?;
                    hits[j].fetch_add(1, Relaxed);
                }
            }
            Ok(())
        },
    )?;
    let show = o.bool("show_empty");
    let stats: Vec<_> = want.iter().zip(&hits).map(|(w, h)| (w.0.clone(), plural(h.load(Relaxed), "item", "items"))).collect();
    let texts: Vec<_> = want.into_iter().map(|w| w.0).zip(v).filter(|(_, t)| show || !t.is_empty()).collect();
    Ok(Output { texts, message: format!("{} compared", plural(n as u64, "list", "lists")), stats, diff: None })
}

/// Which lists each different line occurs in. Empty lines don't count.
fn find_sets(ctx: &Ctx, t: &Tree, fold: bool, trimmed: bool, list_of: &(impl Fn(u64) -> u32 + Sync)) -> Result<Marks> {
    ctx.phase("Reading the lists", t.len());
    let mut seen = Seen::new(ctx, t.len(), t.newlines().map_or(t.len() / 16, |n| n + 1));
    let parts = seen.part_count();
    par_blocks(
        ctx,
        t,
        Cut::Line,
        false,
        Vec::new,
        |tmp, b| {
            Ok(Seen::group(
                parts,
                lines(b.data).filter_map(|(s, c, _)| {
                    let l = &b.data[s..c];
                    let l = if trimmed { trim(l) } else { l };
                    (!l.is_empty()).then(|| (hash(l, fold, tmp), b.off + s as u64))
                }),
            ))
        },
        |_, item| {
            let g = match item {
                Item::Block(g) => g,
                Item::Giant(a, b) => {
                    let (mut x, mut c) = (a, giant_ends(t, a, b)?.0);
                    if trimmed {
                        (x, c) = trim_range(ctx, t, x, c)?;
                    }
                    if x == c {
                        return Ok(());
                    }
                    Seen::group(parts, std::iter::once((hash_range(ctx, t, x, c, fold)?, a)))
                }
            };
            seen.add(g)
        },
        |_| Ok(()),
    )?;
    seen.membership(ctx, list_of)
}

fn compare_texts(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let same = crate::diff::Same { fold: !o.bool("case"), spaces: o.str("spaces").into(), exact: o.bool("patch") && o.str("spaces") == "all" };
    let d = crate::diff::Diff::new(ctx, &t[0], &t[1], &same)?;
    let mut out = Output {
        message: if d.hunks() == 0 {
            "The texts are the same".into()
        } else {
            format!("{} added, {} removed, {} changed", group(d.added), group(d.removed), plural(d.changed, "line", "lines"))
        },
        stats: vec![
            ("Lines added".into(), group(d.added)),
            ("Lines removed".into(), group(d.removed)),
            ("Lines changed".into(), group(d.changed)),
            ("Lines the same".into(), group(d.same)),
        ],
        ..Default::default()
    };
    if o.bool("patch") {
        out.texts.push(("Patch".into(), d.patch(ctx)?));
    }
    out.diff = Some(d);
    Ok(out)
}

// ------------------------------------------------------------------------------ generators

struct Sets {
    prefix: Vec<u8>,
    delims: Vec<Vec<u8>>,
    suffix: Vec<u8>,
    join: Vec<u8>,
}
impl Sets {
    fn from(o: &Opts, t: &Tree) -> Result<Sets> {
        Ok(Sets {
            prefix: o.text("prefix"),
            delims: if o.0.contains_key("delimiters") { delims(o) } else { vec![o.text("delimiter")] },
            suffix: o.text("suffix"),
            join: joiner(o, t)?,
        })
    }
    fn delim(&self, i: usize) -> &[u8] {
        self.delims.get(i).or(self.delims.last()).map_or(&[], |d| d)
    }
    /// Bytes around the items of a set of `n`.
    fn extra(&self, n: usize) -> u128 {
        (self.prefix.len() + self.suffix.len() + self.join.len() + (1..n).map(|i| self.delim(i - 1).len()).sum::<usize>()) as u128
    }
}

fn too_many(n: Option<u128>) -> Result<u64> {
    match n {
        Some(n) if n < 1 << 63 => Ok(n as u64),
        _ => Err(Error::Msg("There are too many possibilities to ever write down.".into())),
    }
}

/// Lines of a list small enough to hold in memory.
fn items(ctx: &Ctx, t: &Tree) -> Result<Vec<Vec<u8>>> {
    if t.len() > ctx.mem / 8 {
        return Err(Error::Msg(format!("The list is too long: this tool can take up to {}.", crate::store::human(ctx.mem / 8))));
    }
    let d = t.to_vec()?;
    let v: Vec<Vec<u8>> = lines(&d).map(|(s, c, _)| d[s..c].to_vec()).filter(|l| !l.is_empty()).collect();
    if v.is_empty() {
        return Err(Error::Msg("Enter the items, one on each line.".into()));
    }
    Ok(v)
}

/// `n` over `k`, or `None` when it is astronomical.
fn choose(n: u128, k: u128) -> Option<u128> {
    if k > n {
        return Some(0);
    }
    let k = k.min(n - k);
    let mut r = 1u128;
    for i in 0..k {
        r = r.checked_mul(n - i)? / (i + 1);
    }
    Some(r)
}

/// The kinds of selections, all in dictionary order of the item numbers.
#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Tuples,
    Arrangements,
    Multisets,
    Combinations,
}

impl Pick {
    fn count(self, n: usize, k: usize) -> Option<u128> {
        let (n, k) = (n as u128, k as u128);
        match self {
            Pick::Tuples => n.checked_pow(k as u32),
            Pick::Arrangements => {
                if k > n {
                    return Some(0);
                }
                (0..k).try_fold(1u128, |r, i| r.checked_mul(n - i))
            }
            Pick::Multisets => choose(n + k - 1, k),
            Pick::Combinations => choose(n, k),
        }
    }
    /// Selection number `i`.
    fn nth(self, n: usize, k: usize, i: u64) -> Vec<usize> {
        let mut i = i as u128;
        let mut v = vec![0; k];
        match self {
            Pick::Tuples => {
                for x in v.iter_mut().rev() {
                    *x = (i % n as u128) as usize;
                    i /= n as u128;
                }
            }
            Pick::Arrangements => {
                let mut pool: Vec<usize> = (0..n).collect();
                for (j, x) in v.iter_mut().enumerate() {
                    let per = Pick::Arrangements.count(n - j - 1, k - j - 1).unwrap();
                    *x = pool.remove((i / per) as usize);
                    i %= per;
                }
            }
            Pick::Combinations => {
                let mut c = 0;
                for (j, x) in v.iter_mut().enumerate() {
                    loop {
                        let per = choose((n - c - 1) as u128, (k - j - 1) as u128).unwrap();
                        if i < per {
                            break;
                        }
                        i -= per;
                        c += 1;
                    }
                    *x = c;
                    c += 1;
                }
            }
            Pick::Multisets => {
                v = Pick::Combinations.nth(n + k - 1, k, i as u64);
                for (j, x) in v.iter_mut().enumerate() {
                    *x -= j;
                }
            }
        }
        v
    }
    /// Step to the following selection. `used` marks taken items (arrangements only).
    fn step(self, n: usize, v: &mut [usize], used: &mut [bool]) {
        let k = v.len();
        match self {
            Pick::Tuples => {
                for x in v.iter_mut().rev() {
                    *x += 1;
                    if *x < n {
                        return;
                    }
                    *x = 0;
                }
            }
            Pick::Combinations => {
                for j in (0..k).rev() {
                    if v[j] < n - k + j {
                        v[j] += 1;
                        for m in j + 1..k {
                            v[m] = v[m - 1] + 1;
                        }
                        return;
                    }
                }
            }
            Pick::Multisets => {
                for j in (0..k).rev() {
                    if v[j] < n - 1 {
                        let x = v[j] + 1;
                        v[j..].fill(x);
                        return;
                    }
                }
            }
            Pick::Arrangements => {
                for j in (0..k).rev() {
                    used[v[j]] = false;
                    if let Some(x) = (v[j] + 1..n).find(|x| !used[*x]) {
                        v[j] = x;
                        used[x] = true;
                        let mut c = 0;
                        for m in &mut v[j + 1..] {
                            while used[c] {
                                c += 1;
                            }
                            *m = c;
                            used[c] = true;
                        }
                        return;
                    }
                }
            }
        }
    }
}

fn write_sets(ctx: &Ctx, items: &[Vec<u8>], k: usize, pick: Pick, s: &Sets) -> Result<(Tree, u64)> {
    let n = items.len();
    let total = too_many(pick.count(n, k))?;
    if total == 0 {
        return Err(Error::Msg(format!("There are only {n} items, so sets of {k} need repeats.")));
    }
    let avg = items.iter().map(|i| i.len() as u128).sum::<u128>() * k as u128 / n as u128;
    let set = avg + s.extra(k);
    check_space(ctx, set.saturating_mul(total as u128))?;
    let per = (ctx.block as u128 / set.max(1)).clamp(1, 1 << 24) as u64;
    let chunks = total.div_ceil(per);
    ctx.phase("Generating", chunks);
    let r = generate(
        ctx,
        chunks,
        (set * total as u128).min(u64::MAX as u128) as u64,
        |i, v| {
            let mut p = pick.nth(n, k, i * per);
            let mut used = vec![false; if pick == Pick::Arrangements { n } else { 0 }];
            if !used.is_empty() {
                p.iter().for_each(|x| used[*x] = true);
            }
            for j in i * per..((i + 1) * per).min(total) {
                if j > i * per {
                    pick.step(n, &mut p, &mut used);
                }
                if j > 0 {
                    v.extend_from_slice(&s.join);
                }
                v.extend_from_slice(&s.prefix);
                for (m, x) in p.iter().enumerate() {
                    if m > 0 {
                        v.extend_from_slice(s.delim(m - 1));
                    }
                    v.extend_from_slice(&items[*x]);
                }
                v.extend_from_slice(&s.suffix);
            }
            Ok(())
        },
        if s.join.ends_with(b"\n") { &s.join } else { b"" },
    )?;
    Ok((r, total))
}

fn combinations(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let pick = match o.str("kind") {
        "arrangements" => Pick::Arrangements,
        "multisets" => Pick::Multisets,
        "combinations" => Pick::Combinations,
        _ => Pick::Tuples,
    };
    let (r, n) = write_sets(ctx, &items(ctx, &t[0])?, o.int("size") as usize, pick, &Sets::from(o, &t[0])?)?;
    Ok(Output::msg(r, plural(n, "set", "sets")))
}

fn permutations(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let v = items(ctx, &t[0])?;
    let (r, n) = write_sets(ctx, &v, v.len(), Pick::Arrangements, &Sets::from(o, &t[0])?)?;
    Ok(Output::msg(r, plural(n, "permutation", "permutations")))
}

/// Lines of a list by number, for lists of any size.
struct Rows<'a> {
    t: &'a Tree,
    n: u64,
    max: u64,
}
#[derive(Default)]
struct Window {
    first: u64,
    data: Vec<u8>,
    lines: Vec<(usize, usize)>,
}
impl Rows<'_> {
    fn get<'w>(&self, i: u64, w: &'w mut Window) -> Result<&'w [u8]> {
        if i < w.first || i - w.first >= w.lines.len() as u64 {
            const STEP: u64 = 256 << 10;
            let small = self.t.len() <= STEP;
            w.first = if small { 0 } else { i };
            let a = self.t.line_start(w.first).unwrap_or(0);
            let mut e = (a + STEP).min(self.t.len());
            if e < self.t.len() {
                e = match self.t.rfind_nl(e, e - a)? {
                    Some(p) => p + 1,
                    None => self.t.find_nl(e, u64::MAX)?.map_or(self.t.len(), |p| p + 1),
                };
            }
            if e - a > self.max {
                return Err(Error::Msg(format!("Line {} is too long to combine ({}).", i + 1, crate::store::human(e - a))));
            }
            w.data = self.t.read(a, e)?;
            w.lines.clear();
            w.lines.extend(lines(&w.data).map(|(s, c, _)| (s, c)));
        }
        let (s, c) = w.lines[(i - w.first) as usize];
        Ok(&w.data[s..c])
    }
}

fn line_combinations(ctx: &Ctx, o: &Opts, t: &[Tree]) -> Result<Output> {
    let s = Sets::from(o, &t[0])?;
    let k = t.len();
    let mut rows = Vec::new();
    for x in t {
        let n = line_total(x, ensure_index(ctx, x)?)?;
        rows.push(Rows { t: x, n, max: ctx.mem / 16 / k as u64 });
    }
    let total = too_many(rows.iter().try_fold(1u128, |a, r| a.checked_mul(r.n as u128)))?;
    if total == 0 {
        return Err(Error::Msg("Every list needs at least one line.".into()));
    }
    let bytes = rows.iter().fold(total as u128 * s.extra(k), |a, r| {
        a.saturating_add((total / r.n) as u128 * (r.t.len() - r.t.newlines().unwrap_or(0).min(r.t.len())) as u128)
    });
    check_space(ctx, bytes)?;
    let per = (ctx.block as u128 * total as u128 / bytes.max(1)).clamp(1, 1 << 20) as u64;
    let chunks = total.div_ceil(per);
    ctx.phase("Combining", chunks);
    let r = generate(
        ctx,
        chunks,
        bytes.min(u64::MAX as u128) as u64,
        |i, v| {
            let mut w: Vec<Window> = (0..k).map(|_| Window::default()).collect();
            let mut at = vec![0u64; k];
            let mut x = i * per;
            for j in (0..k).rev() {
                at[j] = x % rows[j].n;
                x /= rows[j].n;
            }
            for c in i * per..((i + 1) * per).min(total) {
                if c > 0 {
                    v.extend_from_slice(&s.join);
                }
                v.extend_from_slice(&s.prefix);
                for j in 0..k {
                    if j > 0 {
                        v.extend_from_slice(s.delim(j - 1));
                    }
                    v.extend_from_slice(rows[j].get(at[j], &mut w[j])?);
                }
                v.extend_from_slice(&s.suffix);
                for j in (0..k).rev() {
                    at[j] += 1;
                    if at[j] < rows[j].n {
                        break;
                    }
                    at[j] = 0;
                }
            }
            Ok(())
        },
        if s.join.ends_with(b"\n") { &s.join } else { b"" },
    )?;
    Ok(Output::msg(r, plural(total, "combination", "combinations")))
}
