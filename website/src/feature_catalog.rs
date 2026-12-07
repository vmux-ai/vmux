use std::sync::LazyLock;

use crate::mdx::{MdxBlock, MdxDocument};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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

    fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "workspace" => Ok(Self::Workspace),
            "agents" => Ok(Self::Agents),
            "tools" => Ok(Self::Tools),
            other => Err(format!("unknown feature group '{other}'")),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum FeatureStage {
    StepScreenshots(Vec<(String, String)>),
    ChapterVideo {
        video_id: String,
        demo_slug: String,
        poster: String,
        alt: String,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub struct FeatureItem {
    pub slug: String,
    pub icon_slug: String,
    pub group: FeatureGroup,
    pub subgroup: String,
    pub title: String,
    pub lead: String,
    pub command: Option<String>,
    pub steps: Vec<(String, String)>,
    pub links: Vec<(String, String, String)>,
    pub stage: FeatureStage,
    pub extra_blocks: Vec<MdxBlock>,
}

const FEATURE_MDX_SOURCES: &[(&str, &str)] = &[
    (
        "04-start-page.mdx",
        include_str!("../content/features/04-start-page.mdx"),
    ),
    (
        "01-browser.mdx",
        include_str!("../content/features/01-browser.mdx"),
    ),
    (
        "06-knowledge.mdx",
        include_str!("../content/features/06-knowledge.mdx"),
    ),
    (
        "07-bookmarks.mdx",
        include_str!("../content/features/07-bookmarks.mdx"),
    ),
    (
        "08-history.mdx",
        include_str!("../content/features/08-history.mdx"),
    ),
    (
        "09-extensions.mdx",
        include_str!("../content/features/09-extensions.mdx"),
    ),
    (
        "02-layout.mdx",
        include_str!("../content/features/02-layout.mdx"),
    ),
    (
        "05-command-bar.mdx",
        include_str!("../content/features/05-command-bar.mdx"),
    ),
    (
        "03-layout-chrome.mdx",
        include_str!("../content/features/03-layout-chrome.mdx"),
    ),
    (
        "11-themes-profiles.mdx",
        include_str!("../content/features/11-themes-profiles.mdx"),
    ),
    (
        "10-workspace.mdx",
        include_str!("../content/features/10-workspace.mdx"),
    ),
    (
        "14-agents.mdx",
        include_str!("../content/features/14-agents.mdx"),
    ),
    (
        "15-workflows.mdx",
        include_str!("../content/features/15-workflows.mdx"),
    ),
    (
        "13-connectors.mdx",
        include_str!("../content/features/13-connectors.mdx"),
    ),
    (
        "12-onboarding.mdx",
        include_str!("../content/features/12-onboarding.mdx"),
    ),
    (
        "16-code-and-git.mdx",
        include_str!("../content/features/16-code-and-git.mdx"),
    ),
    (
        "17-terminal-vm.mdx",
        include_str!("../content/features/17-terminal-vm.mdx"),
    ),
    (
        "18-simulator.mdx",
        include_str!("../content/features/18-simulator.mdx"),
    ),
    (
        "20-remote.mdx",
        include_str!("../content/features/20-remote.mdx"),
    ),
    (
        "19-vault.mdx",
        include_str!("../content/features/19-vault.mdx"),
    ),
    (
        "21-inspector.mdx",
        include_str!("../content/features/21-inspector.mdx"),
    ),
    (
        "22-ui-gallery.mdx",
        include_str!("../content/features/22-ui-gallery.mdx"),
    ),
];

fn parse_feature_mdx(file: &str, raw: &str) -> Result<FeatureItem, String> {
    let doc = MdxDocument::parse(raw).map_err(|e| format!("{file}: {e}"))?;
    let slug = doc.required("slug").map_err(|e| format!("{file}: {e}"))?;
    let icon_slug = doc.required("icon").map_err(|e| format!("{file}: {e}"))?;
    let group = FeatureGroup::parse(&doc.required("group").map_err(|e| format!("{file}: {e}"))?)?;
    let subgroup = doc
        .required("subgroup")
        .map_err(|e| format!("{file}: {e}"))?;
    let title = doc.required("title").map_err(|e| format!("{file}: {e}"))?;
    let lead = doc.required("lead").map_err(|e| format!("{file}: {e}"))?;
    let command = doc.field("command").map(str::to_string);

    let mut video: Option<FeatureStage> = None;
    let mut screenshots = Vec::new();
    let mut steps = Vec::new();
    let mut links = Vec::new();
    let mut extra_blocks = Vec::new();

    for block in doc.blocks {
        match block {
            MdxBlock::Tag(tag) if tag.name == "ChapterVideo" => {
                video = Some(FeatureStage::ChapterVideo {
                    video_id: tag
                        .attr("id")
                        .ok_or_else(|| format!("{file}: ChapterVideo missing id"))?
                        .to_string(),
                    demo_slug: tag
                        .attr("demo")
                        .ok_or_else(|| format!("{file}: ChapterVideo missing demo"))?
                        .to_string(),
                    poster: tag
                        .attr("poster")
                        .ok_or_else(|| format!("{file}: ChapterVideo missing poster"))?
                        .to_string(),
                    alt: tag
                        .attr("alt")
                        .ok_or_else(|| format!("{file}: ChapterVideo missing alt"))?
                        .to_string(),
                });
            }
            MdxBlock::Tag(tag) if tag.name == "Screenshot" => {
                screenshots.push((
                    tag.attr("src")
                        .ok_or_else(|| format!("{file}: Screenshot missing src"))?
                        .to_string(),
                    tag.attr("alt")
                        .ok_or_else(|| format!("{file}: Screenshot missing alt"))?
                        .to_string(),
                ));
            }
            MdxBlock::Tag(tag) if tag.name == "Step" => {
                let head = tag
                    .attr("title")
                    .ok_or_else(|| format!("{file}: Step missing title"))?
                    .to_string();
                steps.push((head, tag.body));
            }
            MdxBlock::Tag(tag) if tag.name == "RelatedLink" => {
                links.push((
                    tag.attr("label")
                        .ok_or_else(|| format!("{file}: RelatedLink missing label"))?
                        .to_string(),
                    tag.attr("icon")
                        .ok_or_else(|| format!("{file}: RelatedLink missing icon"))?
                        .to_string(),
                    tag.attr("href")
                        .ok_or_else(|| format!("{file}: RelatedLink missing href"))?
                        .to_string(),
                ));
            }
            other => extra_blocks.push(other),
        }
    }

    let stage = match video {
        Some(stage) => stage,
        None => FeatureStage::StepScreenshots(screenshots),
    };

    Ok(FeatureItem {
        slug,
        icon_slug,
        group,
        subgroup,
        title,
        lead,
        command,
        steps,
        links,
        stage,
        extra_blocks,
    })
}

static ALL_FEATURES: LazyLock<Vec<FeatureItem>> = LazyLock::new(|| {
    FEATURE_MDX_SOURCES
        .iter()
        .map(|(file, raw)| parse_feature_mdx(file, raw).expect("valid feature MDX"))
        .collect()
});

pub fn all_features() -> &'static [FeatureItem] {
    &ALL_FEATURES
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos;

    #[test]
    fn all_feature_mdx_files_parse_with_valid_stages_and_demos() {
        let features = all_features();
        assert_eq!(features.len(), 22);
        assert_eq!(features[0].slug, "start-page");
        assert_eq!(features[1].slug, "browser");
        let mut seen_subgroups = Vec::new();
        let mut prev_key: Option<(FeatureGroup, &str)> = None;
        for item in features {
            let key = (item.group, item.subgroup.as_str());
            if prev_key != Some(key) {
                assert!(
                    !seen_subgroups.contains(&key),
                    "non-contiguous feature subgroup {:?} on {}",
                    key,
                    item.slug
                );
                seen_subgroups.push(key);
                prev_key = Some(key);
            }
        }
        let catalog = demos::catalog();
        for item in features {
            assert!(!item.slug.is_empty());
            assert!(!item.steps.is_empty(), "{} missing steps", item.slug);
            match &item.stage {
                FeatureStage::ChapterVideo { demo_slug, .. } => {
                    assert!(
                        catalog.find(demo_slug).is_some(),
                        "{} references unknown demo '{}'",
                        item.slug,
                        demo_slug
                    );
                }
                FeatureStage::StepScreenshots(frames) => {
                    assert!(!frames.is_empty(), "{} missing screenshots", item.slug);
                }
            }
        }
    }
}
