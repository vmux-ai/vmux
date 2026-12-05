use proc_macro::TokenStream;
use quote::quote;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{DeriveInput, Meta, Token, Type, parse_macro_input};

mod app_plugin;
mod bin_event;
mod channel;
mod command;
mod component;
mod contract;
mod feature_manifest;
mod menu;
mod page;
mod phantom_default;
mod plugin;
mod relation;
mod service_message;
mod store;
mod story_catalog;
mod string_id;
mod system_set;
mod tool_input;
mod ui_event_variants;
mod ui_state;
mod variant_names;

#[proc_macro_attribute]
pub fn menu(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match menu::Declaration::parse(args.into(), item, "::vmux_menu") {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn app_menu(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match menu::Declaration::parse(args.into(), item, "::vmux_app::menu") {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn sdk_menu(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match menu::Declaration::parse(args.into(), item, "::vmux_sdk::menu") {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn channels(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match channel::Declaration::parse(args.into(), item, "::vmux_channel") {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ecs_channels(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match channel::Declaration::parse(args.into(), item, "::vmux_ecs::channel") {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn types(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match store::Declaration::parse_types(args.into(), item) {
        Ok(declaration) => declaration.expand_types().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn store(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match store::Declaration::parse(args.into(), item, "::vmux_store") {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ecs_store(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match store::Declaration::parse(args.into(), item, "::vmux_ecs::store") {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn app_plugin(_args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match app_plugin::expand(input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn story_catalog(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match story_catalog::Catalog::parse(args.into(), item) {
        Ok(catalog) => catalog.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn contract(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match contract::expand(args.into(), input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn command(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match command::expand(args.into(), input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn host_event(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match bin_event::expand(args.into(), input, bin_event::Direction::Host) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_event(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match bin_event::expand(args.into(), input, bin_event::Direction::Ui) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn agent(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match bin_event::expand(args.into(), input, bin_event::Direction::Agent) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_event_variants(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match ui_event_variants::expand(args.into(), input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn bidirectional_event(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match bin_event::expand(args.into(), input, bin_event::Direction::Both) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_state(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let args = match Punctuated::<Meta, Token![,]>::parse_terminated.parse(args) {
        Ok(args) => args,
        Err(error) => return error.to_compile_error().into(),
    };
    let mut event_args = Punctuated::<Meta, Token![,]>::new();
    let mut patch = None::<Type>;
    for arg in args {
        let Meta::NameValue(value) = &arg else {
            event_args.push(arg);
            continue;
        };
        if !value.path.is_ident("patch") {
            event_args.push(arg);
            continue;
        }
        if patch.is_some() {
            return syn::Error::new_spanned(value, "duplicate patch")
                .to_compile_error()
                .into();
        }
        let patch_value = &value.value;
        patch = match syn::parse2(quote!(#patch_value)) {
            Ok(patch) => Some(patch),
            Err(error) => return error.to_compile_error().into(),
        };
    }
    let state = match ui_state::derive_state(&input, patch.as_ref()) {
        Ok(tokens) => tokens,
        Err(error) => return error.to_compile_error().into(),
    };
    match bin_event::expand(quote!(#event_args), input, bin_event::Direction::Host) {
        Ok(event) => quote!(#event #state).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_state_patch(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let patch = match ui_state::derive_patch(&input) {
        Ok(tokens) => tokens,
        Err(error) => return error.to_compile_error().into(),
    };
    match contract::expand(args.into(), input) {
        Ok(contract) => quote!(#contract #patch).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn page(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match page::expand(args.into(), input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn service_message(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match service_message::expand(args.into(), input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn string_id(_args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match string_id::expand(input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn input(_args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match tool_input::expand(input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn variant_names(_args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match variant_names::expand(input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn system_set(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match system_set::Declaration::parse(args.into(), item) {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn phantom_default(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match phantom_default::Declaration::parse(args.into(), item) {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn plugin(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match plugin::Declaration::parse(args.into(), item) {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn relation(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match relation::Declaration::parse(args.into(), item) {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn component(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match component::Declaration::parse(args.into(), item) {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn feature_manifest(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match feature_manifest::Declaration::parse(args.into(), item, "::vmux_feature") {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}
