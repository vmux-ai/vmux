#[cfg(feature = "bevy")]
use bevy_reflect::Reflect;

#[cfg_attr(feature = "bevy", derive(Reflect))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api::icon")]
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub enum BuiltinIcon {
    Terminal,
    Files,
    Code,
    Project,
    Brain,
    Server,
    Settings,
    Clock,
    Layers,
    Planet,
    Users,
    Sparkles,
    Activity,
    Puzzle,
    Nushell,
    Bash,
    Zsh,
    Hammer,
    Toolbox,
    Vault,
    Smartphone,
    Keyboard,
    GitBranch,
    Bookmark,
    CheckCircle,
    MessagesRound,
    ListTodo,
    Search,
    Globe,
    Archive,
    GitCommit,
    Branch,
    Container,
    Computer,
    Docker,
    Containers,
    Info,
    Acp,
    Homebrew,
    Mcp,
    Npm,
}

impl BuiltinIcon {
    pub const VARIANT_NAMES: &'static [&'static str] = &[
        "Terminal",
        "Files",
        "Code",
        "Project",
        "Brain",
        "Server",
        "Settings",
        "Clock",
        "Layers",
        "Planet",
        "Users",
        "Sparkles",
        "Activity",
        "Puzzle",
        "Nushell",
        "Bash",
        "Zsh",
        "Hammer",
        "Toolbox",
        "Vault",
        "Smartphone",
        "Keyboard",
        "GitBranch",
        "Bookmark",
        "CheckCircle",
        "MessagesRound",
        "ListTodo",
        "Search",
        "Globe",
        "Archive",
        "GitCommit",
        "Branch",
        "Container",
        "Computer",
        "Docker",
        "Containers",
        "Info",
        "Acp",
        "Homebrew",
        "Mcp",
        "Npm",
    ];
}

#[cfg_attr(feature = "bevy", derive(Reflect))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api::icon")]
#[derive(
    Debug,
    Clone,
    Default,
    PartialEq,
    Eq,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub enum PageIcon {
    #[default]
    None,
    Favicon(String),
    Builtin(BuiltinIcon),
}

impl From<String> for PageIcon {
    fn from(url: String) -> Self {
        if url.is_empty() {
            Self::None
        } else {
            Self::Favicon(url)
        }
    }
}

impl From<&str> for PageIcon {
    fn from(url: &str) -> Self {
        Self::from(url.to_string())
    }
}

impl AsRef<str> for PageIcon {
    fn as_ref(&self) -> &str {
        match self {
            Self::Favicon(url) => url.as_str(),
            _ => "",
        }
    }
}
