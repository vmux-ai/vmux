use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use vmux_profile::storage::STORAGE_CATALOG;

use crate::Result;
use crate::demo::run::batch::DEMO_EXTENSIONS;
use crate::demo::run::stage::{CleanClaudeSettings, CodexConfig, VibeConfig};

const INITIAL_FILES: &[(&str, &str)] = &[
    (".gitignore", "/target\nCargo.lock\n/data/*.sqlite\n"),
    (
        "Cargo.toml",
        "[package]\nname = \"pulse-api\"\nversion = \"0.4.0\"\nedition = \"2024\"\n",
    ),
    (
        "src/main.rs",
        "#![allow(dead_code)]\nmod cache;\nmod router;\n\nfn main() {\n    let policy = router::RetryPolicy::default();\n    let delay = router::backoff_delay_ms(&policy, 2);\n    let mut store = cache::ResponseCache::new(64);\n    store.insert(\"/v1/health\".into(), \"ok\".into());\n    let hit = store.get(\"/v1/health\").unwrap_or(\"miss\");\n    println!(\"pulse-api ready: delay={}ms, cap={}, health={}\", delay, store.capacity(), hit);\n}\n",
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
    (
        "src/counter.rs",
        "#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]\npub struct CounterUiState {\n    pub count: i32,\n    pub locked: bool,\n}\n\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct IncrementCounter {\n    pub delta: i32,\n}\n\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct ToggleLock;\n\npub fn apply_increment(state: &mut CounterUiState, event: IncrementCounter) {\n    if !state.locked {\n        state.count += event.delta;\n    }\n}\n\npub fn apply_toggle_lock(state: &mut CounterUiState, _event: ToggleLock) {\n    state.locked = !state.locked;\n}\n",
    ),
    (
        "tests/counter_state.rs",
        "#[path = \"../src/counter.rs\"]\nmod counter;\n\nuse counter::{CounterUiState, IncrementCounter, ToggleLock, apply_increment, apply_toggle_lock};\n\n#[test]\nfn increment_updates_ui_state() {\n    let mut state = CounterUiState::default();\n    apply_increment(&mut state, IncrementCounter { delta: 1 });\n    apply_increment(&mut state, IncrementCounter { delta: 4 });\n    assert_eq!(state, CounterUiState { count: 5, locked: false });\n}\n\n#[test]\nfn locked_counter_ignores_increment() {\n    let mut state = CounterUiState { count: 2, locked: false };\n    apply_toggle_lock(&mut state, ToggleLock);\n    apply_increment(&mut state, IncrementCounter { delta: 3 });\n    assert_eq!(state, CounterUiState { count: 2, locked: true });\n}\n",
    ),
    (
        "src/vmux.ron",
        "(\n    commands: [\n        (\n            id: \"changelog_open\",\n            label: \"Open Release Changelog\",\n            group: \"Workspace\",\n            shortcuts: [(shortcut: Direct(\"Cmd+Shift+L\"))],\n        ),\n    ],\n    tools: [\n        (\n            name: \"changelog_draft\",\n            description: \"Collect merged PRs since a git tag.\",\n            input_schema: (\n                type: Object,\n                required: [\"since_tag\"],\n                properties: {\n                    \"since_tag\": (type: String),\n                },\n            ),\n        ),\n    ],\n    workflows: [\n        (\n            id: \"changelog\",\n            slash: \"changelog\",\n            title: \"Draft release changelog\",\n            description: \"Group merged PRs into Knowledge.\",\n            icon: \"FileText\",\n            surfaces: [PaneAgentMenu, SlashCommand],\n            contexts: [Any],\n            execution: ForegroundSession,\n            prompt: \"Find latest git tag, call changelog_draft, and write notes/changelog.md in Knowledge.\",\n        ),\n    ],\n)\n",
    ),
    (
        ".vmux/workflows/changelog.md",
        "---\ntitle: Release Changelog\ndescription: Draft release notes from merged PRs\n---\n\nRun `git describe --tags --abbrev=0`, call `changelog_draft`, and save `notes/changelog.md`.\n",
    ),
];

const DIFF_FILES: &[(&str, &str)] = &[
    (
        "src/router.rs",
        "#[derive(Clone, Debug, PartialEq, Eq)]\npub struct RetryPolicy {\n    pub max_attempts: u8,\n    pub base_backoff_ms: u64,\n    pub max_backoff_ms: u64,\n}\n\nimpl Default for RetryPolicy {\n    fn default() -> Self {\n        Self {\n            max_attempts: 4,\n            base_backoff_ms: 150,\n            max_backoff_ms: 2_400,\n        }\n    }\n}\n\npub fn backoff_delay_ms(policy: &RetryPolicy, attempt: u8) -> u64 {\n    let shift = u32::from(attempt.saturating_sub(1).min(6));\n    let delay = policy.base_backoff_ms.saturating_mul(1u64 << shift);\n    delay.min(policy.max_backoff_ms)\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn backoff_respects_ceiling() {\n        let policy = RetryPolicy::default();\n        assert_eq!(backoff_delay_ms(&policy, 1), 150);\n        assert_eq!(backoff_delay_ms(&policy, 3), 600);\n        assert_eq!(backoff_delay_ms(&policy, 8), 2_400);\n    }\n}\n",
    ),
    (
        "src/cache.rs",
        "use std::collections::HashMap;\n\npub struct ResponseCache {\n    capacity: usize,\n    entries: HashMap<String, String>,\n}\n\nimpl ResponseCache {\n    pub fn new(capacity: usize) -> Self {\n        Self {\n            capacity: capacity.max(1),\n            entries: HashMap::new(),\n        }\n    }\n\n    pub fn capacity(&self) -> usize {\n        self.capacity\n    }\n\n    pub fn get(&self, key: &str) -> Option<&str> {\n        self.entries.get(key).map(String::as_str)\n    }\n\n    pub fn insert(\n        &mut self,\n        key: String,\n        body: String,\n    ) {\n        let len = self.entries.len();\n        let has_key = self.entries.contains_key(&key);\n        if len >= self.capacity && !has_key {\n            let oldest = self\n                .entries\n                .keys()\n                .next()\n                .cloned();\n            if let Some(first) = oldest {\n                self.entries.remove(&first);\n            }\n        }\n        self.entries.insert(key, body);\n    }\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn cache_enforces_capacity_and_lookup() {\n        let mut cache = ResponseCache::new(2);\n        cache.insert(\"/v1/health\".into(), \"ok\".into());\n        assert_eq!(cache.get(\"/v1/health\"), Some(\"ok\"));\n        assert_eq!(cache.capacity(), 2);\n    }\n}\n",
    ),
];

const PULSE_SQL: &str = concat!(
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

pub(super) enum WorkspaceSeeder<'a> {
    GitWorkspace(&'a Path),
    Sqlite(&'a Path),
    Git(&'a Path, &'a [&'a str]),
}

impl TryFrom<WorkspaceSeeder<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(seeder: WorkspaceSeeder<'_>) -> Result<Self> {
        match seeder {
            WorkspaceSeeder::GitWorkspace(repo_dir) => {
                let _ = fs::remove_dir_all(repo_dir);
                for sub in ["src", "tests", ".vmux/workflows"] {
                    fs::create_dir_all(repo_dir.join(sub))?;
                }
                for (rel, body) in INITIAL_FILES {
                    vmux_path::AtomicPublication::from((
                        (repo_dir.join(rel)).as_ref(),
                        body.as_bytes(),
                        0o644,
                    ))
                    .result?;
                }
                for args in [
                    &["init", "-b", "main"][..],
                    &["config", "user.name", "Gregor"],
                    &["config", "user.email", "gregor@vmux.ai"],
                    &["add", "."],
                    &["commit", "-m", "feat: bootstrap pulse-api router and cache"],
                ] {
                    Self::try_from(WorkspaceSeeder::Git(repo_dir, args))?;
                }
                if let Some(parent) = repo_dir.parent() {
                    let wt_dir = parent.join("pulse-api-retry");
                    let _ = fs::remove_dir_all(&wt_dir);
                    let wt_arg = wt_dir.display().to_string();
                    Self::try_from(WorkspaceSeeder::Git(
                        repo_dir,
                        &[
                            "worktree",
                            "add",
                            "-b",
                            "feat/retry-policy",
                            &wt_arg,
                            "main",
                        ],
                    ))?;
                }
                for (rel, body) in DIFF_FILES {
                    vmux_path::AtomicPublication::from((
                        (repo_dir.join(rel)).as_ref(),
                        body.as_bytes(),
                        0o644,
                    ))
                    .result?;
                }
                let _ = Command::new("cargo")
                    .args(["test", "--no-run", "--quiet"])
                    .current_dir(repo_dir)
                    .status();
                Self::try_from(WorkspaceSeeder::Sqlite(repo_dir))
            }
            WorkspaceSeeder::Sqlite(repo_dir) => {
                let data_dir = repo_dir.join("data");
                fs::create_dir_all(&data_dir)?;
                let db_path = data_dir.join("pulse.sqlite");
                let _ = fs::remove_file(&db_path);
                let out = Command::new("sqlite3")
                    .arg(&db_path)
                    .arg(PULSE_SQL)
                    .output()?;
                if !out.status.success() {
                    let err = String::from_utf8_lossy(&out.stderr);
                    return Err(format!("sqlite3 seed failed: {}", err.trim()).into());
                }
                Ok(())
            }
            WorkspaceSeeder::Git(dir, args) => {
                let out = Command::new("git").args(args).current_dir(dir).output()?;
                if !out.status.success() {
                    let err = String::from_utf8_lossy(&out.stderr);
                    return Err(format!("git {} failed: {}", args.join(" "), err.trim()).into());
                }
                Ok(())
            }
        }
    }
}

pub(super) enum DataDirSeeder<'a> {
    Extensions(&'a Path, &'a str),
    Vault(&'a Path),
}

impl TryFrom<DataDirSeeder<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(seeder: DataDirSeeder<'_>) -> Result<Self> {
        match seeder {
            DataDirSeeder::Extensions(data_dir, profile) => {
                let ext_dir = data_dir.join("test/extensions");
                let mut entries = Vec::with_capacity(DEMO_EXTENSIONS.len());
                for &(id, name, version, enabled, permissions, host_permissions) in DEMO_EXTENSIONS
                {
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
                        "permissions": permissions,
                        "host_permissions": host_permissions,
                        "background": { "service_worker": "bg.js" }
                    });
                    vmux_path::AtomicEncoded::try_from((
                        (source_dir.join("manifest.json")).as_ref(),
                        &manifest,
                        0o644,
                        serde_json::to_string_pretty,
                    ))
                    .map(|_| ())?;
                    vmux_path::AtomicPublication::from((
                        (source_dir.join("bg.js")).as_ref(),
                        b"\n".as_slice(),
                        0o644,
                    ))
                    .result?;
                    let mut profile_enabled = serde_json::Map::new();
                    profile_enabled.insert(profile.to_owned(), serde_json::json!(enabled));
                    let mut approved_grants = serde_json::Map::new();
                    if enabled {
                        approved_grants.insert(
                            profile.to_owned(),
                            serde_json::json!({ "permissions": permissions, "host_permissions": host_permissions }),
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
                        "permissions": permissions,
                        "optional_permissions": [],
                        "host_permissions": host_permissions,
                        "optional_host_permissions": [],
                        "approved_grants": approved_grants,
                        "source_hash": "",
                        "public_key_b64": null
                    }));
                }
                let index_rel = STORAGE_CATALOG
                    .iter()
                    .find(|entry| entry.id == "extensions_index")
                    .map(|entry| entry.relative_path)
                    .ok_or("missing extensions_index storage catalog entry")?;
                let index_path = data_dir.join("test").join(index_rel);
                let index = serde_json::json!({ "version": 3, "entries": entries });
                vmux_path::AtomicEncoded::try_from((
                    index_path.as_ref(),
                    &index,
                    0o644,
                    serde_json::to_string_pretty,
                ))
                .map(|_| ())?;
                Ok(())
            }
            DataDirSeeder::Vault(data_dir) => {
                let vault_dir = data_dir.join("test/vault");
                let _ = fs::remove_dir_all(&vault_dir);
                fs::create_dir_all(&vault_dir)?;
                let manifest = "(\n    version: 3,\n    cipher: \"AES-256-GCM\",\n    vault_id: \"demo-vault-01\",\n    index: \"index.enc\",\n)\n";
                vmux_path::AtomicPublication::from((
                    (vault_dir.join("vault.ron")).as_ref(),
                    manifest.as_bytes(),
                    0o644,
                ))
                .result?;
                for args in [
                    &["init", "-b", "main"][..],
                    &["config", "user.name", "Gregor"],
                    &["config", "user.email", "gregor@vmux.ai"],
                    &[
                        "remote",
                        "add",
                        "origin",
                        "https://github.com/gregor-dev/vmux-vault.git",
                    ],
                    &["add", "vault.ron"],
                    &["commit", "-m", "chore: initialize vault"],
                ] {
                    Self::try_from(WorkspaceSeeder::Git(&vault_dir, args))?;
                }
                Ok(())
            }
        }
    }
}

