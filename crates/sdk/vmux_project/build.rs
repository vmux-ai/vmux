use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let in_monorepo = manifest
        .join("../../..")
        .join("packaging/macos/Vmux.icns")
        .is_file();
    emit_git_env(in_monorepo);
    emit_platform_cfg();
}

fn emit_platform_cfg() {
    println!("cargo::rustc-check-cfg=cfg(host)");
    println!("cargo::rustc-check-cfg=cfg(ui)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let phone = os == "ios";
    if phone || os == "macos" {
        println!("cargo::rustc-cfg=ui");
    }
    if !phone {
        println!("cargo::rustc-cfg=host");
    }
}

fn emit_git_env(in_monorepo: bool) {
    println!("cargo::rerun-if-env-changed=VMUX_CI_VALIDATION");
    println!("cargo::rerun-if-env-changed=VMUX_TARGET_DESTINATION");
    println!("cargo::rerun-if-env-changed=VMUX_HOST_NAME");
    let validation = is_validation();
    let hash = if !in_monorepo {
        env!("CARGO_PKG_VERSION").to_string()
    } else if validation {
        "ci-validation".to_string()
    } else {
        git_stdout(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".to_string())
    };
    let branch = if !in_monorepo || validation {
        String::new()
    } else {
        git_stdout(&["symbolic-ref", "--quiet", "--short", "HEAD"]).unwrap_or_default()
    };
    let name = std::env::var("VMUX_HOST_NAME").unwrap_or_else(|_| "Vmux".to_string());
    println!("cargo::rustc-env=VMUX_GIT_HASH={hash}");
    println!("cargo::rustc-env=VMUX_GIT_BRANCH={branch}");

    let worktree = if !in_monorepo {
        "external".to_string()
    } else if validation {
        "ci-validation".to_string()
    } else {
        git_stdout(&["rev-parse", "--show-toplevel"]).unwrap_or_else(|| "unknown".to_string())
    };
    println!(
        "cargo::rustc-env=VMUX_WORKTREE_ID={:016x}",
        stable_hash(&worktree)
    );

    let profile = std::env::var("VMUX_BUILD_PROFILE").unwrap_or_else(|_| {
        match std::env::var("PROFILE").as_deref() {
            Ok("release") => "release".to_string(),
            _ => "dev".to_string(),
        }
    });
    let source = if branch.is_empty() { &hash } else { &branch };
    let title = match profile.as_str() {
        "release" => name,
        "local" => format!("{name} ({source})"),
        "dev" => format!("{name} Dev ({source})"),
        other => format!("{name} ({other})"),
    };
    println!("cargo::rustc-env=VMUX_BUILD_PROFILE={profile}");
    println!("cargo::rustc-env=VMUX_BUILD_TITLE={title}");
    println!("cargo::rerun-if-env-changed=VMUX_BUILD_PROFILE");
    if !in_monorepo || validation {
        return;
    }
    let mut refs = vec!["HEAD".to_string(), "logs/HEAD".to_string()];
    if let Some(head_ref) = git_stdout(&["symbolic-ref", "--quiet", "HEAD"]) {
        refs.push(head_ref);
    }
    for rel in refs {
        if let Some(p) = git_stdout(&["rev-parse", "--git-path", &rel])
            && Path::new(&p).exists()
        {
            println!("cargo::rerun-if-changed={p}");
        }
    }
}

fn is_validation() -> bool {
    if std::env::var("VMUX_CI_VALIDATION").as_deref() != Ok("1") {
        return false;
    }
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        return false;
    }
    !matches!(
        std::env::var("VMUX_BUILD_PROFILE").as_deref(),
        Ok("local" | "release")
    )
}

fn stable_hash(value: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in value.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn git_stdout(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}
