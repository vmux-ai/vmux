use super::*;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static WORKSPACE_ROOT: OnceLock<PathBuf> = OnceLock::new();

impl CompilerInputFixture {
    pub(super) fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("crates/sdk/vmux_dx/lints");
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
            .join("crates/sdk/vmux_dx/lints/ui")
            .join(format!("{name}.rs"))
    }
}

impl Repository {
    pub(super) fn new() -> Self {
        let repository = Self(tempfile::tempdir().unwrap());
        repository.write("ecs-policy.ron", "()");
        repository
    }

    pub(super) fn write(&self, path: &str, source: &str) {
        let path = self.0.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }
}

impl Workspace {
    pub(super) fn root() -> &'static Path {
        WORKSPACE_ROOT
            .get_or_init(|| {
                let current = std::env::current_dir().expect("current directory");
                for root in current.ancestors() {
                    if root.join("crates").is_dir() && root.join("Cargo.toml").is_file() {
                        return root.to_path_buf();
                    }
                }
                panic!("ownership checks must run inside the workspace");
            })
            .as_path()
    }

    pub(super) fn current() -> Self {
        Self(Self::root().to_path_buf())
    }
}
