use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, Data, DeriveInput, Fields, GenericArgument, Meta, Path, PathArguments, Token, Type,
    parse_quote,
};

pub(crate) fn expand_state(
    args: TokenStream,
    input: DeriveInput,
    api_crate: &str,
    wire_paths: &crate::contract::WirePaths,
) -> syn::Result<TokenStream> {
    let args = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(args)?;
    let mut event_args = Punctuated::<Meta, Token![,]>::new();
    let mut patch = None::<Type>;
    let mut patch_derives = Vec::<Path>::new();
    for arg in args {
        match &arg {
            Meta::NameValue(value) if value.path.is_ident("patch") => {
                if patch.is_some() {
                    return Err(syn::Error::new_spanned(value, "duplicate patch"));
                }
                let patch_value = &value.value;
                patch = Some(syn::parse2(quote!(#patch_value))?);
            }
            Meta::Path(path) => {
                if path
                    .segments
                    .last()
                    .is_some_and(|seg| seg.ident == "Eq" || seg.ident == "Copy")
                {
                    patch_derives.push(path.clone());
                }
                event_args.push(arg);
            }
            _ => {
                event_args.push(arg);
            }
        }
    }
    let state = derive_state(
        &input,
        patch.as_ref(),
        &patch_derives,
        api_crate,
        wire_paths,
    )?;
    let event = crate::bin_event::expand(
        quote!(#event_args),
        input,
        crate::bin_event::Direction::Host,
        api_crate,
        wire_paths,
    )?;
    Ok(quote!(#event #state))
}

pub(crate) fn expand_patch(
    args: TokenStream,
    input: DeriveInput,
    api_crate: &str,
    wire_paths: &crate::contract::WirePaths,
) -> syn::Result<TokenStream> {
    let patch = derive_patch(&input, api_crate)?;
    let contract = crate::contract::expand(args, input, wire_paths)?;
    Ok(quote!(#contract #patch))
}

pub(crate) fn derive_state(
    input: &DeriveInput,
    patch: Option<&Type>,
    patch_derives: &[Path],
    api_crate: &str,
    wire_paths: &crate::contract::WirePaths,
) -> syn::Result<TokenStream> {
    let api_path = syn::parse_str::<Path>(api_crate)?;
    let ident = &input.ident;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(ident, "UiState requires a struct"));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new_spanned(
            &data.fields,
            "UiState requires named fields",
        ));
    };
    if fields.named.iter().any(|field| {
        field
            .ident
            .as_ref()
            .is_some_and(|name| name == "sequence" || name == "patches")
    }) {
        return Err(syn::Error::new_spanned(
            fields,
            "UiState is a retained snapshot and cannot contain sequence or patches fields",
        ));
    }
    let generics = &input.generics;
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    if let Some(patch) = patch {
        return Ok(quote! {
            impl #impl_generics #api_path::UiState for #ident #type_generics #where_clause {
                type Update = #patch;

                fn from_updates(
                    previous: ::core::option::Option<Self>,
                    updates: ::std::vec::Vec<Self::Update>,
                ) -> Self {
                    let mut state = previous.unwrap_or_default();
                    <Self as #api_path::UiStateProjection<#patch>>::retain(&mut state);
                    <Self as #api_path::UiState>::apply_updates(&mut state, updates);
                    state
                }

                fn apply_updates(&mut self, updates: ::std::vec::Vec<Self::Update>) {
                    for update in updates {
                        <Self as #api_path::UiStateProjection<#patch>>::apply(self, update);
                    }
                }

                fn retain(&mut self) {
                    <Self as #api_path::UiStateProjection<#patch>>::retain(self);
                }

                fn navigation_seed(&self) -> ::core::option::Option<Self> {
                    <Self as #api_path::UiStateProjection<#patch>>::navigation_seed(self)
                }

                fn navigation_ready(&self) -> bool {
                    <Self as #api_path::UiStateProjection<#patch>>::navigation_ready(self)
                }
            }
        });
    }
    if fields.named.len() < 2 {
        return Ok(quote! {
            impl #impl_generics #api_path::UiState for #ident #type_generics #where_clause {
                type Update = Self;

                const AUTO_DIFF: bool = true;

                fn from_updates(
                    _previous: ::core::option::Option<Self>,
                    mut updates: ::std::vec::Vec<Self::Update>,
                ) -> Self {
                    updates.pop().expect("UI state update is never empty")
                }

                fn retain(&mut self) {}

                fn apply_updates(&mut self, mut updates: ::std::vec::Vec<Self::Update>) {
                    if let Some(state) = updates.pop() {
                        *self = state;
                    }
                }

                fn diff_from(&self, previous: &Self) -> ::core::option::Option<Self::Update> {
                    (self != previous).then(|| self.clone())
                }

                fn diff_updates(
                    &mut self,
                    mut updates: ::std::vec::Vec<Self::Update>,
                ) -> ::core::option::Option<Self::Update> {
                    let next = updates.pop()?;
                    if *self == next {
                        return ::core::option::Option::None;
                    }
                    let diff = next.clone();
                    *self = next;
                    ::core::option::Option::Some(diff)
                }
            }
        });
    }
    derive_auto_patch_state(
        input,
        fields,
        patch_derives,
        api_crate,
        &api_path,
        wire_paths,
    )
}

fn derive_auto_patch_state(
    input: &DeriveInput,
    fields: &syn::FieldsNamed,
    patch_derives: &[Path],
    api_crate: &str,
    api_path: &Path,
    wire_paths: &crate::contract::WirePaths,
) -> syn::Result<TokenStream> {
    let mut named = Vec::with_capacity(fields.named.len());
    for field in &fields.named {
        let Some(field_ident) = field.ident.as_ref() else {
            return Err(syn::Error::new_spanned(
                field,
                "UiState requires named fields",
            ));
        };
        named.push((field_ident, field));
    }
    let patch_ident = format_ident!("{}AutoPatch", input.ident);
    let patch_def = build_auto_patch_struct(
        input,
        &named,
        &patch_ident,
        patch_derives,
        api_crate,
        api_path,
        wire_paths,
    );
    let state_impl = build_auto_patch_state_impl(input, &named, &patch_ident, api_path);
    Ok(quote! {
        #patch_def
        #state_impl
    })
}

fn build_auto_patch_struct(
    input: &DeriveInput,
    named: &[(&syn::Ident, &syn::Field)],
    patch_ident: &syn::Ident,
    patch_derives: &[Path],
    api_crate: &str,
    api_path: &Path,
    wire_paths: &crate::contract::WirePaths,
) -> TokenStream {
    let (ident, vis, generics) = (&input.ident, &input.vis, &input.generics);
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    let deserialize_path = format!(
        "<{api_crate}::UiStatePatchField<_> as {api_crate}::UiStatePatch<_>>::deserialize_field"
    );
    let container_rename_all = forwarded_serde_str(&input.attrs, "rename_all")
        .map(|lit| quote!(#[serde(rename_all = #lit)]));
    let mut patch_fields = Vec::with_capacity(named.len());
    let mut default_inits = Vec::with_capacity(named.len());
    let mut from_inits = Vec::with_capacity(named.len());
    let mut apply_stmts = Vec::with_capacity(named.len());

    for &(field_ident, field) in named {
        let (field_vis, field_ty) = (&field.vis, &field.ty);
        let cfgs = forwarded_cfg_attrs(&field.attrs);
        let serde_rename =
            forwarded_serde_str(&field.attrs, "rename").map(|lit| quote!(#[serde(rename = #lit)]));
        patch_fields.push(quote! {
            #(#cfgs)* #serde_rename
            #[serde(
                default,
                skip_serializing_if = "::core::option::Option::is_none",
                deserialize_with = #deserialize_path
            )]
            #field_vis #field_ident: ::core::option::Option<#field_ty>
        });
        default_inits.push(quote! { #(#cfgs)* #field_ident: ::core::option::Option::None });
        from_inits.push(
            quote! { #(#cfgs)* #field_ident: ::core::option::Option::Some(value.#field_ident) },
        );
        apply_stmts.push(quote! {
            #(#cfgs)*
            if let ::core::option::Option::Some(value) = patch.#field_ident {
                self.#field_ident = value;
            }
        });
    }

    let patch_struct: DeriveInput = parse_quote! {
        #[doc(hidden)]
        #container_rename_all
        #vis struct #patch_ident #generics #where_clause {
            #(#patch_fields),*
        }
    };
    let patch_def = crate::contract::expand_with_derives(patch_struct, patch_derives, wire_paths);

    quote! {
        #patch_def

        impl #impl_generics ::core::default::Default for #patch_ident #type_generics #where_clause {
            fn default() -> Self {
                Self { #(#default_inits),* }
            }
        }

        impl #impl_generics ::core::convert::From<#ident #type_generics>
            for #patch_ident #type_generics #where_clause
        {
            fn from(value: #ident #type_generics) -> Self {
                Self { #(#from_inits),* }
            }
        }

        impl #impl_generics #api_path::UiStateProjection<#patch_ident #type_generics>
            for #ident #type_generics #where_clause
        {
            fn apply(&mut self, patch: #patch_ident #type_generics) {
                #(#apply_stmts)*
            }
        }
    }
}

fn build_auto_patch_state_impl(
    input: &DeriveInput,
    named: &[(&syn::Ident, &syn::Field)],
    patch_ident: &syn::Ident,
    api_path: &Path,
) -> TokenStream {
    let ident = &input.ident;
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();
    let mut diff_stmts = Vec::with_capacity(named.len());
    let mut merge_stmts = Vec::with_capacity(named.len());
    let mut diff_update_stmts = Vec::with_capacity(named.len());

    for &(field_ident, field) in named {
        let cfgs = forwarded_cfg_attrs(&field.attrs);
        diff_stmts.push(quote! {
            #(#cfgs)*
            if self.#field_ident != previous.#field_ident {
                diff.#field_ident = ::core::option::Option::Some(self.#field_ident.clone());
                changed = true;
            }
        });
        merge_stmts.push(quote! {
            #(#cfgs)*
            if let ::core::option::Option::Some(value) = update.#field_ident {
                merged.#field_ident = ::core::option::Option::Some(value);
            }
        });
        diff_update_stmts.push(quote! {
            #(#cfgs)*
            if let ::core::option::Option::Some(value) = merged.#field_ident
                && self.#field_ident != value
            {
                diff.#field_ident = ::core::option::Option::Some(value.clone());
                self.#field_ident = value;
                changed = true;
            }
        });
    }

    quote! {
        impl #impl_generics #api_path::UiState for #ident #type_generics #where_clause {
            type Update = #patch_ident #type_generics;

            const AUTO_DIFF: bool = true;

            fn from_updates(
                previous: ::core::option::Option<Self>,
                updates: ::std::vec::Vec<Self::Update>,
            ) -> Self {
                let mut state = previous.unwrap_or_default();
                <Self as #api_path::UiStateProjection<#patch_ident #type_generics>>::retain(
                    &mut state,
                );
                <Self as #api_path::UiState>::apply_updates(&mut state, updates);
                state
            }

            fn apply_updates(&mut self, updates: ::std::vec::Vec<Self::Update>) {
                for update in updates {
                    <Self as #api_path::UiStateProjection<#patch_ident #type_generics>>::apply(
                        self, update,
                    );
                }
            }

            fn retain(&mut self) {
                <Self as #api_path::UiStateProjection<#patch_ident #type_generics>>::retain(self);
            }

            fn diff_from(&self, previous: &Self) -> ::core::option::Option<Self::Update> {
                let mut diff = <#patch_ident #type_generics as ::core::default::Default>::default();
                let mut changed = false;
                #(#diff_stmts)*
                changed.then_some(diff)
            }

            fn diff_updates(
                &mut self,
                updates: ::std::vec::Vec<Self::Update>,
            ) -> ::core::option::Option<Self::Update> {
                let mut merged =
                    <#patch_ident #type_generics as ::core::default::Default>::default();
                for update in updates {
                    #(#merge_stmts)*
                }
                let mut diff = <#patch_ident #type_generics as ::core::default::Default>::default();
                let mut changed = false;
                #(#diff_update_stmts)*
                changed.then_some(diff)
            }
        }
    }
}

fn forwarded_cfg_attrs(attrs: &[Attribute]) -> Vec<&Attribute> {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("cfg"))
        .collect()
}

fn forwarded_serde_str(attrs: &[Attribute], key: &str) -> Option<syn::LitStr> {
    let mut found = None;
    for attr in attrs {
        if !attr.path().is_ident("serde") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident(key)
                && let Ok(value) = meta.value()
                && let Ok(lit) = value.parse::<syn::LitStr>()
            {
                found = Some(lit);
            }
            Ok(())
        });
    }
    found
}

