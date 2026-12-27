use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

fn main() {
    write_cef_embedded_scheme();
    #[cfg(target_os = "windows")]
    windows::copy_cef_files();
}

fn write_cef_embedded_scheme() {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    let scheme = env::var("BEVY_CEF_EMBEDDED_SCHEME").unwrap_or_else(|_| "vmux".to_string());
    println!("cargo:rerun-if-env-changed=BEVY_CEF_EMBEDDED_SCHEME");
    let path = Path::new(&out_dir).join("cef_embedded_scheme.txt");
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .unwrap_or_else(|e| panic!("failed to create {}: {e}", path.display()));
    file.write_all(scheme.trim().as_bytes())
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", path.display()));
}

#[cfg(target_os = "windows")]
mod windows {
    use std::env;
    use std::fs;
    use std::path::{Path, PathBuf};

    const RUNTIME_EXTENSIONS: &[&str; 6] = &["dll", "lib", "pak", "dat", "bin", "json"];
    const RENDER_PROCESS_BINARY: &str = "bevy_cef_render_process.exe";

    pub fn copy_cef_files() {
        println!("cargo:rerun-if-changed=build.rs");
        println!("cargo:rerun-if-env-changed=USERPROFILE");

        let Some(cef_dir) = find_cef_dir() else {
            return;
        };

        let target_dir = find_target_profile_dir();
        let examples_dir = target_dir.join("examples");

        println!(
            "cargo:warning=Copying CEF files from {:?} to {:?}",
            cef_dir, target_dir
        );
        copy_cef_runtime_files(&cef_dir, &target_dir);
        copy_render_process_binary(&cef_dir, &target_dir);

        println!("cargo:warning=Copying CEF files into {:?}", examples_dir);
        fs::create_dir_all(&examples_dir).expect("create examples directory");
        copy_cef_runtime_files(&target_dir, &examples_dir);
        copy_render_process_binary(&target_dir, &examples_dir);
    }

    fn find_cef_dir() -> Option<PathBuf> {
        let home = env::var("USERPROFILE").ok()?;
        let cef_dir = PathBuf::from(home).join(".local/share/cef");
        println!("cargo:rerun-if-changed={}", cef_dir.display());
        if !cef_dir.exists() {
            println!(
                "cargo:warning=CEF directory not found at {:?}. Skipping CEF file copy.",
                cef_dir
            );
            return None;
        }
        Some(cef_dir)
    }

    fn find_target_profile_dir() -> PathBuf {
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
        let mut dir = out_dir.as_path();
        loop {
            if dir.file_name().is_some_and(|n| n == "build") {
                return dir
                    .parent()
                    .expect("target profile directory parent")
                    .to_path_buf();
            }
            dir = dir
                .parent()
                .expect("Could not find target profile directory from OUT_DIR");
        }
    }

    fn is_runtime_file(path: &Path) -> bool {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        RUNTIME_EXTENSIONS.contains(&ext.as_str())
    }

    fn copy_render_process_binary(src: &Path, dst: &Path) {
        let binary = src.join(RENDER_PROCESS_BINARY);
        let binary_in_bin = src.join("bin").join(RENDER_PROCESS_BINARY);
        let binary = if binary.exists() {
            binary
        } else if binary_in_bin.exists() {
            binary_in_bin
        } else {
            println!(
                "cargo:warning=Render process binary not found at {:?}.",
                binary
            );
            return;
        };
        let dest = dst.join(RENDER_PROCESS_BINARY);
        if dest.exists()
            && let (Ok(src_m), Ok(dst_m)) = (
                fs::metadata(&binary).and_then(|m| m.modified()),
                fs::metadata(&dest).and_then(|m| m.modified()),
            )
            && dst_m >= src_m
        {
            return;
        }
        fs::copy(&binary, &dest).unwrap_or_else(|e| {
            panic!("Failed to copy {:?} to {:?}: {}", binary, dest, e);
        });
    }

    fn copy_cef_runtime_files(src: &Path, dst: &Path) {
        let entries = fs::read_dir(src).unwrap_or_else(|e| {
            panic!("Failed to read CEF directory {:?}: {}", src, e);
        });

        for entry in entries.flatten() {
            let path = entry.path();
            let file_name = entry.file_name();

            if path.is_dir() {
                if file_name == "locales" {
                    let dest_dir = dst.join(&file_name);
                    fs::create_dir_all(&dest_dir).expect("create locales directory");
                    copy_cef_runtime_files(&path, &dest_dir);
                }
            } else if is_runtime_file(&path) {
                let dest = dst.join(&file_name);
                if dest.exists()
                    && let (Ok(src_m), Ok(dst_m)) = (
                        fs::metadata(&path).and_then(|m| m.modified()),
                        fs::metadata(&dest).and_then(|m| m.modified()),
                    )
                    && dst_m >= src_m
                {
                    continue;
                }
                fs::copy(&path, &dest).unwrap_or_else(|e| {
                    panic!("Failed to copy {:?} to {:?}: {}", path, dest, e);
                });
            }
        }
    }
}
