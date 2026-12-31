//! Zero-coupling `open_waila` NBT compound helpers for Ex Deorum block entities.

use mod_api::{Compound, Tag};

pub const OPEN_WAILA_KEY: &str = "open_waila";

pub fn humanize_id(id: &str) -> String {
    let path = id.split(':').nth(1).unwrap_or(id);
    path.split('_')
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => {
                    let mut s = first.to_uppercase().collect::<String>();
                    s.push_str(chars.as_str());
                    s
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn make_bar(label: impl Into<String>, value: i32, max: i32, color: &str) -> Tag {
    let mut bar = Compound::new();
    bar.insert("label".into(), Tag::String(label.into().as_str().into()));
    bar.insert("value".into(), Tag::Int(value.max(0)));
    bar.insert("max".into(), Tag::Int(max.max(1)));
    bar.insert("color".into(), Tag::String(color.into()));
    Tag::Compound(bar)
}

pub fn apply_open_waila(nbt: &mut Compound, lines: Vec<String>, bars: Vec<Tag>) {
    if lines.is_empty() && bars.is_empty() {
        nbt.remove(&OPEN_WAILA_KEY.into());
        return;
    }
    let mut section = Compound::new();
    if !lines.is_empty() {
        section.insert(
            "lines".into(),
            Tag::List(
                lines
                    .into_iter()
                    .take(8)
                    .map(|l| Tag::String(l.as_str().into()))
                    .collect(),
            ),
        );
    }
    if bars.len() == 1 {
        section.insert("bar".into(), bars.into_iter().next().unwrap());
    } else if !bars.is_empty() {
        section.insert("bars".into(), Tag::List(bars.into_iter().take(4).collect()));
    }
    nbt.insert(OPEN_WAILA_KEY.into(), Tag::Compound(section));
}
