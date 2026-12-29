use std::any::TypeId;
#[cfg(feature = "ecs")]
use std::any::type_name;
use std::collections::BTreeSet;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin};
#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
use ron::extensions::Extensions;
use ron::value::RawValue;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use vmux_api::address::{AddressIntent, AddressOption};
use vmux_api::flag::Declaration;
#[cfg(feature = "ecs")]
use vmux_api::flag::FlagDeclarations;

use crate::cli::{CliManifest, ValidCliManifest};
#[cfg(feature = "ecs")]
pub use crate::composition::{CompositionPlugin, Profile};
#[cfg(feature = "hosting")]
pub use crate::hosting;
pub use crate::metadata::{Dependency, Lifecycle, Metadata};
#[cfg(feature = "ecs")]
pub use crate::registry::{Registry, RegistryPlugin};
pub use declarations::{
    AgentWorkflow, Command, CommandBarEntry, CommandMcp, CommandToolbar, McpServer, PaneContext,
    PaneToolAction, SearchEngineManifest, Shortcut, ShortcutKind, Tool, ToolAvailability,
    ToolDisclosure, ToolProviderManifest, WorkflowExecution, WorkflowSurface,
};
pub use demos::{DemoCategory, DemoChapterManifest, DemoManifest};
pub use error::ManifestError;
pub use menu_bar::{MenuBarItem, MenuBarLeaf, MenuBarPredefined, MenuBarSection};
pub use pages::{Page, PagePlacement, PageReuse, PageSplitAxis, PageSplitPreference};

use declarations::{ValidAgentWorkflow, ValidTool};
use demos::ValidDemoManifest;
#[cfg(all(not(target_os = "ios"), feature = "page-binding"))]
pub(crate) use pages::PageAssetHost;
pub(crate) use pages::PageBuiltinIcon;
use pages::ValidPage;
mod declarations;
mod demos;
mod error;
mod menu_bar;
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
    pub flag: Option<String>,
    #[serde(default)]
    pub flags: Vec<Declaration>,
    #[serde(default)]
    pub auth_providers: Vec<AuthProvider>,
    #[serde(default)]
    pub pages: Vec<Page>,
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default)]
    pub menu_bar: Vec<MenuBarSection>,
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
    pub settings: ManifestSection,
    #[serde(default)]
    pub policy: ManifestSection,
    #[serde(default)]
    pub policies: ManifestSection,
    #[serde(default)]
    pub session: ManifestSection,
}

impl FeatureManifest {
    pub const CRATE_PATHS: [&str; 4] =
        ["vmux.ron", "src/vmux.ron", "feature.ron", "src/feature.ron"];

    pub fn parse(source: &str) -> Self {
        Self::try_parse(source)
            .unwrap_or_else(|error| panic!("invalid embedded feature manifest: {error}"))
    }

