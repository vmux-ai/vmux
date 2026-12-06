use super::{FeatureGroup, FeatureItem, FeatureStage, LAYOUT_VIDEO_STARTS};

pub const WORKSPACE_FEATURES: &[FeatureItem] = &[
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
        slug: "layout",
        icon_slug: "layout",
        group: FeatureGroup::Workspace,
        title: "Space → Tab → Pane → Stack",
        lead: "Four simple layers—inspired by tmux—to arrange web pages, notes, and tools without losing your place.",
        command: None,
        steps: [
            (
                "Space",
                "Separate contexts like work, personal, or a project. Each keeps its own tabs and layout.",
            ),
            (
                "Tab",
                "Save an entire multi-pane layout in one tab and switch between them in one click.",
            ),
            (
                "Pane",
                "Split horizontally or vertically to view web pages, code, notes, or terminal side by side.",
            ),
            (
                "Stack",
                "Keep multiple pages stacked inside a single pane, each with its own back/forward history.",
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
            demo_slug: "layout",
            poster: "/screenshots/layout-panes.png",
            alt: "Vmux Desktop demonstrating Space, Tab, split Panes, and Stacks in Light theme",
            starts: LAYOUT_VIDEO_STARTS,
        },
    },
    FeatureItem {
        slug: "start-page",
        icon_slug: "start-page",
        group: FeatureGroup::Workspace,
        title: "Prompt-First Start Page",
        lead: "One clean entry point at vmux://start/—enter a URL, run a slash workflow, or prompt any ACP agent with @ file references.",
        command: None,
        steps: [
            (
                "One input for web & agents",
                "Type any website URL to browse immediately, or describe a task to launch a Session.",
            ),
            (
                "Attach @ files & folders",
                "Mention local files or repository paths directly in the prompt bar.",
            ),
            (
                "Pick provider & project",
                "Select Claude, Codex, Gemini, or any ACP provider and working directory before launching.",
            ),
            (
                "Zero modal clutter",
                "Starts straight inside your active Space and pane layout.",
            ),
        ],
        links: &[
            ("Compare purchases", "shopping", "/use-cases#shopping"),
            ("Ship a PR workflow", "make-a-pr", "/use-cases#make-a-pr"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/workspace-overview.png",
                "Vmux Start page launching directly into a split workspace",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Prompting an ACP Session with project context",
            ),
            (
                "/screenshots/browser-shared.png",
                "Opening a live Chromium page from the Start surface",
            ),
            (
                "/screenshots/layout-panes.png",
                "Arranged panes inside the active Space",
            ),
        ]),
    },
    FeatureItem {
        slug: "command-bar",
        icon_slug: "command-bar",
        group: FeatureGroup::Workspace,
        title: "Command Bar & Keyboard Shortcuts",
        lead: "Navigate Spaces, open URLs, trigger workflows, and customize every direct or tmux-style chord shortcut without leaving the keyboard.",
        command: None,
        steps: [
            (
                "Fuzzy Command Bar",
                "Search pages, commands, tabs, and slash workflows in one keystroke.",
            ),
            (
                "Quick URL bar focus",
                "Jump straight to the active pane address bar to navigate or search.",
            ),
            (
                "Local path navigator",
                "Open files and directories directly from the keyboard.",
            ),
            (
                "Custom shortcut editor",
                "Inspect and remap direct shortcuts, leader keys, and chord timeouts at vmux://shortcuts/.",
            ),
        ],
        links: &[
            ("Layout", "layout", "/features#layout"),
            ("Ship a PR workflow", "make-a-pr", "/use-cases#make-a-pr"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/layout-panes.png",
                "Keyboard-driven multi-pane navigation across Spaces and Tabs",
            ),
            (
                "/screenshots/browser-shared.png",
                "Address bar and quick navigation inside Vmux Chromium",
            ),
            (
                "/screenshots/code-and-git.png",
                "Switching seamlessly between Code, Git, and Terminal panes",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Customizable workspace shortcuts and commands",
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
        slug: "history",
        icon_slug: "history",
        group: FeatureGroup::Workspace,
        title: "Unified Workspace History",
        lead: "Search and reopen any visited website or internal vmux:// tool page across Spaces while keeping all history strictly local.",
        command: None,
        steps: [
            (
                "Web & vmux:// timeline",
                "Browse visited websites and internal tool pages together at vmux://history/.",
            ),
            (
                "Instant title & URL search",
                "Filter past research, docs, and local previews in milliseconds.",
            ),
            (
                "Per-pane navigation stack",
                "Every split pane retains its own Back/Forward trail independently.",
            ),
            (
                "Local-only storage",
                "Browsing history stays encrypted on your Mac and never uploads to external servers.",
            ),
        ],
        links: &[
            ("Browser", "browser", "/features#browser"),
            ("Book a flight", "book-a-flight", "/use-cases#book-a-flight"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/browser-shared.png",
                "Independent back/forward browsing inside split panes",
            ),
            (
                "/screenshots/usecase-flight.png",
                "Reopening prior flight research pages beside notes",
            ),
            (
                "/screenshots/layout-panes.png",
                "Unified web and vmux:// navigation across Spaces",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Local-first workspace history and notes",
            ),
        ]),
    },
    FeatureItem {
        slug: "extensions",
        icon_slug: "extensions",
        group: FeatureGroup::Workspace,
        title: "Chrome Extensions",
        lead: "Install Chrome WebExtensions inside Vmux Chromium with per-profile isolation and transparent host and API permissions.",
        command: None,
        steps: [
            (
                "WebExtension runtime",
                "Install Chrome extensions directly into Vmux Chromium alongside built-in features.",
            ),
            (
                "Per-profile isolation",
                "Keep work, personal, and test extensions completely separate by Profile.",
            ),
            (
                "Transparent permission grants",
                "Inspect host and browser API permissions before enabling any extension.",
            ),
            (
                "Address-bar popups",
                "Access extension actions and popups right from the browser toolbar.",
            ),
        ],
        links: &[
            ("Browser", "browser", "/features#browser"),
            (
                "Extend Vmux",
                "feature-development",
                "/framework#extend-vmux",
            ),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/browser-shared.png",
                "Vmux Chromium toolbar with extension actions beside Bookmarks and Profile",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Profile-scoped browser workspace with extensions",
            ),
            (
                "/screenshots/usecase-shopping.png",
                "Live e-commerce browsing with standard Chromium compatibility",
            ),
            (
                "/screenshots/layout-panes.png",
                "Multiple web panes sharing isolated profile extensions",
            ),
        ]),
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
        slug: "themes-profiles",
        icon_slug: "themes-profiles",
        group: FeatureGroup::Workspace,
        title: "Themes, Profiles & 15 Languages",
        lead: "Tailor Vmux with 6 curated theme presets, Light/Dark/System appearance, isolated Chromium Profiles, and 15 bundled UI languages.",
        command: None,
        steps: [
            (
                "6 built-in themes",
                "Switch live between Default, Paper, Latte, Sakura, Ocean, and Studio Dusk in Light, Dark, or System mode.",
            ),
            (
                "Isolated Profiles",
                "Separate cookies, logins, bookmarks, and local storage across Work, Personal, and Demo profiles.",
            ),
            (
                "15 bundled languages",
                "Instant localization across English, Japanese, German, French, Spanish, Korean, Chinese, Arabic, and more.",
            ),
            (
                "Live preferences",
                "Adjust editor keymaps, terminal color schemes, and layout density without restarting.",
            ),
        ],
        links: &[
            ("UI Gallery", "ui-gallery", "/features#ui-gallery"),
            ("Browser", "browser", "/features#browser"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/layout-panes.png",
                "Vmux Light theme with Side Sheet and profile indicator",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Consistent theming across Browser, Session, and Knowledge notes",
            ),
            (
                "/screenshots/code-and-git.png",
                "Syntax and diff colors harmonized with the active theme",
            ),
            (
                "/screenshots/containers-vm.png",
                "Native Light theme across Docker and Terminal views",
            ),
        ]),
    },
];
