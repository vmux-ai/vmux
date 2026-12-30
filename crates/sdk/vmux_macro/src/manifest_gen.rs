use std::env;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::case::{to_snake_case, to_upper_camel_case};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use ron::extensions::Extensions;
use serde::Deserialize;
use syn::{Ident, LitStr, Path as SynPath, Visibility};

use crate::manifest_path::ManifestPathResolver;
use crate::storage::ReadOnlyFile;

#[derive(Default, Deserialize)]
pub(crate) struct ManifestFile {
    #[serde(default)]
    pub(crate) cli: Option<CliSection>,
}

impl TryFrom<(&str, Span)> for ManifestFile {
    type Error = syn::Error;

    fn try_from((source, span): (&str, Span)) -> syn::Result<Self> {
        ron::Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str::<Self>(source)
            .map_err(|error| syn::Error::new(span, format!("invalid feature manifest: {error}")))
    }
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

pub(crate) fn cargo_env(key: &str) -> Option<OsString> {
    env::var_os(key)
}

pub(crate) struct ManifestSource {
    pub(crate) manifest: ManifestFile,
    pub(crate) include: LitStr,
}

impl TryFrom<(Option<&LitStr>, Span, Option<&Path>)> for ManifestSource {
    type Error = syn::Error;

    fn try_from(
        (explicit, span, call_site_file): (Option<&LitStr>, Span, Option<&Path>),
    ) -> syn::Result<Self> {
        let manifest_root = cargo_env("CARGO_MANIFEST_DIR").map(PathBuf::from);
        Self::try_from((explicit, span, call_site_file, manifest_root.as_deref()))
    }
}

impl TryFrom<(Option<&LitStr>, Span, Option<&Path>, Option<&Path>)> for ManifestSource {
    type Error = syn::Error;

    fn try_from(
        (explicit, span, call_site_file, manifest_root): (
            Option<&LitStr>,
            Span,
            Option<&Path>,
            Option<&Path>,
        ),
    ) -> syn::Result<Self> {
        let resolved_manifest =
            ManifestPathResolver::try_from((explicit, span, call_site_file, manifest_root))?;
        let mut file = ReadOnlyFile::try_from(resolved_manifest.resolved.as_path())
            .map_err(|error| {
                syn::Error::new(
                    span,
                    format!(
                        "failed to open feature manifest {}: {error}",
                        resolved_manifest.resolved.display()
                    ),
                )
            })?
            .0;
        let mut body = String::new();
        file.read_to_string(&mut body).map_err(|error| {
            syn::Error::new(
                span,
                format!(
                    "failed to read feature manifest {}: {error}",
                    resolved_manifest.resolved.display()
                ),
            )
        })?;
        let manifest = ManifestFile::try_from((body.as_str(), span))?;
        Ok(Self {
            manifest,
            include: resolved_manifest.include,
        })
    }
}

pub(crate) enum IdentName<'a> {
    Type(&'a str),
    Field(&'a str),
}

impl From<IdentName<'_>> for Ident {
    fn from(name: IdentName<'_>) -> Self {
        const KEYWORDS: &[&str] = &[
            "as", "async", "await", "break", "const", "continue", "dyn", "else", "enum", "extern",
            "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod", "move",
            "mut", "pub", "ref", "return", "static", "struct", "trait", "true", "type", "unsafe",
            "use", "where", "while", "abstract", "become", "box", "do", "final", "macro",
            "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
        ];
        match name {
            IdentName::Type(raw) => {
                let normalized = to_upper_camel_case(&raw.replace(['.', '-', '/', ':'], "_"));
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
                Self::new(&safe, Span::call_site())
            }
            IdentName::Field(raw) => {
                let snake = to_snake_case(&raw.replace(['-', '.', '/', ':'], "_"));
                if snake.is_empty() || snake.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
                    return Self::new(&format!("_{snake}"), Span::call_site());
                }
                if matches!(snake.as_str(), "self" | "Self" | "super" | "crate") {
                    return Self::new(&format!("{snake}_"), Span::call_site());
                }
                if KEYWORDS.contains(&snake.as_str()) {
                    return Self::new_raw(&snake, Span::call_site());
                }
                Self::new(&snake, Span::call_site())
            }
        }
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

impl From<CliCodegen<'_>> for GeneratedCli {
    fn from(codegen: CliCodegen<'_>) -> Self {
        let Some(cli) = &codegen.manifest.cli else {
            return Self::default();
        };
        let mut items = Vec::new();
        let mut registrations = Vec::new();
        let mut stack: Vec<&CliCommandEntry> = cli.commands.iter().rev().collect();
        while let Some(command) = stack.pop() {
            if !command.subcommand_required && command.tool.is_none() {
                let ident = Ident::from(IdentName::Type(&command.id));
                items.push(TokenStream::from(CommandCodegen {
                    command,
                    ident: &ident,
                    crate_path: codegen.crate_path,
                }));
                registrations.push(quote! {
                    cli_commands::#ident::REGISTRATION
                });
            }
            stack.extend(command.commands.iter().rev());
        }
        if items.is_empty() {
            return Self::default();
        }
        let vis = codegen.vis;
        Self {
            module: quote! {
                #[allow(dead_code)]
                #vis mod cli_commands {
                    #(#items)*
                }
            },
            registrations,
        }
    }
}

