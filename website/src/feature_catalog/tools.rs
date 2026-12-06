use super::{CODE_VIDEO_STARTS, FeatureGroup, FeatureItem, FeatureStage};

pub const AGENT_AND_TOOL_FEATURES: &[FeatureItem] = &[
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
        slug: "workflows",
        icon_slug: "workflows",
        group: FeatureGroup::Agents,
        title: "Slash Workflows & Reusable Prompts",
        lead: "Turn recurring multi-step tasks into /slash commands declared in feature.ron and run them from the Start page, Command Bar, or Browser toolbar.",
        command: Some("/note Summarize this page with references and save to Knowledge"),
        steps: [
            (
                "One-click /slash triggers",
                "Launch /note or custom workflows from the Browser address bar, Start page, or Command Bar.",
            ),
            (
                "Scoped tool allowlists",
                "Each workflow explicitly declares which read or write tools the agent is allowed to call.",
            ),
            (
                "Central workflow catalog",
                "Browse, inspect, and invoke installed workflows at vmux://workflows/.",
            ),
            (
                "Declarative feature.ron",
                "Ship personal or team workflows without writing custom UI glue.",
            ),
        ],
        links: &[
            (
                "Extend Vmux",
                "feature-development",
                "/framework#extend-vmux",
            ),
            ("Browser", "browser", "/features#browser"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/projects-sessions.png",
                "Inspecting feature.ron workflows and MCP tools alongside a Session",
            ),
            (
                "/screenshots/browser-shared.png",
                "Running a browser page workflow into a Knowledge note",
            ),
            (
                "/screenshots/agents-approval.png",
                "Scoped approval controls during workflow execution",
            ),
            (
                "/screenshots/usecase-shopping.png",
                "Structured Knowledge output produced by a repeatable workflow",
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
        stage: FeatureStage::ChapterVideo {
            video_id: "features-containers-video",
            demo_slug: "containers",
            poster: "/screenshots/containers-vm.png",
            alt: "Integrated Apple Silicon Linux VM and Docker Compose manager in Vmux",
            starts: CODE_VIDEO_STARTS,
        },
    },
    FeatureItem {
        slug: "simulator",
        icon_slug: "simulator",
        group: FeatureGroup::Tools,
        title: "iOS Simulator & Device Streaming",
        lead: "Boot and stream Apple iOS Simulators directly inside a Vmux split pane beside Code, Terminal, and your ACP agent—with native UI automation tools.",
        command: None,
        steps: [
            (
                "Embedded iOS Simulator pane",
                "Open vmux://simulator/ directly next to your editor and terminal instead of juggling floating windows.",
            ),
            (
                "Live frame streaming",
                "View crisp real-time device output inside the same Space and Tab layout.",
            ),
            (
                "Native agent MCP controls",
                "Agents inspect and drive the UI via simulator_screenshot, simulator_tap, simulator_swipe, simulator_type, and simulator_button.",
            ),
            (
                "Fast mobile iteration",
                "Build, test, and visually verify iOS changes side by side with code and logs.",
            ),
        ],
        links: &[
            ("Code & Git", "code-and-git", "/features#code-and-git"),
            (
                "Vmux Framework",
                "framework-quickstart",
                "/framework#quickstart",
            ),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/code-and-git.png",
                "Developing and testing native code alongside split preview panes",
            ),
            (
                "/screenshots/containers-vm.png",
                "Native device and runtime tooling integrated inside Vmux",
            ),
            (
                "/screenshots/agents-approval.png",
                "Agent-assisted UI verification with explicit approvals",
            ),
            (
                "/screenshots/layout-panes.png",
                "Multi-pane workspace combining previews, notes, and terminal",
            ),
        ]),
    },
    FeatureItem {
        slug: "vault",
        icon_slug: "vault",
        group: FeatureGroup::Tools,
        title: "Vault & Local Safe Storage",
        lead: "Store API keys and local credentials encrypted via macOS Keychain at vmux://vault/—strictly local, never uploaded to any cloud server.",
        command: None,
        steps: [
            (
                "macOS Keychain root key",
                "Secrets are encrypted using a hardware-backed macOS Keychain root key.",
            ),
            (
                "Dedicated Vault view",
                "Manage and check credential status cleanly at vmux://vault/ instead of plain-text env files.",
            ),
            (
                "Zero cloud credential sync",
                "Keys and tokens stay strictly on your Mac even when Profile name sync is enabled.",
            ),
            (
                "Explicit agent boundaries",
                "Agents inspect availability via vault_status without ever exfiltrating raw secrets.",
            ),
        ],
        links: &[
            ("Privacy policy", "validation-and-release", "/privacy"),
            ("Remote Access", "remote", "/features#remote"),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/agents-approval.png",
                "Explicit permission boundaries for sensitive local operations",
            ),
            (
                "/screenshots/remote-iphone.png",
                "Local-first security posture across desktop and paired devices",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Profile-isolated local storage on macOS",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Sessions using locally stored credentials safely",
            ),
        ]),
    },
    FeatureItem {
        slug: "remote",
        icon_slug: "remote",
        group: FeatureGroup::Tools,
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
        slug: "inspector",
        icon_slug: "inspector",
        group: FeatureGroup::Tools,
        title: "ECS Inspector & Live Debug",
        lead: "Inspect live Bevy ECS entities, components, runtime graphs, snapshots, and state diffs at vmux://debug/ or directly from an agent via MCP.",
        command: None,
        steps: [
            (
                "Live ECS world tree",
                "Browse active entities and component values in real time at vmux://debug/.",
            ),
            (
                "Runtime & graph inspection",
                "Query running plugins and schedule graphs via inspect_runtimes and inspect_graph.",
            ),
            (
                "Snapshots & state diffs",
                "Capture world snapshots and diff exact mutations with inspect_snapshot and inspect_diff.",
            ),
            (
                "Trace diagnostics",
                "Pair UI events and ECS state changes with inspect_trace to debug complex flows fast.",
            ),
        ],
        links: &[
            (
                "UiState & UiEvent",
                "framework-core-concepts",
                "/framework#state-and-events",
            ),
            (
                "Extend Vmux",
                "feature-development",
                "/framework#extend-vmux",
            ),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/code-and-git.png",
                "Inspecting code changes and live runtime state side by side",
            ),
            (
                "/screenshots/projects-sessions.png",
                "Agent diagnosing feature manifests and runtime behavior",
            ),
            (
                "/screenshots/containers-vm.png",
                "Observing live services and runtime telemetry in split panes",
            ),
            (
                "/screenshots/layout-panes.png",
                "Multi-pane debugging workspace",
            ),
        ]),
    },
    FeatureItem {
        slug: "ui-gallery",
        icon_slug: "ui-gallery",
        group: FeatureGroup::Tools,
        title: "UI Component Gallery",
        lead: "Preview and test shared Vmux SDK Dioxus components live at vmux://ui/ across Light, Dark, and all 6 theme presets.",
        command: None,
        steps: [
            (
                "Live SDK component catalog",
                "Open vmux://ui/ to explore buttons, dialogs, sheets, inputs, and badges interactively.",
            ),
            (
                "6-theme instant preview",
                "Verify every component across Default, Paper, Latte, Sakura, Ocean, and Studio Dusk.",
            ),
            (
                "Interactive state checks",
                "Test keyboard focus, hover transitions, loading skeletons, and empty states live.",
            ),
            (
                "MIT / Apache-2.0 reusable",
                "Build your own Desktop, Web, or Mobile apps with the exact same vmux_ui kit.",
            ),
        ],
        links: &[
            (
                "Themes & Profiles",
                "themes-profiles",
                "/features#themes-profiles",
            ),
            (
                "Vmux Framework",
                "framework-quickstart",
                "/framework#quickstart",
            ),
        ],
        stage: FeatureStage::StepScreenshots(&[
            (
                "/screenshots/layout-panes.png",
                "Shared Vmux UI surfaces rendered in Light theme",
            ),
            (
                "/screenshots/workspace-overview.png",
                "Consistent Dioxus components across Notes, Browser, and Sessions",
            ),
            (
                "/screenshots/agents-approval.png",
                "Interactive approval cards and keyboard navigation controls",
            ),
            (
                "/screenshots/code-and-git.png",
                "Theme-harmonized syntax, diffs, and toolbars",
            ),
        ]),
    },
];
