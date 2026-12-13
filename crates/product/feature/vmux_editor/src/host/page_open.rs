use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_cef::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Children, Commands, Has, MessageWriter, Query, Res, With};
use bevy_math::Vec2;
use bevy_time::prelude::Time;
use bevy_transform::components::Transform;
use std::option::Option;
use vmux_ecs::page_open::{PageOpenError, PageOpenHandled, PageOpenSet, PageOpenTask};
use vmux_ecs::profile::Projects;
use vmux_ecs::store::PageRestore;
use vmux_ecs::{LastVisitedAt, PageMetadata, PageNavigation, Url};
use vmux_flex::prelude::*;
use vmux_layout::Browser;

use crate::project::ProjectRoute;

use super::editor::{FileNavigateRequest, FileView};
use super::explorer::ExplorerState;
use super::navigation::PendingGoto;
use super::project_store::{Registrations, StoreSet};
use super::viewport::FileViewport;
use target::FilePageTarget;

mod bootstrap;
mod target;
#[cfg(test)]
mod tests;

pub(super) struct PageOpenPlugin;

impl Plugin for PageOpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<vmux_ecs::event::RecordVisitRequest>()
            .add_plugins(bootstrap::BootstrapPlugin)
            .add_systems(
                Update,
                handle_file
                    .in_set(PageOpenSet::HandleKnownPages)
                    .after(StoreSet::Load)
                    .after(vmux_layout::warm_page::PrewarmPageOpenSet),
            );
    }
}

type PendingPageOpen = (Without<PageOpenHandled>, Without<PageOpenError>);

type RecentVisits<'w, 's> =
    Query<'w, 's, (&'static PageMetadata, &'static LastVisitedAt), (With<Url>, Without<FileView>)>;

type ExistingViews<'w, 's> = Query<
    'w,
    's,
    (
        &'static FileView,
        &'static mut PageMetadata,
        Option<&'static vmux_ecs::WorkspaceKind>,
        Has<vmux_layout::hosted_page::SurfaceBlocked>,
        Has<vmux_layout::hosted_page::SurfaceHandoff>,
        Has<vmux_ecs::PageTransition>,
    ),
>;

#[derive(bevy_ecs::system::SystemParam)]
struct FileOpenContext<'w, 's> {
    restored: Query<'w, 's, &'static super::explorer::ArchivedEditorState>,
    workspace: vmux_layout::page_context::Context<'w, 's>,
    navigations: Query<'w, 's, &'static PageNavigation>,
    children: Query<'w, 's, &'static Children>,
    currents: Query<'w, 's, &'static vmux_layout::page_slot::Current>,
    transitions: Query<'w, 's, (), With<vmux_layout::page_slot::Transition>>,
    views: ExistingViews<'w, 's>,
    stack_workspaces: Query<'w, 's, (Option<&'static vmux_ecs::WorkspaceKind>, Has<PageRestore>)>,
    visits: RecentVisits<'w, 's>,
    projects: Projects<'w, 's>,
    registrations: Registrations<'w, 's>,
    commands: Commands<'w, 's>,
    record_writer: MessageWriter<'w, vmux_ecs::event::RecordVisitRequest>,
}

impl FileOpenContext<'_, '_> {
    fn code_directory(&self, stack: Entity) -> Option<PathBuf> {
        self.workspace.directory(stack)
    }

    fn reusable_view(&self, stack: Entity) -> Option<Entity> {
        let stack = (!self.transitions.contains(stack)).then_some(stack)?;
        if let Ok(c) = self.currents.get(stack) {
            return vmux_layout::page_slot::CurrentOps(c)
                .surface()
                .filter(|s| self.settled_view(*s));
        }
        let children = self.children.get(stack).ok()?;
        let mut reusable = children.iter().filter(|child| self.settled_view(*child));
        let view = reusable.next()?;
        reusable.next().is_none().then_some(view)
    }

    fn settled_view(&self, entity: Entity) -> bool {
        self.views
            .get(entity)
            .is_ok_and(|(_, _, _, blocked, handoff, transition)| {
                !blocked && !handoff && !transition
            })
    }
    fn path(&self, task: &PageOpenTask, knowledge_root: &Path) -> Option<Result<PathBuf, String>> {
        let knowledge_landing = if task.url.trim_end_matches('/')
            == vmux_knowledge::KnowledgePlugin::url().trim_end_matches('/')
        {
            KnowledgeLanding::select(knowledge_root, self.visits.iter())
        } else {
            None
        };
        let restored_path = self
            .restored
            .get(task.stack)
            .ok()
            .map(|state| PathBuf::from(&state.active));
        let file_landing = if CodeLanding::is_root(&task.url) {
            self.code_directory(task.stack)
                .map(|directory| CodeLanding::select(&directory))
        } else {
            None
        };
        let project = if ProjectRoute::is_page(&task.url) {
            match self.projects.path() {
                Ok(root) => {
                    if matches!(self.registrations.ready(root), Ok(false)) {
                        return None;
                    }
                    self.registrations.resolve(&task.url, root)
                }
                Err(error) => Some(Err(error)),
            }
        } else {
            None
        };
        let target = if let Some(project) = project {
            Some(match project {
                Ok(path) => FilePageTarget {
                    path: Some(path),
                    error: String::new(),
                },
                Err(error) => FilePageTarget { path: None, error },
            })
        } else {
            FilePageTarget::resolve(
                &task.url,
                self.projects.path(),
                knowledge_root,
                knowledge_landing.as_deref(),
                file_landing.as_deref(),
            )
        };
        let target = target?;
        let Some(path) = target.path else {
            return Some(Err(target.error));
        };
        let path = if CodeLanding::requested(&task.url) {
            path
        } else {
            restored_path.unwrap_or(path)
        };
        Some(Ok(path))
    }

