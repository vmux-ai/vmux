use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::Result;

use super::spec::{DemoSpec, ScenarioCatalog};
use super::sync::ManifestSummary;

const MAX_WATCHED_FILE_BYTES: u64 = 8 * 1024 * 1024;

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

pub(crate) struct DemoFingerprintRoot<'a>(pub &'a Path);

impl DemoFingerprintRoot<'_> {
    pub(crate) fn hash_watched_paths(&self, watch_paths: &[String]) -> Result<String> {
        let mut files = Vec::<PathBuf>::new();
        for raw in watch_paths {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let target = self.0.join(trimmed);
            if target.is_file() {
                files.push(target);
            } else if target.is_dir() {
                Self::collect_dir(&target, &mut files)?;
            }
        }
        files.sort();
        files.dedup();
        let mut hasher = Sha256::new();
        for path in &files {
            let rel = path
                .strip_prefix(self.0)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            hasher.update(rel.as_bytes());
            hasher.update([0u8]);
            let bytes = vmux_path::BoundedFile::read_regular(path, MAX_WATCHED_FILE_BYTES)?;
            hasher.update(&bytes);
            hasher.update([0u8]);
        }
        Ok(HexPrefix(&hasher.finalize()).short_hex())
    }

    fn collect_dir(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            entries.push(entry?.path());
        }
        entries.sort();
        for path in entries {
            if path.is_dir() {
                Self::collect_dir(&path, out)?;
            } else if path.is_file() {
                out.push(path);
            }
        }
        Ok(())
    }
}

pub(crate) struct DemoScenarioHash<'a>(pub &'a DemoSpec);

impl DemoScenarioHash<'_> {
    pub(crate) fn compute(&self, base_ui_hash: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.0.slug.as_bytes());
        hasher.update([0u8]);
        if let Some(space) = self.0.space_name.as_deref() {
            hasher.update(space.as_bytes());
        }
        hasher.update([0u8]);
        if let Some(agent) = self.0.agent.as_deref() {
            hasher.update(agent.as_bytes());
        }
        hasher.update([0u8]);
        for step in &self.0.steps {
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
        format!(
            "{base_ui_hash}:{}",
            HexPrefix(&hasher.finalize()).short_hex()
        )
    }
}

pub(crate) struct StaleAuditor<'a>(pub &'a ScenarioCatalog);

impl StaleAuditor<'_> {
    pub(crate) fn fingerprints(&self, base_ui_hash: &str) -> BTreeMap<String, String> {
        self.0
            .demos
            .iter()
            .map(|demo| {
                (
                    demo.slug.clone(),
                    DemoScenarioHash(demo).compute(base_ui_hash),
                )
            })
            .collect()
    }

    pub(crate) fn audit(&self, base_ui_hash: &str, manifest: &ManifestSummary) -> StaleAuditReport {
        let mut stale = Vec::new();
        let mut fresh = Vec::new();
        for demo in &self.0.demos {
            let current = DemoScenarioHash(demo).compute(base_ui_hash);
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

impl HexPrefix<'_> {
    fn short_hex(self) -> String {
        let mut out = String::with_capacity(16);
        for byte in self.0.iter().take(8) {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_catalog() -> ScenarioCatalog {
        ron::from_str(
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
                        space_name: Some("Kitchen"),
                        agent: Some("codex"),
                        steps: [(action: "start_session", prompt: Some("Plan dinner"), hold_sec: 2.0)],
                    ),
                    (
                        slug: "layout",
                        space_name: Some("Work"),
                        steps: [(action: "open_page", url: Some("vmux://spaces/"), hold_sec: 2.0)],
                    ),
                ],
            )"#,
        )
        .unwrap()
    }

    #[test]
    fn watched_ui_change_invalidates_demos_and_scenario_change_invalidates_only_target() {
        let dir = tempfile::tempdir().unwrap();
        let theme = dir.path().join("ui/theme.css");
        vmux_path::AtomicFile::write_with_mode(&theme, b":root { --card: #fff; }\n", 0o644)
            .unwrap();

        let catalog = sample_catalog();
        let hash_v1 = DemoFingerprintRoot(dir.path())
            .hash_watched_paths(&catalog.defaults.watch_paths)
            .unwrap();
        let fps = StaleAuditor(&catalog).fingerprints(&hash_v1);
        assert!(
            fps.values()
                .all(|fp| fp.starts_with(&format!("{hash_v1}:")))
        );
        let manifest = ManifestSummary {
            chapter_counts: BTreeMap::new(),
            ui_fingerprints: fps.clone(),
        };

        let clean = StaleAuditor(&catalog).audit(&hash_v1, &manifest);
        assert!(clean.stale.is_empty());
        assert_eq!(clean.fresh, vec!["cooking", "layout"]);

        let mut modified = catalog.clone();
        modified.demos[0].steps[0].prompt = Some("Plan quick lunch".into());
        let only_cooking = StaleAuditor(&modified).audit(&hash_v1, &manifest);
        assert_eq!(only_cooking.stale_slugs(), vec!["cooking"]);
        assert_eq!(only_cooking.fresh, vec!["layout"]);

        vmux_path::AtomicFile::write_with_mode(&theme, b":root { --card: #fafafa; }\n", 0o644)
            .unwrap();
        let hash_v2 = DemoFingerprintRoot(dir.path())
            .hash_watched_paths(&catalog.defaults.watch_paths)
            .unwrap();
        assert_ne!(hash_v1, hash_v2);
        let all_stale = StaleAuditor(&catalog).audit(&hash_v2, &manifest);
        assert_eq!(all_stale.stale_slugs(), vec!["cooking", "layout"]);
        assert!(
            all_stale
                .format_markdown()
                .contains("vmux dx demo --only-stale")
        );
    }
}