pub(super) struct AgentHomeSeeder {
    pub(super) home_dir: PathBuf,
    pub(super) agent_home: PathBuf,
}

impl TryFrom<&AgentHomeSeeder> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(seeder: &AgentHomeSeeder) -> Result<Self> {
        let claude_dst = seeder.agent_home.join(".claude");
        let codex_dst = seeder.agent_home.join(".codex");
        let vibe_dst = seeder.agent_home.join(".vibe");
        fs::create_dir_all(&claude_dst)?;
        fs::create_dir_all(&codex_dst)?;
        fs::create_dir_all(&vibe_dst)?;
        let english_rules = b"Respond concisely in clear English.\n";
        let _ = vmux_path::AtomicPublication::from((
            (claude_dst.join("CLAUDE.md")).as_ref(),
            english_rules.as_ref(),
            0o644,
        ))
        .result;
        let _ = vmux_path::AtomicPublication::from((
            (codex_dst.join("AGENTS.md")).as_ref(),
            english_rules.as_ref(),
            0o644,
        ))
        .result;
        let _ = vmux_path::AtomicPublication::from((
            (vibe_dst.join("AGENTS.md")).as_ref(),
            english_rules.as_ref(),
            0o644,
        ))
        .result;
        let claude_creds = seeder.home_dir.join(".claude/.credentials.json");
        if claude_creds.is_file() {
            let _ = fs::copy(&claude_creds, claude_dst.join(".credentials.json"));
        }
        let claude_settings = seeder.home_dir.join(".claude/settings.json");
        if let Ok(raw) = String::try_from(vmux_path::BoundedRegular(
            claude_settings.as_ref(),
            1024 * 1024,
        )) && let Some(cleaned) = Option::<String>::from(CleanClaudeSettings(&raw))
        {
            let _ = vmux_path::AtomicPublication::from((
                (claude_dst.join("settings.json")).as_ref(),
                cleaned.as_bytes(),
                0o644,
            ))
            .result;
        }
        let codex_auth = seeder.home_dir.join(".codex/auth.json");
        if codex_auth.is_file() {
            let _ = fs::copy(&codex_auth, codex_dst.join("auth.json"));
        }
        let codex_cfg = seeder.home_dir.join(".codex/config.toml");
        if let Ok(raw) =
            String::try_from(vmux_path::BoundedRegular(codex_cfg.as_ref(), 1024 * 1024))
        {
            let _ = vmux_path::AtomicPublication::from((
                (codex_dst.join("config.toml")).as_ref(),
                String::from(CodexConfig(&raw)).as_bytes(),
                0o644,
            ))
            .result;
        }
        let vibe_env = seeder.home_dir.join(".vibe/.env");
        if vibe_env.is_file() {
            let _ = fs::copy(&vibe_env, vibe_dst.join(".env"));
        }
        let vibe_cfg = seeder.home_dir.join(".vibe/config.toml");
        if let Ok(raw) = String::try_from(vmux_path::BoundedRegular(vibe_cfg.as_ref(), 1024 * 1024))
        {
            vmux_path::AtomicPublication::from((
                (vibe_dst.join("config.toml")).as_ref(),
                String::from(VibeConfig(&raw)).as_bytes(),
                0o644,
            ))
            .result?;
        }
        Ok(())
    }
}
