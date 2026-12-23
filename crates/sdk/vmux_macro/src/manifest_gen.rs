use std::io::Read;
use std::path::{Path, PathBuf};

use heck::{ToSnakeCase, ToUpperCamelCase};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use serde::Deserialize;
use syn::{Ident, LitStr, Path as SynPath, Visibility};

use crate::manifest_path::ManifestPathResolver;

#[derive(Default, Deserialize)]
pub(crate) struct ManifestFile {
    #[serde(default)]
    pub(crate) cli: Option<CliSection>,
}

#[derive(Default, Deserialize)]
pub(crate) struct CliSection {
    #[serde(default)]
    pub(crate) commands: Vec<CliCommandEntry>,
}

#[derive(Deserialize)]
pub(crate) struct CliCommandEntry {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) arguments: Vec<CliArgumentEntry>,
    #[serde(default)]
    pub(crate) commands: Vec<CliCommandEntry>,
    #[serde(default)]
    pub(crate) subcommand_required: bool,
    #[serde(default)]
    pub(crate) tool: Option<String>,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
pub(crate) enum CliArgKind {
    #[default]
    String,
    Int,
    Uint,
    Bool,
    Flag,
}

#[derive(Deserialize)]
pub(crate) struct CliArgumentEntry {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) required: bool,
    #[serde(default)]
    pub(crate) flag: bool,
    #[serde(default)]
    pub(crate) multiple: bool,
    #[serde(default)]
    pub(crate) arg_type: CliArgKind,
    #[serde(default)]
    pub(crate) tool_arg: Option<String>,
}

pub(crate) struct ManifestSource<'a>(pub(crate) Option<&'a LitStr>, pub(crate) Span);

impl ManifestSource<'_> {
    pub(crate) fn load(
        &self,
        call_site_file: Option<&Path>,
    ) -> syn::Result<(ManifestFile, LitStr)> {
        let manifest_root = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
        self.load_in(call_site_file, manifest_root.as_deref())
    }

    pub(crate) fn load_in(
        &self,
        call_site_file: Option<&Path>,
        manifest_root: Option<&Path>,
    ) -> syn::Result<(ManifestFile, LitStr)> {
        let (resolved, include) = ManifestPathResolver {
            explicit: self.0,
            span: self.1,
        }
        .resolve(call_site_file, manifest_root)?;
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .open(&resolved)
            .map_err(|error| {
                syn::Error::new(
                    self.1,
                    format!(
                        "failed to open feature manifest {}: {error}",
                        resolved.display()
                    ),
                )
            })?;
        let mut body = String::new();
        file.read_to_string(&mut body).map_err(|error| {
            syn::Error::new(
                self.1,
                format!(
                    "failed to read feature manifest {}: {error}",
                    resolved.display()
                ),
            )
        })?;
        let manifest = self.parse(&body)?;
        Ok((manifest, include))
    }

    pub(crate) fn parse(&self, source: &str) -> syn::Result<ManifestFile> {
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str::<ManifestFile>(source)
            .map_err(|error| syn::Error::new(self.1, format!("invalid feature manifest: {error}")))
    }
}

pub(crate) struct IdentName<'a>(pub(crate) &'a str);

impl IdentName<'_> {
    pub(crate) fn type_ident(&self) -> Ident {
        let normalized = self
            .0
            .replace(['.', '-', '/', ':'], "_")
            .to_upper_camel_case();
        let safe = if normalized.is_empty()
            || normalized
                .chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_digit())
        {
            format!("_{normalized}")
        } else {
            normalized
        };
        Ident::new(&safe, Span::call_site())
    }

    pub(crate) fn field_ident(&self) -> Ident {
        let snake = self.0.replace(['-', '.', '/', ':'], "_").to_snake_case();
        if snake.is_empty() || snake.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
            return Ident::new(&format!("_{snake}"), Span::call_site());
        }
        if matches!(snake.as_str(), "self" | "Self" | "super" | "crate") {
            return Ident::new(&format!("{snake}_"), Span::call_site());
        }
        if Self::is_keyword(&snake) {
            return Ident::new_raw(&snake, Span::call_site());
        }
        Ident::new(&snake, Span::call_site())
    }

    fn is_keyword(ident: &str) -> bool {
        const KEYWORDS: &[&str] = &[
            "as", "async", "await", "break", "const", "continue", "dyn", "else", "enum", "extern",
            "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move",
            "mut", "pub", "ref", "return", "static", "struct", "trait", "true", "type", "unsafe",
            "use", "where", "while", "abstract", "become", "box", "do", "final", "macro",
            "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
        ];
        KEYWORDS.contains(&ident)
    }
}

