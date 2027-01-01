use super::Story;
use crate::Snapshot;
use crate::ui::icons::IconLibrary;
use crate::ui::previews::{
    AuxiliaryPreview, BasicPreview, CollectionPreview, ComposerPreview, DataSuitePreview,
    EditingPreview, GuidelinesPreview, LayoutKitPreview, ManagementPreview, MenuPreview,
    NavigationPreview, ParityPreview, ShellSuitePreview, ShellsPreview, SurfacePreview,
    ViewersPreview, WorkbenchPreview,
};
use dioxus::prelude::*;
use vmux_api::address::PageAddress;

#[component]
#[allow(non_snake_case)]
pub(crate) fn RegisteredStory(
    state: Snapshot,
    address: PageAddress,
    favicon_base_url: String,
) -> Element {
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
        | Story::FileTree => rsx! { NavigationPreview { state, address } },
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
        Story::ToastHost
        | Story::ConfirmDialog
        | Story::FormSection
        | Story::CodeView
        | Story::DiffView => {
            rsx! { DataSuitePreview { state } }
        }
        Story::NoticeBanner
        | Story::ActionMenu
        | Story::StatusBar
        | Story::TabStrip
        | Story::EmptyState
        | Story::PaneErrorBoundary
        | Story::FocusTrap => {
            rsx! { ShellSuitePreview { state } }
        }
        Story::Icon => rsx! { IconLibrary { state, favicon_base_url } },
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
