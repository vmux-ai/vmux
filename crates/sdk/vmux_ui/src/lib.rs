#[cfg(feature = "dioxus")]
pub use components::a11y::{
    FocusTrap, RovingDirection, RovingGroup, RovingOrientation, RovingTabindex,
};
#[cfg(feature = "dioxus")]
pub use components::action_menu::{ActionMenu, ActionMenuItem};
#[cfg(feature = "dioxus")]
pub use components::code_view::{CodeBlock, CodeLine, CodeSpan, CodeTokenTone, CodeView};
#[cfg(feature = "dioxus")]
pub use components::collection_toolbar::{
    BulkActionItem, CollectionSummary, CollectionToolbar, FilterChip, SortOption,
};
#[cfg(feature = "dioxus")]
pub use components::confirm_dialog::ConfirmDialog;
#[cfg(feature = "dioxus")]
pub use components::data_table::{
    DataTable, DataTableAlign, DataTableColumn, DataTableQuery, DataTableRow, SortDirection,
    SortSpec,
};
#[cfg(feature = "dioxus")]
pub use components::diff_view::{
    DiffFileSection, DiffHunk, DiffLine, DiffLineKind, DiffSplitRow, DiffView, DiffViewMode,
    DiffViewer,
};
#[cfg(feature = "dioxus")]
pub use components::empty_state::{EmptyState, SkeletonRows};
#[cfg(feature = "dioxus")]
pub use components::error_boundary::{ErrorBoundary, ErrorBoundaryCard, PaneErrorBoundary};
#[cfg(feature = "dioxus")]
pub use components::form_field::{
    FieldDescription, FieldError, FieldLabel, FieldLayout, FormActions, FormField, FormFooter,
    FormSection, FormValidationIssue, FormValidationSummary,
};
#[cfg(feature = "dioxus")]
pub use components::key_recorder::{KeyRecorder, KeyRecorderConflict, RecordedChord};
#[cfg(feature = "dioxus")]
pub use components::list_item::ListItem;
#[cfg(feature = "dioxus")]
pub use components::master_detail_shell::{MasterDetailShell, MasterDetailWidth};
#[cfg(feature = "dioxus")]
pub use components::notice_banner::{NoticeBanner, NoticeTone};
#[cfg(feature = "dioxus")]
pub use components::shortcut_overlay::{
    ShortcutEntry, ShortcutFilter, ShortcutGroup, ShortcutOverlay,
};
#[cfg(feature = "dioxus")]
pub use components::status_bar::{
    StatusBar, StatusBarAlign, StatusBarItem, StatusBarSection, StatusDotTone,
};
#[cfg(feature = "dioxus")]
pub use components::stream_log_viewer::{
    LogLevel, StreamLogFilter, StreamLogLine, StreamLogViewer,
};
#[cfg(feature = "dioxus")]
pub use components::structured_data_viewer::{
    StructuredDataViewer, StructuredTree, StructuredTreeRow, StructuredValue,
};
#[cfg(feature = "dioxus")]
pub use components::tab_strip::{TabStrip, TabStripItem};
#[cfg(feature = "dioxus")]
pub use components::toast_host::{ToastHost, ToastItem, ToastPosition, ToastStack, ToastTone};
#[cfg(feature = "dioxus")]
pub use language_icon::LanguageIconPath;
#[cfg(feature = "dioxus")]
pub use nav::{NavLink, Outlet};
pub use nav::{
    NavRouteState, NavigateBackRequest, NavigateForwardRequest, NavigateRequest, RouteChanged,
    RouteMatch, RouteMatchError, RouteMatchInput, RouteOutletStatus, RoutePattern,
    RoutePreloadRequest, RoutePreloaded, RouteSegment, RouterPlugin, RouterSet,
};
#[cfg(feature = "dioxus")]
pub use runtime as platform;
#[cfg(feature = "dioxus")]
pub use vmux_api as api;
#[cfg(feature = "dioxus")]
pub use vmux_i18n as i18n;

pub mod nav;
pub mod widgets;

#[cfg(feature = "dioxus")]
pub mod agent_accent;
#[cfg(feature = "dioxus")]
pub mod agent_icon;
#[cfg(feature = "dioxus")]
pub mod agent_logo;
#[cfg(feature = "dioxus")]
pub mod animation;

#[cfg(feature = "dioxus")]
pub mod dom;

#[cfg(feature = "dioxus")]
pub mod cn;

#[cfg(feature = "dioxus")]
pub mod clipboard;
#[cfg(feature = "dioxus")]
pub mod command_bar;
#[cfg(feature = "dioxus")]
pub mod demo;

#[cfg(feature = "dioxus")]
pub mod directory;

#[cfg(feature = "dioxus")]
pub mod diff;
#[cfg(feature = "dioxus")]
pub mod favicon;

#[cfg(feature = "dioxus")]
pub mod file_icon;

#[cfg(feature = "dioxus")]
pub mod focus;
#[cfg(feature = "dioxus")]
pub mod format;

#[cfg(feature = "dioxus")]
pub mod icon;
#[cfg(feature = "dioxus")]
pub mod motion;

#[cfg(feature = "dioxus")]
pub mod ime;
#[cfg(feature = "dioxus")]
pub mod matrix_rain;

#[cfg(feature = "dioxus")]
pub mod navigation;

#[cfg(feature = "dioxus")]
pub mod prompt_ghost;
#[cfg(feature = "dioxus")]
pub mod prompt_recall;

#[cfg(feature = "dioxus")]
pub mod theme;

#[cfg(feature = "dioxus")]
mod listener_guard;

#[cfg(feature = "dioxus")]
pub mod transport;

#[cfg(feature = "dioxus")]
pub mod key_stroke;

#[cfg(feature = "dioxus")]
pub mod language_icon;

#[cfg(feature = "dioxus")]
pub mod hooks;

#[cfg(feature = "dioxus")]
pub mod back;

#[cfg(feature = "dioxus")]
pub mod components;

#[cfg(feature = "dioxus")]
pub mod runtime;

#[cfg(feature = "dioxus")]
pub mod media;

#[cfg(feature = "dioxus")]
pub mod script;
#[cfg(feature = "dioxus")]
pub mod scroll;

#[cfg(feature = "dioxus")]
pub mod surface;

#[cfg(feature = "dioxus")]
pub mod text_run;

#[cfg(feature = "dioxus")]
pub mod primitives;

#[cfg(feature = "dioxus")]
pub mod page {
    pub use crate::surface::{
        PageComponent, PageComponentCatalog, PageMount, PageMountConfig, PageMountTarget,
        PageRegistration, UiPagePlugin,
    };
}

#[cfg(feature = "dioxus")]
pub mod dioxus_ext {
    pub use crate::primitives::Attributes;
}

#[cfg(feature = "tui")]
mod ffi;

#[cfg(any(feature = "tui", feature = "tui-theme"))]
pub mod tui;
