use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::MutexGuard;

#[cfg(test)]
static COMPILER_QUEUE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
struct Fixture {
    directory: tempfile::TempDir,
    library: PathBuf,
    _queue: MutexGuard<'static, ()>,
}

#[cfg(test)]
impl Fixture {
    fn new() -> Self {
        let queue = match COMPILER_QUEUE.lock() {
            Ok(queue) => queue,
            Err(poisoned) => poisoned.into_inner(),
        };
        let directory = tempfile::tempdir().unwrap();
        let library = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        std::fs::create_dir(directory.path().join("src")).unwrap();
        std::fs::create_dir(directory.path().join("examples")).unwrap();
        std::fs::write(directory.path().join("src/lib.rs"), "").unwrap();
        std::fs::copy(
            library.join("Cargo.toml"),
            directory.path().join("Cargo.toml"),
        )
        .unwrap();
        std::fs::copy(
            library.join("Cargo.lock"),
            directory.path().join("Cargo.lock"),
        )
        .unwrap();
        Self {
            directory,
            library,
            _queue: queue,
        }
    }

    fn check(&self, name: &str, source: &str, expected: &[&str], code: &str) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env(
                "DYLINT_RUSTFLAGS",
                "-A vmux_ecs_runtime -A vmux_ecs_ownership -A vmux_ecs_driver_io -A vmux_ecs_pure_data -A vmux_ecs_free_fn -A vmux_ecs_conversion_impl",
            )
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, code);
    }

    fn check_ownership(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env(
                "DYLINT_RUSTFLAGS",
                "-A vmux_ecs_runtime -A vmux_ecs_driver_io -A vmux_ecs_pure_data -A vmux_ecs_free_fn -A vmux_ecs_conversion_impl",
            )
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, "vmux_ecs_ownership");
    }

    fn check_driver_io(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env(
                "DYLINT_RUSTFLAGS",
                "-A vmux_ecs_runtime -A vmux_ecs_ownership -A vmux_ecs_pure_data -A vmux_ecs_free_fn -A vmux_ecs_conversion_impl",
            )
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, "vmux_ecs_driver_io");
    }

    fn check_pure_data(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env(
                "DYLINT_RUSTFLAGS",
                "-A vmux_ecs_runtime -A vmux_ecs_ownership -A vmux_ecs_driver_io -A vmux_ecs_free_fn -A vmux_ecs_conversion_impl",
            )
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, "vmux_ecs_pure_data");
    }

    fn check_pure_data_default(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env("DYLINT_RUSTFLAGS", "")
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, "vmux_ecs_pure_data");
    }

    fn check_free_fn(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env(
                "DYLINT_RUSTFLAGS",
                "-A vmux_ecs_runtime -A vmux_ecs_ownership -A vmux_ecs_driver_io -A vmux_ecs_pure_data -A vmux_ecs_conversion_impl",
            )
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, "vmux_ecs_free_fn");
    }

    fn check_free_fn_default(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env("DYLINT_RUSTFLAGS", "")
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, "vmux_ecs_free_fn");
    }

    fn check_ownership_default(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env("DYLINT_RUSTFLAGS", "")
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, "vmux_ecs_ownership");
    }

    fn check_conversion_impl(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env(
                "DYLINT_RUSTFLAGS",
                "-A vmux_ecs_runtime -A vmux_ecs_ownership -A vmux_ecs_driver_io -A vmux_ecs_pure_data -A vmux_ecs_free_fn",
            )
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, "vmux_ecs_conversion_impl");
    }

    fn check_conversion_impl_default(&self, name: &str, source: &str, expected: &[&str]) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env("DYLINT_RUSTFLAGS", "")
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, "vmux_ecs_conversion_impl");
    }

    fn check_default(&self, name: &str, source: &str, expected: &[&str], code: &str) {
        std::fs::write(
            self.directory
                .path()
                .join("examples")
                .join(format!("{name}.rs")),
            source,
        )
        .unwrap();
        let output = Command::new("cargo")
            .env(
                "DYLINT_RUSTFLAGS",
                "-A vmux_ecs_ownership -A vmux_ecs_pure_data -A vmux_ecs_free_fn -A vmux_ecs_conversion_impl",
            )
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--example",
                name,
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, code);
    }

    fn write_src(&self, relative: &str, contents: &str) {
        let path = self.directory.path().join("src").join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    fn check_lib(&self, name: &str, code: &str, rustflags: &str, expected: &[&str]) {
        let output = Command::new("cargo")
            .env("DYLINT_RUSTFLAGS", rustflags)
            .current_dir(self.directory.path())
            .args([
                "dylint",
                "--path",
                self.library.to_str().unwrap(),
                "--",
                "--locked",
                "--lib",
                "--message-format=json",
            ])
            .output()
            .expect("run the prepared Dylint compiler");
        self.verify(name, output, expected, code);
    }

    fn verify(&self, name: &str, output: std::process::Output, expected: &[&str], code: &str) {
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        let (mut diagnostics, unexpected) = self.diagnostics(name, &stdout, code);
        assert!(unexpected.is_empty(), "{name}: {unexpected:?}\n{stderr}");
        let mut expected: Vec<String> = expected
            .iter()
            .map(|name| {
                if code == "vmux_exported_system" {
                    format!("registered system `{name}` must be private to its defining module")
                } else {
                    name.to_string()
                }
            })
            .collect();
        expected.sort();
        diagnostics.sort();
        assert_eq!(diagnostics, expected, "{name}: {stderr}");
        assert_eq!(
            output.status.success(),
            expected.is_empty(),
            "{name}: {stderr}"
        );
    }

    fn diagnostics(&self, name: &str, stdout: &str, code: &str) -> (Vec<String>, Vec<String>) {
        let mut diagnostics = Vec::new();
        let mut unexpected = Vec::new();
        for line in stdout.lines() {
            let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if event["reason"] != "compiler-message" {
                continue;
            }
            let message = &event["message"];
            if message["level"] != "error"
                && !(message["level"] == "warning"
                    && message["code"]["code"] == "vmux_ecs_ownership")
            {
                continue;
            }
            if message["code"]["code"] != code {
                unexpected.push(message.to_string());
                continue;
            }
            let spans = message["spans"]
                .as_array()
                .expect("source-located lint diagnostic");
            assert!(
                spans.iter().any(|span| {
                    span["is_primary"] == true
                        && Path::new(span["file_name"].as_str().unwrap())
                            .file_stem()
                            .unwrap()
                            == name
                        && span["line_start"].as_u64().unwrap() > 0
                }),
                "{name}: {message}"
            );
            let mut diagnostic = message["message"].as_str().unwrap().to_owned();
            if matches!(
                code,
                "vmux_ecs_ownership"
                    | "vmux_ecs_driver_io"
                    | "vmux_ecs_pure_data"
                    | "vmux_ecs_free_fn"
                    | "vmux_ecs_conversion_impl"
            ) {
                let primary = spans
                    .iter()
                    .find(|span| span["is_primary"] == true)
                    .unwrap();
                diagnostic.push_str(&format!(
                    " @ {}:{}-{}:{}",
                    primary["line_start"],
                    primary["column_start"],
                    primary["line_end"],
                    primary["column_end"]
                ));
            }
            diagnostics.push(diagnostic);
        }
        (diagnostics, unexpected)
    }
}

