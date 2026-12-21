use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

mod app_plugin;
mod bin_event;
mod channel;
mod cli_command;
#[cfg(feature = "product")]
mod command;
mod component;
mod contract;
#[cfg(feature = "product")]
mod extension_method;
mod feature_manifest;
mod manifest_gen;
mod menu;
mod page;
mod page_fn;
mod phantom_default;
mod plugin;
mod relation;
#[cfg(feature = "product")]
mod service_message;
mod store;
#[cfg(feature = "product")]
mod story_catalog;
mod string_id;
mod system_set;
#[cfg(feature = "product")]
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

#[cfg(feature = "product")]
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
pub fn sdk_channels(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match channel::Declaration::parse(args.into(), item, "::vmux_sdk::channel") {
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
pub fn sdk_store(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match store::Declaration::parse(args.into(), item, "::vmux_sdk::store") {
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

#[cfg(feature = "product")]
#[proc_macro_attribute]
pub fn story_catalog(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match story_catalog::Catalog::parse(args.into(), item) {
        Ok(catalog) => proc_macro2::TokenStream::from(catalog).into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn contract(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match contract::expand(args.into(), input, &contract::WirePaths::direct()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn sdk_contract(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match contract::expand(args.into(), input, &contract::WirePaths::sdk()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[cfg(feature = "product")]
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
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Host,
        "::vmux_api",
        &contract::WirePaths::direct(),
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn sdk_host_event(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Host,
        "::vmux_sdk::api",
        &contract::WirePaths::sdk(),
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_event(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Ui,
        "::vmux_api",
        &contract::WirePaths::direct(),
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn sdk_ui_event(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Ui,
        "::vmux_sdk::api",
        &contract::WirePaths::sdk(),
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn agent(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Agent,
        "::vmux_api",
        &contract::WirePaths::direct(),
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
    match bin_event::expand(
        args.into(),
        input,
        bin_event::Direction::Both,
        "::vmux_api",
        &contract::WirePaths::direct(),
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_state(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match ui_state::expand_state(
        args.into(),
        input,
        "::vmux_api",
        &contract::WirePaths::direct(),
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn sdk_ui_state(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match ui_state::expand_state(
        args.into(),
        input,
        "::vmux_sdk::api",
        &contract::WirePaths::sdk(),
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn ui_state_patch(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match ui_state::expand_patch(
        args.into(),
        input,
        "::vmux_api",
        &contract::WirePaths::direct(),
    ) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn sdk_ui_state_patch(args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match ui_state::expand_patch(
        args.into(),
        input,
        "::vmux_sdk::api",
        &contract::WirePaths::sdk(),
    ) {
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
            page_fn::expand(args.into(), item_fn, "::vmux_page", "::vmux_api")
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
pub fn sdk_page(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as syn::Item);
    let expanded = match item {
        syn::Item::Struct(item_struct) => {
            let derive_input = DeriveInput::from(item_struct);
            page::expand(args.into(), derive_input)
        }
        syn::Item::Fn(item_fn) => {
            page_fn::expand(args.into(), item_fn, "::vmux_sdk::page", "::vmux_sdk::api")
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

#[cfg(feature = "product")]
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
    match string_id::expand(input, &contract::WirePaths::direct()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn sdk_string_id(_args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match string_id::expand(input, &contract::WirePaths::sdk()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[cfg(feature = "product")]
#[proc_macro_attribute]
pub fn input(_args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match tool_input::expand(input) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[cfg(feature = "product")]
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
    match plugin::Declaration::parse(args.into(), item, plugin::PluginPaths::direct()) {
        Ok(declaration) => declaration.expand().into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn sdk_plugin(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match plugin::Declaration::parse(args.into(), item, plugin::PluginPaths::sdk()) {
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
    let call_site_file = proc_macro::Span::call_site().local_file();
    match feature_manifest::Declaration::parse(args.into(), item, "::vmux_feature")
        .and_then(|declaration| declaration.expand(call_site_file.as_deref()))
    {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[proc_macro_attribute]
pub fn cli_command(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as DeriveInput);
    match cli_command::Declaration::parse(args.into(), item, "::vmux_feature")
        .and_then(|declaration| declaration.expand())
    {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}
