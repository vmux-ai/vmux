use std::option::Option;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use bevy_time::prelude::Time;
use bevy_transform::components::Transform;
use vmux_api::editor::WordWrap;
use vmux_cef::prelude::*;
use vmux_contract::event::RecordVisitRequest;
use vmux_contract::knowledge::KNOWLEDGE_PAGE_URL;
use vmux_contract::layout::surface::{
    Browser, Current, RendererPool, SurfaceBlocked, SurfaceHandoff, Transition,
};
use vmux_contract::layout::tab::Context as TabContext;
use vmux_contract::page_open::{PageOpenError, PageOpenHandled, PageOpenSet, PageOpenTask};
use vmux_contract::store::PageRestore;
use vmux_contract::{PageNavigation, Url, WorkspaceKind};
use vmux_ecs::page::{BindsEditingChords, HostHistory, HostsPage};
use vmux_ecs::{LastVisitedAt, LayoutSet, PageMetadata, PageTransition};
use vmux_flex::prelude::*;
use vmux_path::PathIdentity;
use vmux_profile::{Paths, ProjectsRootError, ProjectsRootFilter, ProjectsRootQuery};
use vmux_project::search::{FileWalkConfig, FileWalkMatch};

use super::editor::{FileNavigateRequest, FileView, FileViewPath};
use super::explorer::{ArchivedEditorState, ExplorerState, RestoreEditors};
use super::navigation::PendingGoto;
use super::viewport::FileViewport;
use target::FilePageTarget;

mod bootstrap;
mod target;
#[cfg(test)]
mod tests;

pub(super) struct PageOpenPlugin;

impl Plugin for PageOpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RecordVisitRequest>()
            .add_plugins(bootstrap::BootstrapPlugin)
            .add_systems(
                Update,
                (resolve_file_target, ApplyDeferred, open_resolved_file)
                    .chain()
                    .in_set(PageOpenSet::HandleKnownPages)
                    .after(LayoutSet::PrewarmPageOpen),
            );
    }
}

#[derive(Component)]
struct ResolvedFileOpen {
    path: PathBuf,
    workspace: WorkspaceKind,
    page_url: String,
}

struct ResolvedPageUrl(String);

impl From<(&str, bool, &Path)> for ResolvedPageUrl {
    fn from((raw, restored, path): (&str, bool, &Path)) -> Self {
        let (clean, fragment) = match raw.split_once('#') {
            Some((base, frag)) if !frag.is_empty() => (base, Some(frag)),
            Some((base, _)) => (base, None),
            None => (raw, None),
        };
        let knowledge = KNOWLEDGE_PAGE_URL.trim_end_matches('/');
        Self(
            if CodeLanding::from(clean).is_root
                || restored
                || clean.trim_end_matches('/') == knowledge
            {
                String::from(FileViewPath(path))
            } else if let Some(fragment) = fragment
                && url::Url::parse(clean)
                    .is_ok_and(|url| url.scheme() == "vmux" && url.host_str() == Some("pdf"))
            {
                format!("{clean}#{fragment}")
            } else {
                clean.to_string()
            },
        )
    }
}

#[derive(Bundle)]
struct FileViewBundle {
    file: FileView,
    workspace: WorkspaceKind,
    viewport: FileViewport,
    explorer: ExplorerState,
    browser: Browser,
    windowed: WebviewWindowed,
    native_focus: WebviewWindowedNativeFocus,
    opaque_background: WebviewOpaqueWindowedBackground,
    metadata: PageMetadata,
    hosts_page: HostsPage,
    binds_editing_chords: BindsEditingChords,
    history: HostHistory,
    size: WebviewSize,
    transform: Transform,
    node: Node,
    visibility: Visibility,
}

impl From<(WorkspaceKind, &str, PathBuf)> for FileViewBundle {
    fn from((workspace, url, path): (WorkspaceKind, &str, PathBuf)) -> Self {
        let file = FileView { path };
        let icon = vmux_api::PageIcon::from(FileViewPath(&file.path));
        let title = if url.starts_with("vmux://") {
            url.to_string()
        } else {
            FileViewPath(&file.path).to_string()
        };
        Self {
            file,
            workspace,
            viewport: FileViewport {
                top_row: 0,
                rows: 0,
                wrap_columns: 0,
                word_wrap: WordWrap::default(),
                word_wrap_column: 80,
                scroll_revision: 0,
            },
            explorer: ExplorerState::default(),
            browser: Browser,
            windowed: WebviewWindowed,
            native_focus: WebviewWindowedNativeFocus,
            opaque_background: WebviewOpaqueWindowedBackground,
            metadata: PageMetadata {
                title,
                url: url.to_string(),
                icon,
                bg_color: None,
            },
            hosts_page: HostsPage,
            binds_editing_chords: BindsEditingChords,
            history: HostHistory::default(),
            size: WebviewSize(Vec2::new(1280.0, 720.0)),
            transform: Transform::default(),
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..Default::default()
            },
            visibility: Visibility::Visible,
        }
    }
}

