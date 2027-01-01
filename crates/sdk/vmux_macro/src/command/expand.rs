use crate::case::to_snake_case;
use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Data, DeriveInput, Field, Fields, GenericArgument, Ident, LitStr, Path, PathArguments, Type,
    parse_quote,
};

use super::parse::{Args, CommandKey, CommandKind, FieldKind, FieldSpec};

pub(super) fn reject_decode_or_owner(args: &Args, ident: &Ident) -> syn::Result<()> {
    if args.decode && args.owner.is_some() {
        return Err(syn::Error::new_spanned(
            ident,
            "`decode` cannot be combined with `owner`",
        ));
    }
    if args.decode
        && matches!(
            args.kind,
            CommandKind::UnitBinding | CommandKind::ManualBinding | CommandKind::ManualMessage
        )
    {
        return Err(syn::Error::new_spanned(
            ident,
            "`decode` requires a command id or mapping",
        ));
    }
    if args.id.is_some() && args.kind != CommandKind::UnitBinding {
        return Err(syn::Error::new_spanned(
            ident,
            "`id = ...` is only valid for unit command bindings",
        ));
    }
    Ok(())
}

fn is_option_type(ty: &Type) -> bool {
    let Type::Path(type_path) = ty else {
        return false;
    };
    let Some(segment) = type_path.path.segments.last() else {
        return false;
    };
    if segment.ident != "Option" {
        return false;
    }
    matches!(
        &segment.arguments,
        PathArguments::AngleBracketed(arguments)
            if arguments.args.len() == 1
                && matches!(arguments.args.first(), Some(GenericArgument::Type(_)))
    )
}

