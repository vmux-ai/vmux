use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    for kind in ["free_fn", "pure_data"] {
        let dir = manifest_dir.join("debt").join(kind);
        println!("cargo:rerun-if-changed={}", dir.display());
        let mut files = Vec::new();
        if dir.is_dir() {
            for entry in fs::read_dir(&dir).expect("read debt directory") {
                let path = entry.expect("debt dir entry").path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("debt") {
                    println!("cargo:rerun-if-changed={}", path.display());
                    files.push(path);
                }
            }
        }
        files.sort();
        let combined = collect_lines(&files);
        fs::write(out_dir.join(format!("{kind}.debt")), combined).expect("write combined debt");
    }
}

fn collect_lines(files: &[PathBuf]) -> String {
    let mut combined = String::new();
    for path in files {
        append_file(path, &mut combined);
    }
    combined
}

fn append_file(path: &Path, combined: &mut String) {
    let content = fs::read_to_string(path).expect("read debt file");
    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            combined.push_str(trimmed);
            combined.push('\n');
        }
    }
}
