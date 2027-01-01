use std::collections::HashSet;
use std::io::{self, Read};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, MessageReader,
    Populated, Query, With, Without,
};
use bevy_ecs::schedule::ApplyDeferred;
use tracing::warn;
use vmux_ecs::watch::{FileWatch, FileWatchBatch, FileWatchPlugin, FileWatchSet, WatchTargetFile};
use vmux_ecs::{FilePath, UiIpcReady};

use crate::host::{HostedPage, PageScriptRequest};
use crate::storage::{LinkMetadata, RegularReadFile};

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

struct StylesheetSwapScript(String);

impl TryFrom<(&str, &str)> for StylesheetSwapScript {
    type Error = serde_json::Error;

    fn try_from((stylesheet_id, css): (&str, &str)) -> Result<Self, Self::Error> {
        let id_json = serde_json::to_string(stylesheet_id)?;
        let css_json = serde_json::to_string(css)?;
        let (prefix, suffix) = SWAP_TEMPLATE
            .split_once("(__VMUX_HOT_RELOAD_ID__, __VMUX_HOT_RELOAD_CSS__)")
            .expect("hot_reload.js placeholder");
        Ok(Self(format!("{prefix}({id_json}, {css_json}){suffix}")))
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

fn attach_watchers(
    pending: Populated<(Entity, &FilePath), (With<HotReloadStylesheet>, Without<AttachedWatch>)>,
    mut commands: Commands,
) {
    for (entity, path) in &pending {
        let Some(directory) = path
            .as_ref()
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        else {
            continue;
        };
        commands.spawn((
            FileWatch::non_recursive(directory),
            WatchTargetFile::from(path.as_ref()),
            ChildOf(entity),
        ));
        commands.entity(entity).try_insert(AttachedWatch);
    }
}

fn apply_changes(
    mut batches: MessageReader<FileWatchBatch>,
    watchers: Query<&ChildOf, With<FileWatch>>,
    ready_pages: Query<(), (With<HostedPage>, With<UiIpcReady>)>,
    mut sheets: Query<(&ChildOf, &FilePath, &mut HotReloadStylesheet)>,
    mut commands: Commands,
) {
    let mut dirty_sheets = HashSet::new();
    for batch in batches.read() {
        if let Ok(parent) = watchers.get(batch.watcher) {
            dirty_sheets.insert(parent.parent());
        }
    }
    if dirty_sheets.is_empty() {
        return;
    }
    for sheet_entity in dirty_sheets {
        let Ok((parent, path, mut sheet)) = sheets.get_mut(sheet_entity) else {
            continue;
        };
        let page = parent.parent();
        if !ready_pages.contains(page) {
            continue;
        }
        let target_path = path.as_ref();
        let read_result: io::Result<String> = (|| {
            let meta = LinkMetadata::try_from(target_path)?.0;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "stylesheet must be a regular file",
                ));
            }
            if meta.len() > MAX_STYLESHEET_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "stylesheet exceeds size limit",
                ));
            }
            let file = RegularReadFile::try_from(target_path)?.0;
            let opened = file.metadata()?;
            if !opened.file_type().is_file() || opened.len() > MAX_STYLESHEET_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "stylesheet must be a regular file within size limit",
                ));
            }
            let mut bytes = Vec::with_capacity(opened.len() as usize);
            file.take(MAX_STYLESHEET_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_STYLESHEET_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "stylesheet exceeds size limit",
                ));
            }
            String::from_utf8(bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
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
        let Ok(StylesheetSwapScript(script)) =
            StylesheetSwapScript::try_from((sheet.stylesheet_id.as_str(), css.as_str()))
        else {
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
    use std::fs;
    use std::time::Duration;

    use super::*;

    use bevy_ecs::prelude::{On, ResMut, Resource, children};
    use dioxus::prelude::*;

    use crate::Page;
    use crate::host::{HostedPagePlugin, PageHostMode, PageLifecycle};
    use vmux_test::{Driver, TempDir, TestCorePlugins};

    #[component]
    fn StyledView() -> Element {
        rsx! { div { "styled" } }
    }

    static STYLED_PAGE: Page = Page {
        url: "app://styled/",
        component: StyledView,
        title: "Styled",
        ..Page::DEFAULT
    };

    #[derive(Resource, Default)]
    struct ReloadCount(u64);

    fn count_reloads(trigger: On<StylesheetReloaded>, mut count: ResMut<ReloadCount>) {
        count.0 = trigger.event().reload_count;
    }

    #[test]
    fn editing_watched_stylesheet_evaluates_hot_reload_script_and_emits_event() {
        let dir = TempDir::new("vmux-page-hot-reload").unwrap();
        let css_path = dir.write_file("theme.css", "body{color:white;}").unwrap();

        let mut app = App::new();
        app.add_plugins((
            TestCorePlugins,
            vmux_flex::FlexPlugin,
            FileWatchPlugin,
            HostedPagePlugin {
                mode: PageHostMode::Headless,
                ..Default::default()
            },
            HotReloadPlugin,
        ))
        .init_resource::<ReloadCount>()
        .add_observer(count_reloads);
        let page = app
            .world_mut()
            .spawn((
                HostedPage::from(&STYLED_PAGE),
                children![(
                    HotReloadStylesheet::from("theme"),
                    FilePath::from(css_path.as_path()),
                )],
            ))
            .id();
        app.update();

        fs::write(&css_path, "body{color:lime;}").unwrap();
        Driver(&mut app)
            .drive_until(Duration::from_secs(5), |world| {
                world.resource::<ReloadCount>().0 > 0
            })
            .unwrap();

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
        let script = StylesheetSwapScript::try_from(("__VMUX_HOT_RELOAD_CSS__", "body{color:red}"))
            .unwrap()
            .0;
        assert!(script.contains("(\"__VMUX_HOT_RELOAD_CSS__\", \"body{color:red}\")"));
        assert_eq!(script.matches("body{color:red}").count(), 1);
    }
}
