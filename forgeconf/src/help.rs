//! `--help` text generated from the config [`Shape`].

use crate::source::cli::long_name;
use crate::source::walk::{Leaf, leaves};
use crate::{FieldInfo, Shape};

/// Widest left column; longer entries put the description on the next line.
const MAX_LEFT: usize = 32;
/// Gap between the left column and the description.
const GAP: usize = 2;

pub(crate) fn render_help(program: &str, shape: Shape) -> String {
    let mut out = format!("Usage: {program} [OPTIONS]\n\n");
    if let Shape::Struct(info) = shape {
        if let Some(doc) = info.docs().filter(|doc| !doc.is_empty()) {
            out.push_str(doc);
            out.push_str("\n\n");
        }
    }
    out.push_str("Options:\n");

    let leaves: Vec<Leaf> = leaves(shape)
        .into_iter()
        .filter(|leaf| !leaf.field.is_skip_cli())
        .collect();
    let longs: Vec<String> = leaves.iter().map(long_name).collect();
    let mut secret = Vec::new();
    if let Shape::Struct(info) = shape {
        secret_fields(info.fields(), false, &mut secret);
    }
    let mut rows: Vec<(String, String)> = leaves
        .iter()
        .zip(&longs)
        .enumerate()
        .map(|(index, (leaf, long))| {
            let negated = is_negatable(leaf, long, index, &longs).then_some(long.as_str());
            let hidden = secret.iter().any(|field| std::ptr::eq(*field, leaf.field));
            (left_column(leaf, long), description(leaf, hidden, negated))
        })
        .collect();
    #[cfg(feature = "inspect")]
    rows.extend(
        [
            ("      --config-schema", "Print the configuration schema as JSON"),
            ("      --config-explain", "Print where every setting comes from, as JSON"),
            ("      --config-check", "Validate the configuration and print errors as JSON"),
        ]
        .map(|(left, desc)| (left.to_owned(), desc.to_owned())),
    );
    rows.push(("  -h, --help".to_owned(), "Print help".to_owned()));

    let width = rows
        .iter()
        .map(|(left, _)| left.chars().count())
        .max()
        .unwrap_or(0)
        .min(MAX_LEFT);
    let lines: Vec<String> = rows
        .into_iter()
        .map(|(left, desc)| {
            let len = left.chars().count();
            if desc.is_empty() {
                left
            } else if len > MAX_LEFT {
                format!("{left}\n{:indent$}{desc}", "", indent = MAX_LEFT + GAP)
            } else {
                format!("{left}{:pad$}{desc}", "", pad = width + GAP - len)
            }
        })
        .collect();
    out.push_str(&lines.join("\n"));
    out
}

/// Whether `--no-<long>` negates `leaf`, the way the command-line parser
/// reads it: a boolean flag, the first one with this name, and no flag named
/// `no-<long>` of its own, since an exact name wins over a negation.
fn is_negatable(leaf: &Leaf, long: &str, index: usize, longs: &[String]) -> bool {
    matches!(leaf.shape, Shape::Bool)
        && longs.iter().position(|other| other == long) == Some(index)
        && !longs
            .iter()
            .any(|other| other.strip_prefix("no-") == Some(long))
}

fn left_column(leaf: &Leaf, long: &str) -> String {
    let mut left = String::from("  ");
    match leaf.field.short_flag() {
        Some(short) => {
            left.push('-');
            left.push(short);
            left.push_str(", ");
        },
        None => left.push_str("    "),
    }
    left.push_str("--");
    left.push_str(long);
    if let Some(label) = value_label(leaf.shape) {
        left.push_str(" <");
        left.push_str(&label);
        left.push('>');
        if matches!(leaf.shape, Shape::List(_)) {
            left.push_str("...");
        }
    }
    left
}

fn value_label(shape: Shape) -> Option<String> {
    match shape {
        Shape::Scalar(label) => Some(label.to_owned()),
        Shape::Enum(info) => Some(
            info.variants()
                .iter()
                .map(|variant| variant.key())
                .collect::<Vec<_>>()
                .join("|"),
        ),
        Shape::List(item) => {
            let mut item = item();
            while let Shape::Optional(inner) = item {
                item = inner();
            }
            value_label(item)
        },
        _ => None,
    }
}

/// The default help shows: the evaluated value when the field has one, else
/// the source text of the expression.
#[cfg(feature = "write")]
fn shown_default(field: &FieldInfo) -> Option<String> {
    field
        .default_node_text()
        .or_else(|| field.default_value().map(str::to_owned))
}

#[cfg(not(feature = "write"))]
fn shown_default(field: &FieldInfo) -> Option<&'static str> {
    field.default_value()
}

/// Collect the settable fields that are `sensitive` or sit below a sensitive
/// table, whose defaults help must not show.
fn secret_fields(fields: &'static [FieldInfo], secret: bool, out: &mut Vec<&'static FieldInfo>) {
    for field in fields {
        let secret = secret || field.is_sensitive();
        let mut shape = field.shape();
        while let Shape::Optional(inner) = shape {
            shape = inner();
        }
        match shape {
            Shape::Struct(info) => secret_fields(info.fields(), secret, out),
            _ if secret => out.push(field),
            _ => {},
        }
    }
}

/// The description column. `hidden` drops the default: the field is secret.
/// `negated` is the flag name when `--no-<name>` turns it off. It is listed
/// here so the flag column still reads `--name`, which scripts and tests
/// search for.
fn description(leaf: &Leaf, hidden: bool, negated: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(line) = leaf.field.docs().and_then(|doc| doc.lines().next()) {
        parts.push(line.trim().trim_end_matches('.').to_owned());
    }
    if !hidden {
        if let Some(default) = shown_default(leaf.field) {
            parts.push(format!("[default: {default}]"));
        }
    }
    if let Some(long) = negated {
        parts.push(format!("[negate: --no-{long}]"));
    }
    if let Some(env) = &leaf.env {
        parts.push(format!("[env: {env}]"));
    }
    if leaf.field.deprecation().is_some() {
        parts.push("[deprecated]".to_owned());
    }
    parts.retain(|part| !part.is_empty());
    parts.join(" ")
}
