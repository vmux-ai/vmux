use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use super::spec::{DemoSpec, ScenarioCatalog};
use super::sync::ManifestSummary;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StaleDemoItem {
    pub slug: String,
    pub recorded_fingerprint: Option<String>,
    pub current_fingerprint: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StaleAuditReport {
    pub current_ui_hash: String,
    pub stale: Vec<StaleDemoItem>,
    pub fresh: Vec<String>,
}

impl StaleAuditReport {
    pub(crate) fn stale_slugs(&self) -> Vec<String> {
        self.stale.iter().map(|item| item.slug.clone()).collect()
    }

    pub(crate) fn format_markdown(&self) -> String {
        let mut out = String::from("### Demo Freshness Audit\n\n");
        out.push_str(&format!(
            "- UI fingerprint: `{}`\n- Fresh: **{}** · Stale: **{}**\n",
            self.current_ui_hash,
            self.fresh.len(),
            self.stale.len()
        ));
        if self.stale.is_empty() {
            out.push_str("\nAll recorded demos match current UI and scenario sources.\n");
            return out;
        }
        out.push_str("\n| Demo | Recorded | Current |\n| --- | --- | --- |\n");
        for item in &self.stale {
            let rec = item.recorded_fingerprint.as_deref().unwrap_or("*(none)*");
            out.push_str(&format!(
                "| `{}` | `{rec}` | `{}` |\n",
                item.slug, item.current_fingerprint
            ));
        }
        let slugs = self.stale_slugs().join(",");
        out.push_str(&format!(
            "\nRe-record stale demos on macOS with:\n```bash\nvmux dx demo --only-stale\n# or explicitly:\nvmux dx demo --only {slugs}\n```\n"
        ));
        out
    }
}

pub(crate) struct WatchedFilesHasher<'a>(pub &'a [(String, Vec<u8>)]);

impl WatchedFilesHasher<'_> {
    pub(crate) fn compute(&self) -> String {
        let mut sorted: Vec<&(String, Vec<u8>)> = self.0.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(&b.0));
        let mut hasher = Sha256::new();
        for (rel, bytes) in sorted {
            hasher.update(rel.as_bytes());
            hasher.update([0u8]);
            hasher.update(bytes);
            hasher.update([0u8]);
        }
        String::from(HexPrefix(&hasher.finalize()))
    }
}

pub(crate) struct DemoScenarioHash<'a> {
    pub demo: &'a DemoSpec,
    pub base_ui_hash: &'a str,
    pub demo_ui_hash: Option<&'a str>,
}

impl From<DemoScenarioHash<'_>> for String {
    fn from(req: DemoScenarioHash<'_>) -> Self {
        let DemoScenarioHash {
            demo,
            base_ui_hash,
            demo_ui_hash,
        } = req;
        let mut hasher = Sha256::new();
        hasher.update(demo.slug.as_bytes());
        hasher.update([0u8]);
        if let Some(space) = demo.space_name.as_deref() {
            hasher.update(space.as_bytes());
        }
        hasher.update([0u8]);
        if let Some(agent) = demo.agent.as_deref() {
            hasher.update(agent.as_bytes());
        }
        hasher.update([0u8]);
        for step in &demo.steps {
            hasher.update(step.action.as_bytes());
            hasher.update([0u8]);
            if let Some(url) = step.url.as_deref() {
                hasher.update(url.as_bytes());
            }
            hasher.update([0u8]);
            if let Some(prompt) = step.prompt.as_deref() {
                hasher.update(prompt.as_bytes());
            }
            hasher.update([0u8]);
            if let Some(cmd) = step.terminal_command.as_deref() {
                hasher.update(cmd.as_bytes());
            }
            hasher.update([0u8]);
            for pane in &step.panes {
                hasher.update(pane.kind.as_bytes());
                hasher.update(b":");
                hasher.update(pane.url.as_bytes());
                hasher.update([0u8]);
            }
        }
        let scope = demo_ui_hash.unwrap_or("-");
        format!(
            "{base_ui_hash}:{scope}:{}",
            String::from(HexPrefix(&hasher.finalize()))
        )
    }
}

pub(crate) struct StaleAuditor<'a>(pub &'a ScenarioCatalog);

impl StaleAuditor<'_> {
    pub(crate) fn fingerprints(
        &self,
        base_ui_hash: &str,
        demo_ui_hashes: &BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        self.0
            .demos
            .iter()
            .map(|demo| {
                let scope = demo_ui_hashes.get(&demo.slug).map(String::as_str);
                (
                    demo.slug.clone(),
                    String::from(DemoScenarioHash {
                        demo,
                        base_ui_hash,
                        demo_ui_hash: scope,
                    }),
                )
            })
            .collect()
    }

    pub(crate) fn audit(
        &self,
        base_ui_hash: &str,
        demo_ui_hashes: &BTreeMap<String, String>,
        manifest: &ManifestSummary,
    ) -> StaleAuditReport {
        let mut stale = Vec::new();
        let mut fresh = Vec::new();
        for demo in &self.0.demos {
            let scope = demo_ui_hashes.get(&demo.slug).map(String::as_str);
            let current = String::from(DemoScenarioHash {
                demo,
                base_ui_hash,
                demo_ui_hash: scope,
            });
            let recorded = manifest.ui_fingerprints.get(&demo.slug).cloned();
            if recorded.as_deref() == Some(current.as_str()) {
                fresh.push(demo.slug.clone());
            } else {
                stale.push(StaleDemoItem {
                    slug: demo.slug.clone(),
                    recorded_fingerprint: recorded,
                    current_fingerprint: current,
                });
            }
        }
        StaleAuditReport {
            current_ui_hash: base_ui_hash.to_owned(),
            stale,
            fresh,
        }
    }
}

