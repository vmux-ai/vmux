pub use crate::agent_icon::{AgentIcon, AgentIconVariant, AgentIconView};
pub use views::{BuiltinIconView, GitIconView, GitSymbolView, LineIconView, PageIconView};

mod brands;
mod views;

pub const GIT_ICON_URL: &str = "vmux://git/assets/favicons/git.svg";

#[vmux_api::contract(Copy, Eq)]
#[vmux_api::variant_names]
pub enum GitSymbol {
    Repository,
    Branch,
    Commit,
    Fork,
    Merge,
    PullRequest,
}

impl GitSymbol {
    fn for_line(icon: LineIcon) -> Option<Self> {
        match icon {
            LineIcon::GitBranch => Some(Self::Branch),
            LineIcon::GitCommit => Some(Self::Commit),
            LineIcon::GitFork => Some(Self::Fork),
            LineIcon::GitMerge => Some(Self::Merge),
            LineIcon::GitPullRequest => Some(Self::PullRequest),
            _ => None,
        }
    }

    fn paths(self) -> &'static [&'static str] {
        match self {
            Self::Repository => &[
                "M2 2.5A2.5 2.5 0 0 1 4.5 0h8.75a.75.75 0 0 1 .75.75v12.5a.75.75 0 0 1-.75.75h-2.5a.75.75 0 0 1 0-1.5h1.75v-2h-8a1 1 0 0 0-.714 1.7.75.75 0 1 1-1.072 1.05A2.495 2.495 0 0 1 2 11.5Zm10.5-1h-8a1 1 0 0 0-1 1v6.708A2.486 2.486 0 0 1 4.5 9h8ZM5 12.25a.25.25 0 0 1 .25-.25h3.5a.25.25 0 0 1 .25.25v3.25a.25.25 0 0 1-.4.2l-1.45-1.087a.249.249 0 0 0-.3 0L5.4 15.7a.25.25 0 0 1-.4-.2Z",
            ],
            Self::Branch => &[
                "M9.5 3.25a2.25 2.25 0 1 1 3 2.122V6A2.5 2.5 0 0 1 10 8.5H6a1 1 0 0 0-1 1v1.128a2.251 2.251 0 1 1-1.5 0V5.372a2.25 2.25 0 1 1 1.5 0v1.836A2.493 2.493 0 0 1 6 7h4a1 1 0 0 0 1-1v-.628A2.25 2.25 0 0 1 9.5 3.25Zm-6 0a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Zm8.25-.75a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5ZM4.25 12a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Z",
            ],
            Self::Commit => &[
                "M11.93 8.5a4.002 4.002 0 0 1-7.86 0H.75a.75.75 0 0 1 0-1.5h3.32a4.002 4.002 0 0 1 7.86 0h3.32a.75.75 0 0 1 0 1.5Zm-1.43-.75a2.5 2.5 0 1 0-5 0 2.5 2.5 0 0 0 5 0Z",
            ],
            Self::Fork => &[
                "M5 5.372v.878c0 .414.336.75.75.75h4.5a.75.75 0 0 0 .75-.75v-.878a2.25 2.25 0 1 1 1.5 0v.878a2.25 2.25 0 0 1-2.25 2.25h-1.5v2.128a2.251 2.251 0 1 1-1.5 0V8.5h-1.5A2.25 2.25 0 0 1 3.5 6.25v-.878a2.25 2.25 0 1 1 1.5 0ZM5 3.25a.75.75 0 1 0-1.5 0 .75.75 0 0 0 1.5 0Zm6.75.75a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5Zm-3 8.75a.75.75 0 1 0-1.5 0 .75.75 0 0 0 0 1.5Z",
            ],
            Self::Merge => &[
                "M5.45 5.154A4.25 4.25 0 0 0 9.25 7.5h1.378a2.251 2.251 0 1 1 0 1.5H9.25A5.734 5.734 0 0 1 5 7.123v3.505a2.25 2.25 0 1 1-1.5 0V5.372a2.25 2.25 0 1 1 1.95-.218ZM4.25 13.5a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5Zm8.5-4.5a.75.75 0 1 0 0-1.5.75.75 0 0 0 0 1.5ZM5 3.25a.75.75 0 1 0 0 .005V3.25Z",
            ],
            Self::PullRequest => &[
                "M1.5 3.25a2.25 2.25 0 1 1 3 2.122v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.25 2.25 0 0 1 1.5 3.25Zm5.677-.177L9.573.677A.25.25 0 0 1 10 .854V2.5h1A2.5 2.5 0 0 1 13.5 5v5.628a2.251 2.251 0 1 1-1.5 0V5a1 1 0 0 0-1-1h-1v1.646a.25.25 0 0 1-.427.177L7.177 3.427a.25.25 0 0 1 0-.354ZM3.75 2.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm0 9.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm8.25.75a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Z",
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[vmux_api::variant_names]
pub enum LineIcon {
    AlertCircle,
    Archive,
    ArrowDown,
    ArrowUp,
    BookOpen,
    Brain,
    Camera,
    Check,
    ChevronDown,
    ChevronsUpDown,
    Clock,
    Copy,
    Ellipsis,
    ExternalLink,
    File,
    FileOutput,
    FastForward,
    GitBranch,
    GitCommit,
    GitFork,
    GitMerge,
    GitPullRequest,
    Globe,
    Grid2X2,
    Hash,
    Image,
    Inbox,
    Layout,
    List,
    MessagesRound,
    Minus,
    Notebook,
    Package,
    Pause,
    Planet,
    Play,
    Pencil,
    Plus,
    RefreshCw,
    RotateCcw,
    Search,
    Shield,
    ShieldCheck,
    Square,
    Tag,
    Terminal,
    Trash,
    Upload,
    Users,
    Wifi,
    Wrench,
    X,
    Columns3,
}

impl LineIcon {
    fn compound_path(self) -> String {
        let mut combined = String::new();
        for path in self.paths() {
            combined.push_str("M0 0 ");
            combined.push_str(path);
            combined.push(' ');
        }
        combined
    }

    pub fn parse(name: &str) -> Option<Self> {
        serde::Deserialize::deserialize(
            serde::de::value::StrDeserializer::<serde::de::value::Error>::new(name),
        )
        .ok()
    }

    pub fn paths(self) -> &'static [&'static str] {
        if let Some(paths) = self.primary_paths() {
            return paths;
        }
        if let Some(paths) = self.secondary_paths() {
            return paths;
        }
        self.tertiary_paths()
    }

    fn primary_paths(self) -> Option<&'static [&'static str]> {
        let paths: &'static [&'static str] = match self {
            Self::AlertCircle => &[
                "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20Z",
                "M12 8v4",
                "M12 16h.01",
            ],
            Self::Archive => &["M21 8v13H3V8", "M1 3h22v5H1Z", "M10 12h4"],
            Self::ArrowDown => &["M12 5v14", "m19 12-7 7-7-7"],
            Self::ArrowUp => &["m5 12 7-7 7 7", "M12 19V5"],
            Self::BookOpen => &[
                "M12 7v14",
                "M3 18a1 1 0 0 1-1-1V5a2 2 0 0 1 2-2h5a3 3 0 0 1 3 3v15a3 3 0 0 0-3-3Z",
                "M21 18a1 1 0 0 0 1-1V5a2 2 0 0 0-2-2h-5a3 3 0 0 0-3 3v15a3 3 0 0 1 3-3Z",
            ],
            Self::Brain => &[
                "M12 18V5",
                "M15 13a4.17 4.17 0 0 1-3-4 4.17 4.17 0 0 1-3 4",
                "M17.598 6.5A3 3 0 1 0 12 5a3 3 0 1 0-5.598 1.5",
                "M17.997 5.125a4 4 0 0 1 2.526 5.77",
                "M18 18a4 4 0 0 0 2-7.464",
                "M19.967 17.483A4 4 0 1 1 12 18a4 4 0 1 1-7.967-.517",
                "M6 18a4 4 0 0 1-2-7.464",
                "M6.003 5.125a4 4 0 0 0-2.526 5.77",
            ],
            Self::Camera => &[
                "M9 4 7.5 6H5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-2.5L15 4Z",
                "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8Z",
            ],
            Self::Check => &["m5 12 4 4L19 6"],
            Self::ChevronDown => &["m6 9 6 6 6-6"],
            Self::ChevronsUpDown => &["m7 15 5 5 5-5", "m7 9 5-5 5 5"],
            Self::Clock => &["M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20Z", "M12 6v6l4 2"],
            Self::Copy => &[
                "M11 9h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2Z",
                "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1",
            ],
            Self::Ellipsis => &["M6 12h.01", "M12 12h.01", "M18 12h.01"],
            Self::ExternalLink => &[
                "M14 3h7v7",
                "m21 3-9 9",
                "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6",
            ],
            Self::File => &[
                "M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z",
                "M14 2v4a2 2 0 0 0 2 2h4",
            ],
            Self::FileOutput => &[
                "M14.5 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5Z",
                "M14 2v6h6",
                "m10 17 3-3-3-3",
                "M13 14H7",
            ],
            Self::FastForward => &["m13 19 9-7-9-7v14Z", "m2 19 9-7-9-7v14Z"],
            _ => return None,
        };
        Some(paths)
    }

    fn secondary_paths(self) -> Option<&'static [&'static str]> {
        let paths: &'static [&'static str] = match self {
            Self::GitBranch => &[
                "M6 3v12",
                "M18 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M6 6a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M6 15c0 3 2 5 5 5h4",
            ],
            Self::GitCommit => &["M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z", "M12 3v6", "M12 15v6"],
            Self::GitFork => &[
                "M12 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M6 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M18 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M18 9a9 9 0 0 1-9 9",
                "M6 9v12",
            ],
            Self::GitMerge => &[
                "M18 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M6 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M6 3v3a12 12 0 0 0 12 12v3",
            ],
            Self::GitPullRequest => &[
                "M18 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M6 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M13 6h3a2 2 0 0 1 2 2v7",
                "m13 3-3 3 3 3",
                "M6 9v12",
            ],
            Self::Globe => &[
                "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Z",
                "M2 12h20",
                "M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10Z",
            ],
            Self::Grid2X2 => &[
                "M4 4h6v6H4Z",
                "M14 4h6v6h-6Z",
                "M4 14h6v6H4Z",
                "M14 14h6v6h-6Z",
            ],
            Self::Hash => &["M4 9h16", "M3 15h16", "M10 3 8 21", "M16 3 14 21"],
            Self::Image => &[
                "M19 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2Z",
                "M10.5 8.5a1.5 1.5 0 1 1-3 0 1.5 1.5 0 0 1 3 0Z",
                "m21 15-5-5L5 21",
            ],
            Self::Inbox => &[
                "M4 4h16l2 10v4a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-4Z",
                "M2 14h5l2 3h6l2-3h5",
            ],
            Self::Layout => &[
                "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z",
                "M16 4v16",
            ],
            Self::List => &["M4 6h16", "M4 12h16", "M4 18h16"],
            Self::MessagesRound => &[
                "M12 4H7a5 5 0 0 0-5 5v.5A4.5 4.5 0 0 0 6.5 14H8l-1 3 4-3h1a5 5 0 0 0 0-10Z",
                "M17 8h.5a4.5 4.5 0 0 1 0 9H17l1 3-4-3h-2",
                "M6.5 9h.01",
                "M9.5 9h.01",
                "M12.5 9h.01",
            ],
            Self::Minus => &["M5 12h14"],
            Self::Notebook => &[
                "M4 19.5A2.5 2.5 0 0 1 6.5 17H20",
                "M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2Z",
            ],
            Self::Package => &[
                "m7.5 4.27 9 5.15",
                "M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z",
                "M3.3 7 12 12l8.7-5",
                "M12 22V12",
            ],
            _ => return None,
        };
        Some(paths)
    }

    fn tertiary_paths(self) -> &'static [&'static str] {
        match self {
            Self::Pause => &["M6 4h4v16H6Z", "M14 4h4v16h-4Z"],
            Self::Planet => &[
                "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16Z",
                "M2.5 15.5c2.8 2.3 8.8.9 13.8-2.5s7.7-7.7 5.2-10.2",
            ],
            Self::Play => &["m6 3 14 9-14 9V3Z"],
            Self::Pencil => &["M12 20h9", "M16.5 3.5a2.12 2.12 0 0 1 3 3L8 18l-4 1 1-4Z"],
            Self::Plus => &["M12 5v14", "M5 12h14"],
            Self::RefreshCw => &[
                "M20 11a8.1 8.1 0 0 0-15.5-2",
                "M4 4v5h5",
                "M4 13a8.1 8.1 0 0 0 15.5 2",
                "M20 20v-5h-5",
            ],
            Self::RotateCcw => &["M3 12a9 9 0 1 0 3-6.7L3 8", "M3 3v5h5"],
            Self::Search => &["M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16Z", "m21 21-4.35-4.35"],
            Self::Shield => &["M20 13c0 5-3.5 7.5-8 9-4.5-1.5-8-4-8-9V5l8-3 8 3v8Z"],
            Self::ShieldCheck => &[
                "M20 13c0 5-3.5 7.5-8 9-4.5-1.5-8-4-8-9V5l8-3 8 3v8Z",
                "m9 12 2 2 4-4",
            ],
            Self::Tag => &[
                "M12.586 2.586A2 2 0 0 0 11.172 2H4a2 2 0 0 0-2 2v7.172a2 2 0 0 0 .586 1.414l8.704 8.704a2.426 2.426 0 0 0 3.42 0l6.58-6.58a2.426 2.426 0 0 0 0-3.42Z",
                "M7.5 7.5h.01",
            ],
            Self::Terminal => &["m4 17 6-6-6-6", "M12 19h8"],
            Self::Trash => &[
                "M3 6h18",
                "M8 6V4h8v2",
                "M19 6l-1 14H6L5 6",
                "M10 11v5",
                "M14 11v5",
            ],
            Self::Upload => &["m12 3 4 4", "m12 3-4 4", "M12 3v12", "M5 21h14"],
            Self::Users => &[
                "M12 8a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z",
                "M5 21v-2a7 7 0 0 1 14 0v2",
                "M5.5 11a2.5 2.5 0 1 0 0-5",
                "M18.5 11a2.5 2.5 0 1 1 0-5",
            ],
            Self::Wifi => &[
                "M5 12.55a11 11 0 0 1 14.08 0",
                "M1.42 9a16 16 0 0 1 21.16 0",
                "M8.53 16.11a6 6 0 0 1 6.95 0",
                "M12 20h.01",
            ],
            Self::Square => {
                &["M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z"]
            }
            Self::Wrench => &[
                "M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76Z",
            ],
            Self::X => &["M18 6 6 18", "m6 6 12 12"],
            Self::Columns3 => &[
                "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z",
                "M9 4v16",
                "M15 4v16",
            ],
            _ => unreachable!("handled by primary_paths or secondary_paths"),
        }
    }
}
