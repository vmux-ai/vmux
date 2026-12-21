use std::collections::HashSet;
use std::env;
use std::path::PathBuf;

use bevy_app::{App, AppExit, Plugin};
use bevy_ecs::prelude::{ChildOf, Entity, With};
use vmux_api::{BinEvent, PageReady, UiEventPermissions};
use vmux_ecs::cli::{CliInvocation, CliInvocationOps, CliResult};
use vmux_ecs::{PagePresented, RegisteredUiPermissions, UiReceiveRaw, UiSurface};
use vmux_feature::manifest::{FeatureManifest, Page as ManifestPage};
use vmux_git::event::GitRepositoryRequest;
use vmux_git::state::GitPanel;
use vmux_git::{GitTuiPlugin, GitUrl};
use vmux_tui_dom::{TerminalOptions, TuiPage, TuiPageRegistration, TuiPlugin, TuiRunner};

use crate::service::ServiceBridgePlugin;
use crate::start_tui::{SESSIONS_PAGE_URL, START_PAGE_URL, StartInitRequest, StartTuiPlugin};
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

type InstalledPagePlugin = (Vec<TuiPageRegistration>, Vec<&'static [&'static str]>);

pub(crate) struct TuiPageHostRunner;

impl TuiPageHostRunner {
    pub(crate) fn run_git(invocation: &CliInvocation) -> CliResult {
        match Self::resolve_git_url(invocation) {
            Ok(url) => Self::run_url(&url, !CliInvocationOps(invocation).flag("no-mouse"), None),
            Err(error) => CliResult(Err(error)),
        }
    }

    pub(crate) fn run_start_with_init(init: StartInitRequest, mouse_enabled: bool) -> CliResult {
        Self::run_url(START_PAGE_URL, mouse_enabled, Some(init))
    }

    pub(crate) fn run_open_url(url: &str, mouse_enabled: bool) -> CliResult {
        Self::run_url(url, mouse_enabled, None)
    }

    pub(crate) fn resolve_workspace_path(invocation: &CliInvocation) -> Result<String, String> {
        Self::resolve_workspace(invocation)
    }

    pub(crate) fn run_open(invocation: &CliInvocation) -> CliResult {
        CliInvocationOps(invocation).value("url").map_or_else(
            || CliResult(Err("vmux tui open requires a URL".into())),
            |url| Self::run_url(url, !CliInvocationOps(invocation).flag("no-mouse"), None),
        )
    }