pub(crate) fn derive_patch(input: &DeriveInput, api_crate: &str) -> syn::Result<TokenStream> {
    let api_path = syn::parse_str::<Path>(api_crate)?;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "UiStatePatch requires a named-field struct",
        ));
    };
    let ident = &input.ident;
    let Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new_spanned(
            &data.fields,
            "UiStatePatch structs require named optional fields",
        ));
    };
    let generics = &input.generics;
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    let mut implementations = Vec::new();
    for field in &fields.named {
        let Some(field_name) = field.ident.as_ref() else {
            return Err(syn::Error::new_spanned(
                field,
                "UiStatePatch fields must be named",
            ));
        };
        let stored = type_arg_inner(&field.ty, "Option").ok_or_else(|| {
            syn::Error::new_spanned(&field.ty, "UiStatePatch fields require type Option<T>")
        })?;
        let boxed = type_arg_inner(stored, "Box");
        let payload = boxed.unwrap_or(stored);
        let value = if boxed.is_some() {
            quote! { ::std::boxed::Box::new(payload) }
        } else {
            quote! { payload }
        };
        let payload_ref = if boxed.is_some() {
            quote! { self.#field_name.as_deref() }
        } else {
            quote! { self.#field_name.as_ref() }
        };
        let empty_fields = fields.named.iter().filter_map(|candidate| {
            let candidate = candidate.ident.as_ref()?;
            (candidate != field_name).then(|| quote! { #candidate: ::core::option::Option::None })
        });
        implementations.push(quote! {
            impl #impl_generics ::core::convert::From<#payload>
                for #ident #type_generics #where_clause
            {
                fn from(payload: #payload) -> Self {
                    Self {
                        #field_name: ::core::option::Option::Some(#value),
                        #(#empty_fields),*
                    }
                }
            }

            impl #impl_generics #api_path::UiStatePatch<#payload>
                for #ident #type_generics #where_clause
            {
                fn payload(&self) -> ::core::option::Option<&#payload> {
                    #payload_ref
                }
            }
        });
    }
    Ok(quote! { #(#implementations)* })
}

fn type_arg_inner<'a>(ty: &'a Type, wrapper: &str) -> Option<&'a Type> {
    let Type::Path(path) = ty else {
        return None;
    };
    let segment = path.path.segments.last()?;
    if segment.ident != wrapper {
        return None;
    }
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    let Some(GenericArgument::Type(inner)) = arguments.args.first() else {
        return None;
    };
    Some(inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::{Item, parse_quote, parse2};

    #[test]
    fn retained_state_rejects_legacy_batch_fields() {
        let input = parse_quote! {
            pub struct EditorState {
                pub sequence: u64,
                pub patches: Vec<EditorPatch>,
            }
        };
        let error = derive_state(
            &input,
            None,
            &[],
            "::vmux_api",
            &crate::contract::WirePaths::default(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("retained snapshot"));
    }

    #[test]
    fn single_field_state_implements_direct_snapshot_update() {
        let input = parse_quote! {
            pub struct ToolState {
                pub loaded: bool,
            }
        };
        let output = derive_state(
            &input,
            None,
            &[],
            "::vmux_api",
            &crate::contract::WirePaths::default(),
        )
        .unwrap();
        let file = parse2::<syn::File>(output).unwrap();
        assert!(matches!(file.items.as_slice(), [Item::Impl(_)]));
    }

    #[test]
    fn multi_field_state_synthesizes_auto_patch_and_diff_impls() {
        let input = parse_quote! {
            pub struct PanelState {
                pub items: Vec<String>,
                pub count: u32,
            }
        };
        let output = derive_state(
            &input,
            None,
            &[parse_quote!(Eq)],
            "::vmux_api",
            &crate::contract::WirePaths::default(),
        )
        .unwrap();
        let file = parse2::<syn::File>(output).unwrap();
        assert_eq!(file.items.len(), 5);
        assert!(matches!(file.items[0], Item::Struct(_)));
        let rendered = quote!(#file).to_string();
        assert!(rendered.contains("struct PanelStateAutoPatch"));
        assert!(rendered.contains("const AUTO_DIFF : bool = true"));
        assert!(rendered.contains("UiStateProjection < PanelStateAutoPatch >"));
        assert!(rendered.contains("fn diff_from"));
        assert!(rendered.contains("fn diff_updates"));
    }

    #[test]
    fn patch_maps_each_payload_type() {
        let input = parse_quote! {
            pub struct EditorPatch {
                pub meta: Option<MetaEvent>,
                pub cursor: Option<CursorEvent>,
            }
        };
        let output = derive_patch(&input, "::vmux_api").unwrap();
        let file = parse2::<syn::File>(output).unwrap();
        assert_eq!(file.items.len(), 4);
        assert!(file.items.iter().all(|item| matches!(item, Item::Impl(_))));
    }

    #[test]
    fn boxed_patch_maps_the_unboxed_payload_type() {
        let input = parse_quote! {
            pub struct EditorPatch {
                pub snapshot: Option<Box<Snapshot>>,
            }
        };
        let output = derive_patch(&input, "::vmux_api").unwrap();
        let file = parse2::<syn::File>(output).unwrap();
        let rendered = quote!(#file).to_string();

        assert!(rendered.contains("From < Snapshot >"));
        assert!(rendered.contains("UiStatePatch < Snapshot >"));
        assert!(rendered.contains("Box :: new (payload)"));
        assert!(rendered.contains("self . snapshot . as_deref ()"));
    }
}
