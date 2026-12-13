use std::fs;
use std::path::Path;
use std::process::Command;

use crate::Result;

const INITIAL_FILES: &[(&str, &str)] = &[
    (".gitignore", "/target\nCargo.lock\n/data/*.sqlite\n"),
    (
        "Cargo.toml",
        "[package]\nname = \"pulse-api\"\nversion = \"0.4.0\"\nedition = \"2024\"\n\n[dependencies]\nserde = { version = \"1\", features = [\"derive\"] }\n",
    ),
    (
        "src/main.rs",
        "mod cache;\nmod router;\n\nfn main() {\n    let config = router::RetryPolicy::default();\n    let store = cache::ResponseCache::new(64);\n    println!(\"pulse-api ready: retries={}, cap={}\", config.max_attempts, store.capacity());\n}\n",
    ),
    (
        "src/router.rs",
        "#[derive(Clone, Debug, PartialEq, Eq)]\npub struct RetryPolicy {\n    pub max_attempts: u8,\n    pub base_backoff_ms: u64,\n}\n\nimpl Default for RetryPolicy {\n    fn default() -> Self {\n        Self { max_attempts: 3, base_backoff_ms: 150 }\n    }\n}\n\npub fn backoff_delay_ms(policy: &RetryPolicy, attempt: u8) -> u64 {\n    policy.base_backoff_ms * u64::from(attempt.max(1))\n}\n",
    ),
    (
        "src/cache.rs",
        "use std::collections::HashMap;\n\npub struct ResponseCache {\n    capacity: usize,\n    entries: HashMap<String, String>,\n}\n\nimpl ResponseCache {\n    pub fn new(capacity: usize) -> Self {\n        Self { capacity, entries: HashMap::new() }\n    }\n\n    pub fn capacity(&self) -> usize {\n        self.capacity\n    }\n\n    pub fn get(&self, key: &str) -> Option<&str> {\n        self.entries.get(key).map(String::as_str)\n    }\n}\n",
    ),
    (
        "tests/integration.rs",
        "#[test]\nfn health_check_path() {\n    assert_eq!(\"/v1/health\", \"/v1/health\");\n}\n",
    ),
];

const DIFF_FILES: &[(&str, &str)] = &[
    (
        "src/router.rs",
        "#[derive(Clone, Debug, PartialEq, Eq)]\npub struct RetryPolicy {\n    pub max_attempts: u8,\n    pub base_backoff_ms: u64,\n    pub max_backoff_ms: u64,\n}\n\nimpl Default for RetryPolicy {\n    fn default() -> Self {\n        Self {\n            max_attempts: 4,\n            base_backoff_ms: 150,\n            max_backoff_ms: 2_400,\n        }\n    }\n}\n\npub fn backoff_delay_ms(\n    policy: &RetryPolicy,\n    attempt: u8,\n) -> u64 {\n    let step = attempt.saturating_sub(1).min(6);\n    let factor = 1u64 << u32::from(step);\n    let scaled = policy\n        .base_backoff_ms\n        .saturating_mul(factor);\n    scaled.min(policy.max_backoff_ms)\n}\n",
    ),
    (
        "src/cache.rs",
        "use std::collections::HashMap;\n\npub struct ResponseCache {\n    capacity: usize,\n    entries: HashMap<String, String>,\n}\n\nimpl ResponseCache {\n    pub fn new(capacity: usize) -> Self {\n        Self {\n            capacity: capacity.max(1),\n            entries: HashMap::new(),\n        }\n    }\n\n    pub fn capacity(&self) -> usize {\n        self.capacity\n    }\n\n    pub fn get(&self, key: &str) -> Option<&str> {\n        self.entries.get(key).map(String::as_str)\n    }\n\n    pub fn insert(\n        &mut self,\n        key: String,\n        body: String,\n    ) {\n        let len = self.entries.len();\n        let has_key = self.entries.contains_key(&key);\n        if len >= self.capacity && !has_key {\n            let oldest = self\n                .entries\n                .keys()\n                .next()\n                .cloned();\n            if let Some(first) = oldest {\n                self.entries.remove(&first);\n            }\n        }\n        self.entries.insert(key, body);\n    }\n}\n",
    ),
];