#[test]
fn runtime_inputs_follow_resolved_systems_and_system_param_methods() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        (
            "runtime_inputs",
            include_str!("../ui/runtime_inputs.rs"),
            &[
                "`inspect`: inherent methods with ECS runtime inputs must belong to a SystemParam",
                "`inspect_access`: inherent methods with ECS runtime inputs must belong to a SystemParam",
                "`unguarded`: inherent methods with ECS runtime inputs must belong to a SystemParam",
                "`isolated`: ECS runtime helpers must be private and have one local registered owner",
                "`shared`: ECS runtime helpers must be private and have one local registered owner",
                "`exposed`: ECS runtime helpers must be private and have one local registered owner",
                "`detached`: ECS runtime helpers must be private and have one local registered owner",
                "`unregistered`: ECS runtime helpers must be private and have one local registered owner",
                "`generic`: ECS runtime helpers must be private and have one local registered owner",
                "`captured`: ECS runtime helpers must be private and have one local registered owner",
                "`disconnected`: ECS runtime helpers must be private and have one local registered owner",
                "`unread`: ECS runtime helpers must be private and have one local registered owner",
                "`plain_helper`: ECS runtime helpers must be private and have one local registered owner",
                "`mixed_callback`: ECS runtime helpers must be private and have one local registered owner",
                "`copied_callback`: ECS runtime helpers must be private and have one local registered owner",
                "`optional_commands`: ECS runtime helpers must be private and have one local registered owner",
                "`vector_commands`: ECS runtime helpers must be private and have one local registered owner",
            ][..],
        ),
        (
            "runtime_inputs_valid",
            include_str!("../ui/runtime_inputs_valid.rs"),
            &[][..],
        ),
    ] {
        fixture.check_default(name, source, expected, "vmux_ecs_runtime");
    }
    fixture.check(
        "runtime_inputs_allowed",
        include_str!("../ui/runtime_inputs.rs"),
        &[],
        "vmux_ecs_runtime",
    );
}

