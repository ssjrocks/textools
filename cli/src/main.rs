//! `textools-cli`: every tool on files of any size, from the command line.

use serde_json::{json, Map, Value};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;
use textools_engine::store::{human, IndexBuilder, Source, Spill};
use textools_engine::tools::{self, Kind, Tool};
use textools_engine::{encoding, save, Config, Ctx, Error, Result, Tree};

const USAGE: &str = "\
Text tools for files of any size.

  textools-cli list [WORD]                  show the tools
  textools-cli help TOOL                    show the options of a tool
  textools-cli TOOL [FILE...] [OPTIONS]     run a tool

Without a FILE (or with -) the text is read from standard input.

  -o, --output FILE     write the result to FILE instead of standard output
  -i, --in-place        change FILE itself
      --encoding NAME   encoding of the files (normally found out by itself)
      --memory SIZE     memory to use at most, such as 500M or 8G
      --threads N       number of threads
      --temp FOLDER     folder for working files
  -q, --quiet           no progress and no summary
      --version         show the version

Tool options are written as --name value; switches as --name or --no-name.
In option values \\n is a line break and \\t a tab. @FILE reads the value from a file.
";

fn fail<T>(s: impl Into<String>) -> Result<T> {
    Err(Error::Msg(s.into()))
}

struct Args {
    tool: &'static Tool,
    files: Vec<String>,
    options: Map<String, Value>,
    output: Option<PathBuf>,
    in_place: bool,
    encoding: Option<String>,
    quiet: bool,
}

fn size(s: &str) -> Result<u64> {
    let t = s.trim().trim_end_matches(['b', 'B']);
    let (n, mul) = match t.char_indices().last() {
        Some((i, 'k' | 'K')) => (&t[..i], 1u64 << 10),
        Some((i, 'm' | 'M')) => (&t[..i], 1 << 20),
        Some((i, 'g' | 'G')) => (&t[..i], 1 << 30),
        _ => (t, 1),
    };
    n.parse::<u64>().ok().and_then(|n| n.checked_mul(mul)).ok_or_else(|| Error::Msg(format!("{s} is not a size")))
}

fn parse(mut it: std::iter::Peekable<impl Iterator<Item = String>>, tool: &'static Tool) -> Result<Args> {
    let mut a = Args {
        tool,
        files: Vec::new(),
        options: Map::new(),
        output: None,
        in_place: false,
        encoding: None,
        quiet: false,
    };
    let mut cfg = Config::default();
    let mut only_files = false;
    while let Some(x) = it.next() {
        if only_files || x == "-" || !x.starts_with('-') {
            a.files.push(x);
            continue;
        }
        if x == "--" {
            only_files = true;
            continue;
        }
        let (name, given) = match x.split_once('=') {
            Some((n, v)) if x.starts_with("--") => (n.to_string(), Some(v.to_string())),
            _ => (x.clone(), None),
        };
        let mut value = |what: &str| match given.clone().or_else(|| it.next()) {
            Some(v) => Ok(v),
            None => fail(format!("{what} needs a value")),
        };
        let key = name.trim_start_matches('-').replace('-', "_");
        // A tool's own option wins, so "--encoding" and the like can never hide one.
        if let Some(o) = a.tool.options.iter().find(|o| o.key == key && name.starts_with("--")) {
            let v = match o.kind {
                Kind::Bool => json!(given.as_deref().is_none_or(|v| matches!(v, "1" | "true" | "yes" | "on"))),
                _ => {
                    let v = value(&name)?;
                    json!(match v.strip_prefix('@') {
                        Some(f) if Path::new(f).is_file() => std::fs::read_to_string(f)?.trim_end_matches(['\r', '\n']).to_string(),
                        _ => v,
                    })
                }
            };
            a.options.insert(o.key.into(), v);
            continue;
        }
        if let Some(o) = key.strip_prefix("no_").and_then(|k| a.tool.options.iter().find(|o| o.key == k)) {
            if matches!(o.kind, Kind::Bool) {
                a.options.insert(o.key.into(), json!(false));
                continue;
            }
        }
        match name.as_str() {
            "-o" | "--output" => a.output = Some(value(&name)?.into()),
            "-i" | "--in-place" => a.in_place = true,
            "-q" | "--quiet" => a.quiet = true,
            "--encoding" => a.encoding = Some(value(&name)?),
            "--memory" => cfg.mem_limit = Some(size(&value(&name)?)?),
            "--threads" => cfg.threads = Some(value(&name)?.parse().map_err(|_| Error::Msg("--threads needs a number".into()))?),
            "--temp" => cfg.temp_dir = Some(value(&name)?.into()),
            _ => return fail(format!("{} has no option {name}. See: textools-cli help {}", a.tool.name, a.tool.id)),
        }
    }
    textools_engine::ctx::set_config(cfg);
    Ok(a)
}

