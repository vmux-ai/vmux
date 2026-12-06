#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FeatureGroup {
    Workspace,
    Agents,
    Tools,
}

impl FeatureGroup {
    pub const ALL: &'static [Self] = &[Self::Workspace, Self::Agents, Self::Tools];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Workspace => "features-group-workspace",
            Self::Agents => "features-group-agents",
            Self::Tools => "features-group-tools",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum FeatureStage {
    StepScreenshots(&'static [(&'static str, &'static str)]),
    ChapterVideo {
        video_id: &'static str,
        demo_slug: &'static str,
        poster: &'static str,
        alt: &'static str,
        starts: &'static [f64],
    },
}

#[derive(PartialEq)]
pub struct FeatureItem {
    pub slug: &'static str,
    pub icon_slug: &'static str,
    pub group: FeatureGroup,
    pub title: &'static str,
    pub lead: &'static str,
    pub command: Option<&'static str>,
    pub steps: [(&'static str, &'static str); 4],
    pub links: &'static [(&'static str, &'static str, &'static str)],
    pub stage: FeatureStage,
}

const CODE_VIDEO_STARTS: &[f64] = &[0.0, 5.0, 10.0, 15.0];

pub const FEATURES: &[FeatureItem] = &[
    FeatureItem {
        slug: "layout",
        icon_slug: "layout",
        group: FeatureGroup::Workspace,
        title: "tmux-like Spaces, Tabs & Split Panes",
        lead: "A nested workspace layout engine combining Spaces, Tabs, and resizable horizontal or vertical Split Panes for web pages, Sessions, and native tools.",
        command: None,
        steps: [
            (
                "Spaces isolate working contexts",
                "Each Space holds its own Project binding, Tabs, and panes; multiple windows can view the same Space with local pane focus.",
            ),
            (
                "Tabs & Stacks store arrangements",
                "Switch between multi-pane arrangements without replacing or resetting neighboring Tabs.",
            ),
            (
                "Independent per-pane history",
                "Every Split Pane runs its own Back/Forward stack and preserves unsaved file buffers across closes.",
            ),
            (
                "Explicit keyboard focus & leader keys",
                "Shortcuts target the focused pane; switching panes never redirects an agent's active Session or working folder.",
            ),
        ],
        links: &[
            ("Ship a PR workflow", "make-a-pr", "/use-cases#make-a-pr"),
            (
                "Flight comparison workflow",
                "book-a-flight",
                "/use-cases#book-a-flight",
            ),
        ],
        stage: FeatureStage::ChapterVideo {
            video_id: "features-layout-video",
            demo_slug: "hero",
            poster: "/screenshots/layout-panes.png",
            alt: "Real Vmux Desktop workspace splitting Session, Git Diff, Terminal, and Browser panes",
            starts: CODE_VIDEO_STARTS,
        },
    },
    FeatureItem {
        slug: "workspace",
        icon_slug: "workspace",
        group: FeatureGroup::Workspace,
        title: "Projects & Persistent Sessions",
        lead: "Bind local folders or Git repositories to Projects, run multiple isolated ACP Sessions per Project, and synchronize selected Profile identities across devices.",
        command: None,
        steps: [
            (
                "Project folder & repo bindings",
                "Group related Sessions under one local directory or Git repository with explicit approval for new folders.",
            ),
            (
                "Multi-Session isolation",
                "Run different ACP providers in parallel Sessions inside the same Project without sharing or clobbering working directories.",
            ),
            (
                "Archive, delete & restore",
                "Archive completed Sessions or restore deleted provider Sessions without interrupting background tasks.",
            ),
            (
                "Opt-in Profile identity sync",
                "Sync selected Profile names across devices while keeping files, credentials, and browser data strictly local.",
            ),
        ],
        links: &[
            ("Ship a PR workflow", "make-a-pr", "/use-cases#make-a-pr"),
            (
                "Extend Vmux",
                "feature-development",
                "/framework#extend-vmux",
            ),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/projects-sessions.png",
                "Projects and persistent ACP Sessions organized in Vmux Desktop",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Active Project Space combining Browser, Sessions, and Knowledge notes",
            ),
            (
                "/screenshots/layout-panes.png",
                "Multi-pane workspace bound to an active repository context",
            ),
            (
                "/screenshots/remote-iphone.png",
                "Opt-in Profile metadata synchronization settings",
            ),
        ]),
    },
    FeatureItem {
        slug: "browser",
        icon_slug: "browser",
        group: FeatureGroup::Workspace,
        title: "Chromium Browser & Agent Toolbar",
        lead: "Real Chromium panes with full web compatibility, shared live DOM context for connected agents, and one-click address-bar workflows.",
        command: Some("/note Summarize this page with references and save to Knowledge"),
        steps: [
            (
                "Full Chromium engine",
                "Standard rendering, cookies, sign-in, search bar, reload, and independent Back/Forward history per split pane.",
            ),
            (
                "Shared live page context",
                "Agents navigate, scroll, and read visible page content via browser_read_page alongside your conversation.",
            ),
            (
                "Address-bar Agent Toolbar",
                "Trigger one-shot feature.ron page workflows like /note with selectable tool permissions next to Bookmark.",
            ),
            (
                "Web & native vmux:// isolation",
                "External websites run as standard web views beside native Vmux tool pages inside the same layout tree.",
            ),
        ],
        links: &[
            ("Compare purchases", "shopping", "/use-cases#shopping"),
            ("Book a flight", "book-a-flight", "/use-cases#book-a-flight"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/browser-shared.png",
                "Real Chromium browser pane running beside an active Vmux workspace",
            ),
            (
                "/screenshots/usecase-shopping.png",
                "Live product page displayed beside a structured comparison note",
            ),
            (
                "/screenshots/usecase-flight.png",
                "Live travel source opened beside a route shortlist",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Chromium pane integrated with Knowledge notes and workspace tools",
            ),
        ]),
    },
    FeatureItem {
        slug: "bookmarks",
        icon_slug: "bookmarks",
        group: FeatureGroup::Workspace,
        title: "Bookmarks & Pins",
        lead: "Top-level quick-access Pins and hierarchical Bookmark folders for organizing external URLs and internal vmux:// pages.",
        command: None,
        steps: [
            (
                "Top-level quick-access Pins",
                "Anchor high-frequency websites and workspace pages at the top of the sidebar across Spaces.",
            ),
            (
                "Nested Bookmark folders",
                "Organize links into collapsible folder and subfolder trees with full path disambiguation in move menus.",
            ),
            (
                "Unified URL & vmux:// support",
                "Save live websites alongside internal routes like vmux://vm/docker/containers or Knowledge notes.",
            ),
            (
                "Agent bookmark tools",
                "Connected agents can list bookmarks, create folders, file links, and pin references on request.",
            ),
        ],
        links: &[
            ("Compare purchases", "shopping", "/use-cases#shopping"),
            ("Plan dinner", "cooking", "/use-cases#cooking"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/layout-panes.png",
                "Sidebar Pins, Bookmark folders, and Spaces in Vmux Desktop",
            ),
            (
                "/screenshots/usecase-shopping.png",
                "Saved product pages organized beside a comparison note",
            ),
            (
                "/screenshots/usecase-flight.png",
                "Saved travel references beside live flight options",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Bookmarks paired with Knowledge notes in one Space",
            ),
        ]),
    },
    FeatureItem {
        slug: "knowledge",
        icon_slug: "knowledge",
        group: FeatureGroup::Workspace,
        title: "3-Tier Knowledge Notes",
        lead: "Local Markdown notes with progressive 3-tier indexing so agents read only the exact section they need and patch updates live beside your workspace.",
        command: None,
        steps: [
            (
                "Tier 0: Compact index",
                "list_knowledge returns paths, titles, tags, and summaries without filling context windows.",
            ),
            (
                "Tier 1: Heading outline",
                "outline_knowledge exposes frontmatter and heading ranges before fetching body prose.",
            ),
            (
                "Tier 2: Section-only reads",
                "read_knowledge(section) loads only the specific heading required for the current step.",
            ),
            (
                "Incremental live patching",
                "patch_knowledge updates a section in place and opens the Markdown note beside the active pane.",
            ),
        ],
        links: &[
            ("Plan dinner", "cooking", "/use-cases#cooking"),
            ("Compare purchases", "shopping", "/use-cases#shopping"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/workspace-overview.png",
                "Markdown Knowledge note open beside a live Chromium browser pane",
            ),
            (
                "/screenshots/usecase-shopping.png",
                "Structured laptop comparison table maintained in Knowledge",
            ),
            (
                "/screenshots/usecase-flight.png",
                "Flight comparison shortlist persisted as a Markdown note",
            ),
            (
                "/screenshots/usecase-cooking.png",
                "Timed recipe and shopping list note stored in Knowledge",
            ),
        ]),
    },
    FeatureItem {
        slug: "remote",
        icon_slug: "remote",
        group: FeatureGroup::Workspace,
        title: "Remote Access & iOS Companion",
        lead: "End-to-end encrypted iOS companion over a zero-storage QUIC relay for resuming Mac Sessions and approving agent tool calls on the go.",
        command: None,
        steps: [
            (
                "QR code device pairing",
                "Pair the iOS companion from the Live header control with time-limited QR codes and instant device revocation.",
            ),
            (
                "End-to-end encrypted QUIC",
                "Inner QUIC sessions terminate on your paired devices; relay.vmux.ai holds zero keys and persists zero content.",
            ),
            (
                "Host-enforced tool approvals",
                "Inspect diffs and unblock waiting shell or write approvals remotely while execution stays on your Mac.",
            ),
            (
                "Session & PTY resumption",
                "Reconnect directly to existing Projects, Sessions, and supported terminals without spawning duplicates.",
            ),
        ],
        links: &[
            ("Privacy policy", "validation-and-release", "/privacy"),
            ("Ship a PR workflow", "make-a-pr", "/use-cases#make-a-pr"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/remote-iphone.png",
                "Vmux Remote Access settings and iOS companion pairing",
            ),
            (
                "/screenshots/agents-approval.png",
                "Tool approval prompt reviewable from desktop or paired iOS device",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Existing host Projects and Sessions accessible remotely",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Local-first desktop workspace synced on demand",
            ),
        ]),
    },
    FeatureItem {
        slug: "agents",
        icon_slug: "agents",
        group: FeatureGroup::Agents,
        title: "Any ACP Agent & Explicit Approvals",
        lead: "Provider-agnostic ACP Sessions supporting Claude, Codex, Gemini, local models, or custom agents with explicit approval gates on mutations.",
        command: None,
        steps: [
            (
                "Zero vendor lock-in",
                "Select Claude, Codex, Gemini, Mistral, OpenCode, Goose, Cline, Ollama, or any ACP binary per Session.",
            ),
            (
                "Explicit write & shell approvals",
                "File edits, shell commands, and folder changes pause with exact arguments visible before execution.",
            ),
            (
                "Permissionless read-only memory",
                "Agents search, outline, and read Knowledge notes without interrupting active work.",
            ),
            (
                "Visible workspace tool execution",
                "Browser navigation, editor edits, Git diffs, and terminal output render live in neighboring panes.",
            ),
        ],
        links: &[
            ("Ship a PR workflow", "make-a-pr", "/use-cases#make-a-pr"),
            ("Compare purchases", "shopping", "/use-cases#shopping"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/agents-approval.png",
                "ACP agent Session showing explicit tool approval controls",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Persistent multi-provider ACP Sessions tied to Projects",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Agent reading browser context and writing structured notes",
            ),
            (
                "/screenshots/usecase-make-a-pr.png",
                "Agent working beside Code Editor and Terminal in one window",
            ),
        ]),
    },
    FeatureItem {
        slug: "code-and-git",
        icon_slug: "code-and-git",
        group: FeatureGroup::Tools,
        title: "Code Editor, Git & Worktrees",
        lead: "Native Rust code editor with LSP diagnostics, multi-caret and Vim bindings, inline Git hunk diffs, and isolated per-task Git worktrees.",
        command: Some("vmux setup"),
        steps: [
            (
                "Native LSP & fast navigation",
                "File tree, filename and full-text search, syntax highlighting, go-to-definition, symbol rename, and diagnostics.",
            ),
            (
                "Inline Git diffs & staging",
                "Inspect changed files, review hunk diffs, stage/unstage changes, and follow commit history natively.",
            ),
            (
                "Isolated per-task worktrees",
                "Branch each Session into its own Git worktree so concurrent tasks never collide on the same checkout.",
            ),
            (
                "Read-only inactive previews",
                "Inspecting external folders stays read-only until explicitly activated for editing.",
            ),
        ],
        links: &[
            ("Ship a PR workflow", "make-a-pr", "/use-cases#make-a-pr"),
            (
                "Vmux Framework",
                "framework-quickstart",
                "/framework#quickstart",
            ),
        ],
        stage: FeatureStage::ChapterVideo {
            video_id: "features-code-git-video",
            demo_slug: "make-a-pr",
            poster: "/screenshots/code-and-git.png",
            alt: "Vmux Code Editor, Git diff, Terminal, and Browser working together",
            starts: CODE_VIDEO_STARTS,
        },
    },
    FeatureItem {
        slug: "terminal-vm",
        icon_slug: "containers",
        group: FeatureGroup::Tools,
        title: "Terminal & Built-in Linux VM",
        lead: "Persistent native local PTYs and an integrated Apple Silicon Linux VM with Docker Compose discovery, streaming logs, and automatic localhost port forwarding.",
        command: Some("vmux container start && docker compose up -d"),
        steps: [
            (
                "Persistent local PTYs",
                "Native shells with Zsh integration, copy-mode, and agent takeover that stay alive across Tab switches.",
            ),
            (
                "Built-in Apple Silicon Linux VM",
                "Native Docker daemon with VM -> Docker -> Containers -> group -> container navigation and persistent guest disks.",
            ),
            (
                "Compose dependency lifecycle",
                "Start or pause the VM, a Compose group, or single containers with automatic dependency readiness checks.",
            ),
            (
                "Automatic localhost port forwarding",
                "Wildcard guest bindings (-p 8080:80) forward automatically to macOS localhost for live Browser inspection.",
            ),
        ],
        links: &[
            (
                "Run local containers",
                "containers",
                "/use-cases#containers",
            ),
            (
                "Extend Vmux",
                "feature-development",
                "/framework#extend-vmux",
            ),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/containers-vm.png",
                "Integrated Apple Silicon Linux VM and Docker Compose manager in Vmux",
            ),
            (
                "/screenshots/usecase-make-a-pr.png",
                "Persistent local terminal running cargo test beside Browser and Code",
            ),
            (
                "/screenshots/code-and-git.png",
                "Code editor and Git view alongside container services",
            ),
            (
                "/screenshots/browser-shared.png",
                "Forwarded localhost endpoint inspected in Vmux Chromium",
            ),
        ]),
    },
];
