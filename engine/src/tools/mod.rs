//! The tool catalogue. The window and the command line both build themselves from it.

use crate::ctx::{Ctx, Error, Result};
use crate::tree::Tree;
use serde::Serialize;
use serde_json::{json, Map, Value};

mod chars;
mod clean;
mod codec;
mod combine;
pub(crate) mod util;
mod generate;
mod layout;
mod lines;
mod misc;
mod words;

#[derive(Serialize, Clone)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Kind {
    Bool,
    Int { min: i64, max: i64 },
    /// One line of text; `\n`, `\t` and `\x` (new line) are understood.
    Text,
    /// Taken exactly as typed.
    Raw,
    /// Several lines of text.
    Lines,
    Password,
    Choice { items: Vec<(&'static str, &'static str)> },
}

#[derive(Serialize, Clone)]
pub struct Opt {
    pub key: &'static str,
    pub label: &'static str,
    #[serde(flatten)]
    pub kind: Kind,
    pub default: Value,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub help: &'static str,
    /// Only shown while another option has one of these values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_if: Option<(&'static str, Vec<Value>)>,
}

impl Opt {
    pub fn help(mut self, h: &'static str) -> Self {
        self.help = h;
        self
    }
    pub fn when(mut self, key: &'static str, vals: &[&str]) -> Self {
        self.show_if = Some((key, vals.iter().map(|v| json!(v)).collect()));
        self
    }
    pub fn when_on(mut self, key: &'static str) -> Self {
        self.show_if = Some((key, vec![json!(true)]));
        self
    }
}
fn opt(key: &'static str, label: &'static str, kind: Kind, default: Value) -> Opt {
    Opt { key, label, kind, default, help: "", show_if: None }
}
pub(crate) fn check(key: &'static str, label: &'static str, on: bool) -> Opt {
    opt(key, label, Kind::Bool, json!(on))
}
pub(crate) fn int(key: &'static str, label: &'static str, d: i64, min: i64, max: i64) -> Opt {
    opt(key, label, Kind::Int { min, max }, json!(d))
}
pub(crate) fn text(key: &'static str, label: &'static str, d: &str) -> Opt {
    opt(key, label, Kind::Text, json!(d))
}
pub(crate) fn raw(key: &'static str, label: &'static str, d: &str) -> Opt {
    opt(key, label, Kind::Raw, json!(d))
}
pub(crate) fn area(key: &'static str, label: &'static str, d: &str) -> Opt {
    opt(key, label, Kind::Lines, json!(d))
}
pub(crate) fn password(key: &'static str, label: &'static str) -> Opt {
    opt(key, label, Kind::Password, json!(""))
}
pub(crate) fn choice(key: &'static str, label: &'static str, items: &[(&'static str, &'static str)]) -> Opt {
    opt(key, label, Kind::Choice { items: items.to_vec() }, json!(items[0].0))
}

type RunFn = fn(&Ctx, &Opts, &[Tree]) -> Result<Output>;

#[derive(Serialize, Clone)]
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
    /// Other names people may search for.
    pub also: &'static str,
    /// Fewest and most texts it takes.
    pub inputs: (u32, u32),
    pub input_names: Vec<&'static str>,
    pub button: &'static str,
    /// Leaves the text alone and only reports something.
    pub report: bool,
    /// The result opens in a new tab unless chosen otherwise.
    pub fresh: bool,
    pub options: Vec<Opt>,
    #[serde(skip)]
    pub run: RunFn,
}