fn stdin_text(ctx: &Ctx) -> Result<Tree> {
    let mut sp = Spill::for_result(ctx);
    let mut ix = IndexBuilder::new(1 << 40);
    let mut buf = vec![0u8; 1 << 20];
    let mut f = std::io::stdin().lock();
    loop {
        ctx.check()?;
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sp.write(&buf[..n])?;
        ix.feed(&buf[..n]);
    }
    Ok(Tree::from_source(sp.finish(ix.finish())))
}

struct Input {
    text: Tree,
    encoding: String,
    bom: bool,
}

fn open(ctx: &Ctx, name: &str, enc: Option<&str>) -> Result<Input> {
    let t = if name == "-" { stdin_text(ctx)? } else { Tree::from_source(Source::open(Path::new(name))?) };
    let g = encoding::guess(&t)?;
    let e = enc.unwrap_or(g.name).to_string();
    let bom = e.eq_ignore_ascii_case(g.name) && g.bom > 0;
    let body = t.slice(if bom { g.bom } else { 0 }, t.len());
    Ok(Input { text: encoding::decode(ctx, &body, &e)?, encoding: e, bom })
}

fn print_text(ctx: &Ctx, t: &Tree) -> Result<()> {
    copy_to(ctx, t, &mut std::io::stdout().lock())
}

fn copy_to(ctx: &Ctx, t: &Tree, o: &mut impl Write) -> Result<()> {
    let mut p = 0;
    while p < t.len() {
        ctx.check()?;
        let w = t.read(p, p + (1 << 20))?;
        if let Err(e) = o.write_all(&w) {
            // "| head" closes the pipe early; that isn't a mistake.
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                std::process::exit(0);
            }
            return Err(e.into());
        }
        p += w.len() as u64;
    }
    let _ = o.flush();
    Ok(())
}

fn store(ctx: &Ctx, t: &Tree, path: &Path, enc: &str, bom: bool) -> Result<()> {
    let (e, lost) = encoding::encode(ctx, t, enc, bom)?;
    if lost > 0 {
        eprintln!("{lost} characters don't exist in {enc} and became question marks");
    }
    if path.metadata().is_ok_and(|m| !m.is_file()) {
        // A device or a pipe: just send the text there.
        return copy_to(ctx, &e, &mut std::fs::OpenOptions::new().write(true).open(path)?);
    }
    let plan = save::plan(&e, path)?;
    save::save(ctx, &e, path, &plan)?;
    Ok(())
}

fn run(a: Args, ctx: &Ctx) -> Result<()> {
    let need = a.tool.inputs;
    let mut files = a.files.clone();
    if files.is_empty() && need.0 == 1 {
        files.push("-".into());
    }
    if (files.len() as u32) < need.0 {
        return fail(format!("{} needs {} files", a.tool.name, need.0));
    }
    // A tool for one text runs on each file in turn when changing files in place.
    let each = a.in_place && need == (1, 1);
    if a.in_place && (!each || files.iter().any(|f| f == "-") || a.output.is_some()) {
        return fail("--in-place works with tools that take one text, on files, without --output");
    }
    if !each && files.len() as u32 > need.1 {
        return fail(format!("{} takes {} at most", a.tool.name, if need.1 == 1 { "1 file".into() } else { format!("{} files", need.1) }));
    }
    let groups: Vec<Vec<String>> = if each { files.into_iter().map(|f| vec![f]).collect() } else { vec![files] };
    for g in groups {
        let inputs: Vec<Input> = g.iter().map(|f| open(ctx, f, a.encoding.as_deref())).collect::<Result<_>>()?;
        let texts: Vec<Tree> = inputs.iter().map(|i| i.text.clone()).collect();
        let r = tools::run(ctx, a.tool.id, &Value::Object(a.options.clone()), &texts)?;
        drop(texts);
        let (enc, bom) = inputs.first().map_or(("UTF-8".to_string(), false), |i| (i.encoding.clone(), i.bom));
        if a.tool.report {
            for (k, v) in &r.stats {
                println!("{k}: {v}");
            }
        }
        if each && !a.tool.report {
            store(ctx, &r.texts[0].1, Path::new(&g[0]), &enc, bom)?;
        } else if let Some(o) = &a.output {
            for (i, (_, t)) in r.texts.iter().enumerate() {
                let p = if i == 0 { o.clone() } else { numbered(o, i + 1) };
                store(ctx, t, &p, &enc, bom)?;
            }
        } else {
            for (i, (name, t)) in r.texts.iter().enumerate() {
                if r.texts.len() > 1 {
                    println!("{}== {} ==", if i > 0 { "\n" } else { "" }, if name.is_empty() { "Result" } else { name });
                }
                print_text(ctx, t)?;
            }
        }
        if !a.quiet && !r.message.is_empty() {
            eprintln!("{}{}", if each { format!("{}: ", g[0]) } else { String::new() }, r.message);
        }
    }
    Ok(())
}