struct CommandCodegen<'a> {
    command: &'a CliCommandEntry,
    ident: &'a Ident,
    crate_path: &'a SynPath,
}

impl From<CommandCodegen<'_>> for TokenStream {
    fn from(codegen: CommandCodegen<'_>) -> Self {
        let ident = codegen.ident;
        let command_lit = LitStr::new(&codegen.command.id, Span::call_site());
        let crate_path = codegen.crate_path;
        let private = quote!(#crate_path::__private);
        let args: Vec<&CliArgumentEntry> = codegen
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
                let field_ident = Ident::from(IdentName::Field(&arg.id));
                let (field_ty, parse_expr) = <(TokenStream, TokenStream)>::from(CliArgMapper {
                    arg,
                    private: &private,
                    crate_path,
                });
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
            impl #ident {
                pub const COMMAND: &'static str = #command_lit;
                pub const REGISTRATION: #crate_path::cli::CliCommandRegistration =
                    #crate_path::cli::CliCommandRegistration {
                        command: #command_lit,
                        insert: |entity, invocation, commands| {
                            let parsed = <Self as ::core::convert::TryFrom<
                                &#private::CliInvocation,
                            >>::try_from(invocation)?;
                            commands.entity(entity).insert(parsed);
                            ::core::result::Result::Ok(())
                        },
                    };
            }
        }
    }
}

struct CliArgMapper<'a> {
    arg: &'a CliArgumentEntry,
    private: &'a TokenStream,
    crate_path: &'a SynPath,
}

