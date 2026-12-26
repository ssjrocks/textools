//! Print every tool with its options, short form.
use textools_engine::tools::{catalog, Kind};
fn main() {
    for t in catalog() {
        println!("## {} [{}] {} {:?}{}{}", t.id, t.category, t.name, t.inputs, if t.report { " report" } else { "" }, if t.fresh { " fresh" } else { "" });
        for o in &t.options {
            let k = match &o.kind {
                Kind::Choice { items } => items.iter().map(|i| i.0).collect::<Vec<_>>().join("|"),
                Kind::Int { min, max } => format!("{min}..{max}"),
                Kind::Bool => "bool".into(),
                Kind::Text => "text".into(),
                Kind::Raw => "raw".into(),
                Kind::Lines => "lines".into(),
                Kind::Password => "password".into(),
            };
            println!("   {}: {} = {}", o.key, k, o.default);
        }
    }
}