fn numbered(p: &Path, n: usize) -> PathBuf {
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    p.with_file_name(format!("{stem}-{n}{ext}"))
}

fn list(word: Option<&str>) {
    let word = word.unwrap_or("").to_lowercase();
    let mut last = "";
    for t in tools::catalog() {
        let hay = format!("{} {} {} {} {}", t.id, t.name, t.summary, t.also, t.category).to_lowercase();
        if !hay.contains(&word) {
            continue;
        }
        if t.category != last {
            println!("\n{}", t.category);
            last = t.category;
        }
        println!("  {:<24}{}", t.id, t.summary);
    }
}

fn help(t: &Tool) {
    println!("{}: {}\n", t.name, t.summary);
    println!("  textools-cli {}{}\n", t.id, match t.inputs {
        (0, _) => " [OPTIONS]".to_string(),
        (1, 1) => " [FILE] [OPTIONS]".to_string(),
        (n, m) => format!(" FILE{} [OPTIONS]   ({})", " FILE".repeat(n as usize - 1), if n == m { format!("{n} files") } else { format!("{n} to {m} files") }),
    });
    for o in &t.options {
        let kind = match &o.kind {
            Kind::Bool => String::new(),
            Kind::Int { .. } => " N".into(),
            Kind::Choice { .. } => " NAME".into(),
            _ => " TEXT".into(),
        };
        let d = match &o.default {
            Value::Bool(b) => if *b { "on".into() } else { "off".into() },
            Value::String(s) if s.is_empty() => String::new(),
            v => v.to_string().trim_matches('"').to_string(),
        };
        println!("  --{:<22}{}{}", format!("{}{kind}", o.key.replace('_', "-")), o.label, if d.is_empty() { String::new() } else { format!("  [{d}]") });
        if let Kind::Choice { items } = &o.kind {
            for (k, l) in items {
                println!("      {k:<20}{l}");
            }
        }
        if !o.help.is_empty() {
            println!("      {}", o.help);
        }
    }
}

fn progress(ctx: Arc<Ctx>) {
    std::thread::spawn(move || {
        let mut shown = false;
        std::thread::sleep(Duration::from_millis(1500));
        while !ctx.cancelled() {
            let (d, t) = (ctx.done.load(Relaxed), ctx.total.load(Relaxed));
            if t > 0 {
                let pct = (d as f64 / t as f64 * 100.0).min(100.0);
                eprint!("\r\x1b[K{}  {pct:.0} %{}", ctx.phase_name(), if t > 1 << 20 { format!("  of {}", human(t)) } else { String::new() });
                shown = true;
            } else if shown {
                eprint!("\r\x1b[K{}", ctx.phase_name());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
}

fn main() {
    textools_engine::sys::start();
    let mut it = std::env::args().skip(1).peekable();
    let first = it.next().unwrap_or_default();
    let tool = match first.as_str() {
        "" | "-h" | "--help" => {
            print!("{USAGE}");
            return;
        }
        "-V" | "--version" => {
            println!("textools-cli {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        "list" => {
            list(it.next().as_deref());
            return;
        }
        "help" => match it.next() {
            None => {
                print!("{USAGE}");
                return;
            }
            Some(n) => match tools::find(&n) {
                Some(t) => {
                    help(t);
                    return;
                }
                None => n,
            },
        },
        _ => first,
    };
    let Some(t) = tools::find(&tool) else {
        eprintln!("There is no tool called {tool}. See: textools-cli list");
        std::process::exit(2);
    };
    if it.peek().is_some_and(|x| x == "--help" || x == "-h") {
        help(t);
        return;
    }
    let a = parse(it, t).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });
    let ctx = Arc::new(Ctx::new());
    let c = ctx.clone();
    let _ = ctrlc::set_handler(move || {
        if c.cancelled() {
            std::process::exit(130);
        }
        c.cancel();
    });
    let bar = !a.quiet && std::io::stderr().is_terminal();
    if bar {
        progress(ctx.clone());
    }
    let r = run(a, &ctx);
    let stopped = ctx.cancelled();
    ctx.cancel(); // ends the progress line
    if bar {
        eprint!("\r\x1b[K");
    }
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(if stopped { 130 } else { 1 });
    }
}
