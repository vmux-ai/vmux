use std::collections::HashSet;
use std::env;
use std::path::PathBuf;

use bevy_app::{App, AppExit, Plugin};
use bevy_ecs::prelude::{ChildOf, Entity, With};
use vmux_api::{BinEvent, PageReady, UiEventPermissions};
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_ecs::{PagePresented, RegisteredUiPermissions, UiReceiveRaw, UiSurface};
use vmux_feature::manifest::{FeatureManifest, Page as ManifestPage};
use vmux_git::event::GitRepositoryRequest;
use vmux_git::state::GitPanel;
use vmux_git::{GitPageUrl, GitTuiPlugin, GitUrl};
use vmux_tui_dom::{
    ColorProfile, TerminalOptions, TuiDomPlugin, TuiDomStore, TuiPage, TuiPageComponent,
    TuiPageRegistration, TuiRunner,
};

use crate::platform::{ProcessTuiEnv, TuiEnvConfig};
use crate::service::ServiceBridgePlugin;
use crate::start_tui::{SESSIONS_PAGE_URL, START_PAGE_URL, StartInitRequest, StartTuiPlugin};
use crate::storage::theme::ThemeStore;
use crate::workspace_tui::containers::ContainersTuiPlugin;
use crate::workspace_tui::editor::EditorTuiPlugin;
use crate::workspace_tui::knowledge::KnowledgeTuiPlugin;
use crate::workspace_tui::tasks::TasksTuiPlugin;
use crate::workspace_tui::workflows::WorkflowsTuiPlugin;
use crate::workspace_tui::{
    CONTAINERS_PAGE_URL, ContainersTuiInitRequest, EDITOR_PAGE_URL, EditorTuiInitRequest,
    FILE_PAGE_PREFIX, KNOWLEDGE_PAGE_URL, KnowledgeTuiInitRequest, TASKS_PAGE_URL,
    TasksTuiInitRequest, WORKFLOWS_PAGE_URL, WorkflowsTuiInitRequest,
};

#[cfg(test)]
mod tests;

type InstalledPagePlugin = (
    Vec<(TuiPageRegistration, TuiPageComponent)>,
    Vec<&'static [&'static str]>,
);
type ResolvedPage<'a> = (
    (TuiPageRegistration, TuiPageComponent),
    &'a [(TuiPageRegistration, TuiPageComponent)],
    &'a [&'static [&'static str]],
);

pub(crate) struct PageLaunch {
    url: String,
    mouse_enabled: bool,
    start_init: Option<StartInitRequest>,
    with_service: bool,
}

impl PageLaunch {
    pub(crate) fn start(init: StartInitRequest, mouse_enabled: bool) -> Self {
        Self {
            url: START_PAGE_URL.to_string(),
            mouse_enabled,
            start_init: Some(init),
            with_service: true,
        }
    }

