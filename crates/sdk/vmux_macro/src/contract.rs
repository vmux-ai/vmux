use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Data, DeriveInput, Path, Token, parse_quote};

#[derive(Clone)]
pub(crate) struct WirePaths {
    pub(crate) serde: Path,
    pub(crate) rkyv: Path,
    pub(crate) serde_crate_attr: Option<String>,
    pub(crate) rkyv_crate_attr: Option<Path>,
}

impl Default for WirePaths {
    fn default() -> Self {
        Self {
            serde: parse_quote!(::serde),
            rkyv: parse_quote!(::rkyv),
            serde_crate_attr: None,
            rkyv_crate_attr: None,
        }
    }
}

impl From<(Option<Path>, Option<Path>)> for WirePaths {
    fn from((serde, rkyv): (Option<Path>, Option<Path>)) -> Self {
        let serde_crate_attr = serde
            .as_ref()
            .map(|path| quote!(#path).to_string().replace(' ', ""));
        let rkyv_crate_attr = rkyv.clone();
        Self {
            serde: serde.unwrap_or_else(|| parse_quote!(::serde)),
            rkyv: rkyv.unwrap_or_else(|| parse_quote!(::rkyv)),
            serde_crate_attr,
            rkyv_crate_attr,
        }
    }
}

impl ToTokens for WirePaths {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        if let Some(text) = &self.serde_crate_attr {
            quote!(#[serde(crate = #text)]).to_tokens(tokens);
        }
        if let Some(path) = &self.rkyv_crate_attr {
            quote!(#[rkyv(crate = #path)]).to_tokens(tokens);
        }
    }
}

pub(crate) fn expand(
    args: TokenStream,
    mut input: DeriveInput,
    paths: &WirePaths,
) -> syn::Result<TokenStream> {
    let args = Punctuated::<Path, Token![,]>::parse_terminated.parse2(args)?;
    let recursive = args.iter().any(|arg| arg.is_ident("recursive"));
    let derives = args.iter().filter(|arg| !arg.is_ident("recursive"));
    if recursive {
        add_recursive_rkyv_attributes(&mut input, paths);
    }
    Ok(expand_with_derives(input, derives, paths))
}

fn add_recursive_rkyv_attributes(input: &mut DeriveInput, paths: &WirePaths) {
    let rkyv = &paths.rkyv;
    input.attrs.push(parse_quote!(
        #[rkyv(serialize_bounds(
            __S: #rkyv::ser::Writer + #rkyv::ser::Allocator,
            __S::Error: #rkyv::rancor::Source
        ))]
    ));
    input.attrs.push(parse_quote!(
        #[rkyv(deserialize_bounds(__D::Error: #rkyv::rancor::Source))]
    ));
    input.attrs.push(parse_quote!(
        #[rkyv(bytecheck(bounds(
            __C: #rkyv::validation::ArchiveContext,
            __C::Error: #rkyv::rancor::Source
        )))]
    ));
    match &mut input.data {
        Data::Struct(item) => add_omit_bounds(&mut item.fields),
        Data::Enum(item) => {
            for variant in &mut item.variants {
                add_omit_bounds(&mut variant.fields);
            }
        }
        Data::Union(item) => {
            for field in &mut item.fields.named {
                field.attrs.push(parse_quote!(#[rkyv(omit_bounds)]));
            }
        }
    }
}

fn add_omit_bounds(fields: &mut syn::Fields) {
    for field in fields {
        field.attrs.push(parse_quote!(#[rkyv(omit_bounds)]));
    }
}

pub(crate) fn expand_with_derives<'a>(
    input: DeriveInput,
    derives: impl IntoIterator<Item = &'a Path>,
    paths: &WirePaths,
) -> TokenStream {
    let unit =
        matches!(&input.data, Data::Struct(item) if matches!(item.fields, syn::Fields::Unit));
    let mut extra_derives = Vec::<Path>::new();
    if unit {
        extra_derives.extend([parse_quote!(Copy), parse_quote!(Default), parse_quote!(Eq)]);
    }
    for derive in derives {
        let Some(name) = derive.segments.last() else {
            extra_derives.push(derive.clone());
            continue;
        };
        if matches!(
            name.ident.to_string().as_str(),
            "Debug" | "Clone" | "PartialEq" | "Serialize" | "Deserialize" | "Archive"
        ) {
            continue;
        }
        if extra_derives.iter().any(|existing| {
            existing
                .segments
                .last()
                .is_some_and(|existing| existing.ident == name.ident)
        }) {
            continue;
        }
        extra_derives.push(derive.clone());
    }
    let serde = &paths.serde;
    let rkyv = &paths.rkyv;
    quote! {
        #[derive(
            Debug,
            Clone,
            PartialEq,
            #serde::Serialize,
            #serde::Deserialize,
            #rkyv::Archive,
            #rkyv::Serialize,
            #rkyv::Deserialize,
            #(#extra_derives),*
        )]
        #paths
        #input
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::{Item, parse_quote, parse2};

    #[test]
    fn contract_adds_serialization_derives_and_requested_extras() {
        let output = expand(
            quote! { Copy, Eq },
            parse_quote! { pub struct Event { value: u32 } },
            &WirePaths::default(),
        )
        .unwrap();
        let file = parse2::<syn::File>(output).unwrap();
        let Item::Struct(item) = &file.items[0] else {
            panic!("expected struct");
        };
        let mut derives = Vec::new();
        item.attrs[0]
            .parse_nested_meta(|meta| {
                derives.push(
                    meta.path
                        .segments
                        .iter()
                        .map(|segment| segment.ident.to_string())
                        .collect::<Vec<_>>()
                        .join("::"),
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(
            derives,
            [
                "Debug",
                "Clone",
                "PartialEq",
                "serde::Serialize",
                "serde::Deserialize",
                "rkyv::Archive",
                "rkyv::Serialize",
                "rkyv::Deserialize",
                "Copy",
                "Eq",
            ]
        );
    }

    #[test]
    fn unit_contract_adds_value_derives_without_duplicates() {
        let output = expand(
            quote! { Copy, Eq },
            parse_quote! { pub struct Event; },
            &WirePaths::default(),
        )
        .unwrap();
        let file = parse2::<syn::File>(output).unwrap();
        let Item::Struct(item) = &file.items[0] else {
            panic!("expected struct");
        };
        let mut derives = Vec::new();
        item.attrs[0]
            .parse_nested_meta(|meta| {
                derives.push(
                    meta.path
                        .segments
                        .iter()
                        .map(|segment| segment.ident.to_string())
                        .collect::<Vec<_>>()
                        .join("::"),
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(
            derives,
            [
                "Debug",
                "Clone",
                "PartialEq",
                "serde::Serialize",
                "serde::Deserialize",
                "rkyv::Archive",
                "rkyv::Serialize",
                "rkyv::Deserialize",
                "Copy",
                "Default",
                "Eq",
            ]
        );
    }

    #[test]
    fn recursive_contract_owns_rkyv_bounds() {
        let output = expand(
            quote! { recursive, Eq },
            parse_quote! {
                pub enum Node {
                    Leaf(String),
                    Branch(Vec<Node>),
                }
            },
            &WirePaths::default(),
        )
        .unwrap();
        let file = parse2::<syn::File>(output).unwrap();
        let Item::Enum(item) = &file.items[0] else {
            panic!("expected enum");
        };
        assert_eq!(
            item.attrs
                .iter()
                .filter(|attribute| attribute.path().is_ident("rkyv"))
                .count(),
            3
        );
        assert!(item.variants.iter().all(|variant| {
            variant.fields.iter().all(|field| {
                field
                    .attrs
                    .iter()
                    .any(|attribute| attribute.path().is_ident("rkyv"))
            })
        }));
    }
}
