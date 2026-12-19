use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::{Data, DeriveInput, Fields, Ident, LitStr, Path, Token, parenthesized};

use crate::manifest_gen::{GenTargets, ManifestCodegen, ManifestSource};

pub(crate) struct Declaration {
    item: DeriveInput,
    path: LitStr,
    crate_path: Path,
    targets: GenTargets,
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
        let path = parsed
            .path
            .unwrap_or_else(|| LitStr::new("feature.ron", Span::call_site()));
        let crate_path = match parsed.crate_path {
            Some(path) => path,
            None => syn::parse_str::<Path>(default_crate)?,
        };
        Ok(Self {
            item,
            path,
            crate_path,
            targets: parsed.targets,
        })
    }

    pub(crate) fn expand(
        &self,
        call_site_file: Option<&std::path::Path>,
    ) -> syn::Result<TokenStream> {
        let item = &self.item;
        let name = &item.ident;
        let path = &self.path;
        let crate_path = &self.crate_path;
        let generated = if self.targets.is_empty() {
            TokenStream::new()
        } else {
            let manifest = ManifestSource(path).load(call_site_file)?;
            ManifestCodegen::new(&manifest, &item.vis, crate_path).generate(self.targets)
        };
        Ok(quote! {
            #item

            impl #crate_path::manifest::FeatureManifestSource for #name {
                const SOURCE: &'static str = ::core::include_str!(#path);
            }

            #generated
        })
    }
}

#[derive(Default)]
struct Arguments {
    path: Option<LitStr>,
    crate_path: Option<Path>,
    targets: GenTargets,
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
        if key == "gen" {
            let content;
            parenthesized!(content in input);
            if content.is_empty() {
                return Err(syn::Error::new_spanned(
                    key,
                    "gen(...) requires at least one of: cli, tools, commands",
                ));
            }
            while !content.is_empty() {
                let target: Ident = content.parse()?;
                match target.to_string().as_str() {
                    "cli" => {
                        if self.targets.cli {
                            return Err(syn::Error::new_spanned(target, "duplicate `cli` target"));
                        }
                        self.targets.cli = true;
                    }
                    "tools" => {
                        if self.targets.tools {
                            return Err(syn::Error::new_spanned(
                                target,
                                "duplicate `tools` target",
                            ));
                        }
                        self.targets.tools = true;
                    }
                    "commands" => {
                        if self.targets.commands {
                            return Err(syn::Error::new_spanned(
                                target,
                                "duplicate `commands` target",
                            ));
                        }
                        self.targets.commands = true;
                    }
                    _ => {
                        return Err(syn::Error::new_spanned(
                            target,
                            "expected `cli`, `tools`, or `commands` inside gen(...)",
                        ));
                    }
                }
                if content.peek(Token![,]) {
                    content.parse::<Token![,]>()?;
                } else if !content.is_empty() {
                    return Err(content.error("expected `,`"));
                }
            }
            return Ok(());
        }
        Err(syn::Error::new_spanned(
            key,
            "expected a manifest path string literal, `crate = path`, or `gen(...)`",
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
        let default_output = Declaration::parse(quote!(), item.clone(), "::vmux_feature")
            .unwrap()
            .expand(None)
            .unwrap()
            .to_string();
        assert!(default_output.contains("pub (crate) struct Feature ;"));
        assert!(
            default_output
                .contains("impl :: vmux_feature :: manifest :: FeatureManifestSource for Feature")
        );
        assert!(default_output.contains(
            "const SOURCE : & 'static str = :: core :: include_str ! (\"feature.ron\") ;"
        ));

        let relative_output = Declaration::parse(quote!("../feature.ron"), item, "::vmux_feature")
            .unwrap()
            .expand(None)
            .unwrap()
            .to_string();
        assert!(relative_output.contains(":: core :: include_str ! (\"../feature.ron\")"));
    }

    #[test]
    fn manifest_supports_crate_path_override() {
        let item: DeriveInput = parse_quote! {
            pub struct Feature;
        };
        let output = Declaration::parse(
            quote!("ci/feature.ron", crate = crate),
            item,
            "::vmux_feature",
        )
        .unwrap()
        .expand(None)
        .unwrap()
        .to_string();
        assert!(output.contains("impl crate :: manifest :: FeatureManifestSource for Feature"));
        assert!(output.contains(":: core :: include_str ! (\"ci/feature.ron\")"));
    }

    #[test]
    fn manifest_parses_and_validates_gen_targets() {
        let item: DeriveInput = parse_quote! {
            pub(crate) struct Feature;
        };
        let parsed = Declaration::parse(
            quote!("feature.ron", gen(cli, tools, commands)),
            item.clone(),
            "::vmux_feature",
        )
        .unwrap();
        assert_eq!(
            parsed.targets,
            GenTargets {
                cli: true,
                tools: true,
                commands: true,
            }
        );

        for bad in [
            quote!("feature.ron", gen()),
            quote!("feature.ron", gen(cli, cli)),
            quote!("feature.ron", gen(unknown)),
        ] {
            assert!(Declaration::parse(bad, item.clone(), "::vmux_feature").is_err());
        }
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
