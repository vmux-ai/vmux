use std::fs;
use std::path::Path;
use std::process::Command;

use crate::Result;

const INITIAL_FILES: &[(&str, &str)] = &[
    (".gitignore", "/target\nCargo.lock\n"),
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
        "#[derive(Clone, Debug, PartialEq, Eq)]\npub struct RetryPolicy {\n    pub max_attempts: u8,\n    pub base_backoff_ms: u64,\n    pub max_backoff_ms: u64,\n}\n\nimpl Default for RetryPolicy {\n    fn default() -> Self {\n        Self {\n            max_attempts: 4,\n            base_backoff_ms: 150,\n            max_backoff_ms: 2_400,\n        }\n    }\n}\n\npub fn backoff_delay_ms(policy: &RetryPolicy, attempt: u8) -> u64 {\n    let shift = u32::from(attempt.saturating_sub(1).min(6));\n    let scaled = policy.base_backoff_ms.saturating_mul(1u64 << shift);\n    scaled.min(policy.max_backoff_ms)\n}\n",
    ),
    (
        "src/cache.rs",
        "use std::collections::HashMap;\n\npub struct ResponseCache {\n    capacity: usize,\n    entries: HashMap<String, String>,\n}\n\nimpl ResponseCache {\n    pub fn new(capacity: usize) -> Self {\n        Self { capacity: capacity.max(1), entries: HashMap::new() }\n    }\n\n    pub fn capacity(&self) -> usize {\n        self.capacity\n    }\n\n    pub fn get(&self, key: &str) -> Option<&str> {\n        self.entries.get(key).map(String::as_str)\n    }\n\n    pub fn insert(&mut self, key: String, body: String) {\n        if self.entries.len() >= self.capacity && !self.entries.contains_key(&key) {\n            if let Some(first) = self.entries.keys().next().cloned() {\n                self.entries.remove(&first);\n            }\n        }\n        self.entries.insert(key, body);\n    }\n}\n",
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
