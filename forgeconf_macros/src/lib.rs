//! Procedural macros for [`forgeconf`](https://docs.rs/forgeconf).
//!
//! This crate exports `#[derive(Config)]` and `#[derive(ToNode)]`. Depend on
//! `forgeconf`, which re-exports them next to the `Config` and `ToNode`
//! traits; the attribute reference lives on the derives themselves.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use syn::{Data, DeriveInput, Error};

mod attr;
mod case;
mod expand_enum;
mod expand_struct;
mod expand_to_node;
mod hint;

use attr::Errors;

/// Derives `FromNode` (and, for structs, `Config`) for a configuration type.
///
/// Structs get `FromNode`, `Config` (`Type::loader()`) and a generated
/// `Shape`. Enums get `FromNode` and a `Shape` only. Generic types, lifetimes,
/// unions and unit structs are rejected. The helper attribute is `config`; the
/// derive emits only a compile error when any attribute is invalid, and
/// reports every error it finds.
///
/// # Struct attributes
///
/// - `file = "path"`: add a file source. Repeatable, kept in declaration order,
///   priority 10 unless overridden.
/// - `file(path = EXPR, format = "toml" | "json" | "yaml" | "yml", priority =
///   N, optional)`: the long form. `path` is required; `format` overrides
///   extension detection; `priority` is a `u8`; `optional` turns a missing file
///   into an empty table.
/// - `env_prefix = "APP_"`: prefix for derived environment variable names.
/// - `rename_all = "..."`: key style for every field, one of `lowercase`,
///   `UPPERCASE`, `snake_case`, `kebab-case`, `camelCase`, `PascalCase`,
///   `SCREAMING_SNAKE_CASE`, `SCREAMING-KEBAB-CASE`.
/// - `deny_unknown_fields`: unknown keys in the table become errors, with a
///   "did you mean" hint when a close key exists. Cannot be combined with
///   `flatten` fields.
/// - `validate = EXPR`: callable as `fn(&Self) -> Result<(), ConfigError>`.
///   Repeatable. Runs only after every field loaded.
///
/// # Field attributes
///
/// - `rename = "key"`: explicit key; wins over `rename_all`.
/// - `alias = "key"`: extra accepted key. Repeatable. The primary key wins when
///   several are present.
/// - `default` / `default = EXPR`: value used when the key is absent. Bare
///   `default` calls `Default::default()`. A string literal goes through
///   `Into`, so `default = "x"` fills `String` and `PathBuf` fields. With
///   forgeconf's `write` feature, a `default = EXPR` that is not a plain
///   literal and whose type implements `ToNode` is also evaluated when
///   templates, help, `schema`, `json_schema` and `explain` are rendered, so
///   they show the value (`120s`) instead of the source text
///   (`Duration::from_secs(120)`). The expression must therefore be safe to run
///   more than once. A default that depends on the machine or the time makes
///   `template` output differ between machines, and `check_template` reports
///   that. A `sensitive` field shows no default either way.
/// - `env = "VAR"`: explicit environment variable name.
/// - `flag = "long-name"` and `short = 'c'`: command-line flag names. `short`
///   takes a single character literal.
/// - `skip_cli`: hide the field from command-line flags.
/// - `insensitive`: match the key ignoring ASCII case.
/// - `validate = EXPR`: callable as `fn(&FieldType) -> Result<(),
///   ConfigError>`. Repeatable. Runs after the value parsed.
/// - `sensitive`: redact the value in error messages. The derive then also
///   implements `Debug`, printing `***` for these fields, so do not also derive
///   `Debug` on such a struct.
/// - `deprecated` / `deprecated = "message"`: warn when the key is present. The
///   default message is `is deprecated`.
/// - `renamed_from = "old"`: an old key the field was stored under. Repeatable.
///   It loads like an `alias` and is also recorded for tools that rewrite
///   config files. With the `rename-warnings` feature of `forgeconf`, the
///   loader also warns when the old key is present. It cannot repeat the
///   field's key, an `alias` or another `renamed_from`.
/// - `guarded`: a key tools must not change without an explicit opt-in, such as
///   a path or endpoint other systems depend on.
/// - `skip`: not loaded, not in the shape; the field is `Default::default()`.
///   Cannot be combined with other attributes.
/// - `flatten`: the field type's keys live at this level. Only `sensitive` may
///   accompany it. A non-struct field type fails at load time.
///
/// A nested struct field whose key is absent or null is loaded from an empty
/// table. It therefore loads when every field in it has a default or is
/// optional, and its `default` expressions and `validate` functions run then;
/// otherwise the error stays `missing value` at the field's path. An
/// `Option<Struct>` field is `None` instead.
///
/// `template`, `schema`, `json_schema`, `explain` and `--help` ask whether a
/// struct can load from nothing, and with `write` they evaluate `default =
/// EXPR` to show its value. Those expressions and validators also run when a
/// description is rendered. The default of a `sensitive` field is not evaluated
/// to show its value.
///
/// The inner field of a newtype struct (`struct Port(u16);`) accepts only
/// `validate`; the struct itself only `file`. Newtypes load transparently as
/// their inner type.
///
/// # Enum attributes
///
/// - `rename_all = "..."`: key style for variant names.
/// - `tag = "type"`: internally tagged representation. The node is a table and
///   the tag key selects the variant. Without `tag`, a unit variant is a plain
///   string and a data variant is a table with exactly one key.
///
/// # Variant attributes
///
/// - `rename = "key"` and `alias = "key"` (repeatable). Struct variants take
///   the field attributes above; their field keys are never case-converted.
///   Newtype variants wrap one value; tuple variants with more fields are
///   rejected.
#[proc_macro_derive(Config, attributes(config))]
pub fn derive_config(input: TokenStream) -> TokenStream {
    let result = syn::parse::<DeriveInput>(input).and_then(|input| expand(&input));
    match result {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

/// Derives `ToNode`, the inverse of `FromNode`, for a configuration type.
///
/// The attributes are the ones `#[derive(Config)]` reads and the same errors
/// are reported: the keys written are exactly the keys `Config` loads, so a
/// value written as TOML, JSON or YAML loads back equal. Only `rename`,
/// `rename_all`, `skip`, `flatten`, `tag` and variant `rename` change what is
/// written; the rest are accepted and ignored.
///
/// - A struct is a table with one entry per field that is not `skip`ped. A
///   field whose value is absent (`None`) is left out. A `flatten` field's
///   entries merge into the table. `sensitive` fields are written here; the
///   writer leaves them out unless asked.
/// - A newtype struct is its inner value.
/// - An enum without `tag` writes a unit variant as its key and a data variant
///   as a table with that one key. With `tag = "t"` every variant is a table
///   holding `t = key` next to the variant's own entries.
///
/// An alias is never written; the variant's primary key is. Generic types and
/// lifetimes are rejected.
#[proc_macro_derive(ToNode, attributes(config))]
pub fn derive_to_node(input: TokenStream) -> TokenStream {
    let result = syn::parse::<DeriveInput>(input).and_then(|input| expand_to_node::expand(&input));
    match result {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

/// Expansion entry point, free of `proc_macro` types so unit tests can call it.
pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let mut errors = Errors::default();
    if !input.generics.params.is_empty() {
        errors.push(Error::new_spanned(
            &input.generics,
            "`Config` cannot be derived for generic types or types with lifetimes",
        ));
    }
    let tokens = match &input.data {
        Data::Struct(data) => expand_struct::expand(input, data, &mut errors),
        Data::Enum(data) => expand_enum::expand(input, data, &mut errors),
        Data::Union(_) => {
            errors.push(Error::new_spanned(&input.ident, "`Config` cannot be derived for unions"));
            TokenStream2::new()
        },
    };
    errors.finish(tokens)
}

#[cfg(test)]
mod tests {
    use super::expand;

    fn run(source: &str) -> Result<String, Vec<String>> {
        let input = syn::parse_str(source).expect("test input parses");
        expand(&input)
            .map(|tokens| tokens.to_string())
            .map_err(|error| error.into_iter().map(|e| e.to_string()).collect())
    }

    fn errors(source: &str) -> Vec<String> {
        run(source).expect_err("expected derive errors")
    }

    fn one_error(source: &str, needle: &str) {
        let errors = errors(source);
        assert!(errors.iter().any(|e| e.contains(needle)), "{needle:?} not in {errors:?}");
    }

    fn compact(tokens: &str) -> String {
        tokens.split_whitespace().collect()
    }

    #[test]
    fn field_metadata_is_emitted_and_old_keys_load_like_aliases() {
        let t = compact(
            &run(r#"
                struct S {
                    #[config(
                        alias = "p",
                        renamed_from = "old",
                        guarded,
                        validate = forgeconf::validators::range(1024..=65535),
                        validate = ::forgeconf::validators::ensure_https,
                        validate = validators::non_empty(),
                        validate = custom_check,
                    )]
                    port: u16,
                    #[config(renamed_from = "gone")]
                    plain: u8,
                }
            "#)
            .expect("expands"),
        );
        for needle in [
            ".guarded()",
            ".renamed_from(&[\"old\"])",
            ".renamed_from(&[\"gone\"])",
            ".aliases(&[\"p\",\"old\"])",
            ".validators(&[\"range(1024..=65535)\",\"ensure_https\",\"non_empty()\",\"\
             custom_check\"])",
            "::forgeconf::__private::field_validated::<u16>(node,__table,&[\"port\",\"p\",\"old\"\
             ],false,",
            "field_or_record::<u8>(&mut__errors,node,__table,&[\"plain\",\"gone\"],false,",
            "::forgeconf::__private::field_owned_validated::<u16>(&mut__owned,&[\"port\",\"p\",\"\
             old\"],false,",
        ] {
            assert!(t.contains(needle), "{needle} missing in {t}");
        }
        let plain = compact(&run("struct S { a: u8 }").expect("expands"));
        for absent in [".guarded()", ".renamed_from(", ".validators("] {
            assert!(!plain.contains(absent), "{absent} emitted without its attribute: {plain}");
        }
    }

    #[test]
    fn insensitive_fields_record_it_in_their_info() {
        let t = compact(&run("struct S { #[config(insensitive)] a: u8, b: u8 }").expect("expands"));
        assert_eq!(t.matches(".insensitive()").count(), 1, "{t}");
        let variant =
            compact(&run("enum E { V { #[config(insensitive)] a: u8 } }").expect("expands"));
        assert!(variant.contains(".insensitive()"), "{variant}");
    }

    #[test]
    fn struct_variant_fields_take_the_new_attributes() {
        let t = compact(
            &run("enum E { V { #[config(renamed_from = \"old\", guarded)] a: u8 } }")
                .expect("expands"),
        );
        assert!(t.contains(".renamed_from(&[\"old\"])") && t.contains(".guarded()"), "{t}");
        assert!(t.contains("&[\"a\",\"old\"]"), "{t}");
    }

    #[test]
    fn rejects_renamed_from_that_repeats_a_key() {
        let repeats = |source: &str| {
            let errors = errors(source);
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert!(errors[0].contains("`renamed_from = \"x\"` repeats"), "{errors:?}");
        };
        repeats("struct S { #[config(alias = \"x\", renamed_from = \"x\")] a: u8 }");
        repeats("struct S { #[config(rename = \"x\", renamed_from = \"x\")] a: u8 }");
        repeats("struct S { #[config(renamed_from = \"x\", renamed_from = \"x\")] a: u8 }");
        one_error(
            "struct S { a: u8, #[config(renamed_from = \"a\")] b: u8 }",
            "duplicate key \"a\"",
        );
    }

    #[test]
    fn guarded_and_renamed_from_follow_the_alias_position_rules() {
        for key in ["guarded", "renamed_from = \"o\""] {
            let skipped = format!("struct S {{ #[config({key}, skip)] a: u8 }}");
            one_error(&skipped, "cannot be combined with `skip`");
            let flat = format!("struct S {{ #[config({key}, flatten)] a: A }}");
            one_error(&flat, "cannot be combined with `flatten`");
            let on_struct = format!("#[config({key})] struct S {{ a: u8 }}");
            one_error(&on_struct, "not allowed on a struct");
            let on_enum = format!("#[config({key})] enum E {{ A }}");
            one_error(&on_enum, "not allowed on an enum");
            let on_variant = format!("enum E {{ #[config({key})] A }}");
            one_error(&on_variant, "not allowed on a variant");
            let on_newtype = format!("struct P(#[config({key})] u8);");
            one_error(&on_newtype, "newtype struct");
        }
        one_error("struct S { #[config(guarded = true)] a: u8 }", "takes no value");
        one_error("struct S { #[config(renamed_from)] a: u8 }", "expected `=`");
    }

    #[test]
    fn to_node_writes_only_the_primary_key() {
        let t = to_node("struct S { #[config(renamed_from = \"old\", guarded)] a: u8 }");
        assert!(t.contains("::forgeconf::__private::put(&mut__table,\"a\","), "{t}");
        assert!(!t.contains("old"), "{t}");
    }

    fn unknown(source: &str) -> String {
        errors(source).into_iter().next().expect("an error")
    }

    #[test]
    fn unknown_key_names_the_forgeconf_spelling() {
        let field_keys = "rename, alias, renamed_from, default, env, flag, short, skip_cli, \
                          insensitive, validate, sensitive, guarded, deprecated, skip, flatten";
        assert_eq!(
            unknown("struct S { #[config(default_value = 1)] a: u8 }"),
            format!(
                "unknown `config` key `default_value`: use `default = EXPR`; valid field keys: \
                 {field_keys}"
            ),
        );
        for (key, hint) in [
            ("long", "use `flag = \"name\"`"),
            ("help", "use a `///` doc comment"),
            (
                "skip_serializing_if",
                "forgeconf has no per-direction skip, `skip` leaves the field out of loading and \
                 writing, `sensitive` keeps it out of saved files",
            ),
            ("deserialize_with", "implement `FromNode` (and `ToNode`) for the field type"),
            ("nested", "nested structs need no attribute"),
            ("redact", "use `sensitive`"),
            ("required", "fields are required unless they have `default` or are `Option`"),
            ("value_parser", "use `validate = EXPR` or implement `FromNode`"),
            ("hidden", "`skip_cli` removes the flag, there is no hidden flag"),
        ] {
            let message = unknown(&format!("struct S {{ #[config({key})] a: u8 }}"));
            assert!(message.contains(&format!("`{key}`: {hint}; valid field keys: ")), "{message}");
        }
        let message = unknown("#[config(env_prefix_all = \"A_\")] struct S { a: u8 }");
        assert!(message.contains("use `env_prefix = \"APP_\"` on the struct; valid struct keys: "));
        let message = unknown("#[config(untagged)] enum E { A }");
        assert!(message.contains("not supported, use `tag = \"type\"`"), "{message}");
        assert!(message.ends_with("valid enum keys: rename_all, tag"), "{message}");
        let message = unknown("#[config(rename_all_fields = \"x\")] enum E { A }");
        assert!(message.contains("use `rename_all` on each variant's struct"), "{message}");
    }

    #[test]
    fn unknown_key_suggests_the_closest_valid_key() {
        assert_eq!(
            unknown("struct S { #[config(sensitve)] a: u8 }")
                .split(';')
                .next(),
            Some("unknown `config` key `sensitve`: did you mean `sensitive`"),
        );
        let message = unknown("enum E { #[config(renam = \"x\")] A }");
        assert_eq!(
            message,
            "unknown `config` key `renam`: did you mean `rename`; valid variant keys: rename, \
             alias"
        );
    }

    #[test]
    fn unknown_key_without_a_hint_lists_the_valid_keys() {
        assert_eq!(
            unknown("struct P(#[config(zzzzzz)] u8);"),
            "unknown `config` key `zzzzzz`: valid newtype field keys: validate"
        );
        let message = unknown("struct S { #[config(zzzzzz)] a: u8 }");
        assert!(!message.contains("did you mean") && message.contains("valid field keys: rename"));
    }

    #[test]
    fn rejects_generics_and_lifetimes() {
        one_error("struct S<T> { a: T }", "generic types");
        one_error("struct S<'a> { a: &'a str }", "lifetimes");
    }

    #[test]
    fn rejects_unions_unit_and_wide_tuples() {
        one_error("union U { a: u8 }", "unions");
        one_error("struct S;", "unit structs");
        one_error("struct S(u8, u8);", "exactly one field");
        one_error("enum E { A(u8, u8) }", "exactly one field");
    }

    #[test]
    fn rejects_deny_unknown_fields_with_flatten() {
        one_error(
            "#[config(deny_unknown_fields)] struct S { #[config(flatten)] a: A }",
            "cannot be combined with `flatten`",
        );
    }

    #[test]
    fn rejects_default_with_skip() {
        one_error(
            "struct S { #[config(default, skip)] a: u8 }",
            "`default` cannot be combined with `skip`",
        );
    }

    #[test]
    fn rejects_unknown_key_and_keeps_going() {
        let errors = errors("struct S { #[config(bogus = 1, skip_cli, nope)] a: u8 }");
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors[0].contains("unknown `config` key `bogus`"));
        assert!(errors[1].contains("unknown `config` key `nope`"));
    }

    #[test]
    fn short_needs_char_literal() {
        one_error("struct S { #[config(short = \"c\")] a: u8 }", "single character literal");
        one_error("struct S { #[config(short = 5)] a: u8 }", "single character literal");
        assert!(run("struct S { #[config(short = 'c')] a: u8 }").is_ok());
    }

    #[test]
    fn rejects_wrong_position() {
        one_error(
            "#[config(rename = \"x\")] struct S { a: u8 }",
            "`rename` is not allowed on a struct",
        );
        one_error("struct S { #[config(env_prefix = \"A_\")] a: u8 }", "not allowed on a field");
        one_error("#[config(file = \"a.toml\")] enum E { A }", "`file` is not allowed on an enum");
        one_error("enum E { #[config(tag = \"t\")] A }", "`tag` is not allowed on a variant");
        one_error("struct P(#[config(default)] u8);", "newtype struct");
        one_error(
            "#[config(rename_all = \"kebab-case\")] struct P(u8);",
            "not allowed on a newtype struct",
        );
    }

    #[test]
    fn rejects_bad_values() {
        one_error(
            "#[config(rename_all = \"Title\")] struct S { a: u8 }",
            "unknown rename_all style",
        );
        one_error(
            "#[config(file(format = \"xml\", path = \"a\"))] struct S { a: u8 }",
            "unknown format",
        );
        one_error("#[config(file(format = \"toml\"))] struct S { a: u8 }", "requires `path");
        one_error("#[config(file(path = \"a\", priority = 300))] struct S { a: u8 }", "too large");
        one_error("struct S { #[config(skip = true)] a: u8 }", "takes no value");
        one_error("struct S { #[config(rename = \"a\", rename = \"b\")] a: u8 }", "duplicate");
    }

    #[test]
    fn rejects_duplicate_keys() {
        one_error("struct S { a: u8, #[config(rename = \"a\")] b: u8 }", "duplicate key \"a\"");
        one_error("enum E { A, #[config(alias = \"A\")] B }", "duplicate variant key");
    }

    #[test]
    fn combines_errors_across_items() {
        let errors = errors(
            "struct S<T> { #[config(default, skip)] a: u8, #[config(short = 1)] b: u8, \
             #[config(env_prefix = \"X\")] c: T }",
        );
        assert!(errors.len() >= 4, "{errors:?}");
    }

    #[test]
    fn struct_expansion_shape() {
        let tokens = run(r#"
            /// Server settings.
            #[config(file = "app.toml", file(path = "local.json", format = "yml", priority = 20, optional))]
            #[config(env_prefix = "APP_", rename_all = "kebab-case", deny_unknown_fields, validate = check)]
            struct Server {
                /// Listen port.
                #[config(default = 8080, alias = "p", env = "PORT", flag = "port", short = 'p', validate = positive)]
                listen_port: u16,
                #[config(sensitive, default = "x", deprecated = "use token")]
                api_key: String,
                #[config(skip)]
                cache: Vec<u8>,
            }
        "#)
        .expect("expands");
        let t = compact(&tokens);
        for needle in [
            "impl::forgeconf::FromNodeforServer",
            "let__table=::forgeconf::__private::table(node,\"Server\")?;",
            "::forgeconf::__private::field_validated::<u16>(node,__table,&[\"listen-port\",\"p\"],\
             false,",
            "::core::option::Option::Some(||8080)",
            "::forgeconf::__private::field::<String>(node,__table,&[\"api-key\"],false,",
            "::core::option::Option::Some(||::core::convert::Into::into(\"x\"))",
            ".map_err(::forgeconf::ConfigError::redacted)",
            "cache:::core::default::Default::default()",
            "::forgeconf::__private::unknown_keys(__table,&[\"listen-port\",\"p\",\"api-key\"],&\
             [],&mut__errors);",
            "__errors.take((check)(&__value));",
            "iflet(::core::option::Option::Some(__f0),::core::option::Option::Some(__f1),)=(__f0,\
             __f1,)",
            "static__FIELDS:[::forgeconf::FieldInfo;2usize]",
            ".default_text(\"8080\")",
            ".default_literal(\"8080\")",
            ".default_text(\"x\")",
            ".default_literal(\"\\\"x\\\"\")",
            ".optional(||true)",
            ".short('p')",
            ".deprecated(\"usetoken\")",
            ".sensitive()",
            ".doc(\"Listenport.\")",
            ".env_prefix(\"APP_\")",
            ".doc(\"Serversettings.\")",
            "::forgeconf::ConfigFile::new(\"app.toml\")",
            ".format(::forgeconf::FileFormat::Yaml).priority(20u8).optional()",
            "impl::core::fmt::DebugforServer",
            ".field(\"api_key\",&::core::format_args!(\"***\"))",
        ] {
            assert!(t.contains(needle), "{needle} missing in {t}");
        }
    }

    #[test]
    fn newtype_expansion_delegates() {
        let t = compact(
            &run("#[config(file = \"p.toml\")] struct Port(#[config(validate = nonzero)] u16);")
                .expect("expands"),
        );
        assert!(t.contains("<u16as::forgeconf::FromNode>::from_missing().map(Self)"));
        assert!(t.contains("<u16as::forgeconf::FromNode>::shape()"));
        assert!(t.contains("(nonzero)(&__value)"));
        assert!(t.contains("impl::forgeconf::ConfigforPort"));
    }

    #[test]
    fn enum_expansion_shape() {
        let t = compact(
            &run(r#"
                #[config(rename_all = "snake_case")]
                enum Backend {
                    /// In memory.
                    InMemory,
                    #[config(alias = "pg")]
                    Postgres { host: String },
                    Redis(String),
                }
            "#)
            .expect("expands"),
        );
        for needle in [
            "const__EXPECTED:&[&str]=&[\"in_memory\"];",
            "\"in_memory\"=>::core::result::Result::Ok(Self::InMemory)",
            "\"postgres\"|\"pg\"=>",
            ".map_err(|e|e.at_key(\"postgres\"))",
            "::forgeconf::__private::scalar(node,\"oneof:in_memory\")?",
            "::forgeconf::VariantInfo::new(\"postgres\").data(||::forgeconf::Shape::Struct(&\
             __V1_INFO))",
            "::forgeconf::VariantInfo::new(\"redis\").data(<Stringas::forgeconf::FromNode>::shape)",
            "::forgeconf::Shape::Enum(&__INFO)",
        ] {
            assert!(t.contains(needle), "{needle} missing in {t}");
        }
        assert!(!t.contains("Config for"), "enums must not implement Config");
    }

    #[test]
    fn tagged_enum_reads_tag_key() {
        let t = compact(&run("#[config(tag = \"type\")] enum E { A, B(u8) }").expect("expands"));
        assert!(t.contains("__table.get(\"type\")"));
        assert!(t.contains(".tag(\"type\")"));
        assert!(t.contains("ConfigError::missing().at_key(\"type\")"));
    }

    #[test]
    fn struct_expansion_reads_owned_tables() {
        let t = compact(
            &run("struct S { a: u8, #[config(validate = v)] b: u8, #[config(skip)] c: u8 }")
                .expect("expands"),
        );
        for needle in [
            "fnfrom_node_owned(node:::forgeconf::ConfigNode,)",
            "::forgeconf::__private::OwnedTable::new(node,\"S\")?;",
            "::forgeconf::__private::field_owned_or_record::<u8>(&mut__errors,&mut__owned,&[\"a\"\
             ],false,",
            "::forgeconf::__private::field_owned_validated::<u8>(&mut__owned,&[\"b\"],false,",
        ] {
            assert!(t.contains(needle), "{needle} missing in {t}");
        }
    }

    #[test]
    fn owned_conversion_is_skipped_where_it_would_differ() {
        let flat = compact(&run("struct S { #[config(flatten)] a: A }").expect("expands"));
        assert!(!flat.contains("from_node_owned"), "{flat}");
        let collide = compact(
            &run("struct S { #[config(insensitive)] a: u8, #[config(rename = \"A\")] b: u8 }")
                .expect("expands"),
        );
        assert!(!collide.contains("from_node_owned"), "{collide}");
        let units = compact(&run("enum E { A, B }").expect("expands"));
        assert!(!units.contains("from_node_owned"), "{units}");
    }

    #[test]
    fn newtype_and_enum_expansions_consume_owned_nodes() {
        let t = compact(&run("struct P(#[config(validate = v)] u16);").expect("expands"));
        assert!(t.contains("<u16as::forgeconf::FromNode>::from_node_owned(node)"));
        let t = compact(&run("struct P(u16);").expect("expands"));
        assert!(t.contains("<u16as::forgeconf::FromNode>::from_node_owned(node).map(Self)"));
        let t = compact(&run("enum E { A, B(u8), C { x: u8 } }").expect("expands"));
        for needle in [
            "::forgeconf::__private::single_entry(node)?",
            "::forgeconf::__private::Single::Entry(__key,__value)",
            "<u8as::forgeconf::FromNode>::from_node_owned(__value)",
            "::forgeconf::__private::OwnedTable::new(__value,\"E::C\")?;",
        ] {
            assert!(t.contains(needle), "{needle} missing in {t}");
        }
        let t = compact(
            &run("#[config(tag = \"t\")] enum E { A, B(u8), C { x: u8 } }").expect("expands"),
        );
        for needle in [
            "let__variant:usize=",
            "<u8as::forgeconf::FromNode>::from_node_owned(node).map(Self::B)",
            "::forgeconf::__private::OwnedTable::new(node,\"E\")?;",
        ] {
            assert!(t.contains(needle), "{needle} missing in {t}");
        }
    }

    fn to_node(source: &str) -> String {
        let input = syn::parse_str(source).expect("test input parses");
        compact(
            &crate::expand_to_node::expand(&input)
                .expect("expands")
                .to_string(),
        )
    }

    fn to_node_errors(source: &str) -> Vec<String> {
        let input = syn::parse_str(source).expect("test input parses");
        let error = crate::expand_to_node::expand(&input).expect_err("expected derive errors");
        error.into_iter().map(|e| e.to_string()).collect()
    }

    #[test]
    fn to_node_struct_expansion_shape() {
        let t = to_node(
            r#"
            #[config(rename_all = "kebab-case")]
            struct Server {
                listen_port: u16,
                #[config(rename = "TOKEN", sensitive)]
                api_key: String,
                #[config(flatten)]
                limits: Limits,
                #[config(skip)]
                cache: Vec<u8>,
            }
        "#,
        );
        for needle in [
            "impl::forgeconf::ToNodeforServer",
            "fnto_node(&self)->::forgeconf::ConfigNode",
            "letmut__table=::forgeconf::Table::new();",
            "::forgeconf::__private::put(&mut__table,\"listen-port\",\
             ::forgeconf::ToNode::to_node(&self.listen_port));",
            "::forgeconf::__private::put(&mut__table,\"TOKEN\",::forgeconf::ToNode::to_node(&self.\
             api_key));",
            "::forgeconf::__private::put_flat(&mut__table,::forgeconf::ToNode::to_node(&self.\
             limits));",
            "::forgeconf::ConfigNode::table(",
        ] {
            assert!(t.contains(needle), "{needle} missing in {t}");
        }
        assert!(!t.contains("cache"), "skipped fields are not written: {t}");
    }

    #[test]
    fn to_node_newtype_delegates() {
        let t = to_node("struct Port(#[config(validate = nonzero)] u16);");
        assert!(t.contains("::forgeconf::ToNode::to_node(&self.0)"), "{t}");
    }

    #[test]
    fn to_node_external_enum_shape() {
        let t = to_node(
            r#"
            #[config(rename_all = "snake_case")]
            enum Backend {
                InMemory,
                #[config(alias = "pg")]
                Postgres { host: String, #[config(skip)] pool: u8 },
                Redis(String),
            }
        "#,
        );
        for needle in [
            "Self::InMemory=>::forgeconf::ConfigNode::scalar(\"in_memory\"),",
            "Self::Postgres{host:__f0,..}=>::forgeconf::__private::entry(\"postgres\",\
             ::forgeconf::ConfigNode::table(",
            "::forgeconf::__private::put(&mut__table,\"host\",::forgeconf::ToNode::to_node(__f0));",
            "Self::Redis(__value)=>::forgeconf::__private::entry(\"redis\",\
             ::forgeconf::ToNode::to_node(__value)),",
        ] {
            assert!(t.contains(needle), "{needle} missing in {t}");
        }
        assert!(!t.contains("\"pg\"") && !t.contains("pool"), "{t}");
    }

    #[test]
    fn to_node_tagged_enum_shape() {
        let t = to_node("#[config(tag = \"type\")] enum E { A, B(u8), C { x: u8 } }");
        for needle in [
            "Self::A=>::forgeconf::__private::tagged(\"type\",\"A\",\
             ::forgeconf::ConfigNode::null()),",
            "Self::B(__value)=>::forgeconf::__private::tagged(\"type\",\"B\",\
             ::forgeconf::ToNode::to_node(__value)),",
            "Self::C{x:__f0,..}=>::forgeconf::__private::tagged(\"type\",\"C\",",
        ] {
            assert!(t.contains(needle), "{needle} missing in {t}");
        }
    }

    #[test]
    fn to_node_reports_the_config_attribute_errors() {
        let has = |source: &str, needle: &str| {
            let errors = to_node_errors(source);
            assert!(errors.iter().any(|e| e.contains(needle)), "{needle:?} not in {errors:?}");
        };
        has("struct S<T> { a: T }", "`ToNode` cannot be derived for generic types");
        has("struct S;", "unit structs cannot derive `ToNode`");
        has("union U { a: u8 }", "unions");
        has("struct S(u8, u8);", "exactly one field");
        has("struct S { #[config(default, skip)] a: u8 }", "`default` cannot be combined");
        has("struct S { a: u8, #[config(rename = \"a\")] b: u8 }", "duplicate key \"a\"");
        has("enum E { A, #[config(alias = \"A\")] B }", "duplicate variant key");
        has("enum E {}", "enums without variants");
    }
}
