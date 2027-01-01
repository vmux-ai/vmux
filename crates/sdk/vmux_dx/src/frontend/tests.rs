use std::ffi::OsString;
use std::fs;
use std::path::Path;

use crate::frontend_init::FrontendInitPlan;
use crate::project_config::DxProjectConfig;
use crate::serve::ServePlan;

use super::{CommandSplitter, FrontendPackageManager, FrontendPlanner};

#[test]
fn detects_package_manager_from_lockfiles_with_npm_fallback() {
    for (lockfile, expected) in [
        ("pnpm-lock.yaml", FrontendPackageManager::Pnpm),
        ("bun.lock", FrontendPackageManager::Bun),
        ("bun.lockb", FrontendPackageManager::Bun),
        ("yarn.lock", FrontendPackageManager::Yarn),
        ("package-lock.json", FrontendPackageManager::Npm),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(lockfile), "").unwrap();
        assert_eq!(
            FrontendPackageManager::from((dir.path(), dir.path())),
            expected
        );
    }
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        FrontendPackageManager::from((empty.path(), empty.path())),
        FrontendPackageManager::Npm
    );
}

#[test]
fn parses_quoted_frontend_commands_and_rejects_unterminated_quotes() {
    let args =
        Vec::<OsString>::try_from(CommandSplitter("pnpm run \"dev:web\" --port '5173'")).unwrap();
    assert_eq!(
        args,
        vec![
            OsString::from("pnpm"),
            OsString::from("run"),
            OsString::from("dev:web"),
            OsString::from("--port"),
            OsString::from("5173"),
        ]
    );
    assert!(Vec::<OsString>::try_from(CommandSplitter("pnpm \"unclosed")).is_err());
    assert!(Vec::<OsString>::try_from(CommandSplitter("   ")).is_err());
}

#[test]
fn init_js_detects_pnpm_vite_wires_sdk_and_generates_valid_vmux_toml() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"my_host\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nvmux_sdk = { version = \"0.0.35\", features = [\"http\"] }\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("web/src")).unwrap();
    fs::write(root.join("web/pnpm-lock.yaml"), "lockfileVersion: '9.0'\n").unwrap();
    fs::write(root.join("web/tsconfig.json"), "{}\n").unwrap();
    fs::write(
        root.join("web/package.json"),
        r#"{"name":"my-web","scripts":{"dev":"vite","build":"vite build"},"devDependencies":{"vite":"^6.0.0","typescript":"^5.7.0"}}"#,
    )
    .unwrap();

    let plan = FrontendInitPlan::try_from((root, None, false)).unwrap();
    assert_eq!(plan.package_manager, FrontendPackageManager::Pnpm);
    assert_eq!(plan.frontend_rel_dir, "web");
    assert_eq!(plan.dev, "pnpm dev");
    assert_eq!(plan.build, "pnpm build");
    assert_eq!(plan.dist, "web/dist");
    assert_eq!(plan.url, "http://127.0.0.1:5173");
    assert_eq!(plan.codegen_out.as_deref(), Some("web/src/contracts.ts"));
    <()>::try_from(&plan).unwrap();

    let config = DxProjectConfig::try_from(root).unwrap();
    let frontend = config.targets.frontend.as_ref().unwrap();
    assert_eq!(frontend.dir, "web");
    assert_eq!(frontend.dev.as_deref(), Some("pnpm dev"));
    assert_eq!(frontend.build.as_deref(), Some("pnpm build"));
    assert_eq!(frontend.dist.as_deref(), Some("web/dist"));
    assert_eq!(
        frontend.codegen_out.as_deref(),
        Some("web/src/contracts.ts")
    );

    let updated_pkg = fs::read_to_string(root.join("web/package.json")).unwrap();
    assert!(updated_pkg.contains("\"@vmux/sdk\""), "{updated_pkg}");
    assert!(
        updated_pkg.contains("vmux dx codegen --from-rust ../src --out src/contracts.ts"),
        "{updated_pkg}"
    );

    assert!(FrontendInitPlan::try_from((root, None, false)).is_err());
    assert!(FrontendInitPlan::try_from((root, None, true)).is_ok());

    let canonical = root.canonicalize().unwrap();
    let serve = ServePlan::try_from((
        root,
        None,
        false,
        [].as_slice(),
        &crate::environment::Environment::default(),
    ))
    .unwrap();
    let fe_serve = serve.frontend.expect("frontend serve plan");
    assert_eq!(fe_serve.dir, canonical.join("web"));
    assert_eq!(
        fe_serve.dev_command,
        vec![OsString::from("pnpm"), OsString::from("dev")]
    );
    assert_eq!(fe_serve.bridge_token.len(), 32);
    let codegen = fe_serve.codegen.expect("codegen plan");
    assert_eq!(codegen.src, canonical.join("src"));
    assert_eq!(codegen.out, canonical.join("web/src/contracts.ts"));

    let fe_bundle = crate::frontend::FrontendBuildPlan::try_from(&FrontendPlanner {
        root: &canonical,
        config: frontend,
    })
    .unwrap();
    assert_eq!(fe_bundle.dir, canonical.join("web"));
    assert_eq!(
        fe_bundle.build_command,
        vec![OsString::from("pnpm"), OsString::from("build")]
    );
    assert_eq!(fe_bundle.dist, canonical.join("web/dist"));
}

#[test]
fn init_js_detects_bun_nextjs_at_root() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("bun.lock"), "").unwrap();
    fs::write(
        root.join("package.json"),
        r#"{"name":"@acme/portal","scripts":{"dev":"next dev","build":"next build"},"dependencies":{"next":"^15.0.0"}}"#,
    )
    .unwrap();

    let plan = FrontendInitPlan::try_from((root, None, false)).unwrap();
    assert_eq!(plan.project_name, "portal");
    assert_eq!(plan.package_manager, FrontendPackageManager::Bun);
    assert_eq!(plan.frontend_rel_dir, ".");
    assert_eq!(plan.dev, "bun run dev");
    assert_eq!(plan.build, "bun run build");
    assert_eq!(plan.dist, ".next");
    assert_eq!(plan.url, "http://127.0.0.1:3000");

    let config =
        DxProjectConfig::try_from((&plan.vmux_toml_contents, &root.join("vmux.toml"))).unwrap();
    let frontend = config.targets.frontend.unwrap();
    let build = crate::frontend::FrontendBuildPlan::try_from(&FrontendPlanner {
        root,
        config: &frontend,
    })
    .unwrap();
    assert_eq!(build.dist, root.join(".next"));
}

#[test]
fn rejects_empty_frontend_dir_in_vmux_toml() {
    let err = DxProjectConfig::try_from((
        "[project]\nname = \"demo\"\n\n[targets.frontend]\ndir = \"  \"\n",
        Path::new("vmux.toml"),
    ))
    .unwrap_err();
    assert!(err.to_string().contains("targets.frontend.dir"), "{err}");
}