    fn resolve_workspace(invocation: &CliInvocation) -> Result<String, String> {
        let raw_path = match CliInvocationOps(invocation).value_os("path") {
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

    fn resolve_git_url(invocation: &CliInvocation) -> Result<String, String> {
        let path = PathBuf::from(Self::resolve_workspace(invocation)?);
        let commit = CliInvocationOps(invocation).value("commit");
        let panel = match CliInvocationOps(invocation).value("view") {
            Some(route) => {
                GitPanel::from_route(route).ok_or_else(|| format!("unknown git view `{route}`"))?
            }
            None if commit.is_some() => GitPanel::Commits,
            None => GitPanel::Files,
        };
        GitUrl::from_view(&path, panel, commit)
            .ok_or_else(|| format!("cannot build git page URL for {}", path.display()))
    }

    fn run_url(url: &str, mouse_enabled: bool, start_init: Option<StartInitRequest>) -> CliResult {
        let options = TerminalOptions {
            mouse_enabled,
            ..TerminalOptions::default()
        };
        let mut app = App::new();
        app.add_plugins(TuiPlugin::interactive(options));
        if let Err(error) = Self.configure_page(&mut app, url, start_init, true) {
            return CliResult(Err(error));
        }
        match TuiRunner::new(options).run(app) {
            Ok(AppExit::Success) => CliResult(Ok(0)),
            Ok(AppExit::Error(code)) => CliResult(Ok(code.get())),
            Err(error) => CliResult(Err(error.to_string())),
        }
    }

    pub(crate) fn configure_page(
        &self,
        app: &mut App,
        url: &str,
        start_init: Option<StartInitRequest>,
        with_service: bool,
    ) -> Result<Entity, String> {
        let mut catalog = Vec::new();
        self.install_page_plugin(app, GitTuiPlugin, &mut catalog);
        self.install_page_plugin(app, StartTuiPlugin, &mut catalog);
        self.install_page_plugin(app, EditorTuiPlugin, &mut catalog);
        self.install_page_plugin(app, KnowledgeTuiPlugin, &mut catalog);
        self.install_page_plugin(app, TasksTuiPlugin, &mut catalog);
        self.install_page_plugin(app, WorkflowsTuiPlugin, &mut catalog);
        self.install_page_plugin(app, ContainersTuiPlugin, &mut catalog);

        let matched = catalog.iter().find_map(|(registrations, permissions)| {
            registrations
                .iter()
                .find(|entry| {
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
        });
        let Some((registration, siblings, registered_permissions)) = matched else {
            let supported: Vec<&str> = catalog
                .iter()
                .flat_map(|(registrations, _)| registrations.iter().map(|entry| entry.url))
                .collect();
            return Err(format!(
                "unsupported TUI page URL `{url}` (supported: {})",
                supported.join(", ")
            ));
        };

        let is_start = url.starts_with(START_PAGE_URL) || url.starts_with(SESSIONS_PAGE_URL);
        if is_start && with_service {
            app.add_plugins(ServiceBridgePlugin::default());
        }

        let manifest_page = self.manifest_page(app, siblings);
        let title = manifest_page
            .as_ref()
            .map(|page| page.title.clone())
            .or_else(|| is_start.then(|| "Start".to_string()))
            .or_else(|| self.workspace_page_title(url).map(str::to_string))
            .unwrap_or_else(|| "Page".to_string());
        let derived_permissions = self.scoped_permissions(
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
        let page = app
            .world_mut()
            .spawn((surface, PagePresented, TuiPage::new(registration.component)))
            .id();
        for permissions in derived_permissions {
            app.world_mut().spawn((
                ChildOf(page),
                UiEventPermissions {
                    url: registration.url,
                    owns_subtree: registration.owns_subtree,
                    permissions,
                },
            ));
        }

        let cwd = env::current_dir()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|_| ".".to_string());
        if is_start {
            let init = start_init.unwrap_or_else(|| StartInitRequest {
                workspace: cwd,
                ..StartInitRequest::default()
            });
            app.world_mut()
                .write_message(UiReceiveRaw::from_event(page, url, (1, 1, 1), &init));
        } else if self.dispatch_workspace_init(app, page, url, cwd) {
        } else if let Some(repo_path) = GitUrl::parse(url) {
            let mut request = GitRepositoryRequest::at(repo_path.to_string_lossy().into_owned());
            if let Some(commit) = GitUrl::commit(url) {
                request = request.with_commit(Some(commit));
            }
            app.world_mut()
                .write_message(UiReceiveRaw::from_event(page, url, (1, 1, 1), &request));
        }

        Ok(page)
    }

    fn install_page_plugin<P: Plugin>(
        &self,
        app: &mut App,
        plugin: P,
        catalog: &mut Vec<InstalledPagePlugin>,
    ) {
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
        let registrations: Vec<TuiPageRegistration> = {
            let world = app.world_mut();
            let mut query = world.query::<(Entity, &TuiPageRegistration)>();
            query
                .iter(world)
                .filter(|(entity, _)| !existing.contains(entity))
                .map(|(_, registration)| *registration)
                .collect()
        };
        catalog.push((registrations, permissions));
    }

    fn manifest_page(
        &self,
        app: &mut App,
        siblings: &[TuiPageRegistration],
    ) -> Option<ManifestPage> {
        let world = app.world_mut();
        let mut query = world.query::<&FeatureManifest>();
        for manifest in query.iter(world) {
            for page in &manifest.pages {
                if siblings
                    .iter()
                    .any(|registration| registration.url == page.url)
                {
                    return Some(page.clone());
                }
            }
        }
        None
    }

    fn scoped_permissions(
        &self,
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

    fn workspace_page_title(&self, url: &str) -> Option<&'static str> {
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

    fn dispatch_workspace_init(&self, app: &mut App, page: Entity, url: &str, cwd: String) -> bool {
        if url.starts_with(EDITOR_PAGE_URL) || url.starts_with(FILE_PAGE_PREFIX) {
            let (workspace, file) = if let Some(raw) = url.strip_prefix(FILE_PAGE_PREFIX) {
                let path = PathBuf::from(raw);
                if path.is_dir() {
                    (path.to_string_lossy().into_owned(), None)
                } else {
                    let cwd_path = PathBuf::from(&cwd);
                    if let Ok(rel) = path.strip_prefix(&cwd_path) {
                        (cwd, Some(rel.to_string_lossy().into_owned()))
                    } else if let (Ok(cf), Ok(cc)) = (path.canonicalize(), cwd_path.canonicalize())
                        && let Ok(rel) = cf.strip_prefix(&cc)
                    {
                        (cwd, Some(rel.to_string_lossy().into_owned()))
                    } else {
                        let parent = path
                            .parent()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or(cwd);
                        let rel = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| raw.to_string());
                        (parent, Some(rel))
                    }
                }
            } else {
                (cwd, None)
            };
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &EditorTuiInitRequest { workspace, file },
            ));
            return true;
        }
        if url.starts_with(KNOWLEDGE_PAGE_URL) {
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &KnowledgeTuiInitRequest { root: None },
            ));
            return true;
        }
        if url.starts_with(TASKS_PAGE_URL) {
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &TasksTuiInitRequest { workspace: cwd },
            ));
            return true;
        }
        if url.starts_with(WORKFLOWS_PAGE_URL) {
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &WorkflowsTuiInitRequest { workspace: cwd },
            ));
            return true;
        }
        if url.starts_with(CONTAINERS_PAGE_URL) {
            app.world_mut().write_message(UiReceiveRaw::from_event(
                page,
                url,
                (1, 1, 1),
                &ContainersTuiInitRequest,
            ));
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use bevy_app::{App, AppExit, Last};
    use bevy_ecs::prelude::{MessageReader, ResMut, Resource};
    use vmux_api::protocol::ClientMessage;
    use vmux_ecs::service::{ServiceConnected, ServiceRequest};
    use vmux_tui_dom::{TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiPlugin, TuiTerminalInput};

    use super::*;

    #[derive(Resource, Default)]
    struct CapturedRequests(Vec<ClientMessage>);

    fn capture_requests(
        mut reader: MessageReader<ServiceRequest>,
        mut captured: ResMut<CapturedRequests>,
    ) {
        for request in reader.read() {
            captured.0.push(request.0.clone());
        }
    }

    #[test]
    fn sessions_route_registers_permissions_under_sessions_url() {
        let mut app = App::new();
        app.init_resource::<CapturedRequests>()
            .add_plugins(TuiPlugin::headless(100, 30))
            .add_systems(Last, capture_requests);
        app.world_mut().spawn(ServiceConnected);

        let workspace = tempfile::tempdir().unwrap();
        let init = StartInitRequest {
            workspace: workspace.path().to_string_lossy().into_owned(),
            agent: Some("claude".to_string()),
            ..StartInitRequest::default()
        };
        TuiPageHostRunner
            .configure_page(&mut app, SESSIONS_PAGE_URL, Some(init), false)
            .expect("sessions route should configure");

        for _ in 0..4 {
            app.update();
        }
        let requests = std::mem::take(&mut app.world_mut().resource_mut::<CapturedRequests>().0);
        assert!(
            requests.iter().any(|msg| matches!(
                msg,
                ClientMessage::ListAcpSessions { agent_id, .. } if agent_id == "claude"
            )),
            "expected StartInitRequest on vmux://sessions/ to pass permissions, got: {requests:?}"
        );

        app.world_mut()
            .write_message(TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
                TuiKeyCode::Char('c'),
                TuiKeyModifiers {
                    ctrl: true,
                    ..TuiKeyModifiers::default()
                },
            )));
        let mut exited = None;
        for _ in 0..4 {
            app.update();
            if let Some(exit) = app.should_exit() {
                exited = Some(exit);
                break;
            }
        }
        assert_eq!(
            exited,
            Some(AppExit::Success),
            "expected StartExitRequest on vmux://sessions/ to pass permissions"
        );
    }

    #[test]
    fn scriptable_start_formats_plain_stdout_without_tty_or_json() {
        let init = StartInitRequest {
            workspace: "/work/pulse-api".to_string(),
            agent: Some("claude".to_string()),
            model: Some("sonnet".to_string()),
            mode: None,
            resume: None,
            resume_latest: true,
            initial_prompt: Some("Fix failing tests".to_string()),
        };
        let output = crate::cli::StartCliSummary(&init).format();
        assert!(output.contains("workspace: /work/pulse-api"));
        assert!(output.contains("agent: claude"));
        assert!(output.contains("resume: latest"));
        assert!(output.contains("prompt: Fix failing tests"));
        assert!(output.contains("vmux tui start"));
        assert!(!output.trim_start().starts_with('{'));
    }

    #[test]
    fn git_route_derives_title_and_least_privilege_permissions_from_feature_manifest() {
        let mut app = App::new();
        app.add_plugins(TuiPlugin::headless(100, 30));
        let url = "git:///tmp/repo";
        let page = TuiPageHostRunner
            .configure_page(&mut app, url, None, false)
            .expect("git route should configure");

        let title = app
            .world()
            .get::<vmux_ecs::PageMetadata>(page)
            .expect("page metadata")
            .title
            .clone();
        assert_eq!(title, "Git");

        let permissions: Vec<UiEventPermissions> = {
            let world = app.world_mut();
            let mut query = world.query::<&UiEventPermissions>();
            query.iter(world).copied().collect()
        };
        assert!(vmux_api::page::UiPermissionCheck::allows_page(
            &permissions,
            url,
            vmux_git::state::GitUiState::PERMISSION
        ));
        assert!(vmux_api::page::UiPermissionCheck::allows_page(
            &permissions,
            url,
            vmux_git::event::GitStageRequest::PERMISSION
        ));
        assert!(vmux_api::page::UiPermissionCheck::allows_page(
            &permissions,
            url,
            vmux_git::event::RepositorySummaryRequest::PERMISSION
        ));
        assert!(
            !vmux_api::page::UiPermissionCheck::allows_page(
                &permissions,
                url,
                vmux_git::event::FileGitBranchesRequest::PERMISSION
            ),
            "git:// must not receive editor-only permissions excluded from git feature.ron"
        );
        assert!(
            !vmux_api::page::UiPermissionCheck::allows_page(
                &permissions,
                url,
                StartInitRequest::PERMISSION
            ),
            "git:// must not receive Start page permissions"
        );
    }

    #[test]
    fn workspace_route_scopes_permissions_to_its_own_plugin() {
        let mut app = App::new();
        app.add_plugins(TuiPlugin::headless(100, 30));
        TuiPageHostRunner
            .configure_page(&mut app, EDITOR_PAGE_URL, None, false)
            .expect("editor route should configure");

        let permissions: Vec<UiEventPermissions> = {
            let world = app.world_mut();
            let mut query = world.query::<&UiEventPermissions>();
            query.iter(world).copied().collect()
        };
        assert!(vmux_api::page::UiPermissionCheck::allows_page(
            &permissions,
            EDITOR_PAGE_URL,
            crate::workspace_tui::contract::EditorTuiKeyRequest::PERMISSION
        ));
        assert!(
            !vmux_api::page::UiPermissionCheck::allows_page(
                &permissions,
                EDITOR_PAGE_URL,
                crate::workspace_tui::contract::ContainersTuiKeyRequest::PERMISSION
            ),
            "editor page must not receive sibling workspace page permissions"
        );
        assert!(
            !vmux_api::page::UiPermissionCheck::allows_page(
                &permissions,
                EDITOR_PAGE_URL,
                vmux_git::event::GitStageRequest::PERMISSION
            ),
            "editor page must not receive git permissions"
        );
    }
}
