use super::{FeatureGroup, FeatureItem, FeatureStage};

pub const ONBOARDING_FEATURES: &[FeatureItem] = &[FeatureItem {
    slug: "onboarding",
    icon_slug: "agents",
    group: FeatureGroup::Agents,
    subgroup: "features-sub-agents",
    title: "Conversational Agent Setup & Onboarding",
    lead: "Pick any ACP agent on first launch, sign in via a compact site popup or paste an API key inline inside the conversation, and jump straight into real work with starter prompts.",
    command: None,
    steps: &[
        (
            "Choose any ACP provider",
            "Pick Claude, Codex, Gemini, Mistral, or registry ACP agents directly inside the welcome conversation.",
        ),
        (
            "Connect popup or API key",
            "Authenticate through a compact popup showing domain and favicon, or enter an API key inline with 1/2 shortcuts.",
        ),
        (
            "Pause, resume & persist",
            "Continue, Stop, or Resume setup at any step while confirmed choices stay visible in the transcript.",
        ),
        (
            "Starter prompts on launch",
            "Move straight from setup into curated starter prompts with isolated per-profile development credentials.",
        ),
    ],
    links: &[
        ("Any ACP Agent", "agents", "/features#agents"),
        ("Ship a PR workflow", "make-a-pr", "/use-cases#make-a-pr"),
    ],
    stage: FeatureStage::StepScreenshots(&[
        (
            "/screenshots/agents-approval.png",
            "Conversational ACP agent setup and explicit controls in Vmux Desktop",
        ),
        (
            "/screenshots/projects-sessions.png",
            "Persistent Sessions and route breadcrumbs after completing setup",
        ),
        (
            "/screenshots/workspace-overview.png",
            "Start page transitioning cleanly into an active workspace Session",
        ),
        (
            "/screenshots/usecase-make-a-pr.png",
            "Starter prompt launching real work across Session, Code, and Terminal",
        ),
    ]),
}];
