use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

use super::AppPlugin;

pub(super) fn graph_tokens(parsed: &AppPlugin, ident: &Ident, descriptor: &Ident) -> TokenStream {
    let visibility = &parsed.visibility;
    let entries = parsed.installs.iter().map(|entry| {
        let option_str = entry.option.to_string();
        let feature = &entry.feature;
        let plugin_strs = entry
            .plugins
            .iter()
            .map(|path| quote! { stringify!(#path) });
        let found = parsed
            .plugin_options
            .iter()
            .find(|opt| opt.field == entry.option);
        let preset_strs = found
            .map(|opt| {
                opt.presets
                    .iter()
                    .map(|preset| preset.to_string())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let require_strs = found
            .map(|opt| {
                opt.requires
                    .iter()
                    .map(|req| req.to_string())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        quote! {
            #descriptor {
                option: #option_str,
                feature: #feature,
                compiled: cfg!(feature = #feature),
                plugins: &[#(#plugin_strs),*],
                presets: &[#(#preset_strs),*],
                requires: &[#(#require_strs),*],
                source_file: file!(),
                source_line: line!(),
            }
        }
    });
    let enabled_checks = parsed.plugin_options.iter().map(|entry| {
        let field = &entry.field;
        let option_str = field.to_string();
        let feature = &entry.feature;
        quote! {
            #[cfg(feature = #feature)]
            if self.options.#field {
                enabled.push(#option_str);
            }
        }
    });
    quote! {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #visibility struct #descriptor {
            pub option: &'static str,
            pub feature: &'static str,
            pub compiled: bool,
            pub plugins: &'static [&'static str],
            pub presets: &'static [&'static str],
            pub requires: &'static [&'static str],
            pub source_file: &'static str,
            pub source_line: u32,
        }

        impl #ident {
            pub const PLUGIN_GRAPH: &'static [#descriptor] = &[#(#entries),*];

            pub fn enabled_options(&self) -> ::std::vec::Vec<&'static str> {
                let mut enabled = ::std::vec::Vec::new();
                let _ = &self.options;
                #(#enabled_checks)*
                enabled
            }
        }
    }
}
