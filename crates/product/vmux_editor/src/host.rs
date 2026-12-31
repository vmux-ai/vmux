use bevy_app::prelude::*;
use vmux_contract::event::FileUiState;
use vmux_ecs::host_spawn::{HostSpawnRoute, HostSpawnRouteKind};
use vmux_ecs::page::{HostedPage, PageManifestPlugin};
use vmux_manifest::settings::SettingsSectionPlugin;

pub use crate::tool::FileToolPlugin;
pub use editor::FileView;
pub use lsp::LspPlugin;
pub use status::FileViewModeRequest;
pub use vmux_contract::event::GlobalSearchRequest;

#[vmux_page::page]
pub struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins((crate::ui::FilePage::plugin(), crate::ui::PdfPage::plugin()));
        app.add_plugins((
            SettingsSectionPlugin::<crate::EditorSettings>::default(),
            FileToolPlugin,
            LspPlugin,
            app_key::KeyPlugin,
            editor_commands::EditorCommandsPlugin,
            search::SearchPlugin,
            directory::DirectoryPlugin,
            command_bar::CommandBarPlugin,
        ))
        .add_message::<FileViewModeRequest>()
        .add_message::<GlobalSearchRequest>()
        .add_plugins(panel::PanelPlugin)
        .add_plugins((
            page_open::PageOpenPlugin,
            file_lifecycle::FileLifecyclePlugin,
            fold_store::FoldStorePlugin,
            workspace_edit::WorkspaceEditPlugin,
            feedback::FeedbackPlugin,
            status::StatusPlugin,
            address::AddressPlugin,
            viewport::ViewportPlugin,
            media::MediaPlugin,
            note::NotePlugin,
            editing::EditorPlugin,
            language::LanguagePlugin,
            shape::ShapePlugin,
            encoding::EncodingPlugin,
        ))
        .add_plugins((
            config_form::ConfigFormPlugin,
            navigation::NavigationPlugin,
            history::HistoryPlugin,
            explorer::ExplorerPlugin,
            knowledge_board::KnowledgeBoardPlugin,
            markdown_diff::MarkdownDiffPlugin,
            vmux_ecs::UiStatePlugin::<FileUiState>::default(),
            vmux_ecs::UiStatePlugin::<crate::event::ExplorerSearchPaginationUiState>::default(),
        ))
        .add_plugins((
            PageManifestPlugin::new(Self::manifest()).route(HostSpawnRoute {
                kind: HostSpawnRouteKind::Scheme,
                target: "file",
            }),
            PageManifestPlugin::new(PdfPage::manifest()).hosted(HostedPage::subtree(
                PdfPage::url(),
                PdfPage::manifest().title,
            )),
        ));
    }
}

#[vmux_page::page(page = "pdf")]
struct PdfPage;

pub mod edit;
pub mod encoding;
pub mod fold;
pub(crate) mod fold_filesystem;
pub(crate) mod fold_preferences;
mod fold_store;
pub(crate) mod highlight;
pub mod keymap;
pub mod lsp;
pub mod markdown;
pub mod shape;

mod address;
pub(crate) mod app_key;
mod command_bar;
pub(crate) mod config_form;
pub(crate) mod directory;
pub(crate) mod editing;
pub(crate) mod editor;
mod editor_commands;
pub(crate) mod explorer;
pub(crate) mod feedback;
mod file_jobs;
pub(crate) mod file_lifecycle;
mod file_loading;
mod file_watch;
pub(crate) mod history;
mod knowledge_board;
pub(crate) mod language;
mod markdown_diff;
pub(crate) mod media;
pub(crate) mod navigation;
pub(crate) mod note;
mod note_links;
pub(crate) mod page_open;
pub(crate) mod panel;
mod parked_edits;
pub(crate) mod picker;
pub(crate) mod preview;
pub(crate) mod search;
pub(crate) mod status;
pub(crate) mod viewport;
pub(crate) mod workspace_edit;
pub(crate) mod wrap;

#[cfg(test)]
mod tests {
    use std::any::type_name;

    use bevy_ecs::component::StorageType;
    use bevy_ecs::prelude::*;

    use super::lsp::manager::{LintRan, LspOpened};

    fn assert_sparse_set<T: Component>(world: &mut World) {
        let id = world.register_component::<T>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet,
            "expected {} to use StorageType::SparseSet",
            type_name::<T>(),
        );
    }

    #[test]
    fn transient_marker_components_use_sparse_set_storage() {
        let mut world = World::new();

        assert_sparse_set::<vmux_ecs::Dirty<super::language::LspChangeElapsed>>(&mut world);
        assert_sparse_set::<vmux_ecs::Dirty<super::fold::FoldState>>(&mut world);
        assert_sparse_set::<vmux_ecs::Dirty<super::explorer::OutlineRows>>(&mut world);
        assert_sparse_set::<vmux_ecs::Dirty<super::explorer::ExplorerState>>(&mut world);
        assert_sparse_set::<super::note::NoteSent>(&mut world);
        assert_sparse_set::<super::note::NoteRevealLine>(&mut world);
        assert_sparse_set::<super::note::NoteEditing>(&mut world);
        assert_sparse_set::<super::status::FileInitialMetaSent>(&mut world);
        assert_sparse_set::<super::status::FileThemeSent>(&mut world);
        assert_sparse_set::<super::status::FileViewModeSent>(&mut world);
        assert_sparse_set::<super::status::FileKeymapSent>(&mut world);
        assert_sparse_set::<super::config_form::ConfigFormSent>(&mut world);
        assert_sparse_set::<super::file_lifecycle::MissingFileView>(&mut world);
        assert_sparse_set::<super::navigation::PendingGoto>(&mut world);
        assert_sparse_set::<super::parked_edits::Parked>(&mut world);
        assert_sparse_set::<LspOpened>(&mut world);
        assert_sparse_set::<LintRan>(&mut world);
    }
}
