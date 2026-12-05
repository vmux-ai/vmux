use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Fields, Ident, Token, Type};

pub(crate) struct Declaration {
    item: DeriveInput,
    target: Ident,
    linked_spawn: bool,
}

impl Declaration {
    pub(crate) fn parse(args: TokenStream, item: DeriveInput) -> syn::Result<Self> {
        let parsed = syn::parse2::<Arguments>(args)?;
        if !item.generics.params.is_empty() {
            return Err(syn::Error::new_spanned(
                &item.generics,
                "#[relation] cannot be used on a generic struct",
            ));
        }
        let Data::Struct(data) = &item.data else {
            return Err(syn::Error::new_spanned(
                &item,
                "#[relation] applies to a tuple struct wrapping Entity",
            ));
        };
        let Fields::Unnamed(fields) = &data.fields else {
            return Err(syn::Error::new_spanned(
                &data.fields,
                "#[relation] applies to a tuple struct wrapping Entity",
            ));
        };
        if fields.unnamed.len() != 1 || !is_entity(&fields.unnamed[0].ty) {
            return Err(syn::Error::new_spanned(
                fields,
                "#[relation] requires exactly one Entity field: struct Name(Entity)",
            ));
        }
        Ok(Self {
            item,
            target: parsed.target,
            linked_spawn: parsed.linked_spawn,
        })
    }

    pub(crate) fn expand(&self) -> TokenStream {
        let item = &self.item;
        let name = &item.ident;
        let vis = &item.vis;
        let target = &self.target;
        let target_attr = if self.linked_spawn {
            quote!(#[relationship_target(relationship = #name, linked_spawn)])
        } else {
            quote!(#[relationship_target(relationship = #name)])
        };
        quote! {
            #[derive(
                ::bevy_ecs::component::Component,
                ::core::clone::Clone,
                ::core::marker::Copy,
                ::core::fmt::Debug,
                ::core::cmp::PartialEq,
                ::core::cmp::Eq,
            )]
            #[relationship(relationship_target = #target)]
            #item

            impl #name {
                pub const fn new(entity: ::bevy_ecs::entity::Entity) -> Self {
                    Self(entity)
                }

                pub const fn entity(&self) -> ::bevy_ecs::entity::Entity {
                    self.0
                }
            }

            #[derive(::bevy_ecs::component::Component, ::core::fmt::Debug)]
            #target_attr
            #vis struct #target(::std::vec::Vec<::bevy_ecs::entity::Entity>);
        }
    }
}

struct Arguments {
    target: Ident,
    linked_spawn: bool,
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut target = None;
        let mut linked_spawn = false;
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                "target" => {
                    if target.is_some() {
                        return Err(syn::Error::new_spanned(key, "duplicate `target`"));
                    }
                    input.parse::<Token![=]>()?;
                    target = Some(input.parse()?);
                }
                "linked_spawn" => {
                    if linked_spawn {
                        return Err(syn::Error::new_spanned(key, "duplicate `linked_spawn`"));
                    }
                    linked_spawn = true;
                }
                _ => {
                    return Err(syn::Error::new_spanned(
                        key,
                        "expected `target = Ident` or `linked_spawn`",
                    ));
                }
            }
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,`"));
            }
        }
        let target = target.ok_or_else(|| input.error("missing `target = Ident`"))?;
        Ok(Self {
            target,
            linked_spawn,
        })
    }
}

fn is_entity(ty: &Type) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };
    path.qself.is_none()
        && path
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "Entity" && segment.arguments.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn relation_expands_paired_relationship_and_target() {
        let item: DeriveInput = parse_quote! {
            pub struct OperationTarget(Entity);
        };
        let output = Declaration::parse(quote!(target = TargetedOperations), item)
            .unwrap()
            .expand()
            .to_string();
        assert!(output.contains("# [relationship (relationship_target = TargetedOperations)]"));
        assert!(
            output.contains("pub const fn new (entity : :: bevy_ecs :: entity :: Entity) -> Self")
        );
        assert!(output.contains("pub const fn entity (& self) -> :: bevy_ecs :: entity :: Entity"));
        assert!(output.contains("# [relationship_target (relationship = OperationTarget)]"));
        assert!(output.contains("pub struct TargetedOperations (:: std :: vec :: Vec < :: bevy_ecs :: entity :: Entity >) ;"));
    }

    #[test]
    fn relation_supports_linked_spawn_and_preserves_visibility() {
        let item: DeriveInput = parse_quote! {
            pub(crate) struct StoreOwner(pub Entity);
        };
        let output = Declaration::parse(quote!(target = StoreRoots, linked_spawn), item)
            .unwrap()
            .expand()
            .to_string();
        assert!(
            output.contains("# [relationship_target (relationship = StoreOwner , linked_spawn)]")
        );
        assert!(output.contains("pub (crate) struct StoreRoots"));
    }

    #[test]
    fn relation_rejects_invalid_inputs() {
        let cases: Vec<(TokenStream, DeriveInput)> = vec![
            (
                quote!(),
                parse_quote!(
                    pub struct Bad(Entity);
                ),
            ),
            (
                quote!(target = Targets),
                parse_quote!(
                    pub struct Bad(u64);
                ),
            ),
            (
                quote!(target = Targets),
                parse_quote!(
                    pub struct Bad<T>(Entity);
                ),
            ),
            (
                quote!(target = Targets),
                parse_quote!(
                    pub struct Bad {
                        entity: Entity,
                    }
                ),
            ),
            (
                quote!(target = Targets, extra),
                parse_quote!(
                    pub struct Bad(Entity);
                ),
            ),
        ];
        for (args, item) in cases {
            assert!(Declaration::parse(args, item).is_err());
        }
    }
}
