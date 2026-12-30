use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use syn::{DeriveInput, parse_macro_input};

mod bin_event;
mod case;
mod channel;
mod cli_command;
mod command;
mod component;
mod contract;
mod crate_path;
mod extension_method;
mod feature_manifest;
mod manifest_gen;
mod manifest_path;
mod menu;
mod page;
mod page_fn;
mod phantom_default;
mod plugin;
mod service_message;
mod storage;
mod store;
mod string_id;
mod system_set;
mod tool_input;
mod ui_event_variants;
mod ui_state;
mod variant_names;

#[proc_macro_attribute]
pub fn menu(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    let deps = crate_path::CallerDeps::default();
    match menu::Declaration::try_from((args.into(), item, deps.menu_crate.as_str())) {
        Ok(declaration) => TokenStream2::from(declaration).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn channels(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    let deps = crate_path::CallerDeps::default();
    match channel::Declaration::try_from((args.into(), item, deps.channel_crate.as_str())) {
        Ok(declaration) => TokenStream2::from(declaration).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn types(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match store::Declaration::try_from((args.into(), item, None)) {
        Ok(declaration) => TokenStream2::from(declaration).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn store(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    let deps = crate_path::CallerDeps::default();
    match store::Declaration::try_from((args.into(), item, Some(deps.store_crate.as_str()))) {
        Ok(declaration) => TokenStream2::from(declaration).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn contract(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let deps = crate_path::CallerDeps::default();
    match contract::expand(args.into(), input, &deps.wire_paths) {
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
    let deps = crate_path::CallerDeps::default();
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Host,
        &deps.api_crate,
        &deps.wire_paths,
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_event(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let deps = crate_path::CallerDeps::default();
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Ui,
        &deps.api_crate,
        &deps.wire_paths,
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn agent(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let deps = crate_path::CallerDeps::default();
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Agent,
        &deps.api_crate,
        &deps.wire_paths,
    ) {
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
    let deps = crate_path::CallerDeps::default();
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Both,
        &deps.api_crate,
        &deps.wire_paths,
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_state(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let deps = crate_path::CallerDeps::default();
    match ui_state::expand_state(args.into(), input, &deps.api_crate, &deps.wire_paths) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_state_patch(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let deps = crate_path::CallerDeps::default();
    match ui_state::expand_patch(args.into(), input, &deps.api_crate, &deps.wire_paths) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn page(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as syn::Item);
    let expanded = match item {
        syn::Item::Struct(item_struct) => {
            let derive_input = DeriveInput::from(item_struct);
            page::expand(args.into(), derive_input)
        }
        syn::Item::Fn(item_fn) => {
            let deps = crate_path::CallerDeps::default();
            page_fn::expand(args.into(), item_fn, &deps.page_crate, &deps.api_crate)
        }
        other => Err(syn::Error::new_spanned(
            other,
            "page requires a unit struct or component function",
        )),
    };
    match expanded {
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
    let deps = crate_path::CallerDeps::default();
    match string_id::expand(input, &deps.wire_paths) {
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
pub fn extension_method(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match extension_method::expand(args.into(), input) {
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
    match system_set::Declaration::try_from((args.into(), item)) {
        Ok(declaration) => TokenStream2::from(declaration).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn phantom_default(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match phantom_default::Declaration::try_from((args.into(), item)) {
        Ok(declaration) => TokenStream2::from(declaration).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn plugin(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    let deps = crate_path::CallerDeps::default();
    match plugin::Declaration::try_from((args.into(), item, deps.plugin_paths)) {
        Ok(declaration) => TokenStream2::from(declaration).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn component(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match component::Declaration::try_from((args.into(), item)) {
        Ok(declaration) => TokenStream2::from(declaration).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn feature_manifest(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    let call_site_file = proc_macro::Span::call_site().local_file();
    match feature_manifest::Declaration::try_from((args.into(), item, "::vmux_manifest")).and_then(
        |mut declaration| {
            declaration.call_site_file = call_site_file;
            TokenStream2::try_from(declaration)
        },
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn cli_command(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match cli_command::Declaration::try_from((args.into(), item, "::vmux_manifest")) {
        Ok(declaration) => TokenStream2::from(declaration).into(),
        Err(error) => error.to_compile_error().into(),
    }
}
