use std::env;
use std::fs;
use std::path::{Path, PathBuf};

mod build_highlight;
mod build_sdk_catalog;
mod build_sdk_parse;
mod build_sdk_toml;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    generate_catalog(&manifest_dir, &out_dir);
    let example_paths = build_sdk_catalog::generate_sdk_catalog(&manifest_dir, &out_dir);
    build_highlight::generate_highlights(&manifest_dir, &out_dir, &example_paths);
}

fn generate_catalog(manifest_dir: &Path, out_dir: &Path) {
    let features_dir = manifest_dir.join("content/features");
    let use_cases_dir = manifest_dir.join("content/use-cases");
    let crates_dir = manifest_dir.join("../crates");

    println!("cargo:rerun-if-changed={}", features_dir.display());
    println!("cargo:rerun-if-changed={}", use_cases_dir.display());
    if crates_dir.is_dir() {
        println!("cargo:rerun-if-changed={}", crates_dir.display());
    }

    let feature_mdx = collect_ordered_mdx(&features_dir, "content/features");
    let use_case_mdx = collect_ordered_mdx(&use_cases_dir, "content/use-cases");
    let all_feature_rons = collect_all_feature_rons(&crates_dir);
    let demo_feature_rons: Vec<&(String, PathBuf)> = all_feature_rons
        .iter()
        .filter(|(_, path)| {
            fs::read_to_string(path)
                .map(|raw| raw.contains("demos:"))
                .unwrap_or(false)
        })
        .collect();

    let mut out = String::new();
    out.push_str("pub const FEATURE_MDX_SOURCES: &[(&str, &str)] = &[\n");
    for (name, rel) in &feature_mdx {
        out.push_str(&format!(
            "    ({name:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{rel}\"))),\n"
        ));
    }
    out.push_str("];\n\n");

    out.push_str("pub const LIVE_WORKFLOW_MDX_SOURCES: &[(&str, &str)] = &[\n");
    for (name, rel) in &use_case_mdx {
        out.push_str(&format!(
            "    ({name:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{rel}\"))),\n"
        ));
    }
    out.push_str("];\n\n");

    out.push_str("pub const FEATURE_RON_DEMOS_SOURCES: &[(&str, &str)] = &[\n");
    for (crate_name, abs_path) in &demo_feature_rons {
        let escaped = abs_path.to_string_lossy().replace('\\', "/");
        out.push_str(&format!(
            "    ({crate_name:?}, include_str!({escaped:?})),\n"
        ));
    }
    out.push_str("];\n\n");

    out.push_str("#[cfg(test)]\npub const FEATURE_RON_ALL_SOURCES: &[(&str, &str)] = &[\n");
    for (crate_name, abs_path) in &all_feature_rons {
        let escaped = abs_path.to_string_lossy().replace('\\', "/");
        out.push_str(&format!(
            "    ({crate_name:?}, include_str!({escaped:?})),\n"
        ));
    }
    out.push_str("];\n");

    fs::write(out_dir.join("generated_catalog.rs"), out).expect("write generated_catalog.rs");
}

fn collect_ordered_mdx(dir: &Path, rel_prefix: &str) -> Vec<(String, String)> {
    let mut entries: Vec<(u32, String, String)> = Vec::new();
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("mdx") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let raw = fs::read_to_string(&path).unwrap_or_default();
        let order = parse_frontmatter_order(&raw).unwrap_or(u32::MAX);
        entries.push((order, name.clone(), format!("{rel_prefix}/{name}")));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    entries
        .into_iter()
        .map(|(_, name, rel)| (name, rel))
        .collect()
}

fn parse_frontmatter_order(raw: &str) -> Option<u32> {
    let rest = raw.trim_start().strip_prefix("---")?;
    let (front, _) = rest.split_once("\n---")?;
    for line in front.lines() {
        if let Some((k, v)) = line.split_once(':')
            && k.trim() == "order"
            && let Ok(order) = v.trim().parse::<u32>()
        {
            return Some(order);
        }
    }
    None
}

fn collect_all_feature_rons(crates_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    walk_feature_rons(crates_dir, &mut found);
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

fn walk_feature_rons(dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if path.file_name().and_then(|n| n.to_str()) == Some("target") {
            continue;
        }
        let manifest = path.join("src/vmux.ron");
        let root_manifest = path.join("vmux.ron");
        let chosen = if manifest.is_file() {
            Some(manifest)
        } else if root_manifest.is_file() {
            Some(root_manifest)
        } else {
            None
        };
        if let Some(manifest) = chosen {
            println!("cargo:rerun-if-changed={}", manifest.display());
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("feature")
                .to_string();
            let canonical = fs::canonicalize(&manifest).unwrap_or(manifest);
            out.push((name, canonical));
        }
        walk_feature_rons(&path, out);
    }
}
