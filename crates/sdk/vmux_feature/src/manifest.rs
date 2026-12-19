use std::any::TypeId;
use std::collections::HashMap;
#[cfg(feature = "ecs")]
use std::marker::PhantomData;
use std::sync::{Mutex, OnceLock};

#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin};
#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
use ron::value::RawValue;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use vmux_api::address::{AddressIntent, AddressOption};

use crate::cli::CliManifest;
#[cfg(feature = "ecs")]
pub use crate::composition::{CompositionPlugin, Profile, ProfileOps};
#[cfg(feature = "hosting")]
pub use crate::hosting;
pub use crate::metadata::{Dependency, Lifecycle, Metadata};
#[cfg(feature = "ecs")]
use crate::registry::RegistryPlugin;
#[cfg(feature = "ecs")]
pub use crate::registry::{Registry, RegistryOps};
pub use declarations::{
    AgentWorkflow, Command, CommandBarEntry, CommandMcp, CommandToolbar, DemoCategory,
    DemoChapterManifest, DemoManifest, McpServer, PaneContext, PaneToolAction,
    SearchEngineManifest, Shortcut, ShortcutKind, Tool, ToolAvailability, ToolDisclosure,
    ToolProviderManifest, WorkflowExecution, WorkflowSurface,
};
pub use pages::{Page, PagePlacement, PageReuse, PageSplitAxis, PageSplitPreference};

mod declarations;
mod pages;

#[derive(Clone, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Component))]
#[cfg_attr(feature = "ecs", component(immutable))]
#[serde(deny_unknown_fields)]
pub struct FeatureManifest {
    #[serde(default)]
    pub metadata: Option<Metadata>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub root: bool,
    #[serde(default)]
    pub flags: Vec<crate::flag::Declaration>,
    #[serde(default)]
    pub auth_providers: Vec<AuthProvider>,
    #[serde(default)]
    pub pages: Vec<Page>,
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default)]
    pub command_bar: Vec<CommandBarEntry>,
    #[serde(default)]
    pub search_engines: Vec<SearchEngineManifest>,
    #[serde(default)]
    pub tool_providers: Vec<ToolProviderManifest>,
    #[serde(default)]
    pub tools: Vec<Tool>,
    #[serde(default)]
    pub workflows: Vec<AgentWorkflow>,
    #[serde(default)]
    pub demos: Vec<DemoManifest>,
    #[serde(default)]
    pub cli: Option<CliManifest>,
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
    #[serde(default)]
    settings: Option<Box<RawValue>>,
    #[serde(default)]
    policy: Option<Box<RawValue>>,
    #[serde(default)]
    policies: Option<Box<RawValue>>,
    #[serde(default, deserialize_with = "FeatureManifestOps::section")]
    session: Option<Box<RawValue>>,
}

impl FeatureManifest {
    pub fn parse(source: &str) -> Self {
        Self::try_parse(source)
            .unwrap_or_else(|error| panic!("invalid embedded feature manifest: {error}"))
    }

    pub fn try_parse(source: &str) -> Result<Self, String> {
        let manifest: Self = ron::from_str(source).map_err(|error| error.to_string())?;
        ManifestValidator(&manifest).validate()?;
        Ok(manifest)
    }
}

#[derive(Clone, Copy)]
pub struct FeatureManifestOps<'a>(pub &'a FeatureManifest);

impl<'a> FeatureManifestOps<'a> {
    pub fn flag(self, key: &str) -> Option<(usize, &'a crate::flag::Declaration)> {
        self.0
            .flags
            .iter()
            .enumerate()
            .find(|(_, declaration)| declaration.key == key)
    }

