use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Ident, LitStr};

use super::graph::graph_tokens;
use super::{AppPlugin, dependency_closure, dependent_closure};

pub(super) fn expand_app_plugin(parsed: AppPlugin) -> syn::Result<TokenStream> {
    let ident = &parsed.ident;
    let options = format_ident!("{ident}Options");
    let builder = format_ident!("{ident}Builder");
    let descriptor = format_ident!("{ident}Descriptor");
    let visibility = &parsed.visibility;
    let docs = &parsed.docs;
    let options_tokens = build_options_tokens(&parsed, &options)?;
    let builder_tokens = build_builder_tokens(&parsed, ident, &options, &builder);
    let graph = graph_tokens(&parsed, ident, &descriptor);
    let plugin_installs = parsed.installs.iter().map(|entry| {
        let field = &entry.option;
        let plugins = &entry.plugins;
        let feature = &entry.feature;
        quote! {
            #[cfg(feature = #feature)]
            if self.options.#field {
                #(builder = builder.add(#plugins);)*
            }
        }
    });
    Ok(quote! {
        #options_tokens
        #builder_tokens

        #(#docs)*
        #visibility struct #ident {
            options: #options,
        }

        impl #ident {
            pub const fn builder() -> #builder {
                #builder {
                    options: #options::none(),
                }
            }
        }

        #graph

        impl ::bevy_app::PluginGroup for #ident {
            fn build(self) -> ::bevy_app::PluginGroupBuilder {
                #[allow(unused_mut)]
                let mut builder = ::bevy_app::PluginGroupBuilder::start::<Self>();
                let _ = &self.options;
                #(#plugin_installs)*
                builder
            }
        }
    })
}

fn build_option_setters(parsed: &AppPlugin) -> syn::Result<Vec<TokenStream>> {
    let mut setters = Vec::with_capacity(parsed.plugin_options.len());
    for entry in &parsed.plugin_options {
        let dependencies = dependency_closure(entry, &parsed.plugin_options)?;
        let dependents = dependent_closure(entry, &parsed.plugin_options)?;
        let enable_dependencies = dependencies.iter().map(|dependency| {
            let field = &dependency.field;
            let feature = &dependency.feature;
            quote! {
                #[cfg(feature = #feature)]
                {
                    self.#field = true;
                }
            }
        });
        let disable_dependents = dependents.iter().map(|dependent| {
            let field = &dependent.field;
            let feature = &dependent.feature;
            quote! {
                #[cfg(feature = #feature)]
                {
                    self.#field = false;
                }
            }
        });
        let field = &entry.field;
        let feature = &entry.feature;
        setters.push(quote! {
            #[cfg(feature = #feature)]
            pub const fn #field(mut self, enabled: bool) -> Self {
                self.#field = enabled;
                if enabled {
                    #(#enable_dependencies)*
                } else {
                    #(#disable_dependents)*
                }
                self
            }
        });
    }
    Ok(setters)
}

fn build_option_presets(parsed: &AppPlugin) -> Vec<TokenStream> {
    let mut presets = Vec::with_capacity(parsed.preset_names.len());
    for preset in &parsed.preset_names {
        let preset_feature = LitStr::new(&preset.to_string(), preset.span());
        let mut enables = Vec::new();
        for entry in &parsed.plugin_options {
            if !entry.presets.iter().any(|found| found == preset) {
                continue;
            }
            let field = &entry.field;
            let feature = &entry.feature;
            enables.push(quote! {
                #[cfg(feature = #feature)]
                {
                    options = options.#field(true);
                }
            });
        }
        presets.push(quote! {
            #[cfg(feature = #preset_feature)]
            pub const fn #preset() -> Self {
                let mut options = Self::none();
                #(#enables)*
                options
            }
        });
    }
    presets
}

fn build_options_tokens(parsed: &AppPlugin, options: &Ident) -> syn::Result<TokenStream> {
    let visibility = &parsed.visibility;
    let option_fields = parsed.plugin_options.iter().map(|entry| {
        let field = &entry.field;
        let feature = &entry.feature;
        quote! {
            #[cfg(feature = #feature)]
            #field: bool,
        }
    });
    let none_fields = parsed.plugin_options.iter().map(|entry| {
        let field = &entry.field;
        let feature = &entry.feature;
        quote! {
            #[cfg(feature = #feature)]
            #field: false,
        }
    });
    let option_setters = build_option_setters(parsed)?;
    let option_presets = build_option_presets(parsed);
    Ok(quote! {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        #visibility struct #options {
            #(#option_fields)*
        }

        impl #options {
            pub const fn none() -> Self {
                Self {
                    #(#none_fields)*
                }
            }

            #(#option_presets)*
            #(#option_setters)*
        }

        impl ::core::default::Default for #options {
            fn default() -> Self {
                Self::none()
            }
        }
    })
}

fn build_builder_tokens(
    parsed: &AppPlugin,
    ident: &Ident,
    options: &Ident,
    builder: &Ident,
) -> TokenStream {
    let visibility = &parsed.visibility;
    let builder_setters = parsed.plugin_options.iter().map(|entry| {
        let field = &entry.field;
        let feature = &entry.feature;
        quote! {
            #[cfg(feature = #feature)]
            pub const fn #field(mut self, enabled: bool) -> Self {
                self.options = self.options.#field(enabled);
                self
            }
        }
    });
    let builder_presets = parsed.preset_names.iter().map(|preset| {
        let preset_feature = LitStr::new(&preset.to_string(), preset.span());
        quote! {
            #[cfg(feature = #preset_feature)]
            pub const fn #preset(mut self) -> Self {
                self.options = #options::#preset();
                self
            }
        }
    });
    quote! {
        #visibility struct #builder {
            options: #options,
        }

        impl #builder {
            #(#builder_presets)*

            pub const fn options(mut self, options: #options) -> Self {
                self.options = options;
                self
            }

            #(#builder_setters)*

            pub const fn build(self) -> #ident {
                #ident {
                    options: self.options,
                }
            }
        }

        impl ::core::default::Default for #builder {
            fn default() -> Self {
                #ident::builder()
            }
        }
    }
}