impl Tool {
    pub fn also(mut self, s: &'static str) -> Self {
        self.also = s;
        self
    }
    pub fn inputs(mut self, min: u32, max: u32, names: &[&'static str]) -> Self {
        self.inputs = (min, max);
        self.input_names = names.to_vec();
        self
    }
    pub fn button(mut self, s: &'static str) -> Self {
        self.button = s;
        self
    }
    pub fn report(mut self) -> Self {
        self.report = true;
        self
    }
    pub fn fresh(mut self) -> Self {
        self.fresh = true;
        self
    }
    pub fn opts(mut self, v: Vec<Opt>) -> Self {
        self.options = v;
        self
    }
}

pub(crate) fn tool(
    id: &'static str,
    name: &'static str,
    category: &'static str,
    summary: &'static str,
    run: RunFn,
) -> Tool {
    Tool {
        id,
        name,
        category,
        summary,
        also: "",
        inputs: (1, 1),
        input_names: Vec::new(),
        button: "Apply",
        report: false,
        fresh: false,
        options: Vec::new(),
        run,
    }
}

#[derive(Default)]
pub struct Output {
    /// Results by name. The first one replaces the text (or opens in a new tab).
    pub texts: Vec<(String, Tree)>,
    /// One line about what happened, such as "12 lines removed".
    pub message: String,
    /// Name and value pairs shown as a table.
    pub stats: Vec<(String, String)>,
    pub diff: Option<crate::diff::Diff>,
}

impl Output {
    pub fn one(t: Tree) -> Output {
        Output { texts: vec![(String::new(), t)], ..Default::default() }
    }
    pub fn msg(t: Tree, m: impl Into<String>) -> Output {
        Output { texts: vec![(String::new(), t)], message: m.into(), ..Default::default() }
    }
}

/// Option values with the defaults filled in.
pub struct Opts(pub Map<String, Value>);

impl Opts {
    pub fn bool(&self, k: &str) -> bool {
        match &self.0[k] {
            Value::Bool(b) => *b,
            Value::String(s) => matches!(s.as_str(), "1" | "true" | "yes" | "on"),
            v => v.as_i64().unwrap_or(0) != 0,
        }
    }
    pub fn int(&self, k: &str) -> i64 {
        match &self.0[k] {
            Value::String(s) => s.trim().parse().unwrap_or(0),
            v => v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).unwrap_or(0),
        }
    }
    pub fn str(&self, k: &str) -> &str {
        self.0[k].as_str().unwrap_or("")
    }
    /// Text with `\n`, `\t`, `\r`, `\x` and `\\` worked out.
    pub fn text(&self, k: &str) -> Vec<u8> {
        unescape(self.str(k)).into_bytes()
    }
    pub fn lines(&self, k: &str) -> Vec<&str> {
        self.str(k).lines().filter(|l| !l.is_empty()).collect()
    }
}

pub fn unescape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.peek() {
            Some('n' | 'x') => o.push('\n'),
            Some('t') => o.push('\t'),
            Some('r') => o.push('\r'),
            Some('\\') => o.push('\\'),
            _ => {
                o.push('\\');
                continue;
            }
        }
        it.next();
    }
    o
}

pub fn catalog() -> &'static [Tool] {
    static C: std::sync::OnceLock<Vec<Tool>> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        let mut v = Vec::new();
        v.extend(lines::tools());
        v.extend(clean::tools());
        v.extend(words::tools());
        v.extend(combine::tools());
        v.extend(layout::tools());
        v.extend(chars::tools());
        v.extend(codec::tools());
        v.extend(misc::tools());
        v.extend(generate::tools());
        // Tools of a category together, whichever file they come from.
        let mut order: Vec<&str> = Vec::new();
        for t in &v {
            if !order.contains(&t.category) {
                order.push(t.category);
            }
        }
        v.sort_by_key(|t: &Tool| order.iter().position(|c| *c == t.category));
        v
    })
}

pub fn find(id: &str) -> Option<&'static Tool> {
    catalog().iter().find(|t| t.id == id)
}

/// Run a tool. Unknown options are an error so typos on the command line are noticed.
pub fn run(ctx: &Ctx, id: &str, options: &Value, inputs: &[Tree]) -> Result<Output> {
    let t = find(id).ok_or_else(|| Error::Msg(format!("There is no tool called \"{id}\".")))?;
    let mut m = Map::new();
    for o in &t.options {
        m.insert(o.key.into(), o.default.clone());
    }
    if let Some(given) = options.as_object() {
        for (k, v) in given {
            let o = t
                .options
                .iter()
                .find(|o| o.key == k)
                .ok_or_else(|| Error::Msg(format!("{} has no option \"{k}\".", t.name)))?;
            match &o.kind {
                Kind::Choice { items } => {
                    let ok = v.as_str().is_some_and(|s| items.iter().any(|i| i.0 == s));
                    if !ok {
                        let all: Vec<_> = items.iter().map(|i| i.0).collect();
                        return Err(Error::Msg(format!("{k} must be one of: {}", all.join(", "))));
                    }
                }
                Kind::Int { min, max } => {
                    let n = v
                        .as_i64()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                        .ok_or_else(|| Error::Msg(format!("{}: enter a whole number.", o.label)))?;
                    if n < *min || n > *max {
                        return Err(Error::Msg(format!("{} must be from {min} to {max}.", o.label)));
                    }
                }
                _ => {}
            }
            m.insert(k.clone(), v.clone());
        }
    }
    let n = inputs.len() as u32;
    if n < t.inputs.0 || n > t.inputs.1 {
        return Err(Error::Msg(format!("{} needs {} texts.", t.name, t.inputs.0)));
    }
    let r = crate::pipe::guard(|| (t.run)(ctx, &Opts(m), inputs));
    if ctx.cancelled() {
        return Err(Error::Cancelled);
    }
    r
}

/// "1 line" / "2,345 lines"
pub(crate) fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", group(n), if n == 1 { one } else { many })
}
pub fn group(n: u64) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
    }
    o
}
