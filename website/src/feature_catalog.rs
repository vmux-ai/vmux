use std::sync::LazyLock;

use crate::demos::{ClientDemoVariant, DemoClient};
use crate::generated::FEATURE_MDX_SOURCES;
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
pub enum StepMedia {
    Video {
        demo_slug: String,
        poster: String,
        alt: String,
    },
    Screenshot {
        src: String,
        alt: String,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub struct FeatureStep {
    pub head: String,
    pub detail: String,
    pub shortcut: Option<String>,
    pub media: Option<StepMedia>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum FeatureStage {
    StepScreenshots(Vec<(String, String)>),
    StepMedia,
    LiveComponent(String),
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
    pub try_url: Option<String>,
    pub steps: Vec<FeatureStep>,
    pub variants: Vec<ClientDemoVariant>,
    pub links: Vec<(String, String, String)>,
    pub stage: FeatureStage,
    pub extra_blocks: Vec<MdxBlock>,
}

fn parse_client_variant_tag(
    file: &str,
    tag: crate::mdx::MdxTag,
) -> Result<ClientDemoVariant, String> {
    let client = DemoClient::parse(
        tag.attr("client")
            .ok_or_else(|| format!("{file}: ClientVariant missing client"))?,
    )
    .map_err(|e| format!("{file}: {e}"))?;
    let alt = tag.attr("alt").unwrap_or(client.label()).to_string();
    let preview_lines: Vec<String> = if tag.body.trim().is_empty() {
        Vec::new()
    } else {
        tag.body.lines().map(str::to_string).collect()
    };
    Ok(ClientDemoVariant {
        client,
        video: tag.attr("video").map(str::to_string),
        r2_key: None,
        poster: tag.attr("poster").map(str::to_string),
        poster_r2_key: None,
        screenshot: tag.attr("screenshot").map(str::to_string),
        command: tag.attr("command").map(str::to_string),
        preview_lines,
        alt,
    })
}

fn parse_step_tag(file: &str, tag: crate::mdx::MdxTag) -> Result<FeatureStep, String> {
    let head = tag
        .attr("title")
        .ok_or_else(|| format!("{file}: Step missing title"))?
        .to_string();
    let shortcut = tag.attr("shortcut").map(str::to_string);
    let media = if let Some(demo_slug) = tag.attr("demo") {
        Some(StepMedia::Video {
            demo_slug: demo_slug.to_string(),
            poster: tag
                .attr("poster")
                .unwrap_or("/screenshots/workspace-overview.png")
                .to_string(),
            alt: tag.attr("alt").unwrap_or(&head).to_string(),
        })
    } else {
        tag.attr("screenshot").map(|src| StepMedia::Screenshot {
            src: src.to_string(),
            alt: tag.attr("alt").unwrap_or(&head).to_string(),
        })
    };
    Ok(FeatureStep {
        head,
        detail: tag.body,
        shortcut,
        media,
    })
}

fn parse_chapter_video_tag(file: &str, tag: &crate::mdx::MdxTag) -> Result<FeatureStage, String> {
    Ok(FeatureStage::ChapterVideo {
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
    })
}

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
    let try_url = doc.field("try_url").map(str::to_string);

    let mut video: Option<FeatureStage> = None;
    let mut live_component: Option<String> = None;
    let mut screenshots = Vec::new();
    let mut steps = Vec::new();
    let mut variants = Vec::new();
    let mut links = Vec::new();
    let mut extra_blocks = Vec::new();

    for block in doc.blocks {
        match block {
            MdxBlock::Tag(tag) if tag.name == "LiveComponent" => {
                live_component = Some(
                    tag.attr("name")
                        .ok_or_else(|| format!("{file}: LiveComponent missing name"))?
                        .to_string(),
                );
            }
            MdxBlock::Tag(tag) if tag.name == "ChapterVideo" => {
                video = Some(parse_chapter_video_tag(file, &tag)?);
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
                steps.push(parse_step_tag(file, tag)?);
            }
            MdxBlock::Tag(tag) if tag.name == "ClientVariant" => {
                variants.push(parse_client_variant_tag(file, tag)?);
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

    let has_step_media = steps.iter().any(|step| step.media.is_some());
    let stage = if let Some(name) = live_component {
        FeatureStage::LiveComponent(name)
    } else if has_step_media {
        FeatureStage::StepMedia
    } else if let Some(stage) = video {
        stage
    } else {
        FeatureStage::StepScreenshots(screenshots)
    };

    Ok(FeatureItem {
        slug,
        icon_slug,
        group,
        subgroup,
        title,
        lead,
        command,
        try_url,
        steps,
        variants,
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
        assert_eq!(features.len(), 38);
        assert!(
            features
                .iter()
                .all(|f| f.slug != "side-sheet" && f.slug != "agent-toolbar")
        );
        assert_eq!(
            features
                .iter()
                .find(|f| f.slug == "layout")
                .unwrap()
                .steps
                .len(),
            6
        );
        assert!(features.iter().any(|f| f.slug == "annotations"));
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
                    let demo = catalog.find_recorded(demo_slug).unwrap_or_else(|| {
                        panic!(
                            "{} references unknown or unrecorded demo '{}'",
                            item.slug, demo_slug
                        )
                    });
                    assert_eq!(
                        item.steps.len(),
                        demo.chapters.len(),
                        "{} has {} steps but demo '{}' has {} chapters",
                        item.slug,
                        item.steps.len(),
                        demo_slug,
                        demo.chapters.len()
                    );
                }
                FeatureStage::StepMedia => {
                    for (idx, step) in item.steps.iter().enumerate() {
                        match step.media.as_ref() {
                            Some(StepMedia::Video { demo_slug, .. }) => {
                                assert!(
                                    catalog.find_recorded(demo_slug).is_some(),
                                    "{} step {} references unknown or unrecorded demo '{}'",
                                    item.slug,
                                    idx + 1,
                                    demo_slug
                                );
                            }
                            Some(StepMedia::Screenshot { src, .. }) => {
                                assert!(
                                    !src.is_empty(),
                                    "{} step {} empty src",
                                    item.slug,
                                    idx + 1
                                );
                            }
                            None => panic!(
                                "{} uses StepMedia but step {} has no media",
                                item.slug,
                                idx + 1
                            ),
                        }
                    }
                }
                FeatureStage::StepScreenshots(frames) => {
                    assert!(!frames.is_empty(), "{} missing screenshots", item.slug);
                }
                FeatureStage::LiveComponent(name) => {
                    assert!(!name.is_empty(), "{} empty live component name", item.slug);
                }
            }
        }
        let browser = features.iter().find(|f| f.slug == "browser").unwrap();
        assert!(browser.command.is_none());
        assert_eq!(browser.stage, FeatureStage::StepMedia);
        assert!(browser.variants.is_empty());
        let code_editor = features.iter().find(|f| f.slug == "code-editor").unwrap();
        assert!(code_editor.command.is_none());
        assert_eq!(code_editor.stage, FeatureStage::StepMedia);
        let git = features.iter().find(|f| f.slug == "git").unwrap();
        assert_eq!(git.stage, FeatureStage::StepMedia);
        assert!(
            git.variants.iter().any(|v| v.client == DemoClient::Tui),
            "git should expose opt-in TUI variant"
        );
        assert!(features.iter().any(|f| f.slug == "worktrees"));
        let agents = features.iter().find(|f| f.slug == "agents").unwrap();
        assert!(agents.variants.iter().any(|v| v.client == DemoClient::Tui));
        assert!(agents.variants.iter().any(|v| v.client == DemoClient::Cli));
        assert!(
            agents
                .variants
                .iter()
                .any(|v| v.client == DemoClient::Mobile)
        );
        assert!(
            matches!(
                agents.steps.first().and_then(|s| s.media.as_ref()),
                Some(StepMedia::Screenshot { src, .. }) if src == "/screenshots/feature-tools-acp.png"
            ),
            "Any ACP Agent step 1 must showcase Tools > ACP Agents (feature-tools-acp.png)"
        );
        assert!(features.iter().any(|f| f.slug == "approvals"));
        assert!(features.iter().any(|f| f.slug == "compare-sessions"));
        assert!(features.iter().any(|f| f.slug == "local-only-spaces"));
        assert!(features.iter().any(|f| f.slug == "privacy-mask"));
        for item in features {
            assert!(
                !item.title.contains(" & "),
                "feature '{}' uses combined A & B title '{}'; split into single-topic features",
                item.slug,
                item.title
            );
        }
    }

    #[test]
    fn every_feature_try_url_is_valid_deep_link_declared_in_feature_ron() {
        let mut declared_routes = std::collections::BTreeSet::<String>::new();
        for (_crate_name, raw) in crate::generated::FEATURE_RON_ALL_SOURCES {
            for line in raw.lines() {
                let trimmed = line.trim();
                for key in ["url: \"", "manifest_url: \""] {
                    for rest in trimmed.split(key).skip(1) {
                        if let Some((val, _)) = rest.split_once('"') {
                            if val.starts_with("vmux://") {
                                declared_routes.insert(val.to_string());
                            } else if let Some(scheme) = val.strip_suffix("://")
                                && !scheme.is_empty()
                            {
                                declared_routes.insert(format!("vmux://{scheme}/"));
                            }
                        }
                    }
                }
                if let Some(rest) = trimmed.split("route: \"").nth(1)
                    && let Some((route, _)) = rest.split_once('"')
                    && !route.is_empty()
                {
                    declared_routes.insert(format!("vmux://tools/{route}"));
                }
            }
        }
        assert!(
            declared_routes.contains("vmux://tasks/"),
            "vmux.ron scan must discover vmux://tasks/"
        );
        let mut with_try = 0usize;
        for item in all_features() {
            let Some(url) = item.try_url.as_deref() else {
                continue;
            };
            with_try += 1;
            let parsed = vmux_api::deep_link::DeepLinkIntent::parse(url).unwrap_or_else(|err| {
                panic!(
                    "feature '{}' try_url '{}' rejected by DeepLinkIntent::parse: {err}",
                    item.slug, url
                )
            });
            if let vmux_api::deep_link::DeepLinkIntent::OpenPage { url: page_url } = parsed {
                let host_root = page_url
                    .strip_prefix("vmux://")
                    .and_then(|rest| rest.split('/').next())
                    .map(|host| format!("vmux://{host}/"))
                    .unwrap_or_default();
                assert!(
                    declared_routes.contains(&page_url) || declared_routes.contains(&host_root),
                    "feature '{}' try_url '{}' is not declared in any crate vmux.ron",
                    item.slug,
                    page_url
                );
            }
        }
        assert!(
            with_try >= 29,
            "expected >= 29 features with verified try_url, got {with_try}"
        );
    }

    #[test]
    fn every_feature_crate_is_covered_by_demo_or_explicit_accounting() {
        const ACCOUNTED_SIBLING_OR_INFRA: &[&str] = &[
            "vmux_account",
            "vmux_bookmark",
            "vmux_cli",
            "vmux_contract",
            "vmux_explorer",
            "vmux_feature",
            "vmux_flag",
            "vmux_git",
            "vmux_input",
            "vmux_layout",
            "vmux_mcp",
            "vmux_remote",
            "vmux_service",
            "vmux_shortcut",
            "vmux_space",
            "vmux_team",
            "vmux_terminal",
            "vmux_tool",
        ];
        let mut uncovered = Vec::new();
        for (crate_name, raw) in crate::generated::FEATURE_RON_ALL_SOURCES {
            if !crate_name.starts_with("vmux_") {
                continue;
            }
            if !raw.contains("demos:") && !ACCOUNTED_SIBLING_OR_INFRA.contains(crate_name) {
                uncovered.push(*crate_name);
            }
        }
        assert!(
            uncovered.is_empty(),
            "new feature crate(s) missing `demos:` in src/vmux.ron: {uncovered:?}"
        );
    }

    #[test]
    fn related_links_have_distinct_labels_and_valid_targets_on_all_pages() {
        let feature_slugs: std::collections::BTreeSet<&str> =
            all_features().iter().map(|f| f.slug.as_str()).collect();
        for locale in [crate::i18n::Locale::EnUs, crate::i18n::Locale::Ja] {
            for item in all_features() {
                let mut seen = std::collections::BTreeSet::new();
                for (label, _icon, href) in &item.links {
                    if let Some(target) = href.strip_prefix("/features#") {
                        assert!(
                            feature_slugs.contains(target),
                            "feature '{}' links to unknown feature anchor '{href}'",
                            item.slug
                        );
                    }
                    let rendered = crate::site::related_link_label_for(locale, href, label);
                    assert!(
                        seen.insert(rendered.clone()),
                        "feature '{}' ({:?}) renders duplicate related link label '{}' (href='{}')",
                        item.slug,
                        locale,
                        rendered,
                        href
                    );
                }
            }
            for case in &demos::catalog().use_cases {
                let mut seen = std::collections::BTreeSet::new();
                for link in &case.links {
                    if let Some(target) = link.href.strip_prefix("/features#") {
                        assert!(
                            feature_slugs.contains(target),
                            "use-case '{}' links to unknown feature anchor '{}'",
                            case.slug,
                            link.href
                        );
                    }
                    let rendered =
                        crate::site::related_link_label_for(locale, &link.href, &link.label);
                    assert!(
                        seen.insert(rendered.clone()),
                        "use-case '{}' ({:?}) renders duplicate related link label '{}'",
                        case.slug,
                        locale,
                        rendered
                    );
                }
            }
        }
    }

    #[test]
    fn feature_sections_have_distinct_verified_screenshot_sets() {
        let public_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("public");
        let mut seen_sets = std::collections::BTreeMap::<Vec<String>, &str>::new();
        for item in all_features() {
            let mut srcs = Vec::new();
            match &item.stage {
                FeatureStage::StepScreenshots(frames) => {
                    for (src, _) in frames {
                        srcs.push(src.clone());
                    }
                    if frames.len() > 1 {
                        let unique: std::collections::BTreeSet<&str> =
                            frames.iter().map(|(s, _)| s.as_str()).collect();
                        assert!(
                            unique.len() > 1,
                            "feature '{}' repeats the exact same screenshot across all {} steps",
                            item.slug,
                            frames.len()
                        );
                    }
                }
                FeatureStage::StepMedia => {
                    for step in &item.steps {
                        if let Some(StepMedia::Screenshot { src, .. }) = step.media.as_ref() {
                            srcs.push(src.clone());
                        }
                    }
                }
                FeatureStage::ChapterVideo { poster, .. } => {
                    srcs.push(poster.clone());
                }
                FeatureStage::LiveComponent(_) => {}
            }
            for src in &srcs {
                if let Some(rel) = src.strip_prefix('/') {
                    let full = public_dir.join(rel);
                    assert!(
                        full.is_file(),
                        "feature '{}' references missing asset {}",
                        item.slug,
                        full.display()
                    );
                }
            }
            if matches!(
                item.stage,
                FeatureStage::StepScreenshots(_) | FeatureStage::StepMedia
            ) && !srcs.is_empty()
                && let Some(prev) = seen_sets.insert(srcs, item.slug.as_str())
            {
                panic!(
                    "feature '{}' reuses the exact same screenshot list as '{}' — capture dedicated live surfaces instead",
                    item.slug, prev
                );
            }
        }
    }

    #[test]
    fn every_website_screenshot_matches_media_window_aspect_ratio() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("public/screenshots");
        let target_ratio = 1568.0f64 / 964.0f64;
        let max_delta = 0.02f64;
        let mut checked = 0usize;
        for entry in std::fs::read_dir(&dir).expect("read screenshots dir") {
            let path = entry.expect("dir entry").path();
            if path.extension().and_then(|e| e.to_str()) != Some("png") {
                continue;
            }
            let bytes = std::fs::read(&path).expect("read png");
            assert!(
                bytes.len() >= 24 && bytes.get(..8) == Some(b"\x89PNG\r\n\x1a\n"),
                "invalid PNG header in {}",
                path.display()
            );
            let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
            let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
            assert!(w > 0 && h > 0, "zero dimensions in {}", path.display());
            let ratio = f64::from(w) / f64::from(h);
            let delta = ((ratio - target_ratio) / target_ratio).abs();
            assert!(
                delta <= max_delta,
                "screenshot {} is {}x{} (aspect {:.4}, {:.1}% off 1568:964 target {:.4}) — .media-window object-cover will clip chrome",
                path.file_name().unwrap().to_string_lossy(),
                w,
                h,
                ratio,
                delta * 100.0,
                target_ratio
            );
            checked += 1;
        }
        assert!(
            checked >= 40,
            "expected >= 40 PNG screenshots, checked {checked}"
        );
    }

    #[test]
    fn all_features_have_15_locale_step_key_parity_and_unique_headings() {
        let parse_ftl = |source: &str| -> std::collections::BTreeMap<String, String> {
            let mut map = std::collections::BTreeMap::new();
            for line in source.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                if let Some((lhs, rhs)) = trimmed.split_once('=') {
                    map.insert(lhs.trim().to_owned(), rhs.trim().to_owned());
                }
            }
            map
        };
        let en = parse_ftl(crate::i18n::Locale::EnUs.source());
        for &locale in crate::i18n::Locale::ALL {
            let ftl = parse_ftl(locale.source());
            for item in all_features() {
                let mut seen_heads = std::collections::BTreeSet::new();
                for (idx, step) in item.steps.iter().enumerate() {
                    let n = idx + 1;
                    let head_key = format!("feat-{}-s{n}-head", item.slug);
                    let detail_key = format!("feat-{}-s{n}-detail", item.slug);
                    if en.contains_key(&head_key) || en.contains_key(&detail_key) {
                        assert!(
                            ftl.contains_key(&head_key),
                            "locale {} missing '{head_key}' for feature '{}' step {n}",
                            locale.code(),
                            item.slug
                        );
                        assert!(
                            ftl.contains_key(&detail_key),
                            "locale {} missing '{detail_key}' for feature '{}' step {n}",
                            locale.code(),
                            item.slug
                        );
                    }
                    let rendered = ftl
                        .get(&head_key)
                        .map(String::as_str)
                        .unwrap_or(step.head.as_str());
                    assert!(
                        seen_heads.insert(rendered.to_owned()),
                        "locale {} feature '{}' has duplicate step heading '{rendered}' at step {n}",
                        locale.code(),
                        item.slug
                    );
                }
            }
        }
    }
}
