use std::path::PathBuf;

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Fields, Ident, LitStr, Path, Token};

use crate::manifest_gen::{CliCodegen, GeneratedCli, ManifestFile, ManifestSource};

pub(crate) struct Declaration {
    item: DeriveInput,
    path: Option<LitStr>,
    crate_path: Path,
    pub(crate) call_site_file: Option<PathBuf>,
    manifest: Option<(ManifestFile, LitStr)>,
}

impl TryFrom<(TokenStream, DeriveInput, &str)> for Declaration {
    type Error = syn::Error;

    fn try_from(
        (args, item, default_crate): (TokenStream, DeriveInput, &str),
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
            call_site_file: None,
            manifest: None,
        })
    }
}

impl TryFrom<Declaration> for TokenStream {
    type Error = syn::Error;

    fn try_from(declaration: Declaration) -> syn::Result<Self> {
        let (manifest, include_path) = match declaration.manifest {
            Some(loaded) => loaded,
            None => {
                let span = declaration
                    .path
                    .as_ref()
                    .map_or_else(Span::call_site, LitStr::span);
                let source = ManifestSource::try_from((
                    declaration.path.as_ref(),
                    span,
                    declaration.call_site_file.as_deref(),
                ))?;
                (source.manifest, source.include)
            }
        };
        let item = &declaration.item;
        let name = &item.ident;
        let crate_path = &declaration.crate_path;
        let generated = GeneratedCli::from(CliCodegen {
            manifest: &manifest,
            vis: &item.vis,
            crate_path,
        });
        let module = generated.module;
        let (cli_commands_const, manifest_init) = if generated.registrations.is_empty() {
            (
                TokenStream::new(),
                quote! {
                    #crate_path::manifest::FeatureDeclaration {
                        source: Self::SOURCE,
                        cache: || {
                            static CACHE: ::std::sync::OnceLock<#crate_path::manifest::FeatureManifest> =
                                ::std::sync::OnceLock::new();
                            &CACHE
                        },
                        cli_commands: &[],
                        marker: ::core::marker::PhantomData,
                    }
                },
            )
        } else {
            let registrations = generated.registrations;
            (
                quote! {
                    pub const CLI_COMMANDS: &'static [#crate_path::cli::CliCommandRegistration] = &[
                        #(#registrations,)*
                    ];
                },
                quote! {
                    #crate_path::manifest::FeatureDeclaration {
                        source: Self::SOURCE,
                        cache: || {
                            static CACHE: ::std::sync::OnceLock<#crate_path::manifest::FeatureManifest> =
                                ::std::sync::OnceLock::new();
                            &CACHE
                        },
                        cli_commands: Self::CLI_COMMANDS,
                        marker: ::core::marker::PhantomData,
                    }
                },
            )
        };
        Ok(quote! {
            #item

            impl #name {
                pub const SOURCE: &'static str = ::core::include_str!(#include_path);
                #cli_commands_const
                pub const MANIFEST: #crate_path::manifest::FeatureDeclaration<Self> =
                    #manifest_init;
            }

            #module
        })
    }
}

#[derive(Default)]
struct Arguments {
    path: Option<LitStr>,
    crate_path: Option<Path>,
}

impl Parse for Arguments {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut args = Self::default();
        while !input.is_empty() {
            if input.peek(LitStr) {
                let path: LitStr = input.parse()?;
                if path.value().trim().is_empty() {
                    return Err(syn::Error::new_spanned(
                        path,
                        "manifest path cannot be empty",
                    ));
                }
                if args.path.is_some() {
                    return Err(syn::Error::new_spanned(path, "duplicate manifest path"));
                }
                args.path = Some(path);
            } else if input.peek(Token![crate]) {
                let key = input.parse::<Token![crate]>()?;
                if args.crate_path.is_some() {
                    return Err(syn::Error::new_spanned(key, "duplicate `crate`"));
                }
                input.parse::<Token![=]>()?;
                args.crate_path = Some(input.parse()?);
            } else {
                let key = Ident::parse_any(input)?;
                return Err(syn::Error::new_spanned(
                    key,
                    "expected a manifest path string literal or `crate = path`",
                ));
            }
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
        let mut default_decl =
            Declaration::try_from((quote!(), item.clone(), "::vmux_manifest")).unwrap();
        default_decl.manifest = Some((
            ManifestFile::default(),
            LitStr::new("vmux.ron", Span::call_site()),
        ));
        let default_output = TokenStream::try_from(default_decl).unwrap().to_string();
        assert!(default_output.contains("pub (crate) struct Feature ;"));
        assert!(default_output.contains(
            "pub const MANIFEST : :: vmux_manifest :: manifest :: FeatureDeclaration < Self >"
        ));
        assert!(default_output.contains(
            "pub const SOURCE : & 'static str = :: core :: include_str ! (\"vmux.ron\") ;"
        ));
        assert!(!default_output.contains("FeatureManifestSource"));
        assert!(!default_output.contains("mod cli_commands"));

        let mut relative_decl =
            Declaration::try_from((quote!("../feature.ron"), item, "::vmux_manifest")).unwrap();
        relative_decl.manifest = Some((
            ManifestFile::default(),
            LitStr::new("../feature.ron", Span::call_site()),
        ));
        let relative_output = TokenStream::try_from(relative_decl).unwrap().to_string();
        assert!(relative_output.contains(":: core :: include_str ! (\"../feature.ron\")"));
    }

    #[test]
    fn manifest_supports_crate_path_override() {
        let item: DeriveInput = parse_quote! {
            pub struct Feature;
        };
        let mut decl = Declaration::try_from((
            quote!("ci/feature.ron", crate = crate),
            item,
            "::vmux_manifest",
        ))
        .unwrap();
        decl.manifest = Some((
            ManifestFile::default(),
            LitStr::new("ci/feature.ron", Span::call_site()),
        ));
        let output = TokenStream::try_from(decl).unwrap().to_string();
        assert!(
            output
                .contains("pub const MANIFEST : crate :: manifest :: FeatureDeclaration < Self >")
        );
        assert!(output.contains(":: core :: include_str ! (\"ci/feature.ron\")"));

        let span = LitStr::new("vmux.ron", Span::call_site());
        let with_cli = ManifestFile::try_from((
            r#"(cli: (commands: [(id: "sample.run", name: "run")]))"#,
            span.span(),
        ))
        .unwrap();
        let cli_item: DeriveInput = parse_quote! {
            pub(crate) struct CliFeature;
        };
        let mut cli_decl =
            Declaration::try_from((quote!("vmux.ron"), cli_item, "::vmux_manifest")).unwrap();
        cli_decl.manifest = Some((with_cli, span));
        let cli_out = TokenStream::try_from(cli_decl).unwrap().to_string();
        assert!(cli_out.contains(
            "pub const CLI_COMMANDS : & 'static [:: vmux_manifest :: cli :: CliCommandRegistration]"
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
                quote!("feature.ron", crate = crate, crate = ::vmux_manifest),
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
            assert!(Declaration::try_from((args, item, "::vmux_manifest")).is_err());
        }
    }
}