#[test]
fn compiler_scope_includes_owned_consumer_packages_and_preserves_external_packages() {
    let fixture = Fixture::new();
    let manifest = fixture.directory.path().join("Cargo.toml");
    let package = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, package.replace("vmux_lints", "consumer")).unwrap();
    fixture.check(
        "external_consumer",
        include_str!("../ui/plugin_names.rs"),
        &[],
        "vmux_plugin_name",
    );
    std::fs::create_dir(fixture.directory.path().join("crates")).unwrap();
    fixture.check(
        "owned_consumer",
        include_str!("../ui/plugin_names.rs"),
        &[
            "Bevy plugin `Http` must use a descriptive name ending in `Plugin`",
            "Bevy plugin `Alias` must use a descriptive name ending in `Plugin`",
            "Bevy plugin `Plugin` must use a descriptive name ending in `Plugin`",
            "Bevy plugin `Engine` must use a descriptive name ending in `Plugin`",
            "Bevy plugin `Root` must use a descriptive name ending in `Plugin`",
            "Bevy plugin `Root` must use a descriptive name ending in `Plugin`",
        ],
        "vmux_plugin_name",
    );
}

#[test]
fn plugin_names_follow_real_implementations_aliases_and_globs() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        (
            "plugin_names",
            include_str!("../ui/plugin_names.rs"),
            &[
                "Bevy plugin `Http` must use a descriptive name ending in `Plugin`",
                "Bevy plugin `Alias` must use a descriptive name ending in `Plugin`",
                "Bevy plugin `Plugin` must use a descriptive name ending in `Plugin`",
                "Bevy plugin `Engine` must use a descriptive name ending in `Plugin`",
                "Bevy plugin `Root` must use a descriptive name ending in `Plugin`",
                "Bevy plugin `Root` must use a descriptive name ending in `Plugin`",
            ][..],
        ),
        (
            "plugin_names_valid",
            include_str!("../ui/plugin_names_valid.rs"),
            &[][..],
        ),
    ] {
        fixture.check(name, source, expected, "vmux_plugin_name");
    }
}