fn resolve_file_target(
    tasks: Populated<
        (Entity, &PageOpenTask, Has<PageRestore>),
        (
            Without<PageOpenHandled>,
            Without<PageOpenError>,
            Without<ResolvedFileOpen>,
        ),
    >,
    stacks: Query<(
        &PageNavigation,
        Option<&ArchivedEditorState>,
        Option<&WorkspaceKind>,
        Has<PageRestore>,
    )>,
    workspace: TabContext,
    visits: Query<(&PageMetadata, &LastVisitedAt), (With<Url>, Without<FileView>)>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    mut record_writer: MessageWriter<RecordVisitRequest>,
    mut commands: Commands,
) {
    let knowledge_root = Paths::from(()).config.join("knowledge");
    let knowledge_url = KNOWLEDGE_PAGE_URL.trim_end_matches('/');
    for (entity, task, restoring) in &tasks {
        let Ok((nav, restored, persisted, stack_restoring)) = stacks.get(task.stack) else {
            continue;
        };
        if nav.0 != task.id {
            continue;
        }
        let knowledge_landing = (task.url.trim_end_matches('/') == knowledge_url)
            .then(|| Option::<PathBuf>::from(KnowledgeLanding(&knowledge_root, visits.iter())))
            .flatten();
        let landing = CodeLanding::from(task.url.as_str());
        let file_landing = landing
            .is_root
            .then(|| workspace.directory(task.stack))
            .flatten()
            .map(|dir| PathBuf::from(CodeDirectory(&dir)));
        let Ok(target) = FilePageTarget::try_from((
            task.url.as_str(),
            projects
                .single()
                .map_err(ProjectsRootError::from)
                .and_then(<&Path>::try_from)
                .map_err(|e| e.to_string()),
            knowledge_root.as_path(),
            knowledge_landing.as_deref(),
            file_landing.as_deref(),
        )) else {
            continue;
        };
        let Some(resolved_path) = target.path else {
            commands.entity(entity).insert(PageOpenError {
                message: target.error,
            });
            continue;
        };
        let path = if landing.requested {
            resolved_path
        } else {
            restored
                .map(|s| PathBuf::from(&s.active))
                .unwrap_or(resolved_path)
        };
        let workspace_kind = if task.url.trim_end_matches('/') == knowledge_url {
            WorkspaceKind::Knowledge
        } else if restoring || stack_restoring {
            persisted.copied().unwrap_or_else(|| {
                let root = PathIdentity::from(&knowledge_root);
                let resolved = PathIdentity::from(&path);
                if resolved.as_path().starts_with(root.as_path()) {
                    WorkspaceKind::Knowledge
                } else {
                    WorkspaceKind::Editor
                }
            })
        } else {
            WorkspaceKind::Editor
        };
        let page_url =
            ResolvedPageUrl::from((task.url.as_str(), restored.is_some(), path.as_path())).0;
        commands.entity(task.stack).insert(workspace_kind);
        if !path.is_dir() {
            let title = FileViewPath(&path).to_string();
            record_writer.write(RecordVisitRequest {
                url: page_url.clone(),
                title,
            });
        }
        let mut task_entity = commands.entity(entity);
        task_entity.insert(ResolvedFileOpen {
            path,
            workspace: workspace_kind,
            page_url,
        });
        if let Ok(pending) = PendingGoto::try_from(task.url.as_str()) {
            task_entity.insert(pending);
        }
    }
}

