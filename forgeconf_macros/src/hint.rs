//! Messages for unknown `config` keys: where another crate's spelling lives
//! in forgeconf, else the closest valid key.

/// Spellings from other crates and what to write instead.
const HINTS: &[(&[&str], &str)] = &[
    (&["default_value", "default_value_t", "default_t"], "use `default = EXPR`"),
    (&["long"], "use `flag = \"name\"`"),
    (&["help", "about", "doc"], "use a `///` doc comment"),
    (
        &["skip_serializing", "skip_deserializing", "skip_serializing_if"],
        "forgeconf has no per-direction skip, `skip` leaves the field out of loading and writing, \
         `sensitive` keeps it out of saved files",
    ),
    (
        &["with", "deserialize_with", "serialize_with", "try_from", "from", "into"],
        "implement `FromNode` (and `ToNode`) for the field type",
    ),
    (&["rename_all_fields"], "use `rename_all` on each variant's struct"),
    (&["prefix", "env_prefix_all"], "use `env_prefix = \"APP_\"` on the struct"),
    (&["nested", "nest"], "nested structs need no attribute"),
    (&["secret", "redact"], "use `sensitive`"),
    (&["required"], "fields are required unless they have `default` or are `Option`"),
    (&["value_parser", "parse"], "use `validate = EXPR` or implement `FromNode`"),
    (&["hide", "hidden"], "`skip_cli` removes the flag, there is no hidden flag"),
    (
        &["untagged", "content"],
        "not supported, use `tag = \"type\"` or the default external tagging",
    ),
];

/// One line naming the unknown `key`, a hint when one applies, and the keys
/// valid at `place`.
pub(crate) fn unknown_key(key: &str, place: &str, valid: &[&str]) -> String {
    let advice = HINTS
        .iter()
        .find(|(names, _)| names.contains(&key))
        .map(|(_, hint)| (*hint).to_owned())
        .or_else(|| closest(key, valid).map(|near| format!("did you mean `{near}`")));
    let valid = valid.join(", ");
    match advice {
        Some(advice) => {
            format!("unknown `config` key `{key}`: {advice}; valid {place} keys: {valid}")
        },
        None => format!("unknown `config` key `{key}`: valid {place} keys: {valid}"),
    }
}

// Within a third of the key's length (at least one edit); the first of equally
// close candidates wins.
fn closest<'a>(key: &str, valid: &[&'a str]) -> Option<&'a str> {
    let bound = (key.chars().count() / 3).max(1);
    valid
        .iter()
        .map(|&candidate| (distance(key, candidate), candidate))
        .filter(|&(d, _)| d <= bound)
        .min_by_key(|&(d, _)| d)
        .map(|(_, candidate)| candidate)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut row = Vec::with_capacity(previous.len());
        row.push(i + 1);
        for (pair, cb) in previous.windows(2).zip(&b) {
            let &[diagonal, above] = pair else { continue };
            let left = row.last().copied().unwrap_or(0);
            row.push(
                (diagonal + usize::from(ca != *cb))
                    .min(above + 1)
                    .min(left + 1),
            );
        }
        previous = row;
    }
    previous.last().copied().unwrap_or(0)
}

#[cfg(test)]
mod test {
    use super::distance;

    #[test]
    fn distance_counts_edits() {
        assert_eq!(distance("", ""), 0);
        assert_eq!(distance("alias", "alias"), 0);
        assert_eq!(distance("", "env"), 3);
        assert_eq!(distance("sensitve", "sensitive"), 1);
        assert_eq!(distance("kitten", "sitting"), 3);
    }
}