#[test]
fn registered_system_names_follow_resolved_functions_and_ignore_other_methods() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        (
            "system_names",
            include_str!("../ui/system_names.rs"),
            &[
                "registered system `bookmark_pin` must use its module's operation name: remove repeated `bookmark` context",
                "registered system `pin_system` must use its module's operation name: remove `system`",
                "registered system `bookmark_condition` must use its module's operation name: remove repeated `bookmark` context",
                "registered system `bookmark_observe` must use its module's operation name: remove repeated `bookmark` context",
                "registered system `bookmark_once` must use its module's operation name: remove repeated `bookmark` context",
                "registered system `bookmark_bind` must use its module's operation name: remove repeated `bookmark` context",
                "registered system `bookmark_remove` must use its module's operation name: remove repeated `bookmark` context",
                "registered system `lints_sync` must use its module's operation name: remove repeated `lints` context",
            ][..],
        ),
        (
            "system_names_valid",
            include_str!("../ui/system_names_valid.rs"),
            &[][..],
        ),
    ] {
        fixture.check(name, source, expected, "vmux_system_name");
    }
}

#[test]
fn compiler_resolves_observers_and_ignores_lookalike_registration_apis() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        (
            "observers",
            include_str!("../ui/observers.rs"),
            &[
                "public",
                "crate_visible",
                "parent_visible",
                "world_visible",
                "entity_visible",
                "commands_visible",
                "deferred_visible",
                "constructed",
            ][..],
        ),
        (
            "unrelated_observers",
            include_str!("../ui/unrelated_observers.rs"),
            &[][..],
        ),
        (
            "runtime_callbacks",
            include_str!("../ui/runtime_callbacks.rs"),
            &[
                "added",
                "removed",
                "once",
                "explicit",
                "tail",
                "labeled",
                "fallible_added",
                "fallible_inserted",
                "fallible_discarded",
                "fallible_removed",
                "fallible_despawned",
            ][..],
        ),
    ] {
        fixture.check(name, source, expected, "vmux_exported_system");
    }
}

#[test]
fn compiler_resolves_registered_systems_and_ignores_other_contracts() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        ("private", include_str!("../ui/private.rs"), &[][..]),
        ("unrelated", include_str!("../ui/unrelated.rs"), &[][..]),
        (
            "exported",
            include_str!("../ui/exported.rs"),
            &["public", "crate_visible", "parent_visible"][..],
        ),
        (
            "aliases",
            include_str!("../ui/aliases.rs"),
            &["exported"][..],
        ),
        (
            "adapters",
            include_str!("../ui/adapters.rs"),
            &["source", "sink", "mapped"][..],
        ),
        (
            "qualified",
            include_str!("../ui/qualified.rs"),
            &["exported"][..],
        ),
        (
            "reassigned",
            include_str!("../ui/reassigned.rs"),
            &["exported"][..],
        ),
        ("overwritten", include_str!("../ui/overwritten.rs"), &[][..]),
        (
            "inside_branch",
            include_str!("../ui/inside_branch.rs"),
            &[][..],
        ),
        ("branch_join", include_str!("../ui/branch_join.rs"), &[][..]),
        (
            "uninitialized",
            include_str!("../ui/uninitialized.rs"),
            &["exported"][..],
        ),
        (
            "block_results",
            include_str!("../ui/block_results.rs"),
            &["exported_block", "exported_if", "exported_match"][..],
        ),
        (
            "loops",
            include_str!("../ui/loops.rs"),
            &["carried", "continued", "from_loop"][..],
        ),
    ] {
        fixture.check(name, source, expected, "vmux_exported_system");
    }
}

#[test]
fn ownership_diagnostics_are_denied_by_default() {
    let fixture = Fixture::new();
    fixture.check_ownership_default(
        "ownership_default",
        "struct Detached(u32); fn main() {}\n",
        &["declaration has no unique resolved registered ECS owner @ 1:1-1:16"],
    );
}

