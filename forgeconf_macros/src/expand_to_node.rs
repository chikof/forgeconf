//! `#[derive(ToNode)]`: the inverse of the `FromNode` expansion. Keys come
//! from the same attribute parsing, so what it writes is what the loader
//! reads.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Data, DataEnum, DeriveInput, Error, Fields, FieldsNamed, FieldsUnnamed};

use crate::attr::{Errors, enum_attrs, field_attrs, struct_attrs};
use crate::expand_enum::{Kind, Variant, parse_variants};
use crate::expand_struct::{FieldDef, parse_fields};

/// Expansion entry point, free of `proc_macro` types so unit tests can call it.
pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut errors = Errors::default();
    if !input.generics.params.is_empty() {
        errors.push(Error::new_spanned(
            &input.generics,
            "`ToNode` cannot be derived for generic types or types with lifetimes",
        ));
    }
    let body = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => named_struct(input, named, &mut errors),
            Fields::Unnamed(unnamed) if unnamed.unnamed.len() == 1 => {
                newtype(input, unnamed, &mut errors)
            },
            Fields::Unnamed(unnamed) => {
                errors.push(Error::new_spanned(
                    unnamed,
                    "tuple structs must have exactly one field; use a named struct instead",
                ));
                TokenStream::new()
            },
            Fields::Unit => {
                errors
                    .push(Error::new_spanned(&input.ident, "unit structs cannot derive `ToNode`"));
                TokenStream::new()
            },
        },
        Data::Enum(data) => enumeration(input, data, &mut errors),
        Data::Union(_) => {
            errors.push(Error::new_spanned(&input.ident, "`ToNode` cannot be derived for unions"));
            TokenStream::new()
        },
    };
    let ident = &input.ident;
    errors.finish(quote! {
        #[automatically_derived]
        impl ::forgeconf::ToNode for #ident {
            fn to_node(&self) -> ::forgeconf::ConfigNode {
                #body
            }
        }
    })
}

/// A block evaluating to the `Table` of `fields`, each value read through
/// `access`. A null value leaves its key out, a flattened field's entries
/// merge into the table, and a skipped field is not written.
fn table_expr(
    fields: &[FieldDef],
    access: impl Fn(usize, &FieldDef) -> TokenStream,
) -> TokenStream {
    let puts = fields
        .iter()
        .enumerate()
        .filter(|(_, field)| !field.attrs.skip)
        .map(|(index, field)| {
            let node = {
                let value = access(index, field);
                quote!(::forgeconf::ToNode::to_node(#value))
            };
            if field.attrs.flatten {
                quote!(::forgeconf::__private::put_flat(&mut __table, #node);)
            } else {
                let key = &field.key;
                quote!(::forgeconf::__private::put(&mut __table, #key, #node);)
            }
        });
    quote! {{
        #[allow(unused_mut)]
        let mut __table = ::forgeconf::Table::new();
        #(#puts)*
        __table
    }}
}

fn named_struct(input: &DeriveInput, named: &FieldsNamed, errors: &mut Errors) -> TokenStream {
    let attrs = struct_attrs(&input.attrs, false, errors);
    let fields = parse_fields(named, attrs.rename_all, errors);
    let table = table_expr(&fields, |_, field| {
        let ident = &field.ident;
        quote!(&self.#ident)
    });
    quote!(::forgeconf::ConfigNode::table(#table))
}

fn newtype(input: &DeriveInput, unnamed: &FieldsUnnamed, errors: &mut Errors) -> TokenStream {
    struct_attrs(&input.attrs, true, errors);
    if let Some(field) = unnamed.unnamed.first() {
        field_attrs(&field.attrs, true, errors);
    }
    quote!(::forgeconf::ToNode::to_node(&self.0))
}

fn enumeration(input: &DeriveInput, data: &DataEnum, errors: &mut Errors) -> TokenStream {
    let attrs = enum_attrs(&input.attrs, errors);
    if data.variants.is_empty() {
        errors.push(Error::new_spanned(
            &input.ident,
            "enums without variants cannot derive `ToNode`",
        ));
    }
    let variants = parse_variants(data, attrs.rename_all, errors);
    let tag = attrs.tag.as_ref().map(syn::LitStr::value);
    let arms = variants.iter().map(|variant| arm(variant, tag.as_deref()));
    quote!(match self { #(#arms)* })
}

/// One `match` arm. Without a tag a unit variant is its key and a data
/// variant is a one-key table; with a tag the payload's table gets the tag
/// key added.
fn arm(variant: &Variant, tag: Option<&str>) -> TokenStream {
    let (ident, key) = (&variant.ident, &variant.key);
    let wrap = |payload: TokenStream| match tag {
        Some(tag) => quote!(::forgeconf::__private::tagged(#tag, #key, #payload)),
        None => quote!(::forgeconf::__private::entry(#key, #payload)),
    };
    match &variant.kind {
        Kind::Unit => {
            let node = match tag {
                Some(_) => wrap(quote!(::forgeconf::ConfigNode::null())),
                None => quote!(::forgeconf::ConfigNode::scalar(#key)),
            };
            quote!(Self::#ident => #node,)
        },
        Kind::Newtype(_) => {
            let node = wrap(quote!(::forgeconf::ToNode::to_node(__value)));
            quote!(Self::#ident(__value) => #node,)
        },
        Kind::Struct(fields) => {
            let binding = |index: usize| format_ident!("__f{}", index);
            let bound = fields
                .iter()
                .enumerate()
                .filter(|(_, field)| !field.attrs.skip)
                .map(|(index, field)| {
                    let (name, var) = (&field.ident, binding(index));
                    quote!(#name: #var,)
                });
            let table = table_expr(fields, |index, _| {
                let var = binding(index);
                quote!(#var)
            });
            let node = wrap(quote!(::forgeconf::ConfigNode::table(#table)));
            quote!(Self::#ident { #(#bound)* .. } => #node,)
        },
    }
}
