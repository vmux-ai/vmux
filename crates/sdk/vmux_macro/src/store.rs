use proc_macro2::{TokenStream, TokenTree};
use quote::quote;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::{Data, DeriveInput, Fields, Ident, Path, Token, Type};

pub(crate) struct Declaration {
    item: DeriveInput,
    crate_path: Option<Path>,
    args: Arguments,
}

impl TryFrom<(TokenStream, DeriveInput, Option<&str>)> for Declaration {
    type Error = syn::Error;

    fn try_from(
        (args, item, default_crate): (TokenStream, DeriveInput, Option<&str>),
    ) -> syn::Result<Self> {
        let crate_path = match default_crate {
            Some(path) => Some(syn::parse_str::<Path>(path)?),
            None => {
                Punctuated::<Type, Token![,]>::parse_terminated.parse2(args.clone())?;
                None
            }
        };
        if !matches!(&item.data, Data::Struct(data) if matches!(&data.fields, Fields::Unit)) {
            return Err(syn::Error::new_spanned(
                &item,
                "a store schema must be a unit struct",
            ));
        }
        if !item.generics.params.is_empty() {
            return Err(syn::Error::new_spanned(
                &item.generics,
                "a store schema cannot have generic parameters",
            ));
        }
        let args = syn::parse2::<Arguments>(args)?;
        if args.types.is_empty() {
            return Err(syn::Error::new_spanned(
                &item,
                "a store schema must declare at least one type",
            ));
        }
        Ok(Self {
            item,
            crate_path,
            args,
        })
    }
}

impl From<Declaration> for TokenStream {
    fn from(declaration: Declaration) -> Self {
        let item = &declaration.item;
        let name = &item.ident;
        let types = &declaration.args.types;
        let Some(crate_path) = &declaration.crate_path else {
            return quote! {
                #item

                impl ::vmux_ecs::types::Schema for #name {
                    fn register(registry: &mut ::vmux_ecs::types::TypeRegistry) {
                        #(registry.register::<#types>();)*
                    }
                }
            };
        };
        let domain = match &declaration.args.domain {
            Some(domain) => quote!(#domain),
            None => quote!(Self),
        };
        let filter = match &declaration.args.filter {
            Some(filter) => quote!(#filter),
            None => quote!(#crate_path::With<#crate_path::Save>),
        };
        let tracking = if declaration.args.track {
            quote! {
                fn track(app: &mut #crate_path::App) {
                    #(app.add_plugins(#crate_path::TrackDomainPlugin::<#domain, #filter, #types>::default());)*
                }
            }
        } else {
            TokenStream::new()
        };
        let clause = &item.generics.where_clause;
        quote! {
            #item

            impl #crate_path::Schema for #name #clause {
                fn register(registry: &mut #crate_path::TypeRegistry) {
                    #(
                        registry.register::<#types>();
                        registry.register_type_data::<
                            #types,
                            #crate_path::StoreDomain<#domain>,
                        >();
                    )*
                }

                fn filter(registry: &#crate_path::TypeRegistry) -> #crate_path::WorldFilter {
                    <#crate_path::StoreDomain<#domain> as #crate_path::Schema>::filter(registry)
                }

                #tracking
            }
        }
    }
}