#[test]
fn compiler_proves_registered_ownership_and_rejects_hidden_or_unused_models() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        ("owned", include_str!("../ui/owned.rs"), &[][..]),
        (
            "shared",
            include_str!("../ui/shared.rs"),
            &[
                "declaration has no unique resolved registered ECS owner @ 7:1-7:14",
                "canonical ECS state hides a dynamic engine @ 21:5-21:20",
            ][..],
        ),
        ("projected", include_str!("../ui/projected.rs"), &[][..]),
        (
            "reachability",
            include_str!("../ui/reachability.rs"),
            &["declaration has no unique resolved registered ECS owner @ 27:5-27:20"][..],
        ),
        (
            "value_graph",
            include_str!("../ui/value_graph.rs"),
            &[
                "canonical ECS state embeds an independently owned model @ 12:5-12:23",
                "canonical ECS state embeds an independently owned model @ 17:5-17:29",
                "canonical ECS state retains a recursive model @ 22:5-22:33",
                "declaration has no unique resolved registered ECS owner @ 7:1-7:11",
            ][..],
        ),
        (
            "unused",
            include_str!("../ui/unused.rs"),
            &[
                "declaration has no unique resolved registered ECS owner @ 7:1-7:14",
                "declaration has no unique resolved registered ECS owner @ 10:1-10:20",
                "declaration has no unique resolved registered ECS owner @ 18:5-18:18",
            ][..],
        ),
        (
            "hidden",
            include_str!("../ui/hidden.rs"),
            &[
                "canonical ECS state embeds an independently owned model @ 12:5-12:19",
                "canonical ECS state embeds an independently owned model @ 22:5-22:31",
                "canonical ECS state embeds an independently owned model @ 37:5-37:17",
                "canonical ECS state hides a dynamic engine @ 29:5-29:28",
                "declaration has no unique resolved registered ECS owner @ 11:1-11:13",
                "declaration has no unique resolved registered ECS owner @ 7:1-7:11",
            ][..],
        ),
        (
            "filtered",
            include_str!("../ui/filtered.rs"),
            &[
                "declaration has no unique resolved registered ECS owner @ 10:1-10:15",
                "declaration has no unique resolved registered ECS owner @ 8:1-8:18",
                "registered system retains Local state without a canonical ECS owner @ 17:1-17:59",
            ][..],
        ),
        (
            "boundaries",
            include_str!("../ui/boundaries.rs"),
            &[
                "declaration has no unique resolved registered ECS owner @ 16:1-16:16",
                "declaration has no unique resolved registered ECS owner @ 29:1-29:23",
            ][..],
        ),
        (
            "state_io",
            include_str!("../ui/state_io.rs"),
            &[
                "canonical ECS state performs direct filesystem, process, or network IO; move direct IO into a registered Bevy system, SystemParam, Job::run, or src/platform/ @ 12:5-12:50",
                "canonical ECS state performs direct filesystem, process, or network IO; move direct IO into a registered Bevy system, SystemParam, Job::run, or src/platform/ @ 25:5-25:50",
            ][..],
        ),
    ] {
        fixture.check_ownership(name, source, expected);
    }
}

