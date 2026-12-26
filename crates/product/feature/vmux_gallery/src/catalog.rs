#[cfg(feature = "ui")]
use crate::GalleryUiState;
use crate::StoryDefinition;
#[cfg(feature = "ui")]
use crate::ui::icons::IconLibrary;
#[cfg(feature = "ui")]
use crate::ui::previews::{
    AuxiliaryPreview, BasicPreview, CollectionPreview, ComposerPreview, EditingPreview,
    GuidelinesPreview, LayoutKitPreview, ManagementPreview, MenuPreview, NavigationPreview,
    ParityPreview, ShellsPreview, SurfacePreview, ViewersPreview, WorkbenchPreview,
};
#[cfg(feature = "ui")]
use dioxus::prelude::*;

#[vmux_api::contract(Default, Copy, Eq)]
pub enum Story {
    DesignSystem,
    Favicon,
    TypeIcon,
    PromptGhost,
    DirectoryNavigator,
    MatrixRain,
    BackButton,
    Address,
    AgentMenu,
    AlertDialog,
    Avatar,
    Badge,
    Breadcrumbs,
    #[default]
    Button,
    Card,
    Checkbox,
    ShellCode,
    CommandPalette,
    PromptComposer,
    ComposerBar,
    ContextMenu,
    CopyButton,
    DataTable,
    Dialog,
    DiffViewer,
    Dropdown,
    EffortMenu,
    ErrorState,
    Field,
    Filter,
    Icon,
    InlineEdit,
    Input,
    KanbanBoard,
    Kbd,
    LiveViewMenu,
    LogViewer,
    Manager,
    MarkdownView,
    McpMenu,
    ModelMenu,
    Motion,
    Notice,
    Page,
    PageAddress,
    Pagination,
    PermissionMenu,
    Popup,
    Progress,
    ProjectPicker,
    PromptBox,
    PromptMediaOptions,
    PropertyGrid,
    Resize,
    SegmentedControl,
    Select,
    Sheet,
    Skeleton,
    DropIndicator,
    SplitPane,
    StartHero,
    Switch,
    Tabs,
    Textarea,
    Timeline,
    ToastStack,
    Tooltip,
    FileTree,
    TreeView,
    VideoPreview,
    VirtualList,
    Accordion,
    Combobox,
    DatePicker,
    Drawer,
    HoverCard,
    MenuItems,
    Meter,
    NumberField,
    OtpInput,
    Popover,
    RadioGroup,
    ScrollArea,
    Separator,
    Slider,
    Tag,
    ToggleGroup,
    MasterDetailShell,
    CollectionToolbar,
    StreamLogViewer,
    StructuredDataViewer,
    KeyRecorder,
    ShortcutOverlay,
}

const STORY_SOURCES: [&str; 93] = [
    include_str!("../../../../sdk/vmux_ui/src/guidelines.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/favicon.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/file_icon.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/prompt_ghost.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/directory.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/matrix_rain.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/back.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/address.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/agent_menu.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/alert_dialog.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/avatar.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/badge.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/breadcrumb.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/button.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/card.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/checkbox.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/code.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/command_palette.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/composer.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/composer_bar.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/context_menu.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/copy.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/data_table.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/dialog.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/diff_viewer.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/dropdown.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/effort_menu.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/error_state.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/field.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/filter.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/icon.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/inline_edit.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/input.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/kanban.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/kbd.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/live_view_menu.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/log_viewer.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/manager.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/markdown_view.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/mcp_menu.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/model_menu.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/motion.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/notice.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/page.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/page_address.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/pagination.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/permission_menu.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/popup.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/progress.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/project_picker.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/prompt_box.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/prompt_media_options.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/property_grid.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/resize.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/segmented_control.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/select.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/sheet.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/skeleton.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/sortable.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/split_pane.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/start_hero.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/switch.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/tabs.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/textarea.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/timeline.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/toast.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/tooltip.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/tree_row.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/tree_view.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/video_preview.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/virtual_list.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/accordion.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/combobox.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/date_picker.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/drawer.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/hover_card.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/menu_items.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/meter.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/number_field.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/otp_input.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/popover.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/radio.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/scroll_area.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/separator.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/slider.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/tag.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/toggle_group.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/master_detail_shell.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/collection_toolbar.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/stream_log_viewer.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/structured_data_viewer.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/key_recorder.stories.ron"),
    include_str!("../../../../sdk/vmux_ui/src/components/shortcut_overlay.stories.ron"),
];

