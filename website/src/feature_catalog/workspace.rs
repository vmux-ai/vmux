use super::{FeatureGroup, FeatureItem, FeatureStage};

pub const WORKSPACE_FEATURES: &[FeatureItem] = &[
    FeatureItem {
        slug: "browser",
        icon_slug: "browser",
        group: FeatureGroup::Workspace,
        subgroup: "features-sub-browsing",
        title: "Chromium Browser & Agent Toolbar",
        lead: "Real Chromium panes with full web compatibility, shared live DOM context for connected agents, and one-click address-bar workflows.",
        command: Some("/note Summarize this page with references and save to Knowledge"),
        steps: &[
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
        ],
        links: &[
            ("Compare purchases", "shopping", "/use-cases#shopping"),
            ("Book a flight", "book-a-flight", "/use-cases#book-a-flight"),
        ],
        stage: FeatureStage::ChapterVideo {
            video_id: "features-browser-video",
            demo_slug: "browser",
            poster: "/screenshots/browser-shared.png",
            alt: "Starting from Vmux Start Page, searching the web, opening Apple Store, and splitting a Knowledge note beside it",
        },
    },
    FeatureItem {
        slug: "layout",
        icon_slug: "layout",
        group: FeatureGroup::Workspace,
        subgroup: "features-sub-layout",
        title: "Window → Space → Tab → Pane → Stack",
        lead: "Five simple layers—inspired by tmux—to arrange web pages, notes, and tools across displays without losing your place.",
        command: None,
        steps: &[
            (
                "Window",
                "Open independent OS windows across displays, each attached to its own Space and layout.",
            ),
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
            alt: "Vmux Desktop demonstrating Window, Space, Tab, split Panes, and Stacks in Light theme",
        },
    },
    FeatureItem {
        slug: "layout-chrome",
        icon_slug: "layout",
        group: FeatureGroup::Workspace,
        subgroup: "features-sub-layout",
        title: "Header Breadcrumb & Side Sheet",
        lead: "Navigate where you are with the floating Space › Tab › Page header breadcrumb and collapsible Side Sheet without crowding your workspace.",
        command: None,
        steps: &[
            (
                "Header Breadcrumb & Controls",
                "See the active Space, Tab, and page breadcrumb alongside Back/Forward, Bookmark, Pin, Profile switcher, and Extensions.",
            ),
            (
                "Collapsible Side Sheet",
                "Toggle the floating left card stack (⌘B) for the Space switcher, Bookmarks & Pins, and per-pane Stack outline.",
            ),
        ],
        links: &[
            ("Layout", "layout", "/features#layout"),
            ("Bookmarks", "bookmarks", "/features#bookmarks"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/layout-panes.png",
                "Floating Header Breadcrumb and Side Sheet framing split panes in Light theme",
            ),
            (
                "/screenshots/feature-start-page.png",
                "Collapsible Side Sheet with Space switcher, Bookmarks, and Stack cards",
            ),
        ]),
    },
    FeatureItem {
        slug: "start-page",
        icon_slug: "start-page",
        group: FeatureGroup::Workspace,
        subgroup: "features-sub-layout",
        title: "Prompt-First Start Page",
        lead: "One clean entry point at vmux://start/—enter a URL, run a slash workflow, or prompt any ACP agent with @ file references.",
        command: None,
        steps: &[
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
        ],
        links: &[
            ("Compare purchases", "shopping", "/use-cases#shopping"),
            ("Ship a PR workflow", "make-a-pr", "/use-cases#make-a-pr"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/feature-start-page.png",
                "Vmux Start page launching directly into web browsing or an ACP Session",
            ),
            (
                "/screenshots/browser-shared.png",
                "Opening a live Chromium page from the Start surface",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Prompting an ACP Session with project context",
            ),
        ]),
    },
    FeatureItem {
        slug: "command-bar",
        icon_slug: "command-bar",
        group: FeatureGroup::Workspace,
        subgroup: "features-sub-layout",
        title: "Command Bar & Keyboard Shortcuts",
        lead: "Navigate Spaces, open URLs, trigger workflows, and customize every direct or tmux-style chord shortcut without leaving the keyboard.",
        command: None,
        steps: &[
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
                "/screenshots/feature-command-bar.png",
                "Keyboard Shortcuts and Command Bar bindings inside Vmux",
            ),
            (
                "/screenshots/feature-start-page.png",
                "Quick URL navigation inside Vmux Chromium",
            ),
            (
                "/screenshots/code-and-git.png",
                "Switching seamlessly between Code, Git, and Terminal panes",
            ),
            (
                "/screenshots/feature-command-bar.png",
                "161 customizable workspace shortcuts at vmux://shortcuts/",
            ),
        ]),
    },
    FeatureItem {
        slug: "knowledge",
        icon_slug: "knowledge",
        group: FeatureGroup::Workspace,
        subgroup: "features-sub-browsing",
        title: "Knowledge Notes",
        lead: "A fast local Markdown notebook right beside your browser—updated live as you and your agent research.",
        command: None,
        steps: &[
            (
                "Plain local Markdown",
                "Notes live on your Mac as standard Markdown files with tags, tables, and frontmatter—yours forever.",
            ),
            (
                "Updated live beside your work",
                "Your agent reads only the relevant section and patches comparisons or summaries right next to your active page.",
            ),
            (
                "Instant recall across Spaces",
                "Search past research, recipes, specs, and project notes from any Space in seconds.",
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
        subgroup: "features-sub-browsing",
        title: "Bookmarks & Pins",
        lead: "Top-level quick-access Pins and hierarchical Bookmark folders for organizing external URLs and internal vmux:// pages.",
        command: None,
        steps: &[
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
        subgroup: "features-sub-browsing",
        title: "Unified Workspace History",
        lead: "Search and reopen any visited website or internal vmux:// tool page across Spaces while keeping all history strictly local.",
        command: None,
        steps: &[
            (
                "Web & vmux:// timeline",
                "Browse visited websites and internal tool pages together at vmux://history/.",
            ),
            (
                "Instant title & URL search",
                "Filter past research, docs, and local previews in milliseconds.",
            ),
        ],
        links: &[
            ("Browser", "browser", "/features#browser"),
            ("Book a flight", "book-a-flight", "/use-cases#book-a-flight"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/feature-history.png",
                "Unified web and vmux:// browsing timeline at vmux://history/",
            ),
            (
                "/screenshots/feature-history.png",
                "Instant title and URL filtering across visited pages",
            ),
        ]),
    },
    FeatureItem {
        slug: "extensions",
        icon_slug: "extensions",
        group: FeatureGroup::Workspace,
        subgroup: "features-sub-browsing",
        title: "Chrome Extensions",
        lead: "Install Chrome WebExtensions inside Vmux Chromium with per-profile isolation and transparent host and API permissions.",
        command: None,
        steps: &[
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
                "/screenshots/feature-themes-profiles.png",
                "Profile-scoped browser settings and extension controls at vmux://settings/",
            ),
            (
                "/screenshots/feature-themes-profiles.png",
                "Profile-scoped browser settings and isolation",
            ),
            (
                "/screenshots/feature-start-page.png",
                "Address-bar toolbar with extensions beside Bookmarks and Profile",
            ),
        ]),
    },
    FeatureItem {
        slug: "workspace",
        icon_slug: "workspace",
        group: FeatureGroup::Workspace,
        subgroup: "features-sub-env",
        title: "Projects & Persistent Sessions",
        lead: "Bind local folders or Git repositories to Projects, run multiple isolated ACP Sessions per Project, and synchronize selected Profile identities across devices.",
        command: None,
        steps: &[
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
        subgroup: "features-sub-env",
        title: "Themes, Profiles & 15 Languages",
        lead: "Tailor Vmux with 6 curated theme presets, Light/Dark/System appearance, isolated Chromium Profiles, and 15 bundled UI languages.",
        command: None,
        steps: &[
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
        ],
        links: &[
            ("UI Gallery", "ui-gallery", "/features#ui-gallery"),
            ("Browser", "browser", "/features#browser"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/feature-themes-profiles.png",
                "Settings Appearance panel showing all 6 theme presets, Light/Dark mode, and language selection",
            ),
            (
                "/screenshots/feature-ui-gallery.png",
                "Consistent theming across shared Vmux UI components",
            ),
            (
                "/screenshots/layout-panes.png",
                "Light theme with Side Sheet and profile indicator",
            ),
        ]),
    },
];
