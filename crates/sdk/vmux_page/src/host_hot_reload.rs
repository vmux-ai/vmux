use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, MessageReader, Query,
    With, Without,
};
use bevy_ecs::schedule::ApplyDeferred;
use tracing::warn;
use vmux_ecs::watch::{FileWatch, FileWatchEvent, FileWatchPlugin, FileWatchSet};
use vmux_ecs::{FilePath, FilePathOps, UiIpcReady};

use crate::host::{HostedPage, PageScriptRequest};
#[cfg(native_webview)]
use crate::platform::{Host, PagePlatform};

const MAX_STYLESHEET_BYTES: u64 = 16 * 1024 * 1024;
const SWAP_TEMPLATE: &str = include_str!("hot_reload.js");

pub struct HotReloadPlugin;

impl Plugin for HotReloadPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (attach_watchers, ApplyDeferred)
                .chain()
                .before(FileWatchSet::Reconcile),
        )
        .add_systems(Update, apply_changes.after(FileWatchSet::Reconcile));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<FileWatchPlugin>(),
            "HotReloadPlugin requires FileWatchPlugin"
        );
    }
}

#[derive(Component, Clone, Debug)]
pub struct HotReloadStylesheet {
    pub stylesheet_id: String,
    pub reload_count: u64,
}

impl<S: Into<String>> From<S> for HotReloadStylesheet {
    fn from(stylesheet_id: S) -> Self {
        Self {
            stylesheet_id: stylesheet_id.into(),
            reload_count: 0,
        }
    }
}

fn swap_script(stylesheet_id: &str, css: &str) -> Result<String, serde_json::Error> {
    let id_json = serde_json::to_string(stylesheet_id)?;
    let css_json = serde_json::to_string(css)?;
    let (prefix, suffix) = SWAP_TEMPLATE
        .split_once("(__VMUX_HOT_RELOAD_ID__, __VMUX_HOT_RELOAD_CSS__)")
        .expect("hot_reload.js placeholder");
    Ok(format!("{prefix}({id_json}, {css_json}){suffix}"))
}

struct StylesheetFileIo<'a>(&'a FilePath);

impl<'a> StylesheetFileIo<'a> {
    fn watch_directory(self) -> Option<&'a Path> {
        FilePathOps(self.0)
            .as_path()
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
    }

    fn matches(self, candidate: &Path) -> bool {
        let target = FilePathOps(self.0).as_path();
        if candidate == target {
            return true;
        }
        matches!(
            (target.canonicalize(), candidate.canonicalize()),
            (Ok(left), Ok(right)) if left == right
        )
    }
}

#[derive(Component)]
struct AttachedWatch;

#[derive(EntityEvent, Clone, Debug)]
pub struct StylesheetReloaded {
    #[event_target]
    pub page: Entity,
    pub stylesheet_id: String,
    pub reload_count: u64,
}

type PendingWatchQuery<'w, 's> =
    Query<'w, 's, (Entity, &'static FilePath), (With<HotReloadStylesheet>, Without<AttachedWatch>)>;

type TrackedStylesheetsQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChildOf,
        &'static FilePath,
        &'static mut HotReloadStylesheet,
    ),
>;

fn attach_watchers(pending: PendingWatchQuery, mut commands: Commands) {
    for (entity, path) in &pending {
        let Some(directory) = StylesheetFileIo(path).watch_directory() else {
            continue;
        };
        commands.spawn((FileWatch::non_recursive(directory), ChildOf(entity)));
        commands.entity(entity).try_insert(AttachedWatch);
    }
}