    pub(crate) fn open_url(url: impl Into<String>, mouse_enabled: bool) -> Self {
        Self {
            url: url.into(),
            mouse_enabled,
            start_init: None,
            with_service: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        url: impl Into<String>,
        start_init: Option<StartInitRequest>,
        with_service: bool,
    ) -> Self {
        Self {
            url: url.into(),
            mouse_enabled: false,
            start_init,
            with_service,
        }
    }

    pub(crate) fn from_git(invocation: &CliInvocation) -> Result<Self, String> {
        let path = PathBuf::from(Self::resolve_workspace(invocation)?);
        let commit = vmux_ecs::cli::CliArgValue::from((invocation, "commit")).0;
        let panel = match vmux_ecs::cli::CliArgValue::from((invocation, "view")).0 {
            Some(route) => {
                GitPanel::from_route(route).ok_or_else(|| format!("unknown git view `{route}`"))?
            }
            None if commit.is_some() => GitPanel::Commits,
            None => GitPanel::Files,
        };
        let url = GitPageUrl::from_view(&path, panel, commit)
            .build()
            .ok_or_else(|| format!("cannot build git page URL for {}", path.display()))?;
        Ok(Self::open_url(
            url,
            !vmux_ecs::cli::CliFlag::from((invocation, "no-mouse")).0,
        ))
    }

    pub(crate) fn from_open(invocation: &CliInvocation) -> Result<Self, String> {
        let url = vmux_ecs::cli::CliArgValue::from((invocation, "url"))
            .0
            .ok_or_else(|| "vmux tui open requires a URL".to_string())?;
        Ok(Self::open_url(
            url,
            !vmux_ecs::cli::CliFlag::from((invocation, "no-mouse")).0,
        ))
    }

    pub(crate) fn resolve_workspace(invocation: &CliInvocation) -> Result<String, String> {
        let raw_path = match vmux_ecs::cli::CliArgOsValue::from((invocation, "path")).0 {
            Some(path) => {
                let candidate = PathBuf::from(path);
                if candidate.is_absolute() {
                    candidate
                } else {
                    env::current_dir()
                        .map_err(|error| error.to_string())?
                        .join(candidate)
                }
            }
            None => env::current_dir().map_err(|error| error.to_string())?,
        };
        let path = raw_path.canonicalize().unwrap_or(raw_path);
        Ok(path.to_string_lossy().into_owned())
    }

    pub(crate) fn run(self) -> CliOutcome {
        let env = TuiEnvConfig::from(ProcessTuiEnv);
        let options = TerminalOptions {
            mouse_enabled: self.mouse_enabled,
            color_profile: ColorProfile::from_env(env.colorterm.as_deref(), env.term.as_deref()),
            ..TerminalOptions::default()
        };
        let palette = ThemeStore::load().palette();
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_feature::RegistryPlugin,
            vmux_job::JobsPlugin,
            TuiDomPlugin::interactive(options).with_palette(palette),
        ));
        if let Err(error) = self.configure(&mut app) {
            return CliOutcome(Err(error));
        }
        match TuiRunner::new(options).run(app) {
            Ok(AppExit::Success) => CliOutcome(Ok(0)),
            Ok(AppExit::Error(code)) => CliOutcome(Ok(code.get())),
            Err(error) => CliOutcome(Err(error.to_string())),
        }
    }

    pub(crate) fn configure(self, app: &mut App) -> Result<Entity, String> {
        let mut installer = PageInstaller {
            app,
            with_service: self.with_service,
        };
        installer.configure(&self.url, self.start_init)
    }
}

#[derive(Default)]
struct PageCatalog {
    entries: Vec<InstalledPagePlugin>,
}

impl PageCatalog {
    fn install_all(app: &mut App) -> Self {
        let mut catalog = Self::default();
        catalog.install_plugin(app, GitTuiPlugin);
        catalog.install_plugin(app, StartTuiPlugin);
        catalog.install_plugin(app, EditorTuiPlugin);
        catalog.install_plugin(app, KnowledgeTuiPlugin);
        catalog.install_plugin(app, TasksTuiPlugin);
        catalog.install_plugin(app, WorkflowsTuiPlugin);
        catalog.install_plugin(app, ContainersTuiPlugin);
        catalog
    }

    fn install_plugin<P: Plugin>(&mut self, app: &mut App, plugin: P) {
        let perm_start = app
            .world()
            .get_resource::<RegisteredUiPermissions>()
            .map_or(0, |registered| registered.0.len());
        let existing: HashSet<Entity> = {
            let world = app.world_mut();
            let mut query = world.query_filtered::<Entity, With<TuiPageRegistration>>();
            query.iter(world).collect()
        };
        app.add_plugins(plugin);
        let permissions = app
            .world()
            .get_resource::<RegisteredUiPermissions>()
            .map(|registered| registered.0[perm_start..].to_vec())
            .unwrap_or_default();
        let registrations: Vec<(TuiPageRegistration, TuiPageComponent)> = {
            let world = app.world_mut();
            let mut query = world.query::<(Entity, &TuiPageRegistration)>();
            let items: Vec<(Entity, TuiPageRegistration)> = query
                .iter(world)
                .filter(|(entity, _)| !existing.contains(entity))
                .map(|(entity, registration)| (entity, *registration))
                .collect();
            let store = world.get_non_send::<TuiDomStore>();
            items
                .into_iter()
                .filter_map(|(entity, registration)| {
                    let component = store.and_then(|store| store.registration(entity))?;
                    Some((registration, component))
                })
                .collect()
        };
        self.entries.push((registrations, permissions));
    }