fn field_initializer(spec: &FieldSpec, field: &Field) -> TokenStream {
    let ident = field.ident.as_ref().expect("named field");
    match spec.kind {
        FieldKind::Caller => quote!(#ident: invocation.caller),
        FieldKind::Value => {
            let expr = spec.value_expr.as_ref().expect("value expression");
            quote!(#ident: #expr)
        }
        FieldKind::Argument => {
            let name = spec
                .arg_name
                .clone()
                .unwrap_or_else(|| LitStr::new(&ident.to_string(), ident.span()));
            let value = quote!(
                invocation
                    .arguments
                    .0
                    .get(#name)
                    .and_then(|value| ::vmux_manifest::command::__private::serde_json::from_value(value.clone()).ok())
            );
            if let Some(default_expr) = &spec.default_expr {
                quote!(#ident: #value.unwrap_or_else(|| #default_expr))
            } else if spec.has_default {
                quote!(#ident: #value.unwrap_or_default())
            } else if is_option_type(&field.ty) {
                quote!(#ident: #value)
            } else {
                quote!(#ident: #value.ok_or(())?)
            }
        }
    }
}

fn registration_tokens(
    ident: &Ident,
    owner: &Path,
    decode: bool,
    ids: &[&CommandKey],
) -> TokenStream {
    if decode {
        return TokenStream::new();
    }
    quote! {
        impl #ident {
            pub const COMMAND_MESSAGE: ::vmux_manifest::command::CommandMessageRegistration =
                ::vmux_manifest::command::CommandMessageRegistration {
                    type_id: ::core::any::TypeId::of::<#ident>,
                    owner: || ::vmux_manifest::manifest::FeatureId(::core::any::TypeId::of::<#owner>()),
                    ids: ::core::option::Option::Some(&[#(#ids),*]),
                    attach: |entity, _, commands| {
                        commands.entity(entity).insert(
                            ::vmux_manifest::command::CommandMessageBinding::<#ident>::default(),
                        );
                    },
                };
        }
    }
}

fn collect_named_initializers(
    input: &mut DeriveInput,
    mapped_field: Option<&Ident>,
) -> syn::Result<Vec<TokenStream>> {
    let Data::Struct(data) = &mut input.data else {
        return Err(syn::Error::new_spanned(
            input,
            "command messages with fields must be structs",
        ));
    };
    let Fields::Named(fields) = &mut data.fields else {
        return Err(syn::Error::new_spanned(
            input,
            "expected named struct fields for command decoding",
        ));
    };
    let mut found_mapped = mapped_field.is_none();
    let mut initializers = Vec::with_capacity(fields.named.len());
    for field in &mut fields.named {
        let spec = FieldSpec::try_from(&mut *field)?;
        let field_ident = field.ident.as_ref().expect("named field");
        if mapped_field.is_some_and(|mapped| mapped == field_ident) {
            if spec.has_attr {
                return Err(syn::Error::new_spanned(
                    field_ident,
                    "mapped command field cannot also have `#[command(...)]`",
                ));
            }
            found_mapped = true;
            initializers.push(quote!(#field_ident));
        } else {
            initializers.push(field_initializer(&spec, field));
        }
    }
    if let Some(mapped) = mapped_field
        && !found_mapped
    {
        return Err(syn::Error::new_spanned(
            mapped,
            "mapped command field does not exist on struct",
        ));
    }
    Ok(initializers)
}

pub(super) fn expand_unit_binding(
    args: Args,
    mut input: DeriveInput,
    owner: Path,
) -> syn::Result<TokenStream> {
    if !matches!(&input.data, Data::Struct(data) if matches!(data.fields, Fields::Unit)) {
        return Err(syn::Error::new_spanned(
            &input,
            "command bindings must be unit structs",
        ));
    }
    let ident = &input.ident;
    let id = args.id.unwrap_or_else(|| {
        let mut name = ident.to_string();
        for suffix in ["Request", "Binding"] {
            if let Some(value) = name.strip_suffix(suffix) {
                name = value.to_string();
                break;
            }
        }
        LitStr::new(&to_snake_case(&name), ident.span())
    });
    input
        .attrs
        .push(parse_quote!(#[derive(::bevy_ecs::prelude::Component)]));
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();
    Ok(quote! {
        #input

        impl #impl_generics ::core::convert::TryFrom<&str> for #ident #type_generics #where_clause {
            type Error = ();

            fn try_from(id: &str) -> ::core::result::Result<Self, Self::Error> {
                if id == #id {
                    ::core::result::Result::Ok(Self)
                } else {
                    ::core::result::Result::Err(())
                }
            }
        }

        impl #impl_generics #ident #type_generics #where_clause {
            pub const COMMAND_BINDING: ::vmux_manifest::command::CommandBindingRegistration =
                ::vmux_manifest::command::CommandBindingRegistration {
                    type_id: ::core::any::TypeId::of::<Self>,
                    feature: ::vmux_manifest::CommandBindingRegistration {
                        owner: || ::vmux_manifest::manifest::FeatureId(::core::any::TypeId::of::<#owner>()),
                        source: #owner::MANIFEST.source,
                        cache: #owner::MANIFEST.cache,
                        selector: ::core::option::Option::Some(#id),
                    },
                    attach: |entity, definition, commands| {
                        if let ::core::result::Result::Ok(bundle) =
                            <Self as ::core::convert::TryFrom<&str>>::try_from(
                                definition.id.as_str(),
                            )
                        {
                            commands.entity(entity).insert(bundle);
                        }
                    },
                };
        }
    })
}

pub(super) fn expand_single_message(
    args: Args,
    mut input: DeriveInput,
    owner: Path,
) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "command messages cannot be generic",
        ));
    }
    let key = args.single.expect("single command key");
    let body = match &input.data {
        Data::Struct(data) if matches!(data.fields, Fields::Unit) => quote!(Self),
        Data::Struct(data) if matches!(data.fields, Fields::Named(_)) => {
            let initializers = collect_named_initializers(&mut input, None)?;
            quote!(Self { #(#initializers,)* })
        }
        _ => {
            return Err(syn::Error::new_spanned(
                &input,
                "single-id command messages must be unit or named structs",
            ));
        }
    };
    let ident = &input.ident;
    let registration = registration_tokens(ident, &owner, args.decode, &[&key]);
    Ok(quote! {
        #input

        impl ::core::convert::TryFrom<&::vmux_manifest::command::CommandInvocation> for #ident {
            type Error = ();

            fn try_from(
                invocation: &::vmux_manifest::command::CommandInvocation,
            ) -> ::core::result::Result<Self, Self::Error> {
                if invocation.id != #key {
                    return ::core::result::Result::Err(());
                }
                ::core::result::Result::Ok(#body)
            }
        }

        #registration
    })
}

pub(super) fn expand_direct_mapping(
    args: Args,
    input: DeriveInput,
    owner: Path,
) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "command messages cannot be generic",
        ));
    }
    let ident = &input.ident;
    let ids = args.arms.iter().map(|arm| &arm.id).collect::<Vec<_>>();
    let match_arms = args.arms.iter().map(|arm| {
        let id = &arm.id;
        let expr = &arm.expr;
        quote!(#id => ::core::result::Result::Ok(#expr))
    });
    let registration = registration_tokens(ident, &owner, args.decode, &ids);
    Ok(quote! {
        #input

        impl ::core::convert::TryFrom<&::vmux_manifest::command::CommandInvocation> for #ident {
            type Error = ();

            fn try_from(
                invocation: &::vmux_manifest::command::CommandInvocation,
            ) -> ::core::result::Result<Self, Self::Error> {
                match invocation.id.as_str() {
                    #(#match_arms,)*
                    _ => ::core::result::Result::Err(()),
                }
            }
        }

        #registration
    })
}

pub(super) fn expand_field_mapping(
    args: Args,
    mut input: DeriveInput,
    owner: Path,
) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "command messages cannot be generic",
        ));
    }
    let mapped_field = args.field.expect("mapped field");
    let initializers = collect_named_initializers(&mut input, Some(&mapped_field))?;
    let ident = &input.ident;
    let ids = args.arms.iter().map(|arm| &arm.id).collect::<Vec<_>>();
    let match_arms = args.arms.iter().map(|arm| {
        let id = &arm.id;
        let expr = &arm.expr;
        quote!(#id => #expr)
    });
    let registration = registration_tokens(ident, &owner, args.decode, &ids);
    Ok(quote! {
        #input

        impl ::core::convert::TryFrom<&::vmux_manifest::command::CommandInvocation> for #ident {
            type Error = ();

            fn try_from(
                invocation: &::vmux_manifest::command::CommandInvocation,
            ) -> ::core::result::Result<Self, Self::Error> {
                let #mapped_field = match invocation.id.as_str() {
                    #(#match_arms,)*
                    _ => return ::core::result::Result::Err(()),
                };
                ::core::result::Result::Ok(Self {
                    #(#initializers,)*
                })
            }
        }

        #registration
    })
}