impl Story {
    pub const ALL: [Self; 93] = [
        Self::DesignSystem,
        Self::Favicon,
        Self::TypeIcon,
        Self::PromptGhost,
        Self::DirectoryNavigator,
        Self::MatrixRain,
        Self::BackButton,
        Self::Address,
        Self::AgentMenu,
        Self::AlertDialog,
        Self::Avatar,
        Self::Badge,
        Self::Breadcrumbs,
        Self::Button,
        Self::Card,
        Self::Checkbox,
        Self::ShellCode,
        Self::CommandPalette,
        Self::PromptComposer,
        Self::ComposerBar,
        Self::ContextMenu,
        Self::CopyButton,
        Self::DataTable,
        Self::Dialog,
        Self::DiffViewer,
        Self::Dropdown,
        Self::EffortMenu,
        Self::ErrorState,
        Self::Field,
        Self::Filter,
        Self::Icon,
        Self::InlineEdit,
        Self::Input,
        Self::KanbanBoard,
        Self::Kbd,
        Self::LiveViewMenu,
        Self::LogViewer,
        Self::Manager,
        Self::MarkdownView,
        Self::McpMenu,
        Self::ModelMenu,
        Self::Motion,
        Self::Notice,
        Self::Page,
        Self::PageAddress,
        Self::Pagination,
        Self::PermissionMenu,
        Self::Popup,
        Self::Progress,
        Self::ProjectPicker,
        Self::PromptBox,
        Self::PromptMediaOptions,
        Self::PropertyGrid,
        Self::Resize,
        Self::SegmentedControl,
        Self::Select,
        Self::Sheet,
        Self::Skeleton,
        Self::DropIndicator,
        Self::SplitPane,
        Self::StartHero,
        Self::Switch,
        Self::Tabs,
        Self::Textarea,
        Self::Timeline,
        Self::ToastStack,
        Self::Tooltip,
        Self::FileTree,
        Self::TreeView,
        Self::VideoPreview,
        Self::VirtualList,
        Self::Accordion,
        Self::Combobox,
        Self::DatePicker,
        Self::Drawer,
        Self::HoverCard,
        Self::MenuItems,
        Self::Meter,
        Self::NumberField,
        Self::OtpInput,
        Self::Popover,
        Self::RadioGroup,
        Self::ScrollArea,
        Self::Separator,
        Self::Slider,
        Self::Tag,
        Self::ToggleGroup,
        Self::MasterDetailShell,
        Self::CollectionToolbar,
        Self::StreamLogViewer,
        Self::StructuredDataViewer,
        Self::KeyRecorder,
        Self::ShortcutOverlay,
    ];

    pub const CATEGORIES: &'static [&'static str] = &[
        "gallery-category-guidelines",
        "gallery-category-primitives",
        "gallery-category-forms",
        "gallery-category-composition",
        "gallery-category-navigation",
        "gallery-category-feedback",
        "gallery-category-icons",
    ];

    pub fn metadata_source(self) -> &'static str {
        STORY_SOURCES[self as usize]
    }

    pub(crate) fn definition(self) -> StoryDefinition {
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(self.metadata_source())
            .expect("compiled story metadata must decode")
    }

    pub fn name(self) -> String {
        self.definition().title
    }

    pub fn slug(self) -> String {
        self.definition().id
    }

    pub fn control_names(self) -> Vec<String> {
        self.definition().controls
    }

    pub fn url(self) -> String {
        format!("vmux://ui/{}", self.slug())
    }

    pub fn from_url(url: &str) -> Option<Self> {
        let path = url.split(['?', '#']).next()?.strip_prefix("vmux://ui")?;
        if path.is_empty() || path == "/" {
            return Some(Self::default());
        }
        let slug = path.strip_prefix('/')?.trim_end_matches('/');
        Self::ALL
            .into_iter()
            .find(|story| slug == story.slug().as_str())
    }
}

