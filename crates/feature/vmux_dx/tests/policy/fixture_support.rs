use super::*;
use std::path::PathBuf;
use std::process::Command;

impl CompilerInputFixture {
    pub(super) fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("crates/feature/vmux_dx/lints");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("ui")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname=\"compiler-fixture\"\nversion=\"0.0.0\"\nedition=\"2024\"\n[workspace]\n").unwrap();
        let mut source = String::from(
            r#"use std::process::Command;
use std::path::PathBuf;

#[cfg(test)]
struct Fixture {
    directory: tempfile::TempDir,
    library: PathBuf,
}

#[cfg(test)]
impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let library = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        std::fs::create_dir(directory.path().join("src")).unwrap();
        std::fs::create_dir(directory.path().join("examples")).unwrap();
        std::fs::write(directory.path().join("src/lib.rs"), "").unwrap();
        std::fs::copy(library.join("Cargo.toml"), directory.path().join("Cargo.toml")).unwrap();
        Self { directory, library }
    }

    fn check(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(self.directory.path().join("examples").join(format!("{name}.rs")), source).unwrap();
        let output = Command::new("cargo")
            .current_dir(self.directory.path())
            .args(["dylint", "--path", self.library.to_str().unwrap(), "--", "--example", name])
            .output()
            .unwrap();
        assert_eq!(output.status.success(), expected.is_empty());
    }
}

#[test]
fn compiled_inputs() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
"#,
        );
        for name in [
            "adapters",
            "aliases",
            "block_results",
            "branch_join",
            "exported",
            "inside_branch",
            "loops",
            "overwritten",
            "private",
            "qualified",
            "reassigned",
            "uninitialized",
            "unrelated",
        ] {
            std::fs::write(root.join("ui").join(format!("{name}.rs")), "fn main() {}\n").unwrap();
            source.push_str(&format!(
                "(\"{name}\", include_str!(\"../ui/{name}.rs\"), &[][..]),\n"
            ));
        }
        source.push_str("] { fixture.check(name, source, expected); }\n}\n");
        std::fs::write(root.join("src/registrations.rs"), source).unwrap();
        Self(directory)
    }

    pub(super) fn input(&self, name: &str) -> PathBuf {
        self.0
            .path()
            .join("crates/feature/vmux_dx/lints/ui")
            .join(format!("{name}.rs"))
    }
}

impl Repository {
    pub(super) fn new() -> Self {
        let repository = Self(tempfile::tempdir().unwrap());
        repository.write(
            "ecs-policy.ron",
            &format!("(revision: \"{FROZEN_REVISION}\")"),
        );
        repository
    }

    pub(super) fn write(&self, path: &str, source: &str) {
        let path = self.0.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }

    pub(super) fn snapshot(&self) {
        for args in [
            vec!["init", "--quiet"],
            vec!["add", "."],
            vec![
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "-m",
                "Policy fixture",
            ],
            vec!["update-ref", "refs/remotes/origin/main", "HEAD"],
        ] {
            let output = Command::new("git")
                .args(args)
                .current_dir(self.0.path())
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE")
                .env("GIT_AUTHOR_NAME", "Policy fixture")
                .env("GIT_AUTHOR_EMAIL", "policy@example.invalid")
                .env("GIT_COMMITTER_NAME", "Policy fixture")
                .env("GIT_COMMITTER_EMAIL", "policy@example.invalid")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

impl Workspace {
    pub(super) fn current() -> Self {
        let current = std::env::current_dir().expect("current directory");
        for root in current.ancestors() {
            if root.join("crates").is_dir() && root.join("Cargo.toml").is_file() {
                return Self(root.to_path_buf());
            }
        }
        panic!("ownership checks must run inside the workspace");
    }
}
