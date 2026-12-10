use std::fs;
use std::path::Path;
use std::process::Command;

use crate::Result;

pub(super) struct SeedDriver;

impl SeedDriver {
    pub(super) fn seed_git_workspace(repo_dir: &Path) -> Result<()> {
        let _ = fs::remove_dir_all(repo_dir);
        fs::create_dir_all(repo_dir.join("src"))?;
        fs::create_dir_all(repo_dir.join("tests"))?;
        Self::write_initial_files(repo_dir)?;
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
        Self::write_diff_files(repo_dir)?;
        Ok(())
    }

    fn write_initial_files(repo_dir: &Path) -> Result<()> {
        let cargo_toml = concat!(
            "[package]\n",
            "name = \"pulse-api\"\n",
            "version = \"0.4.0\"\n",
            "edition = \"2024\"\n\n",
            "[dependencies]\n",
            "serde = { version = \"1\", features = [\"derive\"] }\n",
        );
        let main_rs = concat!(
            "mod cache;\n",
            "mod router;\n\n",
            "fn main() {\n",
            "    let config = router::RetryPolicy::default();\n",
            "    let store = cache::ResponseCache::new(64);\n",
            "    println!(\"pulse-api ready: retries={}, cap={}\", config.max_attempts, store.capacity());\n",
            "}\n",
        );
        let router_v1 = concat!(
            "#[derive(Clone, Debug, PartialEq, Eq)]\n",
            "pub struct RetryPolicy {\n",
            "    pub max_attempts: u8,\n",
            "    pub base_backoff_ms: u64,\n",
            "}\n\n",
            "impl Default for RetryPolicy {\n",
            "    fn default() -> Self {\n",
            "        Self { max_attempts: 3, base_backoff_ms: 150 }\n",
            "    }\n",
            "}\n\n",
            "pub fn backoff_delay_ms(policy: &RetryPolicy, attempt: u8) -> u64 {\n",
            "    policy.base_backoff_ms * u64::from(attempt.max(1))\n",
            "}\n",
        );
        let cache_v1 = concat!(
            "use std::collections::HashMap;\n\n",
            "pub struct ResponseCache {\n",
            "    capacity: usize,\n",
            "    entries: HashMap<String, String>,\n",
            "}\n\n",
            "impl ResponseCache {\n",
            "    pub fn new(capacity: usize) -> Self {\n",
            "        Self { capacity, entries: HashMap::new() }\n",
            "    }\n\n",
            "    pub fn capacity(&self) -> usize {\n",
            "        self.capacity\n",
            "    }\n\n",
            "    pub fn get(&self, key: &str) -> Option<&str> {\n",
            "        self.entries.get(key).map(String::as_str)\n",
            "    }\n",
            "}\n",
        );
        let test_rs = concat!(
            "#[test]\n",
            "fn health_check_path() {\n",
            "    assert_eq!(\"/v1/health\", \"/v1/health\");\n",
            "}\n",
        );
        vmux_path::AtomicFile::write_with_mode(
            repo_dir.join("Cargo.toml"),
            cargo_toml.as_bytes(),
            0o644,
        )?;
        vmux_path::AtomicFile::write_with_mode(
            repo_dir.join("src/main.rs"),
            main_rs.as_bytes(),
            0o644,
        )?;
        vmux_path::AtomicFile::write_with_mode(
            repo_dir.join("src/router.rs"),
            router_v1.as_bytes(),
            0o644,
        )?;
        vmux_path::AtomicFile::write_with_mode(
            repo_dir.join("src/cache.rs"),
            cache_v1.as_bytes(),
            0o644,
        )?;
        vmux_path::AtomicFile::write_with_mode(
            repo_dir.join("tests/integration.rs"),
            test_rs.as_bytes(),
            0o644,
        )?;
        Ok(())
    }

    fn write_diff_files(repo_dir: &Path) -> Result<()> {
        let router_v2 = concat!(
            "#[derive(Clone, Debug, PartialEq, Eq)]\n",
            "pub struct RetryPolicy {\n",
            "    pub max_attempts: u8,\n",
            "    pub base_backoff_ms: u64,\n",
            "    pub max_backoff_ms: u64,\n",
            "}\n\n",
            "impl Default for RetryPolicy {\n",
            "    fn default() -> Self {\n",
            "        Self {\n",
            "            max_attempts: 4,\n",
            "            base_backoff_ms: 150,\n",
            "            max_backoff_ms: 2_400,\n",
            "        }\n",
            "    }\n",
            "}\n\n",
            "pub fn backoff_delay_ms(policy: &RetryPolicy, attempt: u8) -> u64 {\n",
            "    let shift = u32::from(attempt.saturating_sub(1).min(6));\n",
            "    let scaled = policy.base_backoff_ms.saturating_mul(1u64 << shift);\n",
            "    scaled.min(policy.max_backoff_ms)\n",
            "}\n",
        );
        let cache_v2 = concat!(
            "use std::collections::HashMap;\n\n",
            "pub struct ResponseCache {\n",
            "    capacity: usize,\n",
            "    entries: HashMap<String, String>,\n",
            "}\n\n",
            "impl ResponseCache {\n",
            "    pub fn new(capacity: usize) -> Self {\n",
            "        Self { capacity: capacity.max(1), entries: HashMap::new() }\n",
            "    }\n\n",
            "    pub fn capacity(&self) -> usize {\n",
            "        self.capacity\n",
            "    }\n\n",
            "    pub fn get(&self, key: &str) -> Option<&str> {\n",
            "        self.entries.get(key).map(String::as_str)\n",
            "    }\n\n",
            "    pub fn insert(&mut self, key: String, body: String) {\n",
            "        if self.entries.len() >= self.capacity && !self.entries.contains_key(&key) {\n",
            "            if let Some(first) = self.entries.keys().next().cloned() {\n",
            "                self.entries.remove(&first);\n",
            "            }\n",
            "        }\n",
            "        self.entries.insert(key, body);\n",
            "    }\n",
            "}\n",
        );
        vmux_path::AtomicFile::write_with_mode(
            repo_dir.join("src/router.rs"),
            router_v2.as_bytes(),
            0o644,
        )?;
        vmux_path::AtomicFile::write_with_mode(
            repo_dir.join("src/cache.rs"),
            cache_v2.as_bytes(),
            0o644,
        )?;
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