    fn resolve(&self, url: &str) -> Result<ResolvedPage<'_>, String> {
        self.entries
            .iter()
            .find_map(|(registrations, permissions)| {
                registrations
                    .iter()
                    .find(|(entry, _)| {
                        vmux_api::RoutePattern::new(entry.url, entry.owns_subtree).matches(url)
                    })
                    .copied()
                    .map(|registration| {
                        (
                            registration,
                            registrations.as_slice(),
                            permissions.as_slice(),
                        )
                    })
            })
            .ok_or_else(|| {
                let supported: Vec<&str> = self
                    .entries
                    .iter()
                    .flat_map(|(registrations, _)| registrations.iter().map(|(entry, _)| entry.url))
                    .collect();
                format!(
                    "unsupported TUI page URL `{url}` (supported: {})",
                    supported.join(", ")
                )
            })
    }

    fn manifest_page(
        app: &mut App,
        siblings: &[(TuiPageRegistration, TuiPageComponent)],
    ) -> Option<ManifestPage> {
        let world = app.world_mut();
        let mut query = world.query::<&FeatureManifest>();
        for manifest in query.iter(world) {
            for page in &manifest.pages {
                if siblings
                    .iter()
                    .any(|(registration, _)| registration.url == page.url)
                {
                    return Some(page.clone());
                }
            }
        }
        None
    }
}

struct PageInstaller<'a> {
    app: &'a mut App,
    with_service: bool,
}

impl PageInstaller<'_> {
    fn configure(
        &mut self,
        url: &str,
        start_init: Option<StartInitRequest>,
    ) -> Result<Entity, String> {
        let catalog = PageCatalog::install_all(self.app);
        let ((registration, component), siblings, registered_permissions) = catalog.resolve(url)?;
        let is_start = url.starts_with(START_PAGE_URL) || url.starts_with(SESSIONS_PAGE_URL);
        if is_start && self.with_service {
            self.app.add_plugins(ServiceBridgePlugin::default());
        }

        let manifest_page = PageCatalog::manifest_page(self.app, siblings);
        let title = manifest_page
            .as_ref()
            .map(|page| page.title.clone())
            .or_else(|| is_start.then(|| "Start".to_string()))
            .or_else(|| Self::workspace_title(url).map(str::to_string))
            .unwrap_or_else(|| "Page".to_string());
        let derived_permissions = Self::scoped_permissions(
            registered_permissions,
            manifest_page
                .as_ref()
                .map(|page| page.permissions.as_slice()),
        );

        let mut surface = UiSurface::new(registration.url, title, &[PageReady::PERMISSION]);
        if registration.owns_subtree {
            surface = surface.owning_subtree();
        }
        surface.metadata.url = url.to_string();
        let page = self
            .app
            .world_mut()
            .spawn((surface, PagePresented, TuiPage::new(component)))
            .id();
        for permissions in derived_permissions {
            self.app.world_mut().spawn((
                ChildOf(page),
                UiEventPermissions {
                    url: registration.url,
                    owns_subtree: registration.owns_subtree,
                    permissions,
                },
            ));
        }

        WorkspacePageInit {
            app: self.app,
            page,
        }
        .dispatch(url, is_start, start_init);
        Ok(page)
    }

    fn scoped_permissions(
        registered: &[&'static [&'static str]],
        manifest_permissions: Option<&[String]>,
    ) -> Vec<&'static [&'static str]> {
        let Some(allowed) = manifest_permissions else {
            return registered.to_vec();
        };
        registered
            .iter()
            .copied()
            .filter(|slice| {
                !slice.is_empty()
                    && slice
                        .iter()
                        .all(|permission| allowed.iter().any(|entry| entry == permission))
            })
            .collect()
    }

    fn workspace_title(url: &str) -> Option<&'static str> {
        if url.starts_with(EDITOR_PAGE_URL) || url.starts_with(FILE_PAGE_PREFIX) {
            Some("Editor")
        } else if url.starts_with(KNOWLEDGE_PAGE_URL) {
            Some("Knowledge")
        } else if url.starts_with(TASKS_PAGE_URL) {
            Some("Tasks")
        } else if url.starts_with(WORKFLOWS_PAGE_URL) {
            Some("Workflows")
        } else if url.starts_with(CONTAINERS_PAGE_URL) {
            Some("Containers")
        } else {
            None
        }
    }
}