#[test]
fn driver_io_isolates_direct_io_from_components_and_domain_modules() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        (
            "driver_isolation",
            include_str!("../ui/driver_isolation.rs"),
            &[
                "canonical ECS component performs direct filesystem, process, or network IO; move direct IO into a registered Bevy system, SystemParam, Job::run, or src/platform/ @ 10:5-10:50",
                "direct filesystem, process, or network IO impl must be a SystemParam, Job::run, or live in src/platform/ @ 20:5-20:50",
            ][..],
        ),
        (
            "asset_driver",
            include_str!("../ui/asset_driver.rs"),
            &[
                "canonical ECS component performs direct filesystem, process, or network IO; move direct IO into a registered Bevy system, SystemParam, Job::run, or src/platform/ @ 10:5-10:50",
                "direct filesystem, process, or network IO impl must be a SystemParam, Job::run, or live in src/platform/ @ 20:5-20:50",
            ][..],
        ),
        (
            "driver",
            include_str!("../ui/driver.rs"),
            &[
                "canonical ECS component performs direct filesystem, process, or network IO; move direct IO into a registered Bevy system, SystemParam, Job::run, or src/platform/ @ 10:5-10:50",
            ][..],
        ),
        (
            "driver_free_io",
            include_str!("../ui/driver_free_io.rs"),
            &[
                "direct filesystem, process, or network IO impl must be a SystemParam, Job::run, or live in src/platform/ @ 6:5-6:17",
                "direct filesystem, process, or network IO function must be a registered Bevy system/observer or live in src/platform/ @ 11:1-11:21",
                "direct filesystem, process, or network IO function must be a registered Bevy system/observer or live in src/platform/ @ 15:1-15:19",
            ][..],
        ),
        (
            "driver_socket_io",
            include_str!("../ui/driver_socket_io.rs"),
            &[
                "canonical ECS component performs direct filesystem, process, or network IO; move direct IO into a registered Bevy system, SystemParam, Job::run, or src/platform/ @ 10:5-10:44",
                "direct filesystem, process, or network IO impl must be a SystemParam, Job::run, or live in src/platform/ @ 18:5-18:38",
                "direct filesystem, process, or network IO impl must be a SystemParam, Job::run, or live in src/platform/ @ 22:5-22:39",
            ][..],
        ),
    ] {
        fixture.check_driver_io(name, source, expected);
    }
}

#[test]
fn direct_io_allows_systems_observers_system_params_and_platform_and_rejects_ecs_data_and_domain_helpers()
 {
    let fixture = Fixture::new();
    let allowed = r#"use std::net::TcpListener;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

#[derive(Resource)]
struct AssetRoot(PathBuf);

#[derive(EntityEvent)]
struct LoadAsset {
    #[event_target]
    entity: Entity,
    name: String,
}

#[derive(SystemParam)]
struct DiskReader<'w> {
    root: Res<'w, AssetRoot>,
}

impl DiskReader<'_> {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::metadata(self.root.0.join(name)).ok().map(|_| Vec::new())
    }
}

fn sync_assets(reader: DiskReader, root: Res<AssetRoot>) {
    let _ = reader.read("index.css");
    let _ = std::fs::metadata(root.0.join("app.css"));
    let _ = TcpListener::bind("127.0.0.1:0");
}

fn on_load(trigger: On<LoadAsset>, root: Res<AssetRoot>) {
    let _ = std::fs::metadata(root.0.join(&trigger.event().name));
}

struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(AssetRoot(PathBuf::new()))
            .add_observer(on_load)
            .add_systems(Update, sync_assets);
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins(DemoPlugin);
}
"#;
    fixture.check_driver_io("direct_io_allowed", allowed, &[]);
    fixture.check_ownership("direct_io_allowed", allowed, &[]);

    let rejected = r#"use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

#[derive(Resource)]
struct AssetConfig(PathBuf);

impl AssetConfig {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::metadata(self.0.join(name)).ok().map(|_| Vec::new())
    }
}

#[derive(Component)]
struct AssetPath(PathBuf);

impl AssetPath {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::metadata(self.0.join(name)).ok().map(|_| Vec::new())
    }
}

struct DomainHelper {
    root: PathBuf,
}

impl DomainHelper {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::metadata(self.root.join(name)).ok().map(|_| Vec::new())
    }
}

fn unregistered_free_read(path: &std::path::Path) -> Option<Vec<u8>> {
    std::fs::metadata(path).ok().map(|_| Vec::new())
}

fn use_assets(config: Res<AssetConfig>, paths: Query<&AssetPath>) {
    let _ = config.read("index.css");
    let _ = unregistered_free_read(&config.0);
    for path in &paths {
        let _ = path.read("index.css");
        let helper = DomainHelper {
            root: path.0.clone(),
        };
        let _ = helper.read("index.css");
    }
}