    fn presentation(
        &self,
        task: &PageOpenTask,
        restoring: bool,
        path: &Path,
        knowledge_root: &Path,
    ) -> (vmux_ecs::WorkspaceKind, String) {
        let (persisted_workspace, stack_restoring) = self
            .stack_workspaces
            .get(task.stack)
            .unwrap_or((None, false));
        let workspace = if task.url.trim_end_matches('/')
            == vmux_knowledge::KnowledgePlugin::url().trim_end_matches('/')
        {
            vmux_ecs::WorkspaceKind::Knowledge
        } else if restoring || stack_restoring {
            persisted_workspace.copied().unwrap_or_else(|| {
                let knowledge_root = vmux_path::PathIdentity::resolve(knowledge_root);
                let path = vmux_path::PathIdentity::resolve(path);
                if path.as_path().starts_with(knowledge_root.as_path()) {
                    vmux_ecs::WorkspaceKind::Knowledge
                } else {
                    vmux_ecs::WorkspaceKind::Editor
                }
            })
        } else {
            vmux_ecs::WorkspaceKind::Editor
        };
        let page_url = PageOpenUrl(&task.url).resolve(self.restored.contains(task.stack), path);
        (workspace, page_url)
    }
}

struct PageOpenUrl<'a>(&'a str);

impl PageOpenUrl<'_> {
    fn resolve(&self, restored: bool, path: &Path) -> String {
        let (clean, fragment) = match self.0.split_once('#') {
            Some((base, frag)) if !frag.is_empty() => (base, Some(frag)),
            Some((base, _)) => (base, None),
            None => (self.0, None),
        };
        let knowledge = vmux_knowledge::KnowledgePlugin::url().trim_end_matches('/');
        if CodeLanding::is_root(clean) || restored || clean.trim_end_matches('/') == knowledge {
            crate::host::editor::FileViewOps(&FileView {
                path: path.to_path_buf(),
            })
            .url()
        } else if let Some(fragment) = fragment
            && url::Url::parse(clean)
                .is_ok_and(|url| url.scheme() == "vmux" && url.host_str() == Some("pdf"))
        {
            format!("{clean}#{fragment}")
        } else {
            clean.to_string()
        }
    }
}

#[derive(Clone, Copy)]
struct FileViewBundle(vmux_ecs::WorkspaceKind);

impl FileViewBundle {
    fn build(self, url: &str, path: PathBuf) -> impl Bundle {
        let file = FileView { path };
        let icon = crate::host::editor::FileViewOps(&file).page_icon();
        let title = if url.starts_with("vmux://") {
            url.to_string()
        } else {
            crate::host::editor::FileViewOps(&file).page_title()
        };
        (
            (
                file,
                self.0,
                FileViewport {
                    top_row: 0,
                    rows: 0,
                    wrap_columns: 0,
                    word_wrap: vmux_api::editor::WordWrap::default(),
                    word_wrap_column: 80,
                    scroll_revision: 0,
                },
                ExplorerState::default(),
                Browser,
                WebviewWindowed,
                WebviewWindowedNativeFocus,
                WebviewOpaqueWindowedBackground,
                PageMetadata {
                    title,
                    url: url.to_string(),
                    icon,
                    bg_color: None,
                },
                vmux_ecs::page::HostsPage,
                vmux_ecs::page::BindsEditingChords,
                vmux_ecs::page::HostHistory::default(),
            ),
            (
                WebviewSize(Vec2::new(1280.0, 720.0)),
                Transform::default(),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    right: Val::Px(0.0),
                    top: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    ..Default::default()
                },
                Visibility::Visible,
            ),
        )
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct FileViewPreparer<'w> {
    time: Res<'w, Time>,
}