#[derive(Default)]
pub(crate) struct GeneratedCli {
    pub(crate) module: TokenStream,
    pub(crate) registrations: Vec<TokenStream>,
}

pub(crate) struct CliCodegen<'a> {
    pub(crate) manifest: &'a ManifestFile,
    pub(crate) vis: &'a Visibility,
    pub(crate) crate_path: &'a SynPath,
}

impl CliCodegen<'_> {
    pub(crate) fn generate(&self) -> GeneratedCli {
        let Some(cli) = &self.manifest.cli else {
            return GeneratedCli::default();
        };
        let mut items = Vec::new();
        let mut registrations = Vec::new();
        self.collect(&cli.commands, &mut items, &mut registrations);
        if items.is_empty() {
            return GeneratedCli::default();
        }
        let vis = self.vis;
        GeneratedCli {
            module: quote! {
                #[allow(dead_code)]
                #vis mod cli_commands {
                    #(#items)*
                }
            },
            registrations,
        }
    }

    fn collect(
        &self,
        commands: &[CliCommandEntry],
        out: &mut Vec<TokenStream>,
        registrations: &mut Vec<TokenStream>,
    ) {
        let crate_path = self.crate_path;
        for command in commands {
            if !command.subcommand_required && command.tool.is_none() {
                let ident = IdentName(&command.id).type_ident();
                out.push(
                    CommandCodegen {
                        command,
                        ident: &ident,
                        crate_path,
                    }
                    .expand(),
                );
                registrations.push(quote! {
                    <cli_commands::#ident as #crate_path::cli::CliCommandInput>::REGISTRATION
                });
            }
            self.collect(&command.commands, out, registrations);
        }
    }
}

struct CommandCodegen<'a> {
    command: &'a CliCommandEntry,
    ident: &'a Ident,
    crate_path: &'a SynPath,
}

