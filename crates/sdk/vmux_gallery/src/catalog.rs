use crate::StoryDefinition;
use ron::Options;
use ron::extensions::Extensions;
#[cfg(feature = "ui")]
pub(crate) use route::RegisteredStory;
use sources::{ALL_STORIES, STORY_SOURCES};

#[cfg(feature = "ui")]
mod route;
mod sources;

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
    ToastHost,
    ConfirmDialog,
    FormSection,
    CodeView,
    DiffView,
    NoticeBanner,
    ActionMenu,
    StatusBar,
    TabStrip,
    EmptyState,
    PaneErrorBoundary,
    FocusTrap,
}

impl Story {
    pub const ALL: [Self; 105] = ALL_STORIES;

    pub const CATEGORIES: &'static [&'static str] = &[
        "gallery-category-guidelines",
        "gallery-category-primitives",
        "gallery-category-forms",
        "gallery-category-composition",
        "gallery-category-navigation",
        "gallery-category-feedback",
        "gallery-category-icons",
    ];
}

impl From<Story> for &'static str {
    fn from(story: Story) -> Self {
        STORY_SOURCES[story as usize]
    }
}

impl From<Story> for StoryDefinition {
    fn from(story: Story) -> Self {
        Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str(<&str>::from(story))
            .unwrap_or_default()
    }
}

impl From<Story> for String {
    fn from(story: Story) -> Self {
        StoryDefinition::from(story).id
    }
}

impl TryFrom<&str> for Story {
    type Error = ();

    fn try_from(url: &str) -> Result<Self, Self::Error> {
        let without_query = url.split(['?', '#']).next().unwrap_or(url);
        let tail = match without_query.split_once("://") {
            Some((scheme, rest)) => {
                if matches!(scheme, "http" | "https") {
                    return Err(());
                }
                let (host, tail) = rest.split_once('/').unwrap_or((rest, ""));
                if host != "ui" {
                    return Err(());
                }
                tail
            }
            None => without_query.trim_start_matches('/'),
        };
        let slug = tail.trim_end_matches('/');
        if slug.is_empty() {
            return Ok(Self::default());
        }
        Self::ALL
            .into_iter()
            .find(|story| slug == StoryDefinition::from(*story).id.as_str())
            .ok_or(())
    }
}