impl FileViewPreparer<'_> {
    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &self,
        context: &mut FileOpenContext,
        renderers: &mut vmux_layout::warm_page::RendererPool,
        entity: Entity,
        task: &PageOpenTask,
        path: PathBuf,
        workspace: vmux_ecs::WorkspaceKind,
        page_url: &str,
    ) -> Entity {
        if let Some(view) = context.reusable_view(task.stack) {
            if let Ok((file_view, mut metadata, current_workspace, _, _, _)) =
                context.views.get_mut(view)
            {
                if current_workspace.copied() != Some(workspace) {
                    context.commands.entity(view).insert(workspace);
                }
                if file_view.path != path {
                    let request = FileNavigateRequest::new(view, path, 0);
                    let request = if page_url.starts_with("vmux://") {
                        request.with_page_url(page_url.to_string())
                    } else {
                        request
                    };
                    context.commands.trigger(request);
                } else if page_url.starts_with("vmux://") {
                    metadata.title = page_url.to_string();
                    metadata.url = page_url.to_string();
                    metadata.icon = vmux_api::PageIcon::None;
                }
            }
            return view;
        }
        let previous = context
            .children
            .get(task.stack)
            .map(|c| c.iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for surface in &previous {
            context
                .commands
                .entity(*surface)
                .try_insert(vmux_layout::hosted_page::SurfaceBlocked);
        }
        let renderer = (workspace == vmux_ecs::WorkspaceKind::Editor)
            .then(|| renderers.take("file://", entity))
            .flatten();
        let bundle = (
            FileViewBundle(workspace).build(page_url, path),
            ChildOf(task.stack),
        );
        let view = match renderer {
            Some(view) => {
                context.commands.entity(view).insert(bundle);
                view
            }
            None => context.commands.spawn(bundle).id(),
        };
        context.commands.entity(view).insert((
            vmux_layout::hosted_page::SurfaceHandoff::new(
                previous,
                task.id,
                0,
                self.time.elapsed(),
            ),
            Visibility::Hidden,
        ));
        view
    }
}

fn handle_file(
    tasks: Query<(Entity, &PageOpenTask, Has<PageRestore>), PendingPageOpen>,
    mut context: FileOpenContext,
    preparer: FileViewPreparer,
    mut renderers: vmux_layout::warm_page::RendererPool,
) {
    for (entity, task, restoring) in &tasks {
        if !context
            .navigations
            .get(task.stack)
            .is_ok_and(|navigation| vmux_ecs::PageNavigationOps(*navigation).matches(task.id))
        {
            continue;
        }
        let knowledge_root = vmux_knowledge::KnowledgeVault::user().root;
        let Some(path) = context.path(task, &knowledge_root) else {
            continue;
        };
        let path = match path {
            Ok(path) => path,
            Err(message) => {
                context
                    .commands
                    .entity(entity)
                    .insert(PageOpenError { message });
                continue;
            }
        };
        let (workspace, page_url) = context.presentation(task, restoring, &path, &knowledge_root);
        context.commands.entity(task.stack).insert(workspace);
        if !path.is_dir() {
            let title =
                crate::host::editor::FileViewOps(&FileView { path: path.clone() }).page_title();
            context
                .record_writer
                .write(vmux_ecs::event::RecordVisitRequest {
                    url: page_url.clone(),
                    title,
                });
        }
        let pending = PendingGoto::from_url(&task.url);
        let view = preparer.prepare(
            &mut context,
            &mut renderers,
            entity,
            task,
            path,
            workspace,
            &page_url,
        );
        let restored_stack = task.stack;
        context.commands.queue(super::explorer::RestoreEditors {
            stack: restored_stack,
            view,
        });
        if let Some(pending) = pending {
            context.commands.entity(view).insert(pending);
        }
        context.commands.entity(entity).insert(PageOpenHandled);
    }
}

struct CodeLanding;

impl CodeLanding {
    fn is_root(value: &str) -> bool {
        vmux_path::NavigationText::new(value).native_root() == Some("file://")
    }

    fn requested(value: &str) -> bool {
        url::Url::parse(value).is_ok_and(|url| {
            url.query_pairs()
                .any(|(key, value)| key == "vmux-entry" && value == "1")
        })
    }

    fn select(directory: &Path) -> PathBuf {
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
            let path = directory.join(entry);
            if path.is_file() {
                return path;
            }
        }
        directory.to_path_buf()
    }
}

struct KnowledgeLanding;

impl KnowledgeLanding {
    fn select<'a>(
        root: &Path,
        visits: impl Iterator<Item = (&'a PageMetadata, &'a LastVisitedAt)>,
    ) -> Option<PathBuf> {
        let mut recent = None;
        for (metadata, visited) in visits {
            let Some(path) = vmux_path::FileUrl::parse(&metadata.url).and_then(|url| url.path())
            else {
                continue;
            };
            if !path.starts_with(root) || !path.is_file() || !Self::is_note(&path) {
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
        let welcome = root.join("welcome.md");
        if welcome.is_file() {
            return Some(welcome);
        }
        ignore::WalkBuilder::new(root)
            .hidden(true)
            .build()
            .filter_map(Result::ok)
            .map(|entry| entry.into_path())
            .find(|path| path.is_file() && Self::is_note(path))
    }

    fn is_note(path: &Path) -> bool {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| matches!(extension, "md" | "markdown" | "mdx"))
    }
}
