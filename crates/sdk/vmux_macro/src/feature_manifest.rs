use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Fields, Ident, LitStr, Path, Token};

use crate::manifest_gen::{CliCodegen, ManifestFile, ManifestSource};

pub(crate) struct Declaration {
    item: DeriveInput,
    path: Option<LitStr>,
    crate_path: Path,
}

impl Declaration {
    pub(crate) fn parse(
        args: TokenStream,
        item: DeriveInput,
        default_crate: &str,
    ) -> syn::Result<Self> {
        if !matches!(&item.data, Data::Struct(data) if matches!(&data.fields, Fields::Unit)) {
            return Err(syn::Error::new_spanned(
                &item,
                "#[manifest] applies to a unit struct",
            ));
        }
        if !item.generics.params.is_empty() || item.generics.where_clause.is_some() {
            return Err(syn::Error::new_spanned(
                &item.generics,
                "#[manifest] cannot be used on a generic struct",
            ));
        }
        let parsed = syn::parse2::<Arguments>(args)?;
        let crate_path = match parsed.crate_path {
            Some(path) => path,
            None => syn::parse_str::<Path>(default_crate)?,
        };
        Ok(Self {
            item,
            path: parsed.path,
            crate_path,
        })
    }

    pub(crate) fn expand(
        &self,
        call_site_file: Option<&std::path::Path>,
    ) -> syn::Result<TokenStream> {
        let span = self
            .path
            .as_ref()
            .map_or_else(Span::call_site, LitStr::span);
        let (manifest, include_path) =
            ManifestSource(self.path.as_ref(), span).load(call_site_file)?;
        Ok(self.expand_with_manifest(&manifest, &include_path))
    }

    fn expand_with_manifest(&self, manifest: &ManifestFile, include_path: &LitStr) -> TokenStream {
        let item = &self.item;
        let name = &item.ident;
        let crate_path = &self.crate_path;
        let generated = CliCodegen {
            manifest,
            vis: &item.vis,
            crate_path,
        }
        .generate();
        let module = generated.module;
        let (cli_commands_const, with_cli_commands) = if generated.registrations.is_empty() {
            (TokenStream::new(), TokenStream::new())
        } else {
            let registrations = generated.registrations;
            (
                quote! {
                    pub const CLI_COMMANDS: &'static [#crate_path::cli::CliCommandRegistration] = &[
                        #(#registrations,)*
                    ];
                },
                quote! {
                    .with_cli_commands(Self::CLI_COMMANDS)
                },
            )
        };
        quote! {
            #item

            impl #name {
                pub const SOURCE: &'static str = ::core::include_str!(#include_path);
                #cli_commands_const
                pub const MANIFEST: #crate_path::manifest::FeatureDeclaration<Self> =
                    #crate_path::manifest::FeatureDeclaration::new(
                        Self::SOURCE,
                        || {
                            static CACHE: ::std::sync::OnceLock<#crate_path::manifest::FeatureManifest> =
                                ::std::sync::OnceLock::new();
                            &CACHE
                        },
                    )
                    #with_cli_commands;
            }

            #module
        }
    }
}

#[derive(Default)]
struct Arguments {
    path: Option<LitStr>,
    crate_path: Option<Path>,
}