    pub fn try_parse(source: &str) -> Result<Self, ManifestError> {
        let manifest: Self = ron::Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str(source)
            .map_err(|error| ManifestError::InvalidRon(error.to_string()))?;
        ValidFeatureManifest::try_from(&manifest)?;
        Ok(manifest)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestLocation(pub Option<PathBuf>);

impl TryFrom<&Path> for ManifestLocation {
    type Error = String;

    fn try_from(crate_dir: &Path) -> Result<Self, Self::Error> {
        let mut found = Vec::new();
        for relative in FeatureManifest::CRATE_PATHS {
            let candidate = crate_dir.join(relative);
            if candidate.is_file() {
                found.push(candidate);
            }
        }
        match found.len() {
            0 => Ok(Self(None)),
            1 => Ok(Self(found.into_iter().next())),
            _ => {
                let paths = found
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(format!(
                    "duplicate crate manifests in {}: {paths}",
                    crate_dir.display()
                ))
            }
        }
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(transparent)]
pub struct ManifestSection(Option<Box<RawValue>>);

impl ManifestSection {
    pub fn parse<T: DeserializeOwned>(&self) -> Result<Option<T>, ManifestError> {
        self.0
            .as_deref()
            .map(|value| {
                ron::Options::default()
                    .with_default_extension(Extensions::IMPLICIT_SOME)
                    .from_str(value.get_ron())
            })
            .transpose()
            .map_err(|error| ManifestError::InvalidRon(error.to_string()))
    }
}

pub struct AddressOptions(pub Vec<AddressOption>);

impl<'a> FromIterator<&'a FeatureManifest> for AddressOptions {
    fn from_iter<T: IntoIterator<Item = &'a FeatureManifest>>(manifests: T) -> Self {
        let mut entries = Vec::new();
        for manifest in manifests {
            for page in &manifest.pages {
                let Some(order) = page.bookmark else {
                    continue;
                };
                let icon = PageBuiltinIcon::try_from(page)
                    .expect("validated page icon")
                    .0;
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
        Self(entries.into_iter().map(|(_, option)| option).collect())
    }
}

struct ValidFeatureManifest;

impl TryFrom<&FeatureManifest> for ValidFeatureManifest {
    type Error = ManifestError;

    fn try_from(manifest: &FeatureManifest) -> Result<Self, Self::Error> {
        let fail = ManifestError::ValidationFailed;
        if let Some(metadata) = &manifest.metadata {
            metadata.validate().map_err(fail)?;
        }
        if let Some(flag) = &manifest.flag
            && !Declaration::is_valid_key(flag)
        {
            return Err(fail(format!("invalid feature flag key {flag}")));
        }
        for (index, flag) in manifest.flags.iter().enumerate() {
            flag.validate().map_err(|error| fail(error.to_string()))?;
            if manifest.flags[..index].iter().any(|p| p.key == flag.key) {
                return Err(fail(format!("duplicate flag declaration {}", flag.key)));
            }
        }
        for start in &manifest.flags {
            let mut stack = vec![start.key.as_str()];
            let mut visited = BTreeSet::new();
            while let Some(current) = stack.pop() {
                let Some(decl) = manifest.flags.iter().find(|item| item.key == current) else {
                    continue;
                };
                for dep in &decl.requires {
                    if dep == &start.key {
                        return Err(fail(format!(
                            "cyclic flag prerequisite involving {}",
                            start.key
                        )));
                    }
                    if visited.insert(dep.as_str()) {
                        stack.push(dep.as_str());
                    }
                }
            }
        }
        for (index, provider) in manifest.auth_providers.iter().enumerate() {
            if provider.id.trim().is_empty() || provider.label.trim().is_empty() {
                return Err(fail("auth provider requires an id and label".into()));
            }
            if manifest.auth_providers[..index]
                .iter()
                .any(|p| p.id == provider.id)
            {
                return Err(fail(format!("duplicate auth provider {}", provider.id)));
            }
        }
        for (index, page) in manifest.pages.iter().enumerate() {
            ValidPage::try_from(page)?;
            if manifest.pages[..index].iter().any(|p| p.url == page.url) {
                return Err(fail(format!("duplicate page route {}", page.url)));
            }
        }
        for command in &manifest.commands {
            if let Some(flag) = &command.flag
                && !Declaration::is_valid_key(flag)
            {
                return Err(fail(format!("invalid command flag key {flag}")));
            }
            if let Some(mcp) = &command.mcp
                && let Some(input_schema) = &mcp.input_schema
            {
                input_schema
                    .validate()
                    .map_err(|error| fail(format!("invalid command input schema: {error}")))?;
            }
        }
        for section in &manifest.menu_bar {
            menu_bar::ValidMenuBarSection::try_from(section)?;
        }
        for tool in &manifest.tools {
            ValidTool::try_from(tool)?;
        }
        for (index, workflow) in manifest.workflows.iter().enumerate() {
            ValidAgentWorkflow::try_from(workflow)?;
            if manifest.workflows[..index]
                .iter()
                .any(|p| p.id == workflow.id || p.slash == workflow.slash)
            {
                return Err(fail(format!(
                    "duplicate workflow declaration {}",
                    workflow.id
                )));
            }
        }
        for (index, demo) in manifest.demos.iter().enumerate() {
            ValidDemoManifest::try_from(demo)?;
            if manifest.demos[..index].iter().any(|p| p.slug == demo.slug) {
                return Err(fail(format!("duplicate demo declaration {}", demo.slug)));
            }
        }
        if let Some(cli) = &manifest.cli {
            ValidCliManifest::try_from(cli).map_err(fail)?;
        }
        Ok(Self)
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

pub struct FeatureDeclaration<M> {
    pub source: &'static str,
    pub(crate) cache: fn() -> &'static OnceLock<FeatureManifest>,
    #[cfg(feature = "ecs")]
    pub cli_commands: &'static [crate::cli::CliCommandRegistration],
    marker: PhantomData<fn() -> M>,
}

impl<M> Clone for FeatureDeclaration<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for FeatureDeclaration<M> {}

impl<M: 'static> FeatureDeclaration<M> {
    pub const fn new(
        source: &'static str,
        cache: fn() -> &'static OnceLock<FeatureManifest>,
    ) -> Self {
        Self {
            source,
            cache,
            #[cfg(feature = "ecs")]
            cli_commands: &[],
            marker: PhantomData,
        }
    }

    #[cfg(feature = "ecs")]
    pub const fn with_cli_commands(
        mut self,
        cli_commands: &'static [crate::cli::CliCommandRegistration],
    ) -> Self {
        self.cli_commands = cli_commands;
        self
    }

    pub fn manifest(&self) -> &'static FeatureManifest {
        (self.cache)().get_or_init(|| FeatureManifest::parse(self.source))
    }

    #[cfg(feature = "ecs")]
    pub fn registered<'a>(&self, registry: &'a Registry) -> Option<&'a FeatureManifest> {
        registry
            .0
            .get(&FeatureId::of::<M>())
            .map(|entry| &entry.manifest)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ecs", derive(Component))]
pub struct FeatureId(TypeId);

impl FeatureId {
    pub fn of<M: 'static>() -> Self {
        Self(TypeId::of::<M>())
    }
}

#[cfg(feature = "ecs")]
#[derive(Component)]
pub struct FeatureManifestOwner<M>(PhantomData<fn() -> M>);

#[cfg(feature = "ecs")]
pub struct FeaturePlugin<M> {
    declaration: Option<FeatureDeclaration<M>>,
    source: Option<&'static str>,
    manifest: Option<FeatureManifest>,
    marker: PhantomData<fn() -> M>,
}

#[cfg(feature = "ecs")]
impl<M: 'static> FeaturePlugin<M> {
    pub const fn new(declaration: FeatureDeclaration<M>) -> Self {
        Self {
            declaration: Some(declaration),
            source: None,
            manifest: None,
            marker: PhantomData,
        }
    }

    pub const fn from_source(source: &'static str) -> Self {
        Self {
            declaration: None,
            source: Some(source),
            manifest: None,
            marker: PhantomData,
        }
    }

    pub fn from_manifest(manifest: FeatureManifest) -> Self {
        Self {
            declaration: None,
            source: None,
            manifest: Some(manifest),
            marker: PhantomData,
        }
    }
}

#[cfg(feature = "ecs")]
impl<M: 'static> Plugin for FeaturePlugin<M> {
    fn build(&self, app: &mut App) {
        assert!(
            app.world_mut()
                .query_filtered::<Entity, With<Registry>>()
                .iter(app.world())
                .next()
                .is_none(),
            "feature registry is frozen"
        );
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
        let manifest = if let Some(manifest) = &self.manifest {
            manifest.clone()
        } else if let Some(declaration) = self.declaration {
            declaration.manifest().clone()
        } else if let Some(source) = self.source {
            FeatureManifest::parse(source)
        } else {
            panic!("FeaturePlugin requires a manifest, declaration, or source");
        };
        ValidFeatureManifest::try_from(&manifest).expect("valid feature manifest");
        let declarations = FlagDeclarations(manifest.flags.clone());
        app.world_mut().spawn((
            Name::new(type_name::<M>()),
            FeatureId::of::<M>(),
            FeatureManifestOwner::<M>(PhantomData),
            declarations,
            manifest,
        ));
        if let Some(declaration) = self.declaration
            && !declaration.cli_commands.is_empty()
        {
            app.add_plugins(crate::cli::CliCommandPlugin {
                registrations: declaration.cli_commands,
            });
        }
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<RegistryPlugin>(),
            "FeaturePlugin requires vmux_feature::RegistryPlugin"
        );
        let mut manifests = app
            .world_mut()
            .query_filtered::<&FeatureManifest, With<FeatureManifestOwner<M>>>();
        if manifests
            .iter(app.world())
            .any(|manifest| manifest.metadata.is_some())
        {
            assert!(
                app.is_plugin_added::<CompositionPlugin>(),
                "FeaturePlugin requires CompositionPlugin when manifest declares metadata"
            );
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "ecs")]
    use std::collections::BTreeMap;
    use std::iter;
    use std::panic;
    use std::ptr;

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