    pub fn of<M: FeatureManifestSource>() -> &'static FeatureManifest {
        static PARSED: OnceLock<Mutex<HashMap<TypeId, &'static OnceLock<FeatureManifest>>>> =
            OnceLock::new();
        let cell = {
            let mut parsed = PARSED
                .get_or_init(|| Mutex::new(HashMap::new()))
                .lock()
                .expect("feature manifest cache");
            let id = TypeId::of::<M>();
            if let Some(cell) = parsed.get(&id) {
                *cell
            } else {
                let cell: &'static OnceLock<FeatureManifest> = Box::leak(Box::new(OnceLock::new()));
                parsed.insert(id, cell);
                cell
            }
        };
        cell.get_or_init(|| FeatureManifest::parse(M::SOURCE))
    }

    pub fn address_options(
        manifests: impl IntoIterator<Item = &'a FeatureManifest>,
    ) -> Vec<AddressOption> {
        let mut entries = Vec::new();
        for manifest in manifests {
            for page in &manifest.pages {
                let Some(order) = page.bookmark else {
                    continue;
                };
                let icon = page.builtin_icon().expect("validated page icon");
                entries.push((
                    order,
                    AddressOption {
                        label: page.title.clone(),
                        label_key: page.title_message_id.clone(),
                        icon,
                        intent: Some(AddressIntent::Navigate {
                            url: page.url.clone(),
                        }),
                        ..Default::default()
                    },
                ));
            }
        }
        entries.sort_by_key(|(order, _)| *order);
        entries.into_iter().map(|(_, option)| option).collect()
    }

    pub fn policy<T: DeserializeOwned>(self) -> Result<Option<T>, String> {
        Self::decode(&self.0.policy)
    }

    pub fn policies<T: DeserializeOwned>(self) -> Result<Option<T>, String> {
        Self::decode(&self.0.policies)
    }

    pub fn settings<T: DeserializeOwned>(self) -> Result<Option<T>, String> {
        Self::decode(&self.0.settings)
    }

    pub fn session<T: DeserializeOwned>(self) -> Result<Option<T>, String> {
        Self::decode(&self.0.session)
    }

    fn decode<T: DeserializeOwned>(value: &Option<Box<RawValue>>) -> Result<Option<T>, String> {
        value
            .as_deref()
            .map(|value| ron::from_str(value.get_ron()))
            .transpose()
            .map_err(|error| error.to_string())
    }

    fn section<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Box<RawValue>>, D::Error> {
        Box::<RawValue>::deserialize(deserializer).map(Some)
    }
}

#[derive(Clone, Copy)]
struct ManifestValidator<'a>(&'a FeatureManifest);