pub struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(AssetConfig(PathBuf::new()))
            .add_systems(Update, use_assets);
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins(DemoPlugin);
}
"#;
    fixture.check_ownership(
        "direct_io_rejected",
        rejected,
        &[
            "canonical ECS state performs direct filesystem, process, or network IO; move direct IO into a registered Bevy system, SystemParam, Job::run, or src/platform/ @ 10:5-10:50",
        ],
    );
    fixture.check_driver_io(
        "direct_io_rejected",
        rejected,
        &[
            "canonical ECS component performs direct filesystem, process, or network IO; move direct IO into a registered Bevy system, SystemParam, Job::run, or src/platform/ @ 19:5-19:50",
            "direct filesystem, process, or network IO impl must be a SystemParam, Job::run, or live in src/platform/ @ 29:5-29:50",
            "direct filesystem, process, or network IO function must be a registered Bevy system/observer or live in src/platform/ @ 34:1-34:69",
        ],
    );

    fixture.write_src("lib.rs", "mod platform;\n");
    fixture.write_src("platform.rs", "pub mod fallback;\n");
    fixture.write_src(
        "platform/fallback.rs",
        r#"use std::path::Path;

pub struct PlatformBridge;

impl PlatformBridge {
    pub fn read(path: &Path) -> Option<Vec<u8>> {
        std::fs::metadata(path).ok().map(|_| Vec::new())
    }
}

pub fn read_fallback(path: &Path) -> Option<Vec<u8>> {
    std::fs::metadata(path).ok().map(|_| Vec::new())
}
"#,
    );
    fixture.check_lib(
        "fallback",
        "vmux_ecs_driver_io",
        "-A vmux_ecs_runtime -A vmux_ecs_ownership -A vmux_ecs_pure_data -A vmux_ecs_free_fn -A vmux_ecs_conversion_impl",
        &[],
    );
}

#[test]
fn retired_dedicated_io_crates_enforce_driver_io_isolation() {
    for package in [
        "vmux_path",
        "vmux_profile",
        "vmux_vm",
        "vmux_transport",
        "vmux_process",
    ] {
        let fixture = Fixture::new();
        let manifest = fixture.directory.path().join("Cargo.toml");
        let content = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, content.replace("vmux_lints", package)).unwrap();
        fixture.check_driver_io(
            "driver_isolation",
            include_str!("../ui/driver_isolation.rs"),
            &[
                "canonical ECS component performs direct filesystem, process, or network IO; move direct IO into a registered Bevy system, SystemParam, Job::run, or src/platform/ @ 10:5-10:50",
                "direct filesystem, process, or network IO impl must be a SystemParam, Job::run, or live in src/platform/ @ 20:5-20:50",
            ],
        );
    }
}

#[test]
fn pure_data_rejects_inherent_ecs_methods_and_stateful_drivers_and_accepts_traits() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        (
            "pure_data_invalid",
            include_str!("../ui/pure_data_invalid.rs"),
            &[
                "ECS data type `Counter` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 7:1-7:13",
                "ECS data type `Settings` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 18:1-18:14",
                "ECS data type `ResetRequest` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 29:1-29:18",
                "ECS data type `Clicked` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 41:1-41:13",
                "borrowed-reference wrapper `CounterOps` around ECS data type `Counter` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 49:1-49:20",
                "borrowed-reference wrapper `SettingsView` around ECS data type `Settings` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 60:1-60:22",
            ][..],
        ),
        (
            "pure_data_valid",
            include_str!("../ui/pure_data_valid.rs"),
            &[][..],
        ),
        (
            "driver",
            include_str!("../ui/pure_data_driver.rs"),
            &[
                "driver struct `StatefulDriver` retains mutable state or unmanaged thread/channel handles; collapse into a thin ECS handle component/resource driven by systems @ 3:1-3:22",
                "driver spawns an unmanaged thread, mpsc channel, or secondary tokio runtime; use TokioTask, IoTask, JobPlugin, or AsyncChannelPlugin @ 15:1-15:39",
            ][..],
        ),
    ] {
        fixture.check_pure_data(name, source, expected);
    }
}

