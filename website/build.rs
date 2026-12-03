use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use vmux_markdown::MarkdownParser;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let docs = manifest.join("..").join("docs");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("mermaid.rs");

    println!("cargo::rerun-if-changed={}", docs.display());

    let mut rendered: BTreeMap<String, String> = BTreeMap::new();
    for source in Sources::all(&docs) {
        let markdown = std::fs::read_to_string(&source)
            .unwrap_or_else(|error| panic!("read {}: {error}", source.display()));
        for diagram in Diagram::all(&markdown) {
            if rendered.contains_key(&diagram) {
                continue;
            }
            rendered.insert(diagram.clone(), Diagram::render(&diagram, &source));
        }
    }

    let mut generated = String::from("pub static DIAGRAMS: &[(&str, &str)] = &[\n");
    for (diagram, svg) in &rendered {
        generated.push_str(&format!("    ({:?}, {:?}),\n", diagram, svg));
    }
    generated.push_str("];\n");
    std::fs::write(&out, generated).unwrap_or_else(|error| panic!("write {out:?}: {error}"));
}

struct Sources;

impl Sources {
    fn all(docs: &Path) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(docs)
            .unwrap_or_else(|error| panic!("read {}: {error}", docs.display()));
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry
                .unwrap_or_else(|error| panic!("read an entry in {}: {error}", docs.display()));
            let path = entry.path();
            if path.is_dir() {
                found.extend(Self::all(&path));
            } else if path.extension().is_some_and(|extension| extension == "md") {
                found.push(path);
            }
        }
        found.sort();
        found
    }
}

struct Theme;

impl Theme {
    fn site() -> mermaid_rs_renderer::Theme {
        let mut theme = mermaid_rs_renderer::Theme::dark();
        theme.background = "transparent".into();
        theme.primary_color = "#111114".into();
        theme.primary_border_color = "#32323b".into();
        theme.primary_text_color = "#f4f4f5".into();
        theme.text_color = "#f4f4f5".into();
        theme.line_color = "#71717a".into();
        theme.edge_label_background = "transparent".into();
        theme.cluster_background = "#0f1014".into();
        theme.cluster_border = "#232329".into();
        theme.sequence_actor_fill = "#111114".into();
        theme.sequence_actor_border = "#32323b".into();
        theme.sequence_actor_line = "#71717a".into();
        theme.sequence_note_fill = "#111114".into();
        theme.sequence_note_border = "#232329".into();
        theme
    }
}

struct Diagram;

impl Diagram {
    fn all(markdown: &str) -> Vec<String> {
        let mut found = Vec::new();
        for block in MarkdownParser::parse_prose(markdown).code_blocks() {
            if block.lang.trim() == "mermaid" {
                found.push(block.code.trim_end().to_string());
            }
        }
        found
    }

    fn render(diagram: &str, source: &Path) -> String {
        let options = mermaid_rs_renderer::RenderOptions {
            theme: Theme::site(),
            ..Default::default()
        };
        match mermaid_rs_renderer::render_with_options(diagram, options) {
            Ok(svg) => svg,
            Err(error) => panic!(
                "{}: mermaid diagram did not render: {error}\n---\n{diagram}\n---",
                source.display()
            ),
        }
    }
}
