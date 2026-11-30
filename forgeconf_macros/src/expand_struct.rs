//! Struct and newtype expansion, plus the field machinery enum struct
//! variants reuse.

use std::collections::HashSet;
use std::fmt::Write;

use proc_macro2::{Delimiter, Group, Spacing, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::{
    Attribute,
    DataStruct,
    DeriveInput,
    Error,
    Expr,
    ExprLit,
    ExprUnary,
    Fields,
    FieldsNamed,
    Ident,
    Lit,
    Meta,
    MetaNameValue,
    Type,
    UnOp,
};

use crate::attr::{DefaultSpec, Errors, FieldAttrs, FileSpec, Format, field_attrs, struct_attrs};
use crate::case::Case;

pub(crate) struct FieldDef {
    pub ident: Ident,
    pub ty: Type,
    pub key: String,
    pub docs: Option<String>,
    pub attrs: FieldAttrs,
}

impl FieldDef {
    /// Reads a table key (not skipped, not flattened).
    fn is_keyed(&self) -> bool {
        !self.attrs.skip && !self.attrs.flatten
    }

    fn names(&self) -> impl Iterator<Item = String> + '_ {
        std::iter::once(self.key.clone()).chain(
            self.attrs
                .aliases
                .iter()
                .chain(&self.attrs.renamed_from)
                .map(syn::LitStr::value),
        )
    }
}

/// Whether the owned conversion reads these fields identically to the
/// borrowed one. It takes each child out of the table, so a flattened field
/// (which needs the whole node) rules it out, and so does a case-insensitive
/// field whose names match another field's names ignoring case: that field
/// would find a taken placeholder where the borrowed read finds the value.
pub(crate) fn owned_supported(fields: &[FieldDef]) -> bool {
    let keyed: Vec<&FieldDef> = fields.iter().filter(|f| f.is_keyed()).collect();
    if fields.iter().any(|f| f.attrs.flatten) {
        return false;
    }
    keyed.iter().enumerate().all(|(i, a)| {
        keyed.iter().enumerate().all(|(j, b)| {
            i == j
                || !(a.attrs.insensitive || b.attrs.insensitive)
                || a.names()
                    .all(|x| b.names().all(|y| !x.eq_ignore_ascii_case(&y)))
        })
    })
}

pub(crate) fn doc_string(attrs: &[Attribute]) -> Option<String> {
    let lines: Vec<String> = attrs
        .iter()
        .filter(|a| a.path().is_ident("doc"))
        .filter_map(|a| match &a.meta {
            Meta::NameValue(MetaNameValue {
                value: Expr::Lit(ExprLit { lit: Lit::Str(s), .. }),
                ..
            }) => Some(s.value().trim().to_owned()),
            _ => None,
        })
        .collect();
    if lines.is_empty() { None } else { Some(lines.join("\n")) }
}

// A `renamed_from` key that is already the field's key, an alias or an
// earlier `renamed_from` is an error; it is dropped so the generic duplicate
// check does not report it a second time.
fn drop_repeated_renamed_from(key: &str, attrs: &mut FieldAttrs, errors: &mut Errors) {
    let mut taken: HashSet<String> = attrs.aliases.iter().map(syn::LitStr::value).collect();
    taken.insert(key.to_owned());
    attrs.renamed_from.retain(|lit| {
        let fresh = taken.insert(lit.value());
        if !fresh {
            errors.push(Error::new(
                lit.span(),
                format!(
                    "`renamed_from = \"{}\"` repeats the field's key, an `alias` or another \
                     `renamed_from`",
                    lit.value()
                ),
            ));
        }
        fresh
    });
}