fn open_resolved_file(
    tasks: Populated<
        (
            Entity,
            &PageOpenTask,
            &ResolvedFileOpen,
            Option<&PendingGoto>,
        ),
        (Without<PageOpenHandled>, Without<PageOpenError>),
    >,
    stacks: Query<(Option<&Children>, Option<&Current>, Has<Transition>)>,
    mut views: Query<(
        &FileView,
        &mut PageMetadata,
        Option<&WorkspaceKind>,
        Has<SurfaceBlocked>,
        Has<SurfaceHandoff>,
        Has<PageTransition>,
    )>,
    time: Res<Time>,
    mut renderers: RendererPool,
    mut commands: Commands,
) {
    for (entity, task, resolved, pending) in &tasks {
        let reusable = stacks
            .get(task.stack)
            .ok()
            .filter(|(_, _, transitioning)| !*transitioning)
            .and_then(|(children, current, _)| {
                let settled = |view_entity| {
                    views
                        .get(view_entity)
                        .is_ok_and(|(_, _, _, b, h, t)| !b && !h && !t)
                };
                if let Some(current) = current {
                    return current.surface.filter(|s| settled(*s));
                }
                let mut candidates = children?.iter().filter(|e| settled(*e));
                let first = candidates.next()?;
                candidates.next().is_none().then_some(first)
            });
        let view = if let Some(view) = reusable {
            if let Ok((file_view, mut metadata, current_workspace, _, _, _)) = views.get_mut(view) {
                if current_workspace.copied() != Some(resolved.workspace) {
                    commands.entity(view).insert(resolved.workspace);
                }
                if file_view.path != resolved.path {
                    let page_url = resolved
                        .page_url
                        .starts_with("vmux://")
                        .then(|| resolved.page_url.clone());
                    commands.trigger(FileNavigateRequest {
                        entity: view,
                        path: resolved.path.clone(),
                        top_line: 0,
                        page_url,
                    });
                } else if resolved.page_url.starts_with("vmux://") {
                    metadata.title.clone_from(&resolved.page_url);
                    metadata.url.clone_from(&resolved.page_url);
                    metadata.icon = vmux_api::PageIcon::None;
                }
            }
            view
        } else {
            let previous = stacks
                .get(task.stack)
                .ok()
                .and_then(|(children, _, _)| children)
                .map(|c| c.iter().collect::<Vec<_>>())
                .unwrap_or_default();
            for &surface in &previous {
                commands.entity(surface).try_insert(SurfaceBlocked);
            }
            let renderer = (resolved.workspace == WorkspaceKind::Editor)
                .then(|| renderers.take("file://", entity))
                .flatten();
            let bundle = (
                FileViewBundle::from((
                    resolved.workspace,
                    resolved.page_url.as_str(),
                    resolved.path.clone(),
                )),
                ChildOf(task.stack),
            );
            let view = match renderer {
                Some(view) => {
                    commands.entity(view).insert(bundle);
                    view
                }
                None => commands.spawn(bundle).id(),
            };
            let handoff = SurfaceHandoff::from((previous, task.id, 0, time.elapsed()));
            commands.entity(view).insert((handoff, Visibility::Hidden));
            view
        };
        commands.queue(RestoreEditors {
            stack: task.stack,
            view,
        });
        if let Some(&pending) = pending {
            commands.entity(view).insert(pending);
        }
        commands
            .entity(entity)
            .remove::<(ResolvedFileOpen, PendingGoto)>()
            .insert(PageOpenHandled);
    }
}

#[derive(Clone, Copy)]
struct CodeLanding {
    is_root: bool,
    requested: bool,
}

impl From<&str> for CodeLanding {
    fn from(url: &str) -> Self {
        Self {
            is_root: vmux_path::NavigationAnalysis::from(vmux_path::NavigationText(url))
                .native_root
                == Some("file://"),
            requested: url::Url::parse(url).is_ok_and(|parsed| {
                parsed
                    .query_pairs()
                    .any(|(key, value)| key == "vmux-entry" && value == "1")
            }),
        }
    }
}

#[derive(Clone, Copy)]
struct CodeDirectory<'a>(&'a Path);

impl From<CodeDirectory<'_>> for PathBuf {
    fn from(directory: CodeDirectory<'_>) -> Self {
        for entry in [
            "README.md",
            "readme.md",
            "README.mdx",
            "readme.mdx",
            "README.rst",
            "README.txt",
            "README",
            "src/main.rs",
            "src/lib.rs",
            "src/main.tsx",
            "src/main.ts",
            "src/index.tsx",
            "src/index.ts",
            "src/index.js",
            "main.py",
            "main.go",
            "index.html",
        ] {
            let path = directory.0.join(entry);
            if path.is_file() {
                return path;
            }
        }
        directory.0.to_path_buf()
    }
}

struct KnowledgeLanding<'a, I>(&'a Path, I);

impl<'a, I> From<KnowledgeLanding<'a, I>> for Option<PathBuf>
where
    I: Iterator<Item = (&'a PageMetadata, &'a LastVisitedAt)>,
{
    fn from(landing: KnowledgeLanding<'a, I>) -> Self {
        let is_note = |path: &Path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| matches!(extension, "md" | "markdown" | "mdx"))
        };
        let mut recent = None;
        for (metadata, visited) in landing.1 {
            let Some(path) = vmux_path::FileUrl::try_from(&metadata.url)
                .and_then(PathBuf::try_from)
                .ok()
            else {
                continue;
            };
            if !path.starts_with(landing.0) || !path.is_file() || !is_note(&path) {
                continue;
            }
            if recent
                .as_ref()
                .is_none_or(|(_, timestamp)| visited.0 > *timestamp)
            {
                recent = Some((path, visited.0));
            }
        }
        if let Some((path, _)) = recent {
            return Some(path);
        }
        let welcome = landing.0.join("welcome.md");
        if welcome.is_file() {
            return Some(welcome);
        }
        FileWalkMatch::try_from((
            FileWalkConfig {
                include_dirs: false,
                max_entries: None,
                ..FileWalkConfig::default()
            },
            landing.0,
            |path: &Path, is_dir: bool| !is_dir && is_note(path),
        ))
        .ok()
        .map(|found| found.0)
    }
}
