use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    emit_platform_cfg();
    Bundle::build();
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

struct Bundle;

impl Bundle {
    const SKIP_ENV: &str = "VMUX_SKIP_DX_BUILD";
    const SCANNED: &[&str] = &["../../product/vmux_browser/src", "../vmux_git/src", "src"];

    fn build() {
        let skip_env = Self::SKIP_ENV;
        println!("cargo:rerun-if-env-changed={skip_env}");
        if std::env::var_os(Self::SKIP_ENV).is_some()
            || std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        {
            return;
        }
        let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
        let feature_bucket = manifest_dir.join("../../product/feature");
        if !feature_bucket.is_dir() {
            return;
        }
        println!("cargo:rerun-if-changed=assets/index.css");
        println!("cargo:rerun-if-changed=assets/theme.css");
        println!("cargo:rerun-if-changed=assets/favicons");
        println!("cargo:rerun-if-changed=assets/agent-logos");
        println!("cargo:rerun-if-changed=../../product/feature/vmux_terminal/assets/fonts");
        for scanned in Self::SCANNED {
            let path = manifest_dir.join(scanned);
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
        for source in Self::feature_crate_sources(&feature_bucket) {
            println!("cargo:rerun-if-changed={}", source.display());
        }

        let assets = manifest_dir.join("dist").join("assets");
        fs::create_dir_all(&assets).unwrap();
        Self::compile_index_css(&manifest_dir, &assets);
        Self::copy_file(
            &manifest_dir.join("assets/theme.css"),
            &assets.join("theme.css"),
        );
        Self::copy_dir(
            &manifest_dir.join("assets/favicons"),
            &assets.join("favicons"),
        );
        Self::copy_dir(
            &manifest_dir.join("assets/agent-logos"),
            &assets.join("agent-logos"),
        );
        let fonts = manifest_dir.join("../../product/feature/vmux_terminal/assets/fonts");
        if fonts.is_dir() {
            Self::copy_dir(&fonts, &assets.join("fonts"));
        }
        Self::write_bundle_stamp(&manifest_dir.join("dist"));
    }

    fn write_bundle_stamp(dist: &Path) {
        let stamp = dist.join(".bundle-stamp");
        let mut files = Vec::new();
        Self::collect_files(dist, dist, &mut files);
        files.retain(|relative| relative != ".bundle-stamp");
        files.sort();
        let mut manifest = String::new();
        for relative in files {
            let digest = Sha256::digest(fs::read(dist.join(&relative)).expect("bundle file"));
            manifest.push_str(&format!("{digest:x}  {relative}\n"));
        }
        if fs::read_to_string(&stamp).ok().as_deref() != Some(manifest.as_str()) {
            fs::write(&stamp, manifest).expect("bundle stamp");
        }
    }

    fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).expect("bundle directory").flatten() {
            let path = entry.path();
            if path.is_dir() {
                Self::collect_files(root, &path, out);
            } else if path.is_file() {
                out.push(
                    path.strip_prefix(root)
                        .expect("inside the bundle")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }

    fn feature_crate_sources(bucket: &Path) -> Vec<PathBuf> {
        let entries = fs::read_dir(bucket).unwrap_or_else(|error| {
            panic!("cannot read crate bucket {}: {error}", bucket.display())
        });
        let mut sources = Vec::new();
        for entry in entries {
            let crate_dir = entry.expect("bucket entry").path();
            if crate_dir.file_name().and_then(|name| name.to_str()) == Some("vmux_dx") {
                continue;
            }
            let src = crate_dir.join("src");
            if !src.is_dir() {
                continue;
            }
            let Ok(children) = fs::read_dir(&src) else {
                continue;
            };
            for child in children.flatten() {
                let path = child.path();
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if matches!(name, "host" | "driver" | "bin" | "tests") {
                    continue;
                }
                sources.push(path);
            }
        }
        sources.sort();
        sources
    }

    fn compile_index_css(manifest_dir: &Path, assets: &Path) {
        let tailwind = std::env::var_os("TAILWINDCSS")
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| PathBuf::from("tailwindcss"));
        let status = Command::new(&tailwind)
            .args(["-i", "assets/index.css", "-o"])
            .arg(assets.join("index.css"))
            .arg("--minify")
            .current_dir(manifest_dir)
            .status()
            .unwrap_or_else(|error| {
                panic!(
                    "{} not runnable ({error}) — install the Tailwind v4 CLI, set TAILWINDCSS, or set \
                     {} to build without the stylesheet",
                    tailwind.display(),
                    Self::SKIP_ENV
                )
            });
        assert!(status.success(), "tailwindcss exited with {status}");
    }

    fn copy_file(source: &Path, destination: &Path) {
        if let (Ok(src_meta), Ok(dst_meta)) = (fs::metadata(source), fs::metadata(destination))
            && src_meta.len() == dst_meta.len()
            && let (Ok(src_time), Ok(dst_time)) = (src_meta.modified(), dst_meta.modified())
            && dst_time >= src_time
        {
            return;
        }
        fs::copy(source, destination).unwrap_or_else(|error| {
            panic!(
                "cannot copy {} to {}: {error}",
                source.display(),
                destination.display()
            )
        });
    }

    fn copy_dir(source: &Path, destination: &Path) {
        fs::create_dir_all(destination).unwrap();
        for entry in fs::read_dir(source).expect("asset directory").flatten() {
            let path = entry.path();
            if path.is_file() {
                Self::copy_file(&path, &destination.join(entry.file_name()));
            }
        }
    }
}
