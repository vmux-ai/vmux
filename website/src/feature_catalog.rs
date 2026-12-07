use std::sync::LazyLock;

mod connectors;
mod onboarding;
mod tools;
mod workspace;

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
    },
}

#[derive(PartialEq)]
pub struct FeatureItem {
    pub slug: &'static str,
    pub icon_slug: &'static str,
    pub group: FeatureGroup,
    pub subgroup: &'static str,
    pub title: &'static str,
    pub lead: &'static str,
    pub command: Option<&'static str>,
    pub steps: &'static [(&'static str, &'static str)],
    pub links: &'static [(&'static str, &'static str, &'static str)],
    pub stage: FeatureStage,
}

static ALL_FEATURES: LazyLock<Vec<&'static FeatureItem>> = LazyLock::new(|| {
    workspace::WORKSPACE_FEATURES
        .iter()
        .chain(onboarding::ONBOARDING_FEATURES.iter())
        .chain(connectors::CONNECTOR_FEATURES.iter())
        .chain(tools::AGENT_AND_TOOL_FEATURES.iter())
        .collect()
});

pub fn all_features() -> &'static [&'static FeatureItem] {
    &ALL_FEATURES
}
