use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use heck::{ToShoutySnakeCase, ToSnakeCase, ToUpperCamelCase};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use serde::Deserialize;
use syn::{Ident, LitStr, Path as SynPath, Visibility};

use cli::CliCodegen;
use commands::CommandsCodegen;
use tool_inputs::ToolsCodegen;

mod cli;
mod commands;
mod tool_inputs;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct GenTargets {
    pub(crate) tools: bool,
    pub(crate) commands: bool,
}

#[derive(Default, Deserialize)]
pub(crate) struct ManifestFile {
    #[serde(default)]
    pub(crate) cli: Option<CliSection>,
    #[serde(default)]
    pub(crate) tools: Vec<ToolEntry>,
    #[serde(default)]
    pub(crate) commands: Vec<CommandEntry>,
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

#[derive(Deserialize)]
pub(crate) struct ToolEntry {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) input_schema: ToolSchema,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
pub(crate) enum SchemaKind {
    Object,
    String,
    Integer,
    Number,
    Boolean,
    Array,
}

#[derive(Clone, Default, Deserialize)]
pub(crate) struct ToolSchema {
    #[serde(rename = "type", default)]
    pub(crate) schema_type: Option<SchemaKind>,
    #[serde(default)]
    pub(crate) required: Vec<String>,
    #[serde(default)]
    pub(crate) properties: BTreeMap<String, ToolSchema>,
    #[serde(default)]
    pub(crate) additional_properties: bool,
    #[serde(default)]
    pub(crate) minimum: Option<i64>,
    #[serde(default)]
    pub(crate) items: Option<Box<ToolSchema>>,
    #[serde(default)]
    pub(crate) one_of: Vec<ToolSchema>,
    #[serde(default)]
    pub(crate) any_of: Vec<ToolSchema>,
}

#[derive(Deserialize)]
pub(crate) struct CommandEntry {
    pub(crate) id: String,
}

pub(crate) struct ManifestSource<'a>(pub(crate) &'a LitStr);