pub(super) struct SeedDriver;

impl SeedDriver {
    pub(super) fn seed_git_workspace(repo_dir: &Path) -> Result<()> {
        let _ = fs::remove_dir_all(repo_dir);
        fs::create_dir_all(repo_dir.join("src"))?;
        fs::create_dir_all(repo_dir.join("tests"))?;
        for (rel, body) in INITIAL_FILES {
            vmux_path::AtomicFile::write_with_mode(repo_dir.join(rel), body.as_bytes(), 0o644)?;
        }
        Self::git(repo_dir, &["init", "-b", "main"])?;
        Self::git(repo_dir, &["config", "user.name", "Gregor"])?;
        Self::git(repo_dir, &["config", "user.email", "gregor@vmux.ai"])?;
        Self::git(repo_dir, &["add", "."])?;
        Self::git(
            repo_dir,
            &[
                "commit",
                "-m",
                "feat: bootstrap pulse-api router and response cache",
            ],
        )?;
        if let Some(parent) = repo_dir.parent() {
            let wt_dir = parent.join("worktree-retry-policy");
            let _ = fs::remove_dir_all(&wt_dir);
            let wt_arg = wt_dir.display().to_string();
            Self::git(
                repo_dir,
                &[
                    "worktree",
                    "add",
                    "-b",
                    "feat/retry-policy",
                    &wt_arg,
                    "main",
                ],
            )?;
        }
        for (rel, body) in DIFF_FILES {
            vmux_path::AtomicFile::write_with_mode(repo_dir.join(rel), body.as_bytes(), 0o644)?;
        }
        Self::seed_sqlite(repo_dir)?;
        Ok(())
    }

