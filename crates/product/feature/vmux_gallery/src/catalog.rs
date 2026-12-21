#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
use crate::GalleryUiState;
#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
use dioxus::prelude::*;

#[vmux_macro::story_catalog(
    state = GalleryUiState,
    categories = [
        "gallery-category-guidelines",
        "gallery-category-primitives", "gallery-category-forms", "gallery-category-composition",
        "gallery-category-navigation", "gallery-category-feedback", "gallery-category-icons"
    ]
)]
#[vmux_api::contract(Default, Copy, Eq)]
pub enum Story {
    #[story(metadata = "../../../sdk/vmux_ui/src/guidelines.stories.ron", component = crate::ui::previews::GuidelinesPreview)]
    DesignSystem,
    #[story(metadata = "../../../sdk/vmux_ui/src/favicon.stories.ron", component = crate::ui::previews::AuxiliaryPreview)]
    Favicon,
    #[story(metadata = "../../../sdk/vmux_ui/src/file_icon.stories.ron", component = crate::ui::previews::AuxiliaryPreview)]
    TypeIcon,
    #[story(metadata = "../../../sdk/vmux_ui/src/prompt_ghost.stories.ron", component = crate::ui::previews::AuxiliaryPreview)]
    PromptGhost,
    #[story(metadata = "../../../sdk/vmux_ui/src/directory.stories.ron", component = crate::ui::previews::AuxiliaryPreview)]
    DirectoryNavigator,
    #[story(metadata = "../../../sdk/vmux_ui/src/matrix_rain.stories.ron", component = crate::ui::previews::AuxiliaryPreview)]
    MatrixRain,
    #[story(metadata = "../../../sdk/vmux_ui/src/back.stories.ron", component = crate::ui::previews::AuxiliaryPreview)]
    BackButton,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/address.stories.ron", component = crate::ui::previews::NavigationPreview)]
    Address,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/agent_menu.stories.ron", component = crate::ui::previews::MenuPreview)]
    AgentMenu,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/alert_dialog.stories.ron", component = crate::ui::previews::SurfacePreview)]
    AlertDialog,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/avatar.stories.ron", component = crate::ui::previews::BasicPreview)]
    Avatar,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/badge.stories.ron", component = crate::ui::previews::SurfacePreview)]
    Badge,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/breadcrumb.stories.ron", component = crate::ui::previews::NavigationPreview)]
    Breadcrumbs,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/button.stories.ron", component = crate::ui::previews::BasicPreview)]
    #[default]
    Button,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/card.stories.ron", component = crate::ui::previews::BasicPreview)]
    Card,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/checkbox.stories.ron", component = crate::ui::previews::BasicPreview)]
    Checkbox,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/code.stories.ron", component = crate::ui::previews::SurfacePreview)]
    ShellCode,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/command_palette.stories.ron", component = crate::ui::previews::WorkbenchPreview)]
    CommandPalette,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/composer.stories.ron", component = crate::ui::previews::ComposerPreview)]
    PromptComposer,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/composer_bar.stories.ron", component = crate::ui::previews::ComposerPreview)]
    ComposerBar,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/context_menu.stories.ron", component = crate::ui::previews::SurfacePreview)]
    ContextMenu,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/copy.stories.ron", component = crate::ui::previews::SurfacePreview)]
    CopyButton,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/data_table.stories.ron", component = crate::ui::previews::CollectionPreview)]
    DataTable,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/dialog.stories.ron", component = crate::ui::previews::BasicPreview)]
    Dialog,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/diff_viewer.stories.ron", component = crate::ui::previews::ViewersPreview)]
    DiffViewer,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/dropdown.stories.ron", component = crate::ui::previews::NavigationPreview)]
    Dropdown,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/effort_menu.stories.ron", component = crate::ui::previews::MenuPreview)]
    EffortMenu,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/error_state.stories.ron", component = crate::ui::previews::SurfacePreview)]
    ErrorState,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/field.stories.ron", component = crate::ui::previews::BasicPreview)]
    Field,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/filter.stories.ron", component = crate::ui::previews::SurfacePreview)]
    Filter,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/icon.stories.ron", component = crate::ui::icons::IconLibrary)]
    Icon,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/inline_edit.stories.ron", component = crate::ui::previews::EditingPreview)]
    InlineEdit,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/input.stories.ron", component = crate::ui::previews::BasicPreview)]
    Input,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/kanban.stories.ron", component = crate::ui::previews::WorkbenchPreview)]
    KanbanBoard,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/kbd.stories.ron", component = crate::ui::previews::SurfacePreview)]
    Kbd,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/live_view_menu.stories.ron", component = crate::ui::previews::SurfacePreview)]
    LiveViewMenu,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/log_viewer.stories.ron", component = crate::ui::previews::ViewersPreview)]
    LogViewer,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/manager.stories.ron", component = crate::ui::previews::ManagementPreview)]
    Manager,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/markdown_view.stories.ron", component = crate::ui::previews::ViewersPreview)]
    MarkdownView,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/mcp_menu.stories.ron", component = crate::ui::previews::MenuPreview)]
    McpMenu,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/model_menu.stories.ron", component = crate::ui::previews::MenuPreview)]
    ModelMenu,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/motion.stories.ron", component = crate::ui::previews::SurfacePreview)]
    Motion,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/notice.stories.ron", component = crate::ui::previews::SurfacePreview)]
    Notice,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/page.stories.ron", component = crate::ui::previews::SurfacePreview)]
    Page,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/page_address.stories.ron", component = crate::ui::previews::NavigationPreview)]
    PageAddress,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/pagination.stories.ron", component = crate::ui::previews::CollectionPreview)]
    Pagination,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/permission_menu.stories.ron", component = crate::ui::previews::MenuPreview)]
    PermissionMenu,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/popup.stories.ron", component = crate::ui::previews::SurfacePreview)]
    Popup,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/progress.stories.ron", component = crate::ui::previews::BasicPreview)]
    Progress,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/project_picker.stories.ron", component = crate::ui::previews::MenuPreview)]
    ProjectPicker,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/prompt_box.stories.ron", component = crate::ui::previews::ComposerPreview)]
    PromptBox,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/prompt_media_options.stories.ron", component = crate::ui::previews::MenuPreview)]
    PromptMediaOptions,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/property_grid.stories.ron", component = crate::ui::previews::LayoutKitPreview)]
    PropertyGrid,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/resize.stories.ron", component = crate::ui::previews::SurfacePreview)]
    Resize,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/segmented_control.stories.ron", component = crate::ui::previews::NavigationPreview)]
    SegmentedControl,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/select.stories.ron", component = crate::ui::previews::BasicPreview)]
    Select,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/sheet.stories.ron", component = crate::ui::previews::NavigationPreview)]
    Sheet,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/skeleton.stories.ron", component = crate::ui::previews::BasicPreview)]
    Skeleton,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/sortable.stories.ron", component = crate::ui::previews::WorkbenchPreview)]
    DropIndicator,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/split_pane.stories.ron", component = crate::ui::previews::LayoutKitPreview)]
    SplitPane,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/start_hero.stories.ron", component = crate::ui::previews::SurfacePreview)]
    StartHero,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/switch.stories.ron", component = crate::ui::previews::BasicPreview)]
    Switch,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/tabs.stories.ron", component = crate::ui::previews::LayoutKitPreview)]
    Tabs,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/textarea.stories.ron", component = crate::ui::previews::BasicPreview)]
    Textarea,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/timeline.stories.ron", component = crate::ui::previews::LayoutKitPreview)]
    Timeline,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/toast.stories.ron", component = crate::ui::previews::WorkbenchPreview)]
    ToastStack,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/tooltip.stories.ron", component = crate::ui::previews::SurfacePreview)]
    Tooltip,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/tree_row.stories.ron", component = crate::ui::previews::NavigationPreview)]
    FileTree,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/tree_view.stories.ron", component = crate::ui::previews::WorkbenchPreview)]
    TreeView,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/video_preview.stories.ron", component = crate::ui::previews::BasicPreview)]
    VideoPreview,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/virtual_list.stories.ron", component = crate::ui::previews::CollectionPreview)]
    VirtualList,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/accordion.stories.ron", component = crate::ui::previews::ParityPreview)]
    Accordion,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/combobox.stories.ron", component = crate::ui::previews::ParityPreview)]
    Combobox,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/date_picker.stories.ron", component = crate::ui::previews::ParityPreview)]
    DatePicker,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/drawer.stories.ron", component = crate::ui::previews::ParityPreview)]
    Drawer,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/hover_card.stories.ron", component = crate::ui::previews::ParityPreview)]
    HoverCard,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/menu_items.stories.ron", component = crate::ui::previews::ParityPreview)]
    MenuItems,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/meter.stories.ron", component = crate::ui::previews::ParityPreview)]
    Meter,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/number_field.stories.ron", component = crate::ui::previews::ParityPreview)]
    NumberField,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/otp_input.stories.ron", component = crate::ui::previews::ParityPreview)]
    OtpInput,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/popover.stories.ron", component = crate::ui::previews::ParityPreview)]
    Popover,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/radio.stories.ron", component = crate::ui::previews::ParityPreview)]
    RadioGroup,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/scroll_area.stories.ron", component = crate::ui::previews::ParityPreview)]
    ScrollArea,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/separator.stories.ron", component = crate::ui::previews::ParityPreview)]
    Separator,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/slider.stories.ron", component = crate::ui::previews::ParityPreview)]
    Slider,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/tag.stories.ron", component = crate::ui::previews::ParityPreview)]
    Tag,
    #[story(metadata = "../../../sdk/vmux_ui/src/components/toggle_group.stories.ron", component = crate::ui::previews::ParityPreview)]
    ToggleGroup,
}
