use std::collections::HashSet;
use std::env;
use std::path::PathBuf;

use bevy_app::{App, AppExit};
use bevy_ecs::prelude::{ChildOf, Entity, With};
use vmux_api::{BinEvent, PageReady, RouteMatch, RoutePattern, UiEventPermissions};
use vmux_contract::git_ui::RepositoryRequest;
use vmux_contract::git_url::{BuiltGitPageUrl, ParsedGitUrl};
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliInvocation, CliOutcome};
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{PagePresented, RegisteredUiPermissions, UiReceiveRaw, UiSurface};
use vmux_git::state::{Panel, PanelRoute};
use vmux_manifest::manifest::{FeatureManifest, Page as ManifestPage};
use vmux_ui::tui::{
    ColorProfile, TerminalOptions, TuiDomPlugin, TuiDomStore, TuiPage, TuiPageComponent,
    TuiPageMount, TuiPageRegistration, TuiRunOutcome, TuiRunner,
};

use crate::git_tui::GitTuiPlugin;

use crate::platform::{ProcessTuiEnv, TuiEnvConfig};
use crate::service::ServiceBridgePlugin;
use crate::start_tui::{SESSIONS_PAGE_URL, START_PAGE_URL, StartInitRequest, StartTuiPlugin};
use crate::theme::{Palette, ThemePreset, ThemeStore};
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

pub(crate) struct PageLaunch {
    url: String,
    mouse_enabled: bool,
    start_init: Option<StartInitRequest>,
    with_service: bool,
    #[cfg(test)]
    pub(crate) page: Option<Entity>,
}

impl From<(StartInitRequest, bool)> for PageLaunch {
    fn from((init, mouse_enabled): (StartInitRequest, bool)) -> Self {
        Self {
            url: START_PAGE_URL.to_string(),
            mouse_enabled,
            start_init: Some(init),
            with_service: true,
            #[cfg(test)]
            page: None,
        }
    }
}

impl From<(String, bool)> for PageLaunch {
    fn from((url, mouse_enabled): (String, bool)) -> Self {
        Self {
            url,
            mouse_enabled,
            start_init: None,
            with_service: true,
            #[cfg(test)]
            page: None,
        }
    }
}

impl TryFrom<&CliInvocation> for PageLaunch {
    type Error = String;

    fn try_from(invocation: &CliInvocation) -> Result<Self, Self::Error> {
        let mouse_enabled = !CliFlag::from((invocation, "no-mouse")).0;
        let resolve_workspace = || -> Result<String, String> {
            let raw_path = match CliArgOsValue::from((invocation, "path")).0 {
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
        };
        match invocation.command.as_str() {
            "dx.tui.git" => {
                let path = PathBuf::from(resolve_workspace()?);
                let commit = CliArgValue::from((invocation, "commit")).0;
                let panel = match CliArgValue::from((invocation, "view")).0 {
                    Some(route) => Panel::try_from(PanelRoute(route))
                        .map_err(|()| format!("unknown git view `{route}`"))?,
                    None if commit.is_some() => Panel::Commits,
                    None => Panel::Files,
                };
                let url = BuiltGitPageUrl::from((path.as_path(), <&str>::from(panel), commit))
                    .0
                    .ok_or_else(|| format!("cannot build git page URL for {}", path.display()))?;
                Ok(Self::from((url, mouse_enabled)))
            }
            "dx.tui.edit" => {
                let path = resolve_workspace()?;
                Ok(Self::from((format!("file://{path}"), mouse_enabled)))
            }
            "dx.tui.open" => {
                let url = CliArgValue::from((invocation, "url"))
                    .0
                    .ok_or_else(|| "vmux tui open requires a URL".to_string())?;
                Ok(Self::from((url.to_string(), mouse_enabled)))
            }
            other => Err(format!("unsupported TUI page command `{other}`")),
        }
    }
}

impl From<PageLaunch> for CliOutcome {
    fn from(launch: PageLaunch) -> Self {
        let env = TuiEnvConfig::from(ProcessTuiEnv);
        let options = TerminalOptions {
            mouse_enabled: launch.mouse_enabled,
            color_profile: ColorProfile::from((env.colorterm.as_deref(), env.term.as_deref())),
            ..TerminalOptions::default()
        };
        let palette = Palette::from(ThemePreset::from(ThemeStore::default()));
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_manifest::RegistryPlugin,
            vmux_job::JobsPlugin,
            TuiDomPlugin::interactive(options).with_palette(palette),
        ));
        if let Err(error) = PageLaunch::try_from((launch, &mut app)) {
            return CliOutcome(Err(error));
        }
        match TuiRunOutcome::try_from((TuiRunner { options }, app)) {
            Ok(TuiRunOutcome(AppExit::Success)) => CliOutcome(Ok(0)),
            Ok(TuiRunOutcome(AppExit::Error(code))) => CliOutcome(Ok(code.get())),
            Err(error) => CliOutcome(Err(error.to_string())),
        }
    }
}