struct WorkspacePageInit<'a> {
    app: &'a mut App,
    page: Entity,
}

impl WorkspacePageInit<'_> {
    fn emit_init(&mut self, event: UiReceiveRaw) {
        self.app.world_mut().write_message(event);
    }

    fn dispatch(mut self, url: &str, is_start: bool, start_init: Option<StartInitRequest>) {
        let cwd = env::current_dir()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|_| ".".to_string());
        if is_start {
            let init = start_init.unwrap_or_else(|| StartInitRequest {
                workspace: cwd,
                ..StartInitRequest::default()
            });
            self.emit_init(UiReceiveRaw::from_event(self.page, url, (1, 1, 1), &init));
        } else if self.dispatch_workspace(url, &cwd) {
        } else if let Some(repo_path) = GitUrl(url).parse() {
            let mut request = GitRepositoryRequest::at(repo_path.to_string_lossy().into_owned());
            if let Some(commit) = GitUrl(url).commit() {
                request = request.with_commit(Some(commit));
            }
            self.emit_init(UiReceiveRaw::from_event(
                self.page,
                url,
                (1, 1, 1),
                &request,
            ));
        }
    }

    fn dispatch_workspace(&mut self, url: &str, cwd: &str) -> bool {
        let page = self.page;
        let event = if url.starts_with(EDITOR_PAGE_URL) || url.starts_with(FILE_PAGE_PREFIX) {
            let (workspace, file) = Self::editor_target(url, cwd);
            let req = EditorTuiInitRequest { workspace, file };
            UiReceiveRaw::from_event(page, url, (1, 1, 1), &req)
        } else if url.starts_with(KNOWLEDGE_PAGE_URL) {
            UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &KnowledgeTuiInitRequest { root: None },
            )
        } else if url.starts_with(TASKS_PAGE_URL) {
            let req = TasksTuiInitRequest {
                workspace: cwd.to_string(),
            };
            UiReceiveRaw::from_event(page, url, (1, 1, 1), &req)
        } else if url.starts_with(WORKFLOWS_PAGE_URL) {
            let req = WorkflowsTuiInitRequest {
                workspace: cwd.to_string(),
            };
            UiReceiveRaw::from_event(page, url, (1, 1, 1), &req)
        } else if url.starts_with(CONTAINERS_PAGE_URL) {
            UiReceiveRaw::from_event(page, url, (1, 1, 1), &ContainersTuiInitRequest)
        } else {
            return false;
        };
        self.emit_init(event);
        true
    }

    fn editor_target(url: &str, cwd: &str) -> (String, Option<String>) {
        let Some(raw) = url.strip_prefix(FILE_PAGE_PREFIX) else {
            return (cwd.to_string(), None);
        };
        let path = PathBuf::from(raw);
        if path.is_dir() {
            return (path.to_string_lossy().into_owned(), None);
        }
        let cwd_path = PathBuf::from(cwd);
        if let Ok(rel) = path.strip_prefix(&cwd_path) {
            return (cwd.to_string(), Some(rel.to_string_lossy().into_owned()));
        }
        if let (Ok(cf), Ok(cc)) = (path.canonicalize(), cwd_path.canonicalize())
            && let Ok(rel) = cf.strip_prefix(&cc)
        {
            return (cwd.to_string(), Some(rel.to_string_lossy().into_owned()));
        }
        let parent = path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| cwd.to_string());
        let rel = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.to_string());
        (parent, Some(rel))
    }
}