impl ManifestValidator<'_> {
    fn validate(self) -> Result<(), String> {
        let manifest = self.0;
        if let Some(metadata) = &manifest.metadata {
            metadata.validate()?;
        }
        for (index, flag) in manifest.flags.iter().enumerate() {
            flag.validate()?;
            if manifest.flags[..index]
                .iter()
                .any(|previous| previous.key == flag.key)
            {
                return Err(format!("duplicate flag declaration {}", flag.key));
            }
        }
        for (index, provider) in manifest.auth_providers.iter().enumerate() {
            if provider.id.trim().is_empty() || provider.label.trim().is_empty() {
                return Err("auth provider requires an id and label".into());
            }
            if manifest.auth_providers[..index]
                .iter()
                .any(|previous| previous.id == provider.id)
            {
                return Err(format!("duplicate auth provider {}", provider.id));
            }
        }
        for (index, page) in manifest.pages.iter().enumerate() {
            page.validate()?;
            if manifest.pages[..index]
                .iter()
                .any(|first| first.url == page.url)
            {
                return Err(format!("duplicate page route {}", page.url));
            }
        }
        for command in &manifest.commands {
            if let Some(mcp) = &command.mcp
                && let Some(input_schema) = &mcp.input_schema
            {
                input_schema
                    .validate()
                    .map_err(|error| format!("invalid command input schema: {error}"))?;
            }
        }
        for tool in &manifest.tools {
            tool.validate()?;
        }
        self.validate_workflows()?;
        for (index, demo) in manifest.demos.iter().enumerate() {
            demo.validate()?;
            if manifest.demos[..index]
                .iter()
                .any(|previous| previous.slug == demo.slug)
            {
                return Err(format!("duplicate demo declaration {}", demo.slug));
            }
        }
        if let Some(cli) = &manifest.cli {
            self.validate_cli_commands(&cli.commands)?;
        }
        Ok(())
    }

    fn validate_cli_commands(
        self,
        commands: &[crate::cli::CliCommandManifest],
    ) -> Result<(), String> {
        for command in commands {
            if let Some(tool) = &command.tool
                && tool.trim().is_empty()
            {
                return Err(format!("CLI command {} has empty tool binding", command.id));
            }
            for argument in &command.arguments {
                if let Some(tool_arg) = &argument.tool_arg
                    && tool_arg.trim().is_empty()
                {
                    return Err(format!(
                        "CLI command {} argument {} has empty tool_arg",
                        command.id, argument.id
                    ));
                }
            }
            self.validate_cli_commands(&command.commands)?;
        }
        Ok(())
    }

    fn validate_workflows(self) -> Result<(), String> {
        let workflows = &self.0.workflows;
        for (index, workflow) in workflows.iter().enumerate() {
            workflow.validate()?;
            if workflows[..index]
                .iter()
                .any(|previous| previous.id == workflow.id || previous.slash == workflow.slash)
            {
                return Err(format!("duplicate workflow declaration {}", workflow.id));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthProvider {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub permissions: Vec<String>,
}

pub trait FeatureManifestSource: Send + Sync + 'static {
    const SOURCE: &'static str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ecs", derive(Component))]
pub struct FeatureId(TypeId);

impl FeatureId {
    pub fn of<M: FeatureManifestSource>() -> Self {
        Self(TypeId::of::<M>())
    }
}

#[cfg(feature = "ecs")]
#[derive(Component)]
pub struct FeatureManifestOwner<M>(PhantomData<fn() -> M>);

#[cfg(feature = "ecs")]
pub struct FeaturePlugin<M> {
    manifest: Option<FeatureManifest>,
    marker: PhantomData<fn() -> M>,
}

#[cfg(feature = "ecs")]
impl<M> FeaturePlugin<M> {
    pub fn from_manifest(manifest: FeatureManifest) -> Self {
        Self {
            manifest: Some(manifest),
            marker: PhantomData,
        }
    }
}

#[cfg(feature = "ecs")]
impl<M> Default for FeaturePlugin<M> {
    fn default() -> Self {
        Self {
            manifest: None,
            marker: PhantomData,
        }
    }
}

#[cfg(feature = "ecs")]
impl<M: FeatureManifestSource> Plugin for FeaturePlugin<M> {
    fn build(&self, app: &mut App) {
        assert!(
            !app.world().contains_resource::<Registry>(),
            "feature registry is frozen"
        );
        if !app.is_plugin_added::<RegistryPlugin>() {
            app.add_plugins(RegistryPlugin);
        }
        let mut sources = app
            .world_mut()
            .query_filtered::<Entity, With<FeatureManifestOwner<M>>>();
        if sources.iter(app.world()).next().is_some() {
            assert!(
                self.manifest.is_none(),
                "external feature manifest is already registered"
            );
            return;
        }
        let manifest = match &self.manifest {
            Some(manifest) => manifest.clone(),
            None => FeatureManifestOps::of::<M>().clone(),
        };
        ManifestValidator(&manifest)
            .validate()
            .expect("valid feature manifest");
        if manifest.metadata.is_some() && !app.is_plugin_added::<CompositionPlugin>() {
            app.add_plugins(CompositionPlugin::default());
        }
        app.world_mut().spawn((
            Name::new(std::any::type_name::<M>()),
            FeatureId::of::<M>(),
            FeatureManifestOwner::<M>(PhantomData),
            manifest,
        ));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"(
        pages: [(
            url: "vmux://example/",
            title: "Example",
            permissions: ["PageReady"],
        )],
        commands: [(id: "open", label: "Open", group: "File")],
        tools: [(
            name: "open_file",
            description: "Open a file",
            input_schema: (type: Object),
        )],
        cli: Some((
            default: Some("app.open"),
            providers: Some({"example": (enabled: true)}),
        )),
        policy: Some((enabled: true)),
        settings: Some((enabled: true)),
        session: (enabled: true),
    )"#;

    #[cfg(feature = "ecs")]
    #[derive(Debug, Deserialize, PartialEq, Eq)]
    struct Policy {
        enabled: bool,
    }

    #[cfg(feature = "ecs")]
    #[derive(Debug, Deserialize, PartialEq, Eq)]
    struct Provider {
        enabled: bool,
    }

    struct Feature;
    struct OtherFeature;
    struct InvalidFeature;

    impl FeatureManifestSource for Feature {
        const SOURCE: &'static str = SOURCE;
    }

    impl FeatureManifestSource for OtherFeature {
        const SOURCE: &'static str = SOURCE;
    }

    impl FeatureManifestSource for InvalidFeature {
        const SOURCE: &'static str = "invalid manifest";
    }

    #[test]
    fn portable_parser_refuses_invalid_page_registration_metadata() {
        for declaration in [
            r#"(url: "", title: "Invalid")"#,
            r#"(url: "relative/path", title: "Invalid", asset_host: "files")"#,
            r#"(url: "vmux:///missing-host", title: "Invalid")"#,
            r#"(url: "vmux://valid/", title: "Invalid", manifest_url: "relative/path")"#,
            r#"(url: "vmux://valid/", title: "Invalid", asset_host: "bad/host")"#,
            r#"(url: "vmux://valid/", title: "Invalid", icon: "UnknownBuiltinIcon")"#,
            r#"(url: "vmux://valid/", title: "Invalid", placement: Some((group: "")))"#,
            r#"(url: "vmux://valid/", title: "Invalid", placement: Some((group: "files", split: Some((anchor_group: "files", allowed_groups: [], axis: Row)))))"#,
            r#"(url: "vmux://valid/", title: "Invalid", placement: Some((group: "files", split: Some((anchor_group: "files", allowed_groups: ["files", "files"], axis: Row)))))"#,
        ] {
            let source = format!("(pages: [{declaration}])");
            assert!(FeatureManifest::try_parse(&source).is_err(), "{source}");
        }
        assert!(
            FeatureManifest::try_parse(
                r#"(pages: [
                (name: "first", url: "vmux://duplicate/", title: "First"),
                (name: "second", url: "vmux://duplicate/", title: "Second"),
            ])"#,
            )
            .is_err()
        );
        FeatureManifest::try_parse(
            r#"(pages: [
                (url: "file://", title: "Files", asset_host: "files", icon: "Code"),
                (url: "vmux://logical/", title: "Logical", manifest_url: "vmux://document/"),
            ])"#,
        )
        .unwrap();
    }

    #[test]
    fn typed_declarations_refuse_incompatible_defaults_and_unsafe_offline_lifetimes() {
        let valid = r#"(key: "remote.live", type: Boolean, class: Release,
            default: Boolean(true), lifecycle: Temporary, owner: "vmux",
            expiry: Some("2027-01-01T00:00:00Z"), offline: RetainOff)"#;
        FeatureManifest::try_parse(&format!("(flags: [{valid}])")).unwrap();
        for invalid in [
            valid.replace("Boolean(true)", "String(\"true\")"),
            valid.replace("owner: \"vmux\"", "owner: \"\""),
            valid.replace("Some(\"2027-01-01T00:00:00Z\")", "None"),
            valid.replace("00:00:00Z", "00:00:00+01:00"),
            valid.replace("remote.live", "Remote.live"),
            valid
                .replace("type: Boolean", "type: Integer")
                .replace("Boolean(true)", "Integer(1)"),
        ] {
            assert!(FeatureManifest::try_parse(&format!("(flags: [{invalid}])")).is_err());
        }
        assert!(FeatureManifest::try_parse(&format!("(flags: [{valid}, {valid}])")).is_err());
        assert!(FeatureManifest::try_parse("(flagz: [])").is_err());
        FeatureManifest::try_parse(&format!(
            "(flags: [{}])",
            valid.replace("2027-01-01", "2020-01-01")
        ))
        .unwrap();
    }

    #[test]
    fn cached_declarations_keep_owner_identity_and_isolate_invalid_sources() {
        let first = FeatureManifestOps::of::<Feature>();
        assert!(std::panic::catch_unwind(FeatureManifestOps::of::<InvalidFeature>).is_err());
        let repeated = FeatureManifestOps::of::<Feature>();
        assert!(std::ptr::eq(first, repeated));
        assert!(!std::ptr::eq(
            first,
            FeatureManifestOps::of::<OtherFeature>()
        ));
        assert_eq!(first.pages[0].permissions, ["PageReady"]);
    }

    #[cfg(feature = "ecs")]
    #[test]
    fn one_feature_entity_owns_all_parsed_sections() {
        let mut app = App::new();
        app.add_plugins(FeaturePlugin::<Feature>::default());
        app.update();

        let manifests = app
            .world_mut()
            .query::<&FeatureManifest>()
            .iter(app.world())
            .collect::<Vec<_>>();
        assert_eq!(manifests.len(), 1);
        assert_eq!(manifests[0].pages[0].url, "vmux://example/");
        assert_eq!(manifests[0].pages[0].permissions, ["PageReady"]);
        assert_eq!(manifests[0].commands[0].id, "open");
        assert_eq!(manifests[0].tools[0].name, "open_file");
        assert_eq!(
            manifests[0].cli.as_ref().unwrap().default.as_deref(),
            Some("app.open")
        );
        let providers = manifests[0]
            .cli
            .as_ref()
            .unwrap()
            .providers::<std::collections::BTreeMap<String, Provider>>()
            .unwrap()
            .unwrap();
        let policy = FeatureManifestOps(manifests[0]).policy::<Policy>().unwrap();
        let settings = FeatureManifestOps(manifests[0])
            .settings::<Policy>()
            .unwrap();
        let session = FeatureManifestOps(manifests[0])
            .session::<Policy>()
            .unwrap();
        assert_eq!(providers["example"], Provider { enabled: true });
        assert_eq!(policy, Some(Policy { enabled: true }));
        assert_eq!(settings, Some(Policy { enabled: true }));
        assert_eq!(session, Some(Policy { enabled: true }));
    }

    #[cfg(feature = "ecs")]
    #[test]
    fn identical_sources_for_distinct_features_create_distinct_entities() {
        let mut app = App::new();
        app.add_plugins((
            FeaturePlugin::<Feature>::default(),
            FeaturePlugin::<OtherFeature>::default(),
        ));
        app.update();

        let manifests = app
            .world_mut()
            .query::<&FeatureManifest>()
            .iter(app.world())
            .count();
        assert_eq!(manifests, 2);
    }

    #[cfg(feature = "ecs")]
    #[test]
    fn repeated_feature_registration_reuses_the_source_entity() {
        let mut app = App::new();
        app.add_plugins((
            FeaturePlugin::<Feature>::default(),
            FeaturePlugin::<Feature>::default(),
        ));

        let manifests = app
            .world_mut()
            .query_filtered::<&FeatureManifest, With<FeatureManifestOwner<Feature>>>()
            .iter(app.world())
            .count();
        assert_eq!(manifests, 1);
    }

    #[test]
    fn declaration_conversion_orders_bookmarks_and_excludes_unlisted_pages() {
        let manifest = FeatureManifest::parse(
            r#"(pages: [
                (url: "git://", title: "Git", icon: "GitBranch", bookmark: Some(20)),
                (url: "vmux://start/", title: "Start", title_message_id: "start-title", icon: "Sparkles", bookmark: Some(10)),
                (url: "vmux://hidden/", title: "Hidden", icon: "Code"),
            ])"#,
        );
        let options = FeatureManifestOps::address_options(std::iter::once(&manifest));
        assert_eq!(
            options
                .iter()
                .map(|option| option.label.as_str())
                .collect::<Vec<_>>(),
            ["Start", "Git"]
        );
        assert_eq!(options[0].label_key, "start-title");
        assert_eq!(options[1].icon, Some(vmux_api::BuiltinIcon::GitBranch));
    }

    #[test]
    fn tool_manifest_parses_disclosure_defaults_and_group_fallbacks() {
        let manifest = FeatureManifest::try_parse(
            r#"(
                tools: [
                    (
                        name: "simulator_tap",
                        description: "Tap simulator",
                        input_schema: (type: Object),
                    ),
                    (
                        name: "notify",
                        description: "Notify user",
                        input_schema: (type: Object),
                        disclosure: eager,
                        group: Some("command"),
                    ),
                    (
                        name: "request_user_choice",
                        description: "Ask user",
                        input_schema: (type: Object),
                        disclosure: Eager,
                        group: Some("session"),
                    ),
                    (
                        name: "read_layout",
                        description: "Read layout",
                        input_schema: (type: Object),
                        disclosure: Lazy,
                        group: Some("layout"),
                    ),
                ],
            )"#,
        )
        .unwrap();

        assert_eq!(manifest.tools[0].disclosure, ToolDisclosure::Lazy);
        assert_eq!(manifest.tools[0].group, None);
        assert_eq!(manifest.tools[0].resolved_group(), "simulator");

        assert_eq!(manifest.tools[1].disclosure, ToolDisclosure::Eager);
        assert_eq!(manifest.tools[1].group.as_deref(), Some("command"));
        assert_eq!(manifest.tools[1].resolved_group(), "command");

        assert_eq!(manifest.tools[2].disclosure, ToolDisclosure::Eager);
        assert_eq!(manifest.tools[2].resolved_group(), "session");

        assert_eq!(manifest.tools[3].disclosure, ToolDisclosure::Lazy);
        assert_eq!(manifest.tools[3].resolved_group(), "layout");

        assert!(
            FeatureManifest::try_parse(
                r#"(
                    tools: [(
                        name: "bad_tool",
                        description: "Bad group",
                        input_schema: (type: Object),
                        group: Some("   "),
                    )],
                )"#,
            )
            .is_err()
        );
    }

    #[test]
    fn demo_manifest_declarations_parse_and_reject_unrealistic_prompts() {
        let manifest = FeatureManifest::try_parse(
            r#"(demos: [(slug: "containers", category: Developers, tags: ["docker", "vm"], title: "Run local containers", lead: "Boot Linux VM and inspect Compose logs.", prompt: "Start Postgres and Redis Compose stack.", chapters: [(title: "Boot VM", detail: "Start Apple Silicon Linux VM.")])])"#,
        )
        .unwrap();
        assert_eq!(manifest.demos.len(), 1);
        assert_eq!(manifest.demos[0].slug, "containers");
        assert_eq!(manifest.demos[0].category, DemoCategory::Developers);
        assert!(
            FeatureManifest::try_parse(
                r#"(demos: [(slug: "bad-self-ref", category: Developers, title: "Bad demo", lead: "Self-referential opener", prompt: "Open https://vmux.ai/ and summarize it.", chapters: [(title: "Open", detail: "Open")])])"#,
            )
            .is_err()
        );
    }
}