#[cfg(feature = "ui")]
#[component]
#[allow(non_snake_case)]
pub(crate) fn RegisteredStory(state: GalleryUiState) -> Element {
    match state.story {
        Story::DesignSystem => rsx! { GuidelinesPreview { state } },
        Story::Favicon
        | Story::TypeIcon
        | Story::PromptGhost
        | Story::DirectoryNavigator
        | Story::MatrixRain
        | Story::BackButton => rsx! { AuxiliaryPreview { state } },
        Story::Address
        | Story::Breadcrumbs
        | Story::Dropdown
        | Story::PageAddress
        | Story::SegmentedControl
        | Story::Sheet
        | Story::FileTree => rsx! { NavigationPreview { state } },
        Story::AgentMenu
        | Story::EffortMenu
        | Story::McpMenu
        | Story::ModelMenu
        | Story::PermissionMenu
        | Story::ProjectPicker
        | Story::PromptMediaOptions => rsx! { MenuPreview { state } },
        Story::AlertDialog
        | Story::Badge
        | Story::ShellCode
        | Story::ContextMenu
        | Story::CopyButton
        | Story::ErrorState
        | Story::Filter
        | Story::Kbd
        | Story::LiveViewMenu
        | Story::Motion
        | Story::Notice
        | Story::Page
        | Story::Popup
        | Story::Resize
        | Story::StartHero
        | Story::Tooltip => rsx! { SurfacePreview { state } },
        Story::Avatar
        | Story::Button
        | Story::Card
        | Story::Checkbox
        | Story::Dialog
        | Story::Field
        | Story::Input
        | Story::Progress
        | Story::Select
        | Story::Skeleton
        | Story::Switch
        | Story::Textarea
        | Story::VideoPreview => rsx! { BasicPreview { state } },
        Story::CommandPalette
        | Story::KanbanBoard
        | Story::DropIndicator
        | Story::ToastStack
        | Story::TreeView => rsx! { WorkbenchPreview { state } },
        Story::PromptComposer | Story::ComposerBar | Story::PromptBox => {
            rsx! { ComposerPreview { state } }
        }
        Story::DataTable | Story::Pagination | Story::VirtualList => {
            rsx! { CollectionPreview { state } }
        }
        Story::DiffViewer
        | Story::LogViewer
        | Story::MarkdownView
        | Story::StreamLogViewer
        | Story::StructuredDataViewer => {
            rsx! { ViewersPreview { state } }
        }
        Story::MasterDetailShell
        | Story::CollectionToolbar
        | Story::KeyRecorder
        | Story::ShortcutOverlay => {
            rsx! { ShellsPreview { state } }
        }
        Story::Icon => rsx! { IconLibrary { state } },
        Story::InlineEdit => rsx! { EditingPreview { state } },
        Story::Manager => rsx! { ManagementPreview { state } },
        Story::PropertyGrid | Story::SplitPane | Story::Tabs | Story::Timeline => {
            rsx! { LayoutKitPreview { state } }
        }
        Story::Accordion
        | Story::Combobox
        | Story::DatePicker
        | Story::Drawer
        | Story::HoverCard
        | Story::MenuItems
        | Story::Meter
        | Story::NumberField
        | Story::OtpInput
        | Story::Popover
        | Story::RadioGroup
        | Story::ScrollArea
        | Story::Separator
        | Story::Slider
        | Story::Tag
        | Story::ToggleGroup => rsx! { ParityPreview { state } },
    }
}