    impl Feature {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(SOURCE, || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        });
    }

    impl OtherFeature {
        const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(SOURCE, || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        });
    }

    impl InvalidFeature {
        const MANIFEST: FeatureDeclaration<Self> =
            FeatureDeclaration::new("invalid manifest", || {
                static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
                &CACHE
            });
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
            default: true, lifecycle: Temporary, owner: "vmux",
            expiry: Some("2027-01-01T00:00:00Z"), offline: RetainOff)"#;
        FeatureManifest::try_parse(&format!("(flags: [{valid}])")).unwrap();
        for invalid in [
            valid.replace("default: true", "default: \"true\""),
            valid.replace("owner: \"vmux\"", "owner: \"\""),
            valid.replace("Some(\"2027-01-01T00:00:00Z\")", "None"),
            valid.replace("00:00:00Z", "00:00:00+01:00"),
            valid.replace("remote.live", "Remote.live"),
            valid
                .replace("type: Boolean", "type: Integer")
                .replace("default: true", "default: 1"),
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
        let first = Feature::MANIFEST.manifest();
        assert!(panic::catch_unwind(|| InvalidFeature::MANIFEST.manifest()).is_err());
        let repeated = Feature::MANIFEST.manifest();
        assert!(ptr::eq(first, repeated));
        assert!(!ptr::eq(first, OtherFeature::MANIFEST.manifest()));
        assert_eq!(first.pages[0].permissions, ["PageReady"]);
    }

    #[cfg(feature = "ecs")]
    #[test]
    fn one_feature_entity_owns_all_parsed_sections() {
        let mut app = App::new();
        app.add_plugins((RegistryPlugin, FeaturePlugin::new(Feature::MANIFEST)));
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
            .providers::<BTreeMap<String, Provider>>()
            .unwrap()
            .unwrap();
        let policy = manifests[0].policy.parse::<Policy>().unwrap();
        let settings = manifests[0].settings.parse::<Policy>().unwrap();
        let session = manifests[0].session.parse::<Policy>().unwrap();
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
            RegistryPlugin,
            FeaturePlugin::new(Feature::MANIFEST),
            FeaturePlugin::new(OtherFeature::MANIFEST),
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
            RegistryPlugin,
            FeaturePlugin::new(Feature::MANIFEST),
            FeaturePlugin::new(Feature::MANIFEST),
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
        let options = iter::once(&manifest).collect::<AddressOptions>().0;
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