impl CommandCodegen<'_> {
    fn expand(&self) -> TokenStream {
        let ident = self.ident;
        let command_lit = LitStr::new(&self.command.id, Span::call_site());
        let crate_path = self.crate_path;
        let private = quote!(#crate_path::__private);
        let args: Vec<&CliArgumentEntry> = self
            .command
            .arguments
            .iter()
            .filter(|arg| {
                arg.tool_arg.is_some() || !matches!(arg.id.as_str(), "json" | "anchor" | "profile")
            })
            .collect();
        let (definition, parse_body) = if args.is_empty() {
            (
                quote! {
                    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
                    pub struct #ident;
                },
                quote! {
                    let _ = invocation;
                    ::core::result::Result::Ok(Self)
                },
            )
        } else {
            let mut fields = Vec::with_capacity(args.len());
            let mut inits = Vec::with_capacity(args.len());
            for arg in args {
                let field_ident = IdentName(&arg.id).field_ident();
                let (field_ty, parse_expr) = CliArgMapper(arg).map(&private, crate_path);
                fields.push(quote! { pub #field_ident: #field_ty });
                inits.push(quote! { #field_ident: #parse_expr });
            }
            (
                quote! {
                    #[derive(Clone, Debug, PartialEq, Eq)]
                    pub struct #ident { #(#fields,)* }
                },
                quote! {
                    ::core::result::Result::Ok(Self { #(#inits,)* })
                },
            )
        };
        quote! {
            #definition
            impl #private::Component for #ident {
                const STORAGE_TYPE: #private::StorageType = #private::StorageType::Table;
                type Mutability = #private::Mutable;
            }
            impl ::core::convert::TryFrom<&#private::CliInvocation> for #ident {
                type Error = #crate_path::cli::CliCommandParseError;
                fn try_from(invocation: &#private::CliInvocation) -> ::core::result::Result<Self, Self::Error> {
                    #parse_body
                }
            }
            impl #crate_path::cli::CliCommandInput for #ident {
                const COMMAND: &'static str = #command_lit;
                const REGISTRATION: #crate_path::cli::CliCommandRegistration =
                    #crate_path::cli::CliCommandRegistration {
                        command: #command_lit,
                        insert: <Self as #crate_path::cli::CliCommandInput>::insert_parsed,
                    };
                fn parse_invocation(invocation: &#private::CliInvocation) -> ::core::result::Result<Self, #crate_path::cli::CliCommandParseError> {
                    <Self as ::core::convert::TryFrom<&#private::CliInvocation>>::try_from(invocation)
                }
            }
        }
    }
}

struct CliArgMapper<'a>(&'a CliArgumentEntry);

impl CliArgMapper<'_> {
    fn map(&self, private: &TokenStream, crate_path: &SynPath) -> (TokenStream, TokenStream) {
        let arg = self.0;
        let id = LitStr::new(&arg.id, Span::call_site());
        if arg.flag || arg.arg_type == CliArgKind::Flag {
            return (
                quote! { bool },
                quote! { #private::CliFlag::from((invocation, #id)).0 },
            );
        }
        let scalar = self.scalar_type();
        if arg.multiple {
            let expr = if arg.arg_type == CliArgKind::String {
                quote! {
                    #private::CliArgValues::from((invocation, #id))
                        .0
                        .into_iter()
                        .map(::std::string::ToString::to_string)
                        .collect::<::std::vec::Vec<_>>()
                }
            } else {
                quote! {
                    #private::CliArgValues::from((invocation, #id))
                        .0
                        .into_iter()
                        .map(|raw| {
                            raw.parse::<#scalar>().map_err(|_| {
                                #crate_path::cli::CliCommandParseError::InvalidValue {
                                    argument: #id,
                                    value: raw.to_string(),
                                }
                            })
                        })
                        .collect::<::core::result::Result<::std::vec::Vec<_>, _>>()?
                }
            };
            return (quote! { ::std::vec::Vec<#scalar> }, expr);
        }
        if arg.required {
            let expr = if arg.arg_type == CliArgKind::String {
                quote! {
                    #private::CliArgValue::from((invocation, #id))
                        .0
                        .map(::std::string::ToString::to_string)
                        .ok_or(#crate_path::cli::CliCommandParseError::MissingArgument(#id))?
                }
            } else {
                quote! {
                    {
                        let raw = #private::CliArgValue::from((invocation, #id))
                            .0
                            .ok_or(#crate_path::cli::CliCommandParseError::MissingArgument(#id))?;
                        raw.parse::<#scalar>().map_err(|_| {
                            #crate_path::cli::CliCommandParseError::InvalidValue {
                                argument: #id,
                                value: raw.to_string(),
                            }
                        })?
                    }
                }
            };
            return (scalar, expr);
        }
        let expr = if arg.arg_type == CliArgKind::String {
            quote! {
                #private::CliArgValue::from((invocation, #id))
                    .0
                    .map(::std::string::ToString::to_string)
            }
        } else {
            quote! {
                match #private::CliArgValue::from((invocation, #id)).0 {
                    ::core::option::Option::Some(raw) => ::core::option::Option::Some(
                        raw.parse::<#scalar>().map_err(|_| {
                            #crate_path::cli::CliCommandParseError::InvalidValue {
                                argument: #id,
                                value: raw.to_string(),
                            }
                        })?,
                    ),
                    ::core::option::Option::None => ::core::option::Option::None,
                }
            }
        };
        (quote! { ::core::option::Option<#scalar> }, expr)
    }

    fn scalar_type(&self) -> TokenStream {
        match self.0.arg_type {
            CliArgKind::String => quote! { ::std::string::String },
            CliArgKind::Int => quote! { i64 },
            CliArgKind::Uint => quote! { u64 },
            CliArgKind::Bool | CliArgKind::Flag => quote! { bool },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    const SAMPLE_MANIFEST: &str = r#"(
        cli: Some((
            commands: [
                (
                    id: "agent.bookmark",
                    name: "bookmark",
                    subcommand_required: true,
                    commands: [
                        (id: "agent.bookmark.list", name: "list"),
                        (
                            id: "agent.bookmark.add",
                            name: "add",
                            tool: Some("bookmark_add"),
                            arguments: [(id: "url", required: true)],
                        ),
                        (
                            id: "agent.bookmark.pin",
                            name: "pin",
                            arguments: [
                                (id: "target"),
                                (id: "ref", arg_type: Uint),
                                (id: "delta", arg_type: Int),
                                (id: "force", flag: true),
                                (id: "json", flag: true),
                            ],
                        ),
                    ],
                ),
                (
                    id: "agent.ask",
                    name: "ask",
                    arguments: [
                        (id: "question", required: true),
                        (id: "options", required: true, multiple: true),
                        (id: "anchor"),
                    ],
                ),
            ],
        )),
    )"#;

    #[test]
    fn generates_cli_commands_and_skips_declarative_only_manifests() {
        let span = LitStr::new("feature.ron", Span::call_site());
        let manifest = ManifestSource(Some(&span), span.span())
            .parse(SAMPLE_MANIFEST)
            .unwrap();
        let vis: Visibility = parse_quote!(pub(crate));
        let crate_path: SynPath = parse_quote!(::vmux_feature);

        let generated = CliCodegen {
            manifest: &manifest,
            vis: &vis,
            crate_path: &crate_path,
        }
        .generate();
        let output = generated.module.to_string();

        assert!(output.contains("pub (crate) mod cli_commands"));
        assert!(output.contains("pub struct AgentBookmarkList ;"));
        assert!(
            output.contains("impl :: vmux_feature :: __private :: Component for AgentBookmarkList")
        );
        assert!(output.contains(":: vmux_feature :: __private :: CliInvocation"));
        assert!(
            output
                .contains("const REGISTRATION : :: vmux_feature :: cli :: CliCommandRegistration")
        );
        assert!(!output.contains("inventory"));
        assert_eq!(generated.registrations.len(), 3);
        assert!(output.contains("pub struct AgentBookmarkPin"));
        assert!(!output.contains("pub struct AgentBookmarkAdd"));
        assert!(output.contains("pub r#ref : :: core :: option :: Option < u64 >"));
        assert!(output.contains("pub delta : :: core :: option :: Option < i64 >"));
        assert!(output.contains("pub force : bool"));
        assert!(!output.contains("pub json :"));
        assert!(output.contains("pub struct AgentAsk"));
        assert!(
            output.contains("pub options : :: std :: vec :: Vec < :: std :: string :: String >")
        );
        assert!(!output.contains("pub anchor :"));

        let declarative_only = ManifestSource(Some(&span), span.span())
            .parse(
                r#"(
                    cli: (
                        commands: [(
                            id: "agent.vault",
                            name: "vault",
                            subcommand_required: true,
                            commands: [(
                                id: "agent.vault.status",
                                name: "status",
                                tool: "vault_status",
                            )],
                        )],
                    ),
                )"#,
            )
            .unwrap();
        let skipped = CliCodegen {
            manifest: &declarative_only,
            vis: &vis,
            crate_path: &crate_path,
        }
        .generate();
        assert!(skipped.module.is_empty());
        assert!(skipped.registrations.is_empty());
    }

    #[test]
    fn ident_name_escapes_keywords_and_normalizes_identifiers() {
        assert_eq!(
            IdentName("agent.bookmark.pin").type_ident().to_string(),
            "AgentBookmarkPin"
        );
        assert_eq!(IdentName("ref").field_ident().to_string(), "r#ref");
        assert_eq!(IdentName("self").field_ident().to_string(), "self_");
        assert_eq!(
            IdentName("max-steps").field_ident().to_string(),
            "max_steps"
        );
        assert_eq!(IdentName("target").field_ident().to_string(), "target");
    }

    #[test]
    fn resolves_manifest_relative_to_call_site_file_before_manifest_root() {
        let base = std::env::temp_dir().join(format!(
            "vmux-macro-manifest-resolve-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let root_src = base.join("src");
        let nested_dir = root_src.join("nested");
        std::fs::create_dir_all(&nested_dir).unwrap();
        let root_manifest = root_src.join("feature.ron");
        let nested_manifest = nested_dir.join("feature.ron");
        std::fs::write(
            &root_manifest,
            r#"(cli: Some((commands: [(id: "root.cmd", name: "root")])))"#,
        )
        .unwrap();
        std::fs::write(
            &nested_manifest,
            r#"(cli: (commands: [(id: "nested.cmd", name: "nested")]))"#,
        )
        .unwrap();

        let call_site = nested_dir.join("feature.rs");
        let span = LitStr::new("feature.ron", Span::call_site());
        let (resolved, include) = ManifestPathResolver {
            explicit: Some(&span),
            span: span.span(),
        }
        .resolve(Some(&call_site), Some(&base))
        .unwrap();
        assert_eq!(resolved, nested_manifest);
        assert_eq!(include.value(), "feature.ron");
        let (loaded, _) = ManifestSource(Some(&span), span.span())
            .load_in(Some(&call_site), Some(&base))
            .unwrap();
        assert_eq!(loaded.cli.unwrap().commands[0].id, "nested.cmd");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn discovers_vmux_and_feature_ron_and_rejects_duplicates() {
        let cases = [
            ("vmux.ron", "../vmux.ron"),
            ("src/vmux.ron", "vmux.ron"),
            ("feature.ron", "../feature.ron"),
            ("src/feature.ron", "feature.ron"),
        ];
        for (index, (relative, expected_include)) in cases.into_iter().enumerate() {
            let base = std::env::temp_dir().join(format!(
                "vmux-macro-discover-{}-{index}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir_all(base.join("src")).unwrap();
            std::fs::write(
                base.join(relative),
                r#"(cli: (commands: [(id: "sample.ok", name: "ok")]))"#,
            )
            .unwrap();
            let call_site = base.join("src/lib.rs");
            let (manifest, include) = ManifestSource(None, Span::call_site())
                .load_in(Some(&call_site), Some(&base))
                .unwrap();
            assert_eq!(include.value(), expected_include);
            assert_eq!(manifest.cli.unwrap().commands[0].id, "sample.ok");
            let _ = std::fs::remove_dir_all(&base);
        }

        let dup_base =
            std::env::temp_dir().join(format!("vmux-macro-discover-dup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dup_base);
        std::fs::create_dir_all(dup_base.join("src")).unwrap();
        std::fs::write(dup_base.join("vmux.ron"), "()").unwrap();
        std::fs::write(dup_base.join("src/feature.ron"), "()").unwrap();
        let call_site = dup_base.join("src/lib.rs");
        assert!(
            ManifestSource(None, Span::call_site())
                .load_in(Some(&call_site), Some(&dup_base))
                .is_err()
        );
        let explicit = LitStr::new("feature.ron", Span::call_site());
        assert!(
            ManifestSource(Some(&explicit), explicit.span())
                .load_in(Some(&call_site), Some(&dup_base))
                .is_err()
        );
        let _ = std::fs::remove_dir_all(&dup_base);
    }
}
