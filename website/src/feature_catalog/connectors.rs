use super::{FeatureGroup, FeatureItem, FeatureStage};

pub const CONNECTOR_FEATURES: &[FeatureItem] = &[FeatureItem {
    slug: "connectors",
    icon_slug: "tools",
    group: FeatureGroup::Tools,
    subgroup: "features-sub-dev",
    title: "Connectors & Shared Conversational Setup",
    lead: "Connect GitHub, Linear, Notion, Slack, or custom MCP servers once in Tools and share them across every ACP agent Session with explicit per-session scopes and guided OAuth or token setup.",
    command: None,
    steps: &[
        (
            "One catalog for MCP connectors",
            "Browse curated connectors or add custom stdio and remote MCP servers directly from vmux://tools/.",
        ),
        (
            "Shared conversational sign-in",
            "Authenticate through OAuth popups or inline token entry using the same calm conversational setup flow as agents.",
        ),
        (
            "Per-Session tool scopes",
            "Enable or pause connected services per Session so every agent receives only the tools you allow.",
        ),
        (
            "Health checks & instant reconnect",
            "Inspect connector status, refresh expired credentials, or revoke access from a single control surface.",
        ),
    ],
    links: &[
        ("Onboarding", "onboarding", "/features#onboarding"),
        ("Any ACP Agent", "agents", "/features#agents"),
    ],
    stage: FeatureStage::StepScreenshots(&[
        (
            "/screenshots/agents-approval.png",
            "Guided conversational connector setup and explicit tool approvals in Vmux Desktop",
        ),
        (
            "/screenshots/projects-sessions.png",
            "Sharing connected MCP services across persistent ACP Sessions",
        ),
        (
            "/screenshots/workspace-overview.png",
            "Workspace panes working alongside connected external services",
        ),
        (
            "/screenshots/usecase-make-a-pr.png",
            "Agents using connected GitHub and Linear tools inside one workspace",
        ),
    ]),
}];