#[cfg(test)]
impl PageLaunch {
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
            page: None,
        }
    }
}

impl TryFrom<(PageLaunch, &mut App)> for PageLaunch {
    type Error = String;

    fn try_from((launch, app): (PageLaunch, &mut App)) -> Result<Self, String> {
        let url = launch.url.as_str();
        let catalog = PageCatalog::from(&mut *app);
        let resolved = PageInstaller::try_from((&catalog, url))?;
        let is_start = url.starts_with(START_PAGE_URL) || url.starts_with(SESSIONS_PAGE_URL);
        if is_start && launch.with_service {
            app.add_plugins(ServiceBridgePlugin::default());
        }
        let mut manifest_page: Option<ManifestPage> = None;
        {
            let world = app.world_mut();
            let mut query = world.query::<&FeatureManifest>();
            for manifest in query.iter(world) {
                if let Some(found) = manifest.pages.iter().find(|page| {
                    resolved
                        .siblings
                        .iter()
                        .any(|(registration, _)| registration.url == page.url)
                }) {
                    manifest_page = Some(found.clone());
                    break;
                }
            }
        }

        const WORKSPACE_TITLES: [(&str, &str); 6] = [
            (EDITOR_PAGE_URL, "Editor"),
            (FILE_PAGE_PREFIX, "Editor"),
            (KNOWLEDGE_PAGE_URL, "Knowledge"),
            (TASKS_PAGE_URL, "Tasks"),
            (WORKFLOWS_PAGE_URL, "Workflows"),
            (CONTAINERS_PAGE_URL, "Containers"),
        ];
        let title = manifest_page
            .as_ref()
            .map(|page| page.title.clone())
            .or_else(|| is_start.then(|| "Start".to_string()))
            .or_else(|| {
                WORKSPACE_TITLES
                    .iter()
                    .find_map(|(prefix, name)| url.starts_with(prefix).then(|| (*name).to_string()))
            })
            .unwrap_or_else(|| "Page".to_string());
        let derived_permissions: Vec<&'static [&'static str]> = match manifest_page.as_ref() {
            Some(page) => resolved
                .permissions
                .iter()
                .copied()
                .filter(|slice| {
                    !slice.is_empty()
                        && slice
                            .iter()
                            .all(|perm| page.permissions.iter().any(|e| e == perm))
                })
                .collect(),
            None => resolved.permissions.to_vec(),
        };
        let mut surface =
            UiSurface::new(resolved.registration.url, title, &[PageReady::PERMISSION]);
        if resolved.registration.owns_subtree {
            surface = surface.owning_subtree();
        }
        surface.metadata.url = launch.url.clone();
        let page = app
            .world_mut()
            .spawn((
                surface,
                PagePresented,
                (TuiPage::default(), TuiPageMount(resolved.component)),
            ))
            .id();
        for permissions in derived_permissions {
            app.world_mut().spawn((
                ChildOf(page),
                UiEventPermissions {
                    url: resolved.registration.url,
                    owns_subtree: resolved.registration.owns_subtree,
                    permissions,
                },
            ));
        }
        if let Some(event) = Option::<UiReceiveRaw>::from(WorkspacePageInit {
            page,
            url,
            is_start,
            start_init: launch.start_init,
        }) {
            app.world_mut().write_message(event);
        }
        Ok(Self {
            url: launch.url,
            mouse_enabled: launch.mouse_enabled,
            start_init: None,
            with_service: launch.with_service,
            #[cfg(test)]
            page: Some(page),
        })
    }
}

struct PageInstaller<'a> {
    registration: TuiPageRegistration,
    component: TuiPageComponent,
    siblings: &'a [(TuiPageRegistration, TuiPageComponent)],
    permissions: &'a [&'static [&'static str]],
}