#[test]
fn pure_data_diagnostics_are_denied_by_default() {
    let fixture = Fixture::new();
    fixture.check_pure_data_default(
        "pure_data_default",
        include_str!("../ui/pure_data_invalid.rs"),
        &[
            "ECS data type `Counter` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 7:1-7:13",
            "ECS data type `Settings` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 18:1-18:14",
            "ECS data type `ResetRequest` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 29:1-29:18",
            "ECS data type `Clicked` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 41:1-41:13",
            "borrowed-reference wrapper `CounterOps` around ECS data type `Counter` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 49:1-49:20",
            "borrowed-reference wrapper `SettingsView` around ECS data type `Settings` must not define inherent behavior methods; move behavior into private Bevy systems or From/TryFrom converters @ 60:1-60:22",
        ],
    );
}

#[test]
fn free_fn_rejects_non_system_free_functions_and_accepts_systems_hooks_and_main() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        (
            "free_fn_invalid",
            include_str!("../ui/free_fn_invalid.rs"),
            &[
                "free function `helper_add` is not a registered Bevy system, observer, hook, or framework entry point @ 7:1-7:33",
                "free function `exported_helper` is not a registered Bevy system, observer, hook, or framework entry point @ 11:1-11:42",
            ][..],
        ),
        (
            "free_fn_valid",
            include_str!("../ui/free_fn_valid.rs"),
            &[][..],
        ),
    ] {
        fixture.check_free_fn(name, source, expected);
    }
}

#[test]
fn free_fn_diagnostics_are_denied_by_default() {
    let fixture = Fixture::new();
    fixture.check_free_fn_default(
        "free_fn_default",
        include_str!("../ui/free_fn_invalid.rs"),
        &[
            "free function `helper_add` is not a registered Bevy system, observer, hook, or framework entry point @ 7:1-7:33",
            "free function `exported_helper` is not a registered Bevy system, observer, hook, or framework entry point @ 11:1-11:42",
        ],
    );
}

#[test]
fn conversion_impl_rejects_inherent_codec_and_conversion_methods_and_accepts_traits() {
    let fixture = Fixture::new();
    for (name, source, expected) in [
        (
            "conversion_impl_invalid",
            include_str!("../ui/conversion_impl_invalid.rs"),
            &[
                "inherent conversion/codec method `WirePayload::encode` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 7:5-7:32",
                "inherent conversion/codec method `WirePayload::decode` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 11:5-11:44",
                "inherent conversion/codec method `WirePayload::into_string` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 15:5-15:35",
                "inherent conversion/codec method `WirePayload::to_header` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 19:5-19:34",
                "inherent conversion/codec method `DisposableEncoder::encode_prefixed` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 27:5-27:41",
            ][..],
        ),
        (
            "conversion_impl_valid",
            include_str!("../ui/conversion_impl_valid.rs"),
            &[][..],
        ),
    ] {
        fixture.check_conversion_impl(name, source, expected);
    }
}

#[test]
fn conversion_impl_diagnostics_are_denied_by_default() {
    let fixture = Fixture::new();
    fixture.check_conversion_impl_default(
        "conversion_impl_default",
        include_str!("../ui/conversion_impl_invalid.rs"),
        &[
            "inherent conversion/codec method `WirePayload::encode` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 7:5-7:32",
            "inherent conversion/codec method `WirePayload::decode` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 11:5-11:44",
            "inherent conversion/codec method `WirePayload::into_string` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 15:5-15:35",
            "inherent conversion/codec method `WirePayload::to_header` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 19:5-19:34",
            "inherent conversion/codec method `DisposableEncoder::encode_prefixed` must use From/TryFrom/Display/FromStr traits, Reflect/codec registries, or private Bevy systems @ 27:5-27:41",
        ],
    );
}