pub(crate) fn parse_fields(
    fields: &FieldsNamed,
    rename_all: Option<Case>,
    errors: &mut Errors,
) -> Vec<FieldDef> {
    let mut out = Vec::new();
    for field in &fields.named {
        let Some(ident) = field.ident.clone() else { continue };
        let mut attrs = field_attrs(&field.attrs, false, errors);
        let plain = ident.unraw().to_string();
        let key = match (&attrs.rename, rename_all) {
            (Some(lit), _) => lit.value(),
            (None, Some(case)) => case.apply_field(&plain),
            (None, None) => plain,
        };
        drop_repeated_renamed_from(&key, &mut attrs, errors);
        out.push(FieldDef {
            ident,
            ty: field.ty.clone(),
            key,
            docs: doc_string(&field.attrs),
            attrs,
        });
    }
    let mut seen = HashSet::new();
    for field in out.iter().filter(|f| f.is_keyed()) {
        for name in field.names() {
            if !seen.insert(name.clone()) {
                errors.push(Error::new(field.ident.span(), format!("duplicate key \"{name}\"")));
            }
        }
    }
    out
}

fn default_tokens(field: &FieldDef) -> TokenStream {
    let ty = &field.ty;
    match &field.attrs.default {
        None => quote!(::core::option::Option::None),
        Some(DefaultSpec::Trait) => {
            quote!(::core::option::Option::Some(<#ty as ::core::default::Default>::default))
        },
        Some(DefaultSpec::Expr(expr)) => {
            if matches!(**expr, Expr::Lit(ExprLit { lit: Lit::Str(_), .. })) {
                quote!(::core::option::Option::Some(|| ::core::convert::Into::into(#expr)))
            } else {
                quote!(::core::option::Option::Some(|| #expr))
            }
        },
    }
}

fn default_text(expr: &Expr) -> String {
    match expr {
        Expr::Lit(ExprLit { lit: Lit::Str(s), .. }) => s.value(),
        Expr::Lit(lit) => lit.to_token_stream().to_string(),
        other => compact(other.to_token_stream()),
    }
}

// The default as a literal that reads the same in TOML, JSON and YAML, or
// `None` when the expression is not a plain literal.
fn config_literal(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(ExprLit { lit, .. }) => literal_text(lit),
        Expr::Unary(ExprUnary { op: UnOp::Neg(_), expr, .. }) => match &**expr {
            Expr::Lit(ExprLit {
                lit: lit @ (Lit::Int(_) | Lit::Float(_)), ..
            }) => literal_text(lit).map(|text| format!("-{text}")),
            _ => None,
        },
        _ => None,
    }
}

fn literal_text(lit: &Lit) -> Option<String> {
    Some(match lit {
        Lit::Str(s) => json_quote(&s.value()),
        Lit::Char(c) => json_quote(&c.value().to_string()),
        Lit::Bool(b) => b.value.to_string(),
        Lit::Int(i) => i.base10_digits().to_owned(),
        Lit::Float(f) => {
            let digits = f.base10_digits();
            if digits.ends_with('.') { format!("{digits}0") } else { digits.to_owned() }
        },
        _ => return None,
    })
}

fn json_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < '\u{20}' || c == '\u{7f}' => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            },
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// Token streams print with a space between every token (`Log :: Info`);
// help text should read like the source (`Log::Info`).
fn compact(stream: TokenStream) -> String {
    let mut printer = Printer {
        out: String::new(),
        glue: true,
        unary: true,
        callable: false,
    };
    printer.stream(stream);
    printer.out
}

// `glue`: the next token follows with no space. `unary`: a `-`, `&` or `*`
// next is a prefix operator. `callable`: a `(` or `[` next is a call or an
// index.
struct Printer {
    out: String,
    glue: bool,
    unary: bool,
    callable: bool,
}

impl Printer {
    fn space(&mut self, stick: bool) {
        if !self.glue && !stick {
            self.out.push(' ');
        }
    }

    fn word(&mut self, text: &str, callable: bool) {
        self.space(false);
        self.out.push_str(text);
        self.glue = false;
        self.unary = false;
        self.callable = callable;
    }

    fn stream(&mut self, stream: TokenStream) {
        let mut trees = stream.into_iter().peekable();
        while let Some(tree) = trees.next() {
            match tree {
                TokenTree::Group(group) => self.group(&group),
                TokenTree::Ident(ident) => self.word(&ident.to_string(), true),
                TokenTree::Literal(literal) => self.word(&literal.to_string(), false),
                TokenTree::Punct(first) => {
                    let mut op = first.as_char().to_string();
                    let mut joint = first.spacing() == Spacing::Joint;
                    while joint {
                        let Some(TokenTree::Punct(next)) = trees.peek() else { break };
                        op.push(next.as_char());
                        joint = next.spacing() == Spacing::Joint;
                        trees.next();
                    }
                    let macro_bang =
                        self.callable && matches!(trees.peek(), Some(TokenTree::Group(_)));
                    self.operator(&op, macro_bang);
                },
            }
        }
    }

    fn group(&mut self, group: &Group) {
        let (open, close) = match group.delimiter() {
            Delimiter::Parenthesis => ("(", ")"),
            Delimiter::Bracket => ("[", "]"),
            Delimiter::Brace => ("{", "}"),
            Delimiter::None => {
                self.stream(group.stream());
                return;
            },
        };
        let stick = self.callable && open != "{";
        self.space(stick);
        self.out.push_str(open);
        self.glue = true;
        self.unary = true;
        self.callable = false;
        self.stream(group.stream());
        self.out.push_str(close);
        self.glue = false;
        self.unary = false;
        self.callable = true;
    }

    fn operator(&mut self, op: &str, macro_bang: bool) {
        match op {
            "," | ";" | "?" => {
                self.out.push_str(op);
                self.glue = false;
                self.unary = op != "?";
            },
            "::" | "." | ".." | "..=" => {
                self.out.push_str(op);
                self.glue = true;
                self.unary = true;
            },
            "!" => {
                self.space(macro_bang);
                self.out.push('!');
                self.glue = true;
                self.unary = true;
            },
            "-" | "&" | "*" if self.unary => {
                self.space(false);
                self.out.push_str(op);
                self.glue = true;
            },
            _ => {
                self.space(false);
                self.out.push_str(op);
                self.glue = false;
                self.unary = true;
            },
        }
        self.callable = false;
    }
}

// `validate = EXPR` as source text, without the path to forgeconf's own
// validators so `forgeconf::validators::range(1..=5)` reads `range(1..=5)`.
fn validator_text(expr: &Expr) -> String {
    const PREFIXES: [&str; 3] =
        ["::forgeconf::validators::", "forgeconf::validators::", "validators::"];
    let text = compact(expr.to_token_stream());
    let rest = PREFIXES.iter().find_map(|prefix| text.strip_prefix(prefix));
    rest.map_or_else(|| text.clone(), str::to_owned)
}

fn validate_tokens(field: &FieldDef) -> TokenStream {
    let ty = &field.ty;
    let validators = &field.attrs.validators;
    quote! {
        |__value: &#ty| {
            #( (#validators)(__value)?; )*
            ::core::result::Result::Ok(())
        }
    }
}

fn field_stmt(index: usize, field: &FieldDef, owned: bool) -> TokenStream {
    let var = quote::format_ident!("__f{}", index);
    let ty = &field.ty;
    if field.attrs.flatten {
        return quote! {
            let #var = __errors.take(<#ty as ::forgeconf::FromNode>::from_node(node));
        };
    }
    let names = field.names();
    let insensitive = field.attrs.insensitive;
    let default = default_tokens(field);
    let redact = field
        .attrs
        .sensitive
        .then(|| quote!(.map_err(::forgeconf::ConfigError::redacted)));
    let validated = !field.attrs.validators.is_empty();
    let validate = validated.then(|| {
        let validate = validate_tokens(field);
        quote!(, #validate)
    });
    if !validated && redact.is_none() {
        return if owned {
            quote! {
                let #var = ::forgeconf::__private::field_owned_or_record::<#ty>(&mut __errors, &mut __owned, &[#(#names),*], #insensitive, #default);
            }
        } else {
            quote! {
                let #var = ::forgeconf::__private::field_or_record::<#ty>(&mut __errors, node, __table, &[#(#names),*], #insensitive, #default);
            }
        };
    }
    if owned {
        let read = if validated { quote!(field_owned_validated) } else { quote!(field_owned) };
        return quote! {
            let #var = __errors.take(
                ::forgeconf::__private::#read::<#ty>(&mut __owned, &[#(#names),*], #insensitive, #default #validate)
                    #redact
            );
        };
    }
    let read = if validated { quote!(field_validated) } else { quote!(field) };
    quote! {
        let #var = __errors.take(
            ::forgeconf::__private::#read::<#ty>(node, __table, &[#(#names),*], #insensitive, #default #validate)
                #redact
        );
    }
}

/// Statements plus tail expression reading `fields` from `node` / `__table`
/// (or, when `owned`, from the `__owned` table being consumed) and building
/// `ctor { .. }`. The tail has type `Result<_, ConfigError>`.
pub(crate) fn from_table(
    fields: &[FieldDef],
    ctor: &TokenStream,
    deny_unknown_fields: bool,
    validators: &[Expr],
    owned: bool,
) -> TokenStream {
    let mut stmts = Vec::new();
    let mut vars = Vec::new();
    let mut inits = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let ident = &field.ident;
        if field.attrs.skip {
            inits.push(quote!(#ident: ::core::default::Default::default()));
            continue;
        }
        let var = quote::format_ident!("__f{}", index);
        stmts.push(field_stmt(index, field, owned));
        inits.push(quote!(#ident: #var));
        vars.push(var);
    }
    let unknown = deny_unknown_fields.then(|| {
        let known = fields.iter().filter(|f| f.is_keyed()).flat_map(FieldDef::names);
        let insensitive = fields
            .iter()
            .filter(|f| f.is_keyed() && f.attrs.insensitive)
            .flat_map(FieldDef::names);
        let table = if owned { quote!(__owned.table()) } else { quote!(__table) };
        quote!(::forgeconf::__private::unknown_keys(#table, &[#(#known),*], &[#(#insensitive),*], &mut __errors);)
    });
    let build = quote! {
        let __value = #ctor { #(#inits),* };
        #( __errors.take((#validators)(&__value)); )*
        __errors.finish(__value)
    };
    let finish = if vars.is_empty() {
        build
    } else {
        quote! {
            if let (#(::core::option::Option::Some(#vars),)*) = (#(#vars,)*) {
                #build
            } else {
                ::core::result::Result::Err(__errors.into_error())
            }
        }
    };
    quote! {
        #[allow(unused_mut)]
        let mut __errors = ::forgeconf::__private::Collector::new();
        #(#stmts)*
        #unknown
        #finish
    }
}

pub(crate) fn field_info(field: &FieldDef) -> TokenStream {
    let key = &field.key;
    let ty = &field.ty;
    let attrs = &field.attrs;
    let mut info = quote!(::forgeconf::FieldInfo::new(#key, <#ty as ::forgeconf::FromNode>::shape));
    if !attrs.aliases.is_empty() || !attrs.renamed_from.is_empty() {
        let aliases = attrs.aliases.iter().chain(&attrs.renamed_from);
        info = quote!(#info.aliases(&[#(#aliases),*]));
    }
    if !attrs.renamed_from.is_empty() {
        let old = &attrs.renamed_from;
        info = quote!(#info.renamed_from(&[#(#old),*]));
    }
    if let Some(doc) = &field.docs {
        info = quote!(#info.doc(#doc));
    }
    if let Some(env) = &attrs.env {
        info = quote!(#info.env(#env));
    }
    if let Some(flag) = &attrs.flag {
        info = quote!(#info.flag(#flag));
    }
    if let Some(short) = &attrs.short {
        info = quote!(#info.short(#short));
    }
    if attrs.skip_cli {
        info = quote!(#info.skip_cli());
    }
    if let Some(DefaultSpec::Expr(expr)) = &attrs.default {
        let text = default_text(expr);
        info = quote!(#info.default_text(#text));
        info = match config_literal(expr) {
            Some(literal) => quote!(#info.default_literal(#literal)),
            None => quote! {
                #info.default_node(|| {
                    #[allow(unused_imports)]
                    use ::forgeconf::__private::{ViaNone as _, ViaToNode as _};
                    let __value: #ty = #expr;
                    (&::forgeconf::__private::Probe(&__value)).node()
                })
            },
        };
    }
    info = if attrs.default.is_some() {
        quote!(#info.optional(|| true))
    } else {
        quote!(#info.optional(|| <#ty as ::forgeconf::FromNode>::from_missing().is_some()))
    };
    if attrs.sensitive {
        info = quote!(#info.sensitive());
    }
    if attrs.insensitive {
        info = quote!(#info.insensitive());
    }
    if attrs.guarded {
        info = quote!(#info.guarded());
    }
    if !attrs.validators.is_empty() {
        let texts = attrs.validators.iter().map(validator_text);
        info = quote!(#info.validators(&[#(#texts),*]));
    }
    if let Some(message) = &attrs.deprecated {
        info = quote!(#info.deprecated(#message));
    }
    if attrs.flatten {
        info = quote!(#info.flatten());
    }
    info
}

/// `static` field array named `fields_name` plus `static` struct info named
/// `info_name`, to be emitted inside a function body.
pub(crate) fn struct_info_statics(
    fields_name: &Ident,
    info_name: &Ident,
    type_name: &str,
    fields: &[FieldDef],
    docs: Option<&str>,
    env_prefix: Option<&str>,
) -> TokenStream {
    let infos: Vec<_> = fields
        .iter()
        .filter(|f| !f.attrs.skip)
        .map(field_info)
        .collect();
    let count = infos.len();
    let doc = docs.map(|d| quote!(.doc(#d)));
    let prefix = env_prefix.map(|p| quote!(.env_prefix(#p)));
    quote! {
        static #fields_name: [::forgeconf::FieldInfo; #count] = [#(#infos),*];
        static #info_name: ::forgeconf::StructInfo =
            ::forgeconf::StructInfo::new(#type_name, &#fields_name) #doc #prefix;
    }
}

fn config_impl(ident: &Ident, files: &[FileSpec]) -> TokenStream {
    let files = files.iter().map(|file| {
        let path = &file.path;
        let mut tokens = quote!(::forgeconf::ConfigFile::new(#path));
        if let Some(format) = file.format {
            let variant = match format {
                Format::Toml => quote!(Toml),
                Format::Json => quote!(Json),
                Format::Yaml => quote!(Yaml),
            };
            tokens = quote!(#tokens.format(::forgeconf::FileFormat::#variant));
        }
        if let Some(priority) = file.priority {
            tokens = quote!(#tokens.priority(#priority));
        }
        if file.optional {
            tokens = quote!(#tokens.optional());
        }
        quote!(.file(#tokens))
    });
    quote! {
        #[automatically_derived]
        impl ::forgeconf::Config for #ident {
            fn loader() -> ::forgeconf::Loader<Self> {
                ::forgeconf::Loader::new() #(#files)*
            }
        }
    }
}

fn debug_impl(ident: &Ident, fields: &[FieldDef]) -> TokenStream {
    let name = ident.unraw().to_string();
    let entries = fields.iter().map(|field| {
        let id = &field.ident;
        let label = id.unraw().to_string();
        if field.attrs.sensitive {
            quote!(.field(#label, &::core::format_args!("***")))
        } else {
            quote!(.field(#label, &self.#id))
        }
    });
    quote! {
        #[automatically_derived]
        impl ::core::fmt::Debug for #ident {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.debug_struct(#name) #(#entries)* .finish()
            }
        }
    }
}

pub(crate) fn expand(input: &DeriveInput, data: &DataStruct, errors: &mut Errors) -> TokenStream {
    match &data.fields {
        Fields::Named(named) => named_struct(input, named, errors),
        Fields::Unnamed(unnamed) if unnamed.unnamed.len() == 1 => newtype(input, unnamed, errors),
        Fields::Unnamed(unnamed) => {
            errors.push(Error::new_spanned(
                unnamed,
                "tuple structs must have exactly one field; use a named struct instead",
            ));
            TokenStream::new()
        },
        Fields::Unit => {
            errors.push(Error::new_spanned(&input.ident, "unit structs cannot derive `Config`"));
            TokenStream::new()
        },
    }
}

fn named_struct(input: &DeriveInput, named: &FieldsNamed, errors: &mut Errors) -> TokenStream {
    let ident = &input.ident;
    let name = ident.unraw().to_string();
    let attrs = struct_attrs(&input.attrs, false, errors);
    let fields = parse_fields(named, attrs.rename_all, errors);
    if let Some(span) = attrs.deny_unknown_fields {
        if fields.iter().any(|f| f.attrs.flatten) {
            errors.push(Error::new(
                span,
                "`deny_unknown_fields` cannot be combined with `flatten` fields",
            ));
        }
    }
    let deny = attrs.deny_unknown_fields.is_some();
    let body = from_table(&fields, &quote!(Self), deny, &attrs.validators, false);
    let owned = owned_supported(&fields).then(|| {
        let body = from_table(&fields, &quote!(Self), deny, &attrs.validators, true);
        quote! {
            fn from_node_owned(
                node: ::forgeconf::ConfigNode,
            ) -> ::core::result::Result<Self, ::forgeconf::ConfigError> {
                #[allow(unused_mut)]
                let mut __owned = ::forgeconf::__private::OwnedTable::new(node, #name)?;
                #body
            }
        }
    });
    let statics = struct_info_statics(
        &quote::format_ident!("__FIELDS"),
        &quote::format_ident!("__INFO"),
        &name,
        &fields,
        doc_string(&input.attrs).as_deref(),
        attrs.env_prefix.as_ref().map(syn::LitStr::value).as_deref(),
    );
    let config = config_impl(ident, &attrs.files);
    let debug = fields
        .iter()
        .any(|f| f.attrs.sensitive)
        .then(|| debug_impl(ident, &fields));
    quote! {
        #[automatically_derived]
        impl ::forgeconf::FromNode for #ident {
            fn from_node(
                node: &::forgeconf::ConfigNode,
            ) -> ::core::result::Result<Self, ::forgeconf::ConfigError> {
                let __table = ::forgeconf::__private::table(node, #name)?;
                #body
            }

            #owned

            // A struct field that is absent loads from an empty table when it
            // can, so a table of defaults needs no entry in the file. Kept out
            // of line: inlined, it grows the field helper that every present
            // key also runs through.
            #[cold]
            #[inline(never)]
            fn from_missing() -> ::core::option::Option<Self> {
                <Self as ::forgeconf::FromNode>::from_node(&::forgeconf::ConfigNode::null()).ok()
            }

            fn shape() -> ::forgeconf::Shape {
                #statics
                ::forgeconf::Shape::Struct(&__INFO)
            }
        }
        #config
        #debug
    }
}

fn newtype(input: &DeriveInput, unnamed: &syn::FieldsUnnamed, errors: &mut Errors) -> TokenStream {
    let ident = &input.ident;
    let attrs = struct_attrs(&input.attrs, true, errors);
    let Some(field) = unnamed.unnamed.first() else { return TokenStream::new() };
    let inner = &field.ty;
    let field_attrs = field_attrs(&field.attrs, true, errors);
    let validators = &field_attrs.validators;
    let config = config_impl(ident, &attrs.files);
    let owned_body = if validators.is_empty() {
        quote!(<#inner as ::forgeconf::FromNode>::from_node_owned(node).map(Self))
    } else {
        quote! {
            let __origin = node.origin().cloned();
            let __value = <#inner as ::forgeconf::FromNode>::from_node_owned(node)?;
            #(
                (#validators)(&__value)
                    .map_err(|e: ::forgeconf::ConfigError| e.with_origin(__origin.as_ref()))?;
            )*
            ::core::result::Result::Ok(Self(__value))
        }
    };
    quote! {
        #[automatically_derived]
        impl ::forgeconf::FromNode for #ident {
            fn from_node(
                node: &::forgeconf::ConfigNode,
            ) -> ::core::result::Result<Self, ::forgeconf::ConfigError> {
                let __value = <#inner as ::forgeconf::FromNode>::from_node(node)?;
                #(
                    (#validators)(&__value)
                        .map_err(|e: ::forgeconf::ConfigError| e.with_origin(node.origin()))?;
                )*
                ::core::result::Result::Ok(Self(__value))
            }

            fn from_node_owned(
                node: ::forgeconf::ConfigNode,
            ) -> ::core::result::Result<Self, ::forgeconf::ConfigError> {
                #owned_body
            }

            fn from_missing() -> ::core::option::Option<Self> {
                <#inner as ::forgeconf::FromNode>::from_missing().map(Self)
            }

            fn shape() -> ::forgeconf::Shape {
                <#inner as ::forgeconf::FromNode>::shape()
            }
        }
        #config
    }
}

#[cfg(test)]
mod test {
    use super::{config_literal, default_text, validator_text};

    #[test]
    fn default_text_reads_like_source() {
        let text = |src: &str| default_text(&syn::parse_str(src).expect("expression parses"));
        assert_eq!(text("Duration::from_secs(30)"), "Duration::from_secs(30)");
        assert_eq!(text("Log::Info"), "Log::Info");
        assert_eq!(text("vec![1, 2]"), "vec![1, 2]");
        assert_eq!(text("\"h\""), "h");
        assert_eq!(text("8080"), "8080");
    }

    #[test]
    fn validator_text_keeps_string_literals_verbatim() {
        let text = |src: &str| validator_text(&syn::parse_str(src).expect("expression parses"));
        assert_eq!(text(r#"one_of(["a (b)", "x . y"])"#), r#"one_of(["a (b)", "x . y"])"#);
        assert_eq!(text(r#"one_of(["a :: b", "c , d"])"#), r#"one_of(["a :: b", "c , d"])"#);
    }

    #[test]
    fn validator_text_reads_like_source() {
        let text = |src: &str| validator_text(&syn::parse_str(src).expect("expression parses"));
        assert_eq!(text("forgeconf::validators::range(1024..=65535)"), "range(1024..=65535)");
        assert_eq!(text("::forgeconf::validators::range(1 .. 5)"), "range(1..5)");
        assert_eq!(text("validators::range(..=5)"), "range(..=5)");
        assert_eq!(text("range(-5..=5)"), "range(-5..=5)");
        assert_eq!(text("range(..=-5)"), "range(..=-5)");
        assert_eq!(text("range(-5..)"), "range(-5..)");
        assert_eq!(text("ensure_https"), "ensure_https");
        assert_eq!(text("non_empty()"), "non_empty()");
        assert_eq!(text("len(1..=8)"), "len(1..=8)");
        assert_eq!(text("one_of([1, 2, 3])"), "one_of([1, 2, 3])");
        assert_eq!(text("check(a == -5, &x, !y)"), "check(a == -5, &x, !y)");
        assert_eq!(text("check(a - 5, a & b, vec![1])"), "check(a - 5, a & b, vec![1])");
    }

    #[test]
    fn config_literal_is_valid_in_every_format() {
        let literal = |src: &str| config_literal(&syn::parse_str(src).expect("expression parses"));
        assert_eq!(literal(r#""a\"b\nc""#).as_deref(), Some(r#""a\"b\nc""#));
        assert_eq!(literal(r#""\u{1}\u{7f}\\""#).as_deref(), Some(r#""\u0001\u007F\\""#));
        assert_eq!(literal("'x'").as_deref(), Some("\"x\""));
        assert_eq!(literal("1_000u32").as_deref(), Some("1000"));
        assert_eq!(literal("-5").as_deref(), Some("-5"));
        assert_eq!(literal("1.5").as_deref(), Some("1.5"));
        assert_eq!(literal("true").as_deref(), Some("true"));
        assert_eq!(literal("Log::Info"), None);
    }
}
