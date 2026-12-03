use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn catalog_matches_cargo_manifest_and_docs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    let catalog_doc =
        std::fs::read_to_string(root.join("../docs/dx/framework/framework-examples.md")).unwrap();

    assert!(
        readme.contains("../docs/dx/framework/framework-examples.md"),
        "examples/README.md must link to ../docs/dx/framework/framework-examples.md"
    );

    let mut declared = BTreeSet::new();
    let mut declared_paths = BTreeSet::new();
    let mut in_example = false;
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed == "[[example]]" {
            in_example = true;
            continue;
        }
        if trimmed.starts_with('[') {
            in_example = false;
            continue;
        }
        if in_example
            && let Some(name) = trimmed
                .strip_prefix("name = \"")
                .and_then(|rest| rest.strip_suffix('"'))
        {
            declared.insert(name.to_string());
        }
        if in_example
            && let Some(path) = trimmed
                .strip_prefix("path = \"")
                .and_then(|rest| rest.strip_suffix('"'))
        {
            assert!(
                path.starts_with("apps/")
                    || path.starts_with("features/")
                    || path.starts_with("primitives/"),
                "example path `{path}` must live under apps/, features/, or primitives/"
            );
            assert!(
                root.join(path).is_file(),
                "declared example path `{path}` does not exist"
            );
            declared_paths.insert(path.to_string());
        }
    }

    let mut disk_paths = BTreeSet::new();
    for dir in ["apps", "features", "primitives"] {
        collect_rs_files(root, &root.join(dir), &mut disk_paths);
    }
    assert_eq!(declared_paths, disk_paths);

    for path in &declared_paths {
        let expected = format!("examples/{path}");
        assert!(
            catalog_doc.contains(&expected),
            "docs/dx/framework/framework-examples.md is missing `{expected}`"
        );
    }

    let mut listed = BTreeSet::new();
    for name in vmux_examples::EXAMPLES {
        listed.insert((*name).to_string());
    }
    for (_, name) in vmux_examples::FEATURE_EXAMPLES {
        listed.insert((*name).to_string());
    }
    assert_eq!(declared, listed);
}

fn collect_rs_files(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(root, &path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let relative = path.strip_prefix(root).unwrap().to_str().unwrap();
            out.insert(relative.replace('\\', "/"));
        }
    }
}