impl<'a> TryFrom<(&'a PageCatalog, &str)> for PageInstaller<'a> {
    type Error = String;

    fn try_from((catalog, url): (&'a PageCatalog, &str)) -> Result<Self, Self::Error> {
        catalog
            .entries
            .iter()
            .find_map(|(registrations, permissions)| {
                registrations
                    .iter()
                    .find(|(entry, _)| {
                        bool::from(RouteMatch(
                            RoutePattern::from((entry.url, entry.owns_subtree)),
                            url,
                        ))
                    })
                    .copied()
                    .map(|(registration, component)| Self {
                        registration,
                        component,
                        siblings: registrations.as_slice(),
                        permissions: permissions.as_slice(),
                    })
            })
            .ok_or_else(|| {
                let supported: Vec<&str> = catalog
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
}

#[derive(Default)]
struct PageCatalog {
    entries: Vec<InstalledPagePlugin>,
}

impl From<&mut App> for PageCatalog {
    fn from(app: &mut App) -> Self {
        let mut catalog = Self::default();
        let installers: [fn(&mut App); 7] = [
            |app| {
                app.add_plugins(GitTuiPlugin);
            },
            |app| {
                app.add_plugins(StartTuiPlugin);
            },
            |app| {
                app.add_plugins(EditorTuiPlugin);
            },
            |app| {
                app.add_plugins(KnowledgeTuiPlugin);
            },
            |app| {
                app.add_plugins(TasksTuiPlugin);
            },
            |app| {
                app.add_plugins(WorkflowsTuiPlugin);
            },
            |app| {
                app.add_plugins(ContainersTuiPlugin);
            },
        ];
        for install in installers {
            let perm_start = app
                .world()
                .get_resource::<RegisteredUiPermissions>()
                .map_or(0, |registered| registered.0.len());
            let existing: HashSet<Entity> = {
                let world = app.world_mut();
                let mut query = world.query_filtered::<Entity, With<TuiPageRegistration>>();
                query.iter(world).collect()
            };
            install(app);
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
                        let component =
                            store.and_then(|store| store.registrations.get(&entity).copied())?;
                        Some((registration, component))
                    })
                    .collect()
            };
            catalog.entries.push((registrations, permissions));
        }
        catalog
    }
}

struct WorkspacePageInit<'a> {
    page: Entity,
    url: &'a str,
    is_start: bool,
    start_init: Option<StartInitRequest>,
}

impl From<WorkspacePageInit<'_>> for Option<UiReceiveRaw> {
    fn from(init_ctx: WorkspacePageInit<'_>) -> Self {
        let WorkspacePageInit {
            page,
            url,
            is_start,
            start_init,
        } = init_ctx;
        let cwd = env::current_dir()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|_| ".".to_string());
        if is_start {
            let init = start_init.unwrap_or_else(|| StartInitRequest {
                workspace: cwd,
                ..StartInitRequest::default()
            });
            return Some(UiReceiveRaw::from_event(page, url, (1, 1, 1), &init));
        }
        if url.starts_with(EDITOR_PAGE_URL) || url.starts_with(FILE_PAGE_PREFIX) {
            let (workspace, file) = match url.strip_prefix(FILE_PAGE_PREFIX) {
                None => (cwd.clone(), None),
                Some(raw) => {
                    let path = PathBuf::from(raw);
                    if path.is_dir() {
                        (path.to_string_lossy().into_owned(), None)
                    } else {
                        let cwd_path = PathBuf::from(&cwd);
                        if let Ok(rel) = path.strip_prefix(&cwd_path) {
                            (cwd.clone(), Some(rel.to_string_lossy().into_owned()))
                        } else if let (Ok(cf), Ok(cc)) =
                            (path.canonicalize(), cwd_path.canonicalize())
                            && let Ok(rel) = cf.strip_prefix(&cc)
                        {
                            (cwd.clone(), Some(rel.to_string_lossy().into_owned()))
                        } else {
                            let parent = path
                                .parent()
                                .map(|p| p.to_string_lossy().into_owned())
                                .unwrap_or_else(|| cwd.clone());
                            let rel = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| raw.to_string());
                            (parent, Some(rel))
                        }
                    }
                }
            };
            let req = EditorTuiInitRequest { workspace, file };
            return Some(UiReceiveRaw::from_event(page, url, (1, 1, 1), &req));
        }
        if url.starts_with(KNOWLEDGE_PAGE_URL) {
            return Some(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &KnowledgeTuiInitRequest { root: None },
            ));
        }
        if url.starts_with(TASKS_PAGE_URL) {
            let req = TasksTuiInitRequest { workspace: cwd };
            return Some(UiReceiveRaw::from_event(page, url, (1, 1, 1), &req));
        }
        if url.starts_with(WORKFLOWS_PAGE_URL) {
            let req = WorkflowsTuiInitRequest { workspace: cwd };
            return Some(UiReceiveRaw::from_event(page, url, (1, 1, 1), &req));
        }
        if url.starts_with(CONTAINERS_PAGE_URL) {
            return Some(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &ContainersTuiInitRequest,
            ));
        }
        let repo_path = ParsedGitUrl::from(url).path?;
        let mut request = RepositoryRequest::from(repo_path.to_string_lossy().into_owned());
        if let Some(commit) = ParsedGitUrl::from(url).commit {
            request.commit = commit;
        }
        Some(UiReceiveRaw::from_event(page, url, (1, 1, 1), &request))
    }
}
