use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/index.css");
    println!("cargo:rerun-if-env-changed=VMUX_SKIP_DX_BUILD");
    println!("cargo:rerun-if-env-changed=TAILWINDCSS");

    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    for dir in ["apps", "features", "primitives"] {
        let path = manifest_dir.join(dir);
        if path.is_dir() {
            watch_dir(&path);
        }
    }

    let output = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("tailwind.css");
    if std::env::var_os("VMUX_SKIP_DX_BUILD").is_some() {
        fs::write(&output, "").expect("write fallback stylesheet");
        return;
    }

    let tailwind = std::env::var_os("TAILWINDCSS")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("tailwindcss"));

    let status = Command::new(&tailwind)
        .args(["-i", "assets/index.css", "-o"])
        .arg(&output)
        .arg("--minify")
        .current_dir(&manifest_dir)
        .status();

    match status {
        Ok(status) if status.success() => {}
        Ok(status) => panic!("tailwindcss exited with {status}"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::write(&output, "").expect("write fallback stylesheet");
        }
        Err(error) => panic!("failed to run {}: {error}", tailwind.display()),
    }
}

fn watch_dir(dir: &Path) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            watch_dir(&path);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}