impl From<CliArgMapper<'_>> for (TokenStream, TokenStream) {
    fn from(mapper: CliArgMapper<'_>) -> Self {
        let (arg, private, crate_path) = (mapper.arg, mapper.private, mapper.crate_path);
        let id = LitStr::new(&arg.id, Span::call_site());
        if arg.flag || arg.arg_type == CliArgKind::Flag {
            return (
                quote! { bool },
                quote! { #private::CliFlag::from((invocation, #id)).0 },
            );
        }
        let scalar = match arg.arg_type {
            CliArgKind::String => quote! { ::std::string::String },
            CliArgKind::Int => quote! { i64 },
            CliArgKind::Uint => quote! { u64 },
            CliArgKind::Bool | CliArgKind::Flag => quote! { bool },
        };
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
}

#[cfg(test)]
mod tests {
    use std::{fs, process};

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
        let manifest = ManifestFile::try_from((SAMPLE_MANIFEST, span.span())).unwrap();
        let vis: Visibility = parse_quote!(pub(crate));
        let crate_path: SynPath = parse_quote!(::vmux_feature);

        let generated = GeneratedCli::from(CliCodegen {
            manifest: &manifest,
            vis: &vis,
            crate_path: &crate_path,
        });
        let output = generated.module.to_string();

        assert!(output.contains("pub (crate) mod cli_commands"));
        assert!(output.contains("pub struct AgentBookmarkList ;"));
        assert!(
            output.contains("impl :: vmux_feature :: __private :: Component for AgentBookmarkList")
        );
        assert!(output.contains(":: vmux_feature :: __private :: CliInvocation"));
        assert!(
            output.contains(
                "pub const REGISTRATION : :: vmux_feature :: cli :: CliCommandRegistration"
            )
        );
        assert!(!output.contains("CliCommandInput"));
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

        let declarative_only = ManifestFile::try_from((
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
            span.span(),
        ))
        .unwrap();
        let skipped = GeneratedCli::from(CliCodegen {
            manifest: &declarative_only,
            vis: &vis,
            crate_path: &crate_path,
        });
        assert!(skipped.module.is_empty());
        assert!(skipped.registrations.is_empty());
    }

    #[test]
    fn ident_name_escapes_keywords_and_normalizes_identifiers() {
        assert_eq!(
            Ident::from(IdentName::Type("agent.bookmark.pin")).to_string(),
            "AgentBookmarkPin"
        );
        assert_eq!(Ident::from(IdentName::Field("ref")).to_string(), "r#ref");
        assert_eq!(Ident::from(IdentName::Field("self")).to_string(), "self_");
        assert_eq!(
            Ident::from(IdentName::Field("max-steps")).to_string(),
            "max_steps"
        );
        assert_eq!(
            Ident::from(IdentName::Field("target")).to_string(),
            "target"
        );
    }

    #[test]
    fn resolves_manifest_relative_to_call_site_file_before_manifest_root() {
        let base = env::temp_dir().join(format!("vmux-macro-manifest-resolve-{}", process::id()));
        let _ = fs::remove_dir_all(&base);
        let root_src = base.join("src");
        let nested_dir = root_src.join("nested");
        fs::create_dir_all(&nested_dir).unwrap();
        let root_manifest = root_src.join("feature.ron");
        let nested_manifest = nested_dir.join("feature.ron");
        fs::write(
            &root_manifest,
            r#"(cli: Some((commands: [(id: "root.cmd", name: "root")])))"#,
        )
        .unwrap();
        fs::write(
            &nested_manifest,
            r#"(cli: (commands: [(id: "nested.cmd", name: "nested")]))"#,
        )
        .unwrap();

        let call_site = nested_dir.join("feature.rs");
        let span = LitStr::new("feature.ron", Span::call_site());
        let resolved = ManifestPathResolver::try_from((
            Some(&span),
            span.span(),
            Some(call_site.as_path()),
            Some(base.as_path()),
        ))
        .unwrap();
        assert_eq!(resolved.resolved, nested_manifest);
        assert_eq!(resolved.include.value(), "feature.ron");
        let loaded = ManifestSource::try_from((
            Some(&span),
            span.span(),
            Some(call_site.as_path()),
            Some(base.as_path()),
        ))
        .unwrap();
        assert_eq!(loaded.manifest.cli.unwrap().commands[0].id, "nested.cmd");

        let _ = fs::remove_dir_all(&base);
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
            let base =
                env::temp_dir().join(format!("vmux-macro-discover-{}-{index}", process::id()));
            let _ = fs::remove_dir_all(&base);
            fs::create_dir_all(base.join("src")).unwrap();
            fs::write(
                base.join(relative),
                r#"(cli: (commands: [(id: "sample.ok", name: "ok")]))"#,
            )
            .unwrap();
            let call_site = base.join("src/lib.rs");
            let loaded = ManifestSource::try_from((
                None,
                Span::call_site(),
                Some(call_site.as_path()),
                Some(base.as_path()),
            ))
            .unwrap();
            assert_eq!(loaded.include.value(), expected_include);
            assert_eq!(loaded.manifest.cli.unwrap().commands[0].id, "sample.ok");
            let _ = fs::remove_dir_all(&base);
        }

        let dup_base = env::temp_dir().join(format!("vmux-macro-discover-dup-{}", process::id()));
        let _ = fs::remove_dir_all(&dup_base);
        fs::create_dir_all(dup_base.join("src")).unwrap();
        fs::write(dup_base.join("vmux.ron"), "()").unwrap();
        fs::write(dup_base.join("src/feature.ron"), "()").unwrap();
        let call_site = dup_base.join("src/lib.rs");
        assert!(
            ManifestSource::try_from((
                None,
                Span::call_site(),
                Some(call_site.as_path()),
                Some(dup_base.as_path()),
            ))
            .is_err()
        );
        let explicit = LitStr::new("feature.ron", Span::call_site());
        assert!(
            ManifestSource::try_from((
                Some(&explicit),
                explicit.span(),
                Some(call_site.as_path()),
                Some(dup_base.as_path()),
            ))
            .is_err()
        );
        let _ = fs::remove_dir_all(&dup_base);
    }
}