fn apply_changes(
    mut events: MessageReader<FileWatchEvent>,
    ready_pages: Query<(), (With<HostedPage>, With<UiIpcReady>)>,
    mut sheets: TrackedStylesheetsQuery,
    mut commands: Commands,
) {
    let mut changed_paths = Vec::new();
    for event in events.read() {
        changed_paths.extend(event.paths.iter().cloned());
    }
    if changed_paths.is_empty() {
        return;
    }
    for (parent, path, mut sheet) in &mut sheets {
        let page = parent.parent();
        if !ready_pages.contains(page) {
            continue;
        }
        if !changed_paths
            .iter()
            .any(|candidate| StylesheetFileIo(path).matches(candidate))
        {
            continue;
        }
        let target_path = FilePathOps(path).as_path();
        let read_result: Result<String, std::io::Error> = (|| {
            let meta = fs::symlink_metadata(target_path)?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "stylesheet must be a regular file",
                ));
            }
            if meta.len() > MAX_STYLESHEET_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "stylesheet exceeds size limit",
                ));
            }
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(native_webview)]
            Host::apply_regular_read_flags(&mut options);
            let file = options.open(target_path)?;
            let opened = file.metadata()?;
            if !opened.file_type().is_file() || opened.len() > MAX_STYLESHEET_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "stylesheet must be a regular file within size limit",
                ));
            }
            let mut bytes = Vec::with_capacity(opened.len() as usize);
            file.take(MAX_STYLESHEET_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_STYLESHEET_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "stylesheet exceeds size limit",
                ));
            }
            String::from_utf8(bytes)
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
        })();
        let css = match read_result {
            Ok(css) => css,
            Err(error) => {
                warn!(
                    "vmux_page: skipping hot reload for {}: {error}",
                    target_path.display()
                );
                continue;
            }
        };
        let Ok(script) = swap_script(&sheet.stylesheet_id, &css) else {
            continue;
        };
        sheet.reload_count = sheet.reload_count.saturating_add(1);
        commands.trigger(PageScriptRequest { page, script });
        commands.trigger(StylesheetReloaded {
            page,
            stylesheet_id: sheet.stylesheet_id.clone(),
            reload_count: sheet.reload_count,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    use bevy_ecs::prelude::{On, ResMut, Resource};
    use dioxus::prelude::*;

    use crate::Page;
    use crate::host::{PageHostPlugin, PageLifecycle};

    #[component]
    fn StyledView() -> Element {
        rsx! { div { "styled" } }
    }

    static STYLED_PAGE: Page = Page::pane("app://styled/", StyledView).titled("Styled");

    #[derive(Resource, Default)]
    struct ReloadCount(u64);

    fn count_reloads(trigger: On<StylesheetReloaded>, mut count: ResMut<ReloadCount>) {
        count.0 = trigger.event().reload_count;
    }

    #[test]
    fn editing_watched_stylesheet_evaluates_hot_reload_script_and_emits_event() {
        let dir = tempfile::tempdir().unwrap();
        let css_path = dir.path().join("theme.css");
        std::fs::write(&css_path, "body{color:white;}").unwrap();

        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            vmux_flex::FlexPlugin,
            FileWatchPlugin,
            PageHostPlugin::headless(),
            HotReloadPlugin,
        ))
        .init_resource::<ReloadCount>()
        .add_observer(count_reloads);
        let page = app.world_mut().spawn(HostedPage::new(&STYLED_PAGE)).id();
        app.world_mut().spawn((
            HotReloadStylesheet::from("theme"),
            FilePath::from(css_path.as_path()),
            ChildOf(page),
        ));
        app.update();

        std::fs::write(&css_path, "body{color:lime;}").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.world().resource::<ReloadCount>().0 == 0 {
            app.update();
            assert!(Instant::now() < deadline, "hot reload timed out");
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(app.world().resource::<ReloadCount>().0, 1);
        assert_eq!(
            app.world()
                .get::<PageLifecycle>(page)
                .unwrap()
                .scripts_evaluated,
            1
        );
    }

    #[test]
    fn swap_script_does_not_substitute_placeholder_inside_stylesheet_id() {
        let script = swap_script("__VMUX_HOT_RELOAD_CSS__", "body{color:red}").unwrap();
        assert!(script.contains("(\"__VMUX_HOT_RELOAD_CSS__\", \"body{color:red}\")"));
        assert_eq!(script.matches("body{color:red}").count(), 1);
    }
}
