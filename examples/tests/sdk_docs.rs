#![allow(dead_code)]

use std::path::Path;

mod sdk_docs {
    pub mod client_desktop;
    #[cfg(feature = "js-sdk")]
    pub mod client_js;
    #[cfg(feature = "mobile")]
    pub mod client_mobile;
    pub mod client_service;
    pub mod client_tui;
    #[cfg(feature = "web")]
    pub mod client_web;
    pub mod ecs_composition;
    pub mod ecs_system_param;
    pub mod extend_plugin;
    pub mod headless_test;
    pub mod plugins_composition;
    pub mod portable_host;
    pub mod query_cache;
    pub mod quickstart_desktop;
    #[cfg(feature = "js-sdk")]
    pub mod quickstart_js;
    pub mod state_and_events_host;
    pub mod state_and_events_ui;
    pub mod todo;
}

pub use sdk_docs::todo;

fn extract_rust_fences(raw: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(buf) = current.as_mut() {
            if trimmed == "```" {
                blocks.push(buf.trim_end_matches('\n').to_string());
                current = None;
            } else {
                buf.push_str(line);
                buf.push('\n');
            }
        } else if trimmed.starts_with("```rust") {
            current = Some(String::new());
        }
    }
    blocks
}

#[test]
fn website_framework_mdx_rust_blocks_match_compiled_examples_exactly() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let docs_dir = root.join("../website/content/framework");
    let expected: &[(&str, &[&str])] = &[
        (
            "04-ecs-architecture.mdx",
            &[
                include_str!("sdk_docs/ecs_composition.rs"),
                include_str!("sdk_docs/ecs_system_param.rs"),
            ],
        ),
        ("04-host.mdx", &[include_str!("sdk_docs/portable_host.rs")]),
        (
            "05-plugins.mdx",
            &[
                include_str!("sdk_docs/plugins_composition.rs"),
                include_str!("sdk_docs/query_cache.rs"),
            ],
        ),
        (
            "05-state-and-events.mdx",
            &[include_str!("sdk_docs/state_and_events_host.rs")],
        ),
        (
            "06-extend-vmux.mdx",
            &[include_str!("sdk_docs/extend_plugin.rs")],
        ),
        (
            "08-testing.mdx",
            &[include_str!("sdk_docs/headless_test.rs")],
        ),
    ];

    let mut mdx_files: Vec<String> = std::fs::read_dir(&docs_dir)
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.ends_with(".mdx").then_some(name)
        })
        .collect();
    mdx_files.sort();

    for file in mdx_files {
        let raw = std::fs::read_to_string(docs_dir.join(&file)).unwrap();
        let blocks = extract_rust_fences(&raw);
        let mapped = expected
            .iter()
            .find(|(name, _)| *name == file.as_str())
            .map(|(_, list)| *list)
            .unwrap_or(&[]);
        assert_eq!(
            blocks.len(),
            mapped.len(),
            "{file} has {} rust blocks but {} compiled examples mapped",
            blocks.len(),
            mapped.len()
        );
        for (idx, (actual, compiled)) in blocks.iter().zip(mapped.iter()).enumerate() {
            assert_eq!(
                actual.trim(),
                compiled.trim(),
                "{file} rust block #{} drifted from its compiled sdk_docs example",
                idx + 1
            );
        }
    }
}