struct HexPrefix<'a>(&'a [u8]);

impl From<HexPrefix<'_>> for String {
    fn from(prefix: HexPrefix<'_>) -> Self {
        let mut out = String::with_capacity(16);
        for byte in prefix.0.iter().take(8) {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_catalog() -> ScenarioCatalog {
        r#"(
            defaults: (
                target_duration_sec: 20.0,
                max_width: 1440,
                profile: "gregor",
                appearance_mode: "light",
                appearance_preset: "default",
                locale: "en-US",
                desktop_binary: "vmux_desktop",
                cli_binary: "vmux",
                internal_scheme: "vmux://",
                watch_paths: ["ui/theme.css"],
            ),
            agents: [(id: "codex", label: "Codex", command: "npx", args: [])],
            demos: [
                (
                    slug: "cooking",
                    space_name: "Kitchen",
                    agent: "codex",
                    watch_paths: ["feature/knowledge/src"],
                    steps: [(action: "start_session", prompt: "Plan dinner", hold_sec: 2.0)],
                ),
                (
                    slug: "layout",
                    space_name: Some("Work"),
                    steps: [(action: "open_page", url: Some("vmux://spaces/"), hold_sec: 2.0)],
                ),
            ],
        )"#
        .parse()
        .unwrap()
    }

    #[test]
    fn watched_ui_change_invalidates_demos_and_scenario_change_invalidates_only_target() {
        let catalog = sample_catalog();
        let v1_files = vec![(
            "ui/theme.css".to_owned(),
            b":root { --card: #fff; }\n".to_vec(),
        )];
        let hash_v1 = WatchedFilesHasher(&v1_files).compute();
        let mut demo_hashes = BTreeMap::new();
        let cooking_ui_v1 = WatchedFilesHasher(&[(
            "feature/knowledge/src/ui.rs".to_owned(),
            b"fn note() {}\n".to_vec(),
        )])
        .compute();
        demo_hashes.insert("cooking".to_owned(), cooking_ui_v1.clone());

        let fps = StaleAuditor(&catalog).fingerprints(&hash_v1, &demo_hashes);
        assert!(fps["cooking"].starts_with(&format!("{hash_v1}:{cooking_ui_v1}:")));
        assert!(fps["layout"].starts_with(&format!("{hash_v1}:-:")));
        let manifest = ManifestSummary {
            chapter_counts: BTreeMap::new(),
            ui_fingerprints: fps.clone(),
        };

        let clean = StaleAuditor(&catalog).audit(&hash_v1, &demo_hashes, &manifest);
        assert!(clean.stale.is_empty());
        assert_eq!(clean.fresh, vec!["cooking", "layout"]);

        let mut demo_hashes_v2 = BTreeMap::new();
        demo_hashes_v2.insert(
            "cooking".to_owned(),
            WatchedFilesHasher(&[(
                "feature/knowledge/src/ui.rs".to_owned(),
                b"fn note_v2() {}\n".to_vec(),
            )])
            .compute(),
        );
        let only_cooking_crate = StaleAuditor(&catalog).audit(&hash_v1, &demo_hashes_v2, &manifest);
        assert_eq!(only_cooking_crate.stale_slugs(), vec!["cooking"]);
        assert_eq!(only_cooking_crate.fresh, vec!["layout"]);

        let mut modified = catalog.clone();
        modified.demos[0].steps[0].prompt = Some("Plan quick lunch".into());
        let only_cooking = StaleAuditor(&modified).audit(&hash_v1, &demo_hashes, &manifest);
        assert_eq!(only_cooking.stale_slugs(), vec!["cooking"]);
        assert_eq!(only_cooking.fresh, vec!["layout"]);

        let v2_files = vec![(
            "ui/theme.css".to_owned(),
            b":root { --card: #fafafa; }\n".to_vec(),
        )];
        let hash_v2 = WatchedFilesHasher(&v2_files).compute();
        assert_ne!(hash_v1, hash_v2);
        let all_stale = StaleAuditor(&catalog).audit(&hash_v2, &demo_hashes, &manifest);
        assert_eq!(all_stale.stale_slugs(), vec!["cooking", "layout"]);
        assert!(
            all_stale
                .format_markdown()
                .contains("vmux dx demo --only-stale")
        );
    }
}
