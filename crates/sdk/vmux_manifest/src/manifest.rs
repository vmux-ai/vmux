use std::any::TypeId;
#[cfg(feature = "ecs")]
use std::any::type_name;
use std::collections::BTreeSet;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::str::FromStr;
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
#[cfg(feature = "ecs")]
use vmux_api::flag::FlagDeclarations;
use vmux_api::flag::{Declaration, ValidFlagKey};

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
    PaneContextMatch, PaneToolAction, SearchEngineManifest, Shortcut, ShortcutKind, Tool,
    ToolAvailability, ToolDisclosure, ToolProviderManifest, WorkflowExecution, WorkflowSurface,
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
}

impl TryFrom<&str> for FeatureManifest {
    type Error = ManifestError;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let manifest: Self = ron::Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str(source)
            .map_err(|error| ManifestError::InvalidRon(error.to_string()))?;
        ValidFeatureManifest::try_from(&manifest)?;
        Ok(manifest)
    }
}

impl TryFrom<&String> for FeatureManifest {
    type Error = ManifestError;

    fn try_from(source: &String) -> Result<Self, Self::Error> {
        Self::try_from(source.as_str())
    }
}

impl FromStr for FeatureManifest {
    type Err = ManifestError;

    fn from_str(source: &str) -> Result<Self, Self::Err> {
        Self::try_from(source)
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedManifestSection<T>(pub Option<T>);

impl<T: DeserializeOwned> TryFrom<&ManifestSection> for ParsedManifestSection<T> {
    type Error = ManifestError;

    fn try_from(section: &ManifestSection) -> Result<Self, Self::Error> {
        section
            .0
            .as_deref()
            .map(|value| {
                ron::Options::default()
                    .with_default_extension(Extensions::IMPLICIT_SOME)
                    .from_str(value.get_ron())
            })
            .transpose()
            .map(Self)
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

pub(crate) struct ValidFeatureManifest;

impl TryFrom<&FeatureManifest> for ValidFeatureManifest {
    type Error = ManifestError;

    fn try_from(manifest: &FeatureManifest) -> Result<Self, Self::Error> {
        let fail = ManifestError::ValidationFailed;
        if let Some(metadata) = &manifest.metadata {
            Self::try_from(metadata).map_err(fail)?;
        }
        if let Some(flag) = &manifest.flag
            && ValidFlagKey::try_from(flag.as_str()).is_err()
        {
            return Err(fail(format!("invalid feature flag key {flag}")));
        }
        for (index, flag) in manifest.flags.iter().enumerate() {
            <()>::try_from(flag).map_err(|error| fail(error.to_string()))?;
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
                && ValidFlagKey::try_from(flag.as_str()).is_err()
            {
                return Err(fail(format!("invalid command flag key {flag}")));
            }
            if let Some(mcp) = &command.mcp
                && let Some(input_schema) = &mcp.input_schema
            {
                <()>::try_from(input_schema)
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
    pub cache: fn() -> &'static OnceLock<FeatureManifest>,
    pub cli_commands: &'static [crate::cli::CliCommandRegistration],
    pub marker: PhantomData<fn() -> M>,
}

impl<M> Clone for FeatureDeclaration<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for FeatureDeclaration<M> {}

impl<M: 'static> From<FeatureDeclaration<M>> for &'static FeatureManifest {
    fn from(declaration: FeatureDeclaration<M>) -> Self {
        (declaration.cache)().get_or_init(|| {
            FeatureManifest::try_from(declaration.source)
                .unwrap_or_else(|error| panic!("invalid embedded feature manifest: {error}"))
        })
    }
}

#[cfg(feature = "ecs")]
#[derive(Clone, Copy)]
pub struct RegisteredManifest<'a>(pub Option<&'a FeatureManifest>);

#[cfg(feature = "ecs")]
impl<'a, M: 'static> From<(FeatureDeclaration<M>, &'a Registry)> for RegisteredManifest<'a> {
    fn from((_, registry): (FeatureDeclaration<M>, &'a Registry)) -> Self {
        Self(
            registry
                .0
                .get(&FeatureId(TypeId::of::<M>()))
                .map(|entry| &entry.manifest),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ecs", derive(Component))]
pub struct FeatureId(pub TypeId);

impl From<TypeId> for FeatureId {
    fn from(id: TypeId) -> Self {
        Self(id)
    }
}

#[cfg(feature = "ecs")]
#[derive(Component)]
pub struct FeatureManifestOwner<M>(PhantomData<fn() -> M>);

#[cfg(feature = "ecs")]
pub struct ManifestPlugin<M> {
    declaration: Option<FeatureDeclaration<M>>,
    source: Option<&'static str>,
    manifest: Option<FeatureManifest>,
    marker: PhantomData<fn() -> M>,
}

#[cfg(feature = "ecs")]
impl<M: 'static> ManifestPlugin<M> {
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
impl<M: 'static> Plugin for ManifestPlugin<M> {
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
            <&FeatureManifest>::from(declaration).clone()
        } else if let Some(source) = self.source {
            FeatureManifest::try_from(source)
                .unwrap_or_else(|error| panic!("invalid embedded feature manifest: {error}"))
        } else {
            panic!("ManifestPlugin requires a manifest, declaration, or source");
        };
        ValidFeatureManifest::try_from(&manifest).expect("valid feature manifest");
        let declarations = FlagDeclarations(manifest.flags.clone());
        app.world_mut().spawn((
            Name::new(type_name::<M>()),
            FeatureId(TypeId::of::<M>()),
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
            "ManifestPlugin requires vmux_manifest::RegistryPlugin"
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
                "ManifestPlugin requires CompositionPlugin when manifest declares metadata"
            );
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests;