    fn seed_sqlite(repo_dir: &Path) -> Result<()> {
        let data_dir = repo_dir.join("data");
        fs::create_dir_all(&data_dir)?;
        let db_path = data_dir.join("pulse.sqlite");
        let _ = fs::remove_file(&db_path);
        let sql = concat!(
            "CREATE TABLE service_metrics (\n",
            "  service TEXT NOT NULL,\n",
            "  region TEXT NOT NULL,\n",
            "  p95_ms INTEGER NOT NULL,\n",
            "  rps INTEGER NOT NULL,\n",
            "  error_rate TEXT NOT NULL,\n",
            "  status TEXT NOT NULL\n",
            ");\n",
            "INSERT INTO service_metrics VALUES\n",
            "  ('billing-worker', 'us-east-1', 61, 420, '0.14%', 'degraded'),\n",
            "  ('webhook-relay', 'ap-northeast-1', 44, 680, '0.04%', 'healthy'),\n",
            "  ('checkout-api', 'us-east-1', 38, 1290, '0.03%', 'healthy'),\n",
            "  ('invoice-pdf', 'eu-west-1', 31, 210, '0.02%', 'healthy'),\n",
            "  ('auth-gateway', 'eu-west-1', 24, 3410, '0.01%', 'healthy'),\n",
            "  ('pulse-api', 'eu-west-1', 18, 4820, '0.02%', 'healthy'),\n",
            "  ('search-index', 'eu-west-1', 15, 1950, '0.00%', 'healthy'),\n",
            "  ('token-issuer', 'us-west-2', 12, 2740, '0.00%', 'healthy'),\n",
            "  ('edge-proxy', 'eu-central-1', 9, 8120, '0.01%', 'healthy'),\n",
            "  ('cache-shard-01', 'eu-west-1', 4, 9640, '0.00%', 'healthy');\n",
            "CREATE TABLE deployments (\n",
            "  id INTEGER PRIMARY KEY,\n",
            "  service TEXT NOT NULL,\n",
            "  sha TEXT NOT NULL,\n",
            "  region TEXT NOT NULL,\n",
            "  deployed_at TEXT NOT NULL\n",
            ");\n",
            "INSERT INTO deployments VALUES\n",
            "  (1, 'pulse-api', '9f4a21c', 'eu-west-1', '2026-12-13 18:10'),\n",
            "  (2, 'billing-worker', '7c81e04', 'us-east-1', '2026-12-13 17:45'),\n",
            "  (3, 'auth-gateway', '3b20d91', 'eu-west-1', '2026-12-13 16:30');\n",
        );
        let out = Command::new("sqlite3").arg(&db_path).arg(sql).output()?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("sqlite3 seed failed: {}", err.trim()).into());
        }
        Ok(())
    }

    pub(super) fn seed_extensions(data_dir: &Path, profile: &str) -> Result<()> {
        let ext_dir = data_dir.join("test/extensions");
        let specs = [
            (
                "bcjindcccaagfpapjjmafapmmgkkhgoa",
                "JSON Formatter",
                "0.7.1",
                true,
            ),
            (
                "fmkadmapgofadopljbjfkapdkoienihi",
                "React Developer Tools",
                "6.1.1",
                true,
            ),
            (
                "hlepfoohegkhhmjieoechaddaejaokhf",
                "Refined GitHub",
                "26.4.12",
                false,
            ),
        ];
        let mut entries = Vec::with_capacity(specs.len());
        for (id, name, version, enabled) in specs {
            let source_dir = ext_dir
                .join("packages")
                .join(id)
                .join(version)
                .join("source");
            fs::create_dir_all(&source_dir)?;
            let manifest = serde_json::json!({
                "manifest_version": 3,
                "name": name,
                "version": version,
                "background": { "service_worker": "bg.js" }
            });
            vmux_path::AtomicFile::write_with_mode(
                source_dir.join("manifest.json"),
                serde_json::to_string_pretty(&manifest)?.as_bytes(),
                0o644,
            )?;
            vmux_path::AtomicFile::write_with_mode(source_dir.join("bg.js"), b"\n", 0o644)?;
            let mut profile_enabled = serde_json::Map::new();
            profile_enabled.insert(profile.to_owned(), serde_json::json!(enabled));
            let mut approved_grants = serde_json::Map::new();
            if enabled {
                approved_grants.insert(
                    profile.to_owned(),
                    serde_json::json!({ "permissions": [], "host_permissions": [] }),
                );
            }
            entries.push(serde_json::json!({
                "id": id,
                "name": name,
                "version": version,
                "popup": null,
                "icon": null,
                "enabled": false,
                "profile_enabled": profile_enabled,
                "profile_pinned": {},
                "permissions": [],
                "optional_permissions": [],
                "host_permissions": [],
                "optional_host_permissions": [],
                "approved_grants": approved_grants,
                "source_hash": "",
                "public_key_b64": null
            }));
        }
        let index = serde_json::json!({ "version": 3, "entries": entries });
        vmux_path::AtomicFile::write_with_mode(
            ext_dir.join("index.json"),
            serde_json::to_string_pretty(&index)?.as_bytes(),
            0o644,
        )?;
        Ok(())
    }

    pub(super) fn seed_vault(data_dir: &Path) -> Result<()> {
        let vault_dir = data_dir.join("test/vault");
        let _ = fs::remove_dir_all(&vault_dir);
        fs::create_dir_all(&vault_dir)?;
        Self::git(&vault_dir, &["init", "-b", "main"])?;
        Self::git(&vault_dir, &["config", "user.name", "Gregor"])?;
        Self::git(&vault_dir, &["config", "user.email", "gregor@vmux.ai"])?;
        Self::git(
            &vault_dir,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/gregor-dev/vmux-vault.git",
            ],
        )?;
        let manifest = "(\n    version: 3,\n    cipher: \"AES-256-GCM\",\n    vault_id: \"demo-vault-01\",\n    index: \"index.enc\",\n)\n";
        vmux_path::AtomicFile::write_with_mode(
            vault_dir.join("vault.ron"),
            manifest.as_bytes(),
            0o644,
        )?;
        Self::git(&vault_dir, &["add", "vault.ron"])?;
        Self::git(&vault_dir, &["commit", "-m", "chore: initialize vault"])?;
        Ok(())
    }

    fn git(dir: &Path, args: &[&str]) -> Result<()> {
        let out = Command::new("git").args(args).current_dir(dir).output()?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(format!("git {} failed: {}", args.join(" "), err.trim()).into());
        }
        Ok(())
    }
}