impl Arguments {
    fn parse_entry(&mut self, input: ParseStream) -> syn::Result<()> {
        if input.peek(LitStr) {
            let path: LitStr = input.parse()?;
            if path.value().trim().is_empty() {
                return Err(syn::Error::new_spanned(
                    path,
                    "manifest path cannot be empty",
                ));
            }
            if self.path.is_some() {
                return Err(syn::Error::new_spanned(path, "duplicate manifest path"));
            }
            self.path = Some(path);
            return Ok(());
        }
        if input.peek(Token![crate]) {
            let key = input.parse::<Token![crate]>()?;
            if self.crate_path.is_some() {
                return Err(syn::Error::new_spanned(key, "duplicate `crate`"));
            }
            input.parse::<Token![=]>()?;
            self.crate_path = Some(input.parse()?);
            return Ok(());
        }
        let key = Ident::parse_any(input)?;
        Err(syn::Error::new_spanned(
            key,
            "expected a manifest path string literal or `crate = path`",
        ))
    }
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            args.parse_entry(input)?;
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,`"));
            }
        }
        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    #[test]
    fn manifest_expands_default_and_explicit_paths() {
        let item: DeriveInput = parse_quote! {
            pub(crate) struct Feature;
        };
        let empty = ManifestFile::default();
        let default_lit = LitStr::new("vmux.ron", Span::call_site());
        let default_output = Declaration::parse(quote!(), item.clone(), "::vmux_feature")
            .unwrap()
            .expand_with_manifest(&empty, &default_lit)
            .to_string();
        assert!(default_output.contains("pub (crate) struct Feature ;"));
        assert!(default_output.contains(
            "pub const MANIFEST : :: vmux_feature :: manifest :: FeatureDeclaration < Self >"
        ));
        assert!(default_output.contains(
            "pub const SOURCE : & 'static str = :: core :: include_str ! (\"vmux.ron\") ;"
        ));
        assert!(!default_output.contains("FeatureManifestSource"));
        assert!(!default_output.contains("mod cli_commands"));

        let relative_lit = LitStr::new("../feature.ron", Span::call_site());
        let relative_output = Declaration::parse(quote!("../feature.ron"), item, "::vmux_feature")
            .unwrap()
            .expand_with_manifest(&empty, &relative_lit)
            .to_string();
        assert!(relative_output.contains(":: core :: include_str ! (\"../feature.ron\")"));
    }

    #[test]
    fn manifest_supports_crate_path_override() {
        let item: DeriveInput = parse_quote! {
            pub struct Feature;
        };
        let empty = ManifestFile::default();
        let ci_lit = LitStr::new("ci/feature.ron", Span::call_site());
        let output = Declaration::parse(
            quote!("ci/feature.ron", crate = crate),
            item,
            "::vmux_feature",
        )
        .unwrap()
        .expand_with_manifest(&empty, &ci_lit)
        .to_string();
        assert!(
            output
                .contains("pub const MANIFEST : crate :: manifest :: FeatureDeclaration < Self >")
        );
        assert!(output.contains(":: core :: include_str ! (\"ci/feature.ron\")"));

        let span = LitStr::new("vmux.ron", Span::call_site());
        let with_cli = ManifestSource(Some(&span), span.span())
            .parse(r#"(cli: (commands: [(id: "sample.run", name: "run")]))"#)
            .unwrap();
        let cli_item: DeriveInput = parse_quote! {
            pub(crate) struct CliFeature;
        };
        let cli_out = Declaration::parse(quote!("vmux.ron"), cli_item, "::vmux_feature")
            .unwrap()
            .expand_with_manifest(&with_cli, &span)
            .to_string();
        assert!(cli_out.contains(
            "pub const CLI_COMMANDS : & 'static [:: vmux_feature :: cli :: CliCommandRegistration]"
        ));
        assert!(cli_out.contains("cli_commands :: SampleRun :: REGISTRATION"));
        assert!(!cli_out.contains("inventory"));
    }

    #[test]
    fn manifest_rejects_invalid_targets_and_arguments() {
        let cases: Vec<(TokenStream, DeriveInput)> = vec![
            (
                quote!(""),
                parse_quote!(
                    pub struct Feature;
                ),
            ),
            (
                quote!("   "),
                parse_quote!(
                    pub struct Feature;
                ),
            ),
            (
                quote!("a.ron", "b.ron"),
                parse_quote!(
                    pub struct Feature;
                ),
            ),
            (
                quote!("feature.ron", crate = crate, crate = ::vmux_feature),
                parse_quote!(
                    pub struct Feature;
                ),
            ),
            (
                quote!("feature.ron", gen(tools)),
                parse_quote!(
                    pub struct Feature;
                ),
            ),
            (
                quote!(unknown),
                parse_quote!(
                    pub struct Feature;
                ),
            ),
            (
                quote!("feature.ron"),
                parse_quote!(
                    pub struct Feature {
                        state: String,
                    }
                ),
            ),
            (
                quote!("feature.ron"),
                parse_quote!(
                    pub struct Feature(u32);
                ),
            ),
            (
                quote!("feature.ron"),
                parse_quote!(
                    pub struct Feature<T>;
                ),
            ),
            (
                quote!("feature.ron"),
                parse_quote!(
                    pub enum Feature {
                        A,
                    }
                ),
            ),
        ];
        for (args, item) in cases {
            assert!(Declaration::parse(args, item, "::vmux_feature").is_err());
        }
    }
}