impl ManifestSource<'_> {
    pub(crate) fn load(&self, call_site_file: Option<&Path>) -> syn::Result<ManifestFile> {
        let resolved = self.resolve_path(call_site_file)?;
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .open(&resolved)
            .map_err(|error| {
                syn::Error::new_spanned(
                    self.0,
                    format!(
                        "failed to open feature manifest {}: {error}",
                        resolved.display()
                    ),
                )
            })?;
        let mut body = String::new();
        file.read_to_string(&mut body).map_err(|error| {
            syn::Error::new_spanned(
                self.0,
                format!(
                    "failed to read feature manifest {}: {error}",
                    resolved.display()
                ),
            )
        })?;
        self.parse(&body)
    }

    pub(crate) fn parse(&self, source: &str) -> syn::Result<ManifestFile> {
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str::<ManifestFile>(source)
            .map_err(|error| {
                syn::Error::new_spanned(self.0, format!("invalid feature manifest: {error}"))
            })
    }

    fn resolve_path(&self, call_site_file: Option<&Path>) -> syn::Result<PathBuf> {
        let raw = self.0.value();
        let relative = Path::new(&raw);
        if relative.is_absolute() {
            return Ok(relative.to_path_buf());
        }
        let manifest_root = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
        if let Some(source_dir) = call_site_file.and_then(Path::parent) {
            let direct = source_dir.join(relative);
            if direct.exists() {
                return Ok(direct);
            }
            if source_dir.is_relative()
                && let Some(root) = manifest_root.as_deref()
            {
                for ancestor in root.ancestors() {
                    let candidate = ancestor.join(source_dir).join(relative);
                    if candidate.exists() {
                        return Ok(candidate);
                    }
                }
            }
        }
        let root = manifest_root.ok_or_else(|| {
            syn::Error::new_spanned(self.0, "CARGO_MANIFEST_DIR is not set for manifest codegen")
        })?;
        for candidate in [
            root.join("src").join(relative),
            root.join(relative),
            root.join("tests").join(relative),
        ] {
            if candidate.exists() {
                return Ok(candidate);
            }
        }
        Ok(root.join(relative))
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

    pub(crate) fn const_ident(&self) -> Ident {
        let normalized = self
            .0
            .replace(['.', '-', '/', ':'], "_")
            .to_shouty_snake_case();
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

    pub(crate) fn field_ident(&self) -> (Ident, bool) {
        let snake = self.0.replace(['-', '.', '/', ':'], "_").to_snake_case();
        let needs_prefix =
            snake.is_empty() || snake.chars().next().is_some_and(|ch| ch.is_ascii_digit());
        if needs_prefix {
            return (Ident::new(&format!("_{snake}"), Span::call_site()), true);
        }
        if matches!(snake.as_str(), "self" | "Self" | "super" | "crate") {
            return (Ident::new(&format!("{snake}_"), Span::call_site()), true);
        }
        if Self::is_keyword(&snake) {
            return (Ident::new_raw(&snake, Span::call_site()), true);
        }
        let renamed = snake != self.0;
        (Ident::new(&snake, Span::call_site()), renamed)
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

pub(crate) struct ManifestCodegen<'a> {
    manifest: &'a ManifestFile,
    vis: &'a Visibility,
    crate_path: &'a SynPath,
}

impl<'a> ManifestCodegen<'a> {
    pub(crate) fn new(
        manifest: &'a ManifestFile,
        vis: &'a Visibility,
        crate_path: &'a SynPath,
    ) -> Self {
        Self {
            manifest,
            vis,
            crate_path,
        }
    }

    pub(crate) fn generate(&self, targets: GenTargets) -> TokenStream {
        let mut sections = Vec::new();
        if let Some(cli) = &self.manifest.cli {
            let cli_tokens = CliCodegen::new(cli, self.vis, self.crate_path).expand();
            if !cli_tokens.is_empty() {
                sections.push(cli_tokens);
            }
        }
        if targets.tools {
            sections.push(ToolsCodegen::new(&self.manifest.tools, self.vis).expand());
        }
        if targets.commands {
            sections.push(CommandsCodegen::new(&self.manifest.commands, self.vis).expand());
        }
        quote! { #(#sections)* }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    const SAMPLE_MANIFEST: &str = r#"(
        commands: [
            (id: "browser_reload", label: "Reload", group: "Browser"),
            (id: "tab.close-all", label: "Close All", group: "Tabs"),
        ],
        tools: [
            (
                name: "bookmark_list",
                description: "List",
                input_schema: (type: Object),
            ),
            (
                name: "browser_click",
                description: "Click",
                input_schema: (
                    type: Object,
                    required: ["ref"],
                    properties: {
                        "ref": (type: Integer, minimum: 0),
                        "target": (type: String),
                        "flags": (type: Array, items: (type: String)),
                    },
                ),
            ),
            (
                name: "bookmark_pin",
                description: "Pin",
                input_schema: (
                    one_of: [
                        (type: Object, required: ["uuid"], properties: {"uuid": (type: String)}),
                        (
                            type: Object,
                            required: ["url"],
                            properties: {
                                "url": (type: String),
                                "type": (type: String),
                            },
                        ),
                    ],
                ),
            ),
        ],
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
    fn generates_cli_tools_and_commands_from_shared_manifest_schema() {
        let span = LitStr::new("feature.ron", Span::call_site());
        let manifest = ManifestSource(&span).parse(SAMPLE_MANIFEST).unwrap();
        let vis: Visibility = parse_quote!(pub(crate));
        let crate_path: SynPath = parse_quote!(::vmux_feature);

        let output = ManifestCodegen::new(&manifest, &vis, &crate_path)
            .generate(GenTargets {
                tools: true,
                commands: true,
            })
            .to_string();

        assert!(output.contains("pub (crate) mod cli_commands"));
        assert!(output.contains("pub struct AgentBookmarkList ;"));
        assert!(
            output.contains("impl :: vmux_feature :: __private :: Component for AgentBookmarkList")
        );
        assert!(output.contains(":: vmux_feature :: __private :: CliInvocation"));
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

        let declarative_only = ManifestSource(&span)
            .parse(
                r#"(
                    cli: Some((
                        commands: [(
                            id: "agent.vault",
                            name: "vault",
                            subcommand_required: true,
                            commands: [(
                                id: "agent.vault.status",
                                name: "status",
                                tool: Some("vault_status"),
                            )],
                        )],
                    )),
                )"#,
            )
            .unwrap();
        let empty_output = ManifestCodegen::new(&declarative_only, &vis, &crate_path)
            .generate(GenTargets::default())
            .to_string();
        assert!(empty_output.is_empty());

        assert!(output.contains("pub (crate) mod tool_inputs"));
        assert!(output.contains("pub struct BookmarkList { }"));
        assert!(output.contains("pub struct BrowserClick"));
        assert!(output.contains("# [serde (rename = \"ref\")] pub r#ref : u64"));
        assert!(output.contains("pub flags : :: core :: option :: Option < :: std :: vec :: Vec < :: std :: string :: String > >"));
        assert!(output.contains("pub struct BookmarkPin"));
        assert!(
            output
                .contains("pub uuid : :: core :: option :: Option < :: std :: string :: String >")
        );
        assert!(output.contains("# [serde (rename = \"type\")] pub r#type : :: core :: option :: Option < :: std :: string :: String >"));
        assert!(output.contains("pub const BROWSER_CLICK : & 'static str = \"browser_click\""));

        assert!(output.contains("pub (crate) mod commands"));
        assert!(output.contains("pub struct BrowserReload ;"));
        assert!(output.contains("pub const ID : & 'static str = \"browser_reload\""));
        assert!(output.contains("pub struct TabCloseAll ;"));
        assert!(output.contains("pub const TAB_CLOSE_ALL : & 'static str = \"tab.close-all\""));
    }

    #[test]
    fn ident_name_escapes_keywords_and_normalizes_identifiers() {
        assert_eq!(
            IdentName("agent.bookmark.pin").type_ident().to_string(),
            "AgentBookmarkPin"
        );
        assert_eq!(
            IdentName("tab.close-all").const_ident().to_string(),
            "TAB_CLOSE_ALL"
        );
        let (ref_ident, ref_renamed) = IdentName("ref").field_ident();
        assert_eq!(ref_ident.to_string(), "r#ref");
        assert!(ref_renamed);
        let (self_ident, self_renamed) = IdentName("self").field_ident();
        assert_eq!(self_ident.to_string(), "self_");
        assert!(self_renamed);
        let (dash_ident, dash_renamed) = IdentName("max-steps").field_ident();
        assert_eq!(dash_ident.to_string(), "max_steps");
        assert!(dash_renamed);
        let (plain_ident, plain_renamed) = IdentName("target").field_ident();
        assert_eq!(plain_ident.to_string(), "target");
        assert!(!plain_renamed);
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
            r#"(commands: [(id: "root_cmd", label: "Root", group: "Test")])"#,
        )
        .unwrap();
        std::fs::write(
            &nested_manifest,
            r#"(commands: [(id: "nested_cmd", label: "Nested", group: "Test")])"#,
        )
        .unwrap();

        let call_site = nested_dir.join("feature.rs");
        let span = LitStr::new("feature.ron", Span::call_site());
        let resolved = ManifestSource(&span)
            .resolve_path(Some(&call_site))
            .unwrap();
        assert_eq!(resolved, nested_manifest);
        let loaded = ManifestSource(&span).load(Some(&call_site)).unwrap();
        assert_eq!(loaded.commands[0].id, "nested_cmd");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn one_of_conflicting_property_types_fall_back_to_json_value() {
        let source = r#"(
            tools: [(
                name: "set_value",
                description: "Set value",
                input_schema: (
                    one_of: [
                        (
                            type: Object,
                            required: ["value", "optional_mixed"],
                            properties: {
                                "value": (type: String),
                                "optional_mixed": (type: String),
                            },
                        ),
                        (
                            type: Object,
                            required: ["value"],
                            properties: {
                                "value": (type: Integer),
                                "optional_mixed": (type: Integer),
                            },
                        ),
                    ],
                ),
            )],
        )"#;
        let span = LitStr::new("feature.ron", Span::call_site());
        let manifest = ManifestSource(&span).parse(source).unwrap();
        let vis: Visibility = parse_quote!(pub(crate));
        let crate_path: SynPath = parse_quote!(::vmux_feature);

        let output = ManifestCodegen::new(&manifest, &vis, &crate_path)
            .generate(GenTargets {
                tools: true,
                commands: false,
            })
            .to_string();

        assert!(output.contains("pub value : :: serde_json :: Value"));
        assert!(output.contains(
            "pub optional_mixed : :: core :: option :: Option < :: serde_json :: Value >"
        ));
    }
}