struct Arguments {
    domain: Option<Type>,
    filter: Option<Type>,
    track: bool,
    types: Vec<Type>,
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut domain = None;
        let mut filter = None;
        let mut track = false;
        let mut has_options = false;
        let fork = input.fork();
        while !fork.is_empty() {
            if fork.peek(Token![;]) {
                has_options = true;
                break;
            }
            if fork.parse::<TokenTree>().is_err() {
                break;
            }
        }
        if has_options {
            while !input.peek(Token![;]) {
                let option: Ident = input.parse()?;
                match option.to_string().as_str() {
                    "domain" => {
                        if domain.is_some() {
                            return Err(syn::Error::new_spanned(option, "duplicate domain"));
                        }
                        input.parse::<Token![=]>()?;
                        domain = Some(input.parse()?);
                    }
                    "filter" => {
                        if filter.is_some() {
                            return Err(syn::Error::new_spanned(option, "duplicate filter"));
                        }
                        input.parse::<Token![=]>()?;
                        filter = Some(input.parse()?);
                    }
                    "track" => {
                        if track {
                            return Err(syn::Error::new_spanned(option, "duplicate track"));
                        }
                        track = true;
                    }
                    _ => {
                        return Err(syn::Error::new_spanned(
                            option,
                            "expected domain, filter, or track",
                        ));
                    }
                }
                if input.peek(Token![,]) {
                    input.parse::<Token![,]>()?;
                } else {
                    break;
                }
            }
            input.parse::<Token![;]>()?;
            if filter.is_some() && !track {
                return Err(syn::Error::new(
                    input.span(),
                    "filter option requires track",
                ));
            }
        }
        let declared = Punctuated::<Type, Token![,]>::parse_terminated(input)?;
        let mut types = Vec::new();
        for ty in declared {
            types.push(ty);
        }
        Ok(Self {
            domain,
            filter,
            track,
            types,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn store_schemas_reject_payloads_generics_and_empty_declarations() {
        let cases = [
            (
                quote!(Name),
                parse_quote!(
                    struct Store(String);
                ),
            ),
            (
                quote!(Name),
                parse_quote!(
                    struct Store<T>;
                ),
            ),
            (
                quote!(domain = WorkspaceStore, changed; Name),
                parse_quote!(
                    struct Store;
                ),
            ),
            (
                quote!(scope = WorkspaceStore; Name),
                parse_quote!(
                    struct Store;
                ),
            ),
            (
                quote!(domain = WorkspaceStore, track;),
                parse_quote!(
                    struct Store;
                ),
            ),
            (
                quote!(filter = BookmarkFilter; Name),
                parse_quote!(
                    struct Store;
                ),
            ),
            (
                quote!(track, track; Name),
                parse_quote!(
                    struct Store;
                ),
            ),
            (
                quote!(),
                parse_quote!(
                    struct Store;
                ),
            ),
        ];
        for (args, item) in cases {
            assert!(Declaration::try_from((args, item, Some("::vmux_store"))).is_err());
        }
    }

    #[test]
    fn store_schemas_support_standalone_track_and_custom_filters() {
        let standalone = Declaration::try_from((
            quote!(track; Name, Title),
            parse_quote!(
                struct NotesStore;
            ),
            Some("::vmux_sdk::store"),
        ))
        .unwrap();
        let expanded = TokenStream::from(standalone).to_string();
        assert!(expanded.contains("TrackDomainPlugin :: < Self , :: vmux_sdk :: store :: With < :: vmux_sdk :: store :: Save > , Name > :: default ()"));
        assert!(expanded.contains("TrackDomainPlugin :: < Self , :: vmux_sdk :: store :: With < :: vmux_sdk :: store :: Save > , Title > :: default ()"));

        let direct = Declaration::try_from((
            quote!(track; Name, Title),
            parse_quote!(
                struct DirectNotesStore;
            ),
            Some("::vmux_store"),
        ))
        .unwrap();
        let expanded = TokenStream::from(direct).to_string();
        assert!(expanded.contains("impl :: vmux_store :: Schema for DirectNotesStore"));
        assert!(expanded.contains(
            "TrackDomainPlugin :: < Self , :: vmux_store :: With < :: vmux_store :: Save > , Name > :: default ()"
        ));

        let filtered = Declaration::try_from((
            quote!(filter = BookmarkFilter, track; Pin, Name),
            parse_quote!(
                struct BookmarkStore;
            ),
            Some("::vmux_store"),
        ))
        .unwrap();
        let expanded = TokenStream::from(filtered).to_string();
        assert!(
            expanded.contains("TrackDomainPlugin :: < Self , BookmarkFilter , Pin > :: default ()")
        );
        assert!(
            expanded
                .contains("TrackDomainPlugin :: < Self , BookmarkFilter , Name > :: default ()")
        );
    }

    #[test]
    fn reflection_declarations_reject_store_options_and_invalid_schema_shapes() {
        let cases = [
            (
                quote!(domain = WorkspaceStore; Name),
                parse_quote!(
                    struct Types;
                ),
            ),
            (
                quote!(Name),
                parse_quote!(
                    struct Types(String);
                ),
            ),
            (
                quote!(Name),
                parse_quote!(
                    struct Types<T>;
                ),
            ),
            (
                quote!(),
                parse_quote!(
                    struct Types;
                ),
            ),
        ];
        for (args, item) in cases {
            assert!(Declaration::try_from((args, item, None)).is_err());
        }
        assert!(
            Declaration::try_from((
                quote!(Name, Cwd),
                parse_quote!(
                    struct Types;
                ),
                None,
            ))
            .is_ok()
        );
    }
}
