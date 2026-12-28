use std::path::Path;
use std::sync::OnceLock;

#[cfg(not(feature = "full-syntaxes"))]
use syntect::dumps::from_uncompressed_data;
use syntect::parsing::{SyntaxReference, SyntaxSet};
#[cfg(feature = "full-syntaxes")]
use two_face::syntax::extra_newlines;

#[cfg(not(feature = "full-syntaxes"))]
const CURATED_PACKDUMP: &[u8] = include_bytes!("../assets/curated_syntaxes.packdump");

#[cfg(not(feature = "full-syntaxes"))]
const CURATED_KEYS: &[(&[u8], usize)] = &[
    (b".dockerfile", 29),
    (b".gitattributes", 5),
    (b".gitconfig", 8),
    (b".gitignore", 9),
    (b".gitmodules", 8),
    (b"bash", 23),
    (b"c", 2),
    (b"c++", 1),
    (b"cargo.lock", 32),
    (b"cc", 1),
    (b"cjs", 14),
    (b"commit_editmsg", 6),
    (b"cpp", 1),
    (b"css", 3),
    (b"cts", 33),
    (b"cxx", 1),
    (b"diff", 4),
    (b"dockerfile", 29),
    (b"git-rebase-todo", 10),
    (b"gitattributes", 5),
    (b"gitconfig", 8),
    (b"gitignore", 9),
    (b"gnumakefile", 16),
    (b"go", 11),
    (b"golang", 11),
    (b"h", 2),
    (b"hh", 1),
    (b"hpp", 1),
    (b"htm", 12),
    (b"html", 12),
    (b"hxx", 1),
    (b"javascript", 14),
    (b"js", 14),
    (b"json", 13),
    (b"json5", 13),
    (b"jsonc", 13),
    (b"jsx", 34),
    (b"kotlin", 30),
    (b"kt", 30),
    (b"kts", 30),
    (b"make", 16),
    (b"makefile", 16),
    (b"markdown", 17),
    (b"md", 17),
    (b"mdown", 17),
    (b"mdx", 17),
    (b"merge_msg", 6),
    (b"mjs", 14),
    (b"mk", 16),
    (b"mts", 33),
    (b"patch", 4),
    (b"plain text", 0),
    (b"py", 18),
    (b"pyi", 18),
    (b"python", 18),
    (b"ron", 21),
    (b"rs", 21),
    (b"rust", 21),
    (b"sh", 23),
    (b"shell", 23),
    (b"sql", 22),
    (b"svg", 26),
    (b"swift", 31),
    (b"text", 0),
    (b"toml", 32),
    (b"ts", 33),
    (b"tsx", 34),
    (b"txt", 0),
    (b"typescript", 33),
    (b"typescriptreact", 34),
    (b"xml", 26),
    (b"yaml", 27),
    (b"yml", 27),
    (b"zig", 35),
    (b"zon", 35),
    (b"zsh", 23),
];

#[derive(Clone, Copy)]
pub struct GrammarPack(pub &'static SyntaxSet);

impl Default for GrammarPack {
    fn default() -> Self {
        static SET: OnceLock<SyntaxSet> = OnceLock::new();
        let set = SET.get_or_init(|| {
            #[cfg(not(feature = "full-syntaxes"))]
            {
                from_uncompressed_data(CURATED_PACKDUMP)
                    .expect("embedded curated syntax packdump is valid")
            }
            #[cfg(feature = "full-syntaxes")]
            {
                extra_newlines()
            }
        });
        Self(set)
    }
}

#[derive(Clone, Copy)]
pub struct ResolvedGrammar(pub &'static SyntaxReference);

impl From<&Path> for ResolvedGrammar {
    fn from(path: &Path) -> Self {
        let pack = GrammarPack::default();
        if let Some(ext) = path.extension().and_then(|ext| ext.to_str())
            && let Some(syntax) = ExtensionSyntax::from((pack, ext)).0
        {
            return Self(syntax);
        }
        if let Some(name) = path.file_name().and_then(|name| name.to_str())
            && let Some(syntax) = ExtensionSyntax::from((pack, name)).0
        {
            return Self(syntax);
        }
        Self(pack.0.find_syntax_plain_text())
    }
}

impl From<&str> for ResolvedGrammar {
    fn from(token: &str) -> Self {
        let pack = GrammarPack::default();
        if let Some(syntax) = TokenSyntax::from((pack, token)).0 {
            return Self(syntax);
        }
        if let Some(mapped) = SyntaxAlias::from(token).0
            && let Some(syntax) = TokenSyntax::from((pack, mapped)).0
        {
            return Self(syntax);
        }
        Self(pack.0.find_syntax_plain_text())
    }
}

#[derive(Clone, Copy)]
struct ExtensionSyntax(Option<&'static SyntaxReference>);

impl From<(GrammarPack, &str)> for ExtensionSyntax {
    fn from((pack, ext): (GrammarPack, &str)) -> Self {
        #[cfg(not(feature = "full-syntaxes"))]
        if let Some(index) = CuratedSyntaxIndex::from(ext).0
            && let Some(syntax) = pack.0.syntaxes().get(index)
        {
            return Self(Some(syntax));
        }
        if let Some(syntax) = pack.0.find_syntax_by_extension(ext) {
            return Self(Some(syntax));
        }
        let Some(mapped) = SyntaxAlias::from(ext).0 else {
            return Self(None);
        };
        #[cfg(not(feature = "full-syntaxes"))]
        if let Some(index) = CuratedSyntaxIndex::from(mapped).0
            && let Some(syntax) = pack.0.syntaxes().get(index)
        {
            return Self(Some(syntax));
        }
        Self(pack.0.find_syntax_by_extension(mapped))
    }
}

#[derive(Clone, Copy)]
struct TokenSyntax(Option<&'static SyntaxReference>);

impl From<(GrammarPack, &str)> for TokenSyntax {
    fn from((pack, token): (GrammarPack, &str)) -> Self {
        #[cfg(not(feature = "full-syntaxes"))]
        if let Some(index) = CuratedSyntaxIndex::from(token).0
            && let Some(syntax) = pack.0.syntaxes().get(index)
        {
            return Self(Some(syntax));
        }
        Self(pack.0.find_syntax_by_token(token))
    }
}

#[derive(Clone, Copy)]
struct SyntaxAlias(Option<&'static str>);

impl From<&str> for SyntaxAlias {
    fn from(token: &str) -> Self {
        let mapped = if token.eq_ignore_ascii_case("ron") {
            Some("rs")
        } else if token.eq_ignore_ascii_case("mjs") || token.eq_ignore_ascii_case("cjs") {
            Some("js")
        } else if token.eq_ignore_ascii_case("jsx") {
            Some("tsx")
        } else if token.eq_ignore_ascii_case("mdx") {
            Some("md")
        } else if token.eq_ignore_ascii_case("jsonc") || token.eq_ignore_ascii_case("json5") {
            Some("json")
        } else if token.eq_ignore_ascii_case("shell") {
            Some("sh")
        } else {
            None
        };
        Self(mapped)
    }
}

#[cfg(not(feature = "full-syntaxes"))]
#[derive(Clone, Copy)]
struct CuratedSyntaxIndex(Option<usize>);

#[cfg(not(feature = "full-syntaxes"))]
impl From<&str> for CuratedSyntaxIndex {
    fn from(key: &str) -> Self {
        let bytes = key.as_bytes();
        if bytes.is_empty() || bytes.len() > 16 {
            return Self(None);
        }
        let mut lower = [0u8; 16];
        for (idx, &byte) in bytes.iter().enumerate() {
            lower[idx] = byte.to_ascii_lowercase();
        }
        let needle = &lower[..bytes.len()];
        Self(
            CURATED_KEYS
                .binary_search_by_key(&needle, |&(entry, _)| entry)
                .ok()
                .map(|pos| CURATED_KEYS[pos].1),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use super::*;
    use crate::HighlightedLines;

    #[test]
    fn packdump_has_no_unlinked_contexts() {
        let unlinked = GrammarPack::default().0.find_unlinked_contexts();
        assert!(unlinked.is_empty(), "unlinked contexts: {unlinked:?}");
    }

    #[test]
    fn resolves_all_curated_languages_and_filenames() {
        let cases = [
            ("lib.rs", "Rust"),
            ("mcp.ron", "Rust"),
            ("app.ts", "TypeScript"),
            ("app.tsx", "TypeScriptReact"),
            ("app.jsx", "TypeScriptReact"),
            ("index.js", "JavaScript"),
            ("index.mjs", "JavaScript"),
            ("index.cjs", "JavaScript"),
            ("config.json", "JSON"),
            ("tsconfig.jsonc", "JSON"),
            ("Cargo.toml", "TOML"),
            ("Cargo.lock", "TOML"),
            ("ci.yaml", "YAML"),
            ("ci.yml", "YAML"),
            ("README.md", "Markdown"),
            ("guide.mdx", "Markdown"),
            ("index.html", "HTML"),
            ("styles.css", "CSS"),
            ("main.py", "Python"),
            ("main.go", "Go"),
            ("deploy.sh", "Bourne Again Shell (bash)"),
            ("schema.sql", "SQL"),
            ("fix.diff", "Diff"),
            ("fix.patch", "Diff"),
            ("main.c", "C"),
            ("main.cpp", "C++"),
            ("main.hpp", "C++"),
            ("App.swift", "Swift"),
            ("Main.kt", "Kotlin"),
            ("build.zig", "Zig"),
            ("Dockerfile", "Dockerfile"),
            ("Makefile", "Makefile"),
            ("icon.svg", "XML"),
            (".gitignore", "Git Ignore"),
            ("notes.txt", "Plain Text"),
            ("notes.xyzzy", "Plain Text"),
        ];
        for (path, expected) in cases {
            assert_eq!(
                ResolvedGrammar::from(Path::new(path)).0.name,
                expected,
                "path {path}"
            );
        }
    }

    #[test]
    fn resolves_curated_tokens_and_case_insensitively() {
        let cases = [
            ("rust", "Rust"),
            ("RS", "Rust"),
            ("ron", "Rust"),
            ("typescript", "TypeScript"),
            ("tsx", "TypeScriptReact"),
            ("jsx", "TypeScriptReact"),
            ("javascript", "JavaScript"),
            ("mjs", "JavaScript"),
            ("toml", "TOML"),
            ("bash", "Bourne Again Shell (bash)"),
            ("shell", "Bourne Again Shell (bash)"),
            ("sh", "Bourne Again Shell (bash)"),
            ("dockerfile", "Dockerfile"),
            ("kotlin", "Kotlin"),
            ("swift", "Swift"),
            ("zig", "Zig"),
            ("unknown_lang", "Plain Text"),
        ];
        for (token, expected) in cases {
            assert_eq!(
                ResolvedGrammar::from(token).0.name,
                expected,
                "token {token}"
            );
        }
    }

    #[test]
    fn highlights_curated_core_languages_with_multiple_colors() {
        let samples = [
            ("rust", "pub fn main() { let x = \"ok\"; }\n"),
            ("toml", "[package]\nname = \"vmux\"\n"),
            ("ts", "export const n: number = 42;\n"),
            ("tsx", "export function App() { return <div>{1}</div>; }\n"),
            (
                "jsx",
                "export function App() { return <div>\"hi\"</div>; }\n",
            ),
            ("py", "def add(a: int, b: int) -> int:\n    return a + b\n"),
            ("go", "package main\nfunc main() { println(\"hi\") }\n"),
            ("bash", "#!/usr/bin/env bash\necho \"hello\"\n"),
            ("sql", "SELECT id FROM users WHERE active = 1;\n"),
            ("swift", "struct User { let name: String }\n"),
            ("kt", "data class User(val name: String)\n"),
            ("zig", "pub fn main() void { const x: u32 = 1; }\n"),
            ("dockerfile", "FROM rust:1.85\nRUN cargo build\n"),
        ];
        for (lang, code) in samples {
            let lines = HighlightedLines::from((code, lang, true)).0;
            let colors: HashSet<_> = lines
                .iter()
                .flat_map(|line| line.iter().map(|span| span.fg))
                .collect();
            assert!(
                colors.len() > 1,
                "expected multiple colors for {lang}, got {colors:?}"
            );
        }
    }

    #[cfg(not(feature = "full-syntaxes"))]
    #[test]
    fn curated_pack_stays_lean_sorted_and_matches_fast_path_indices() {
        let syntaxes = GrammarPack::default().0;
        assert_eq!(syntaxes.syntaxes().len(), 36);
        assert_eq!(ResolvedGrammar::from(Path::new("main.h")).0.name, "C");
        for pair in CURATED_KEYS.windows(2) {
            assert!(
                pair[0].0 < pair[1].0,
                "CURATED_KEYS must be strictly sorted: {:?} >= {:?}",
                pair[0].0,
                pair[1].0
            );
        }
        let check = [
            ("txt", "Plain Text"),
            ("cpp", "C++"),
            ("c", "C"),
            ("h", "C"),
            ("css", "CSS"),
            ("diff", "Diff"),
            ("gitattributes", "Git Attributes"),
            ("commit_editmsg", "Git Commit"),
            ("gitconfig", "Git Config"),
            ("gitignore", "Git Ignore"),
            ("git-rebase-todo", "Git Rebase Todo"),
            ("go", "Go"),
            ("html", "HTML"),
            ("json", "JSON"),
            ("js", "JavaScript"),
            ("makefile", "Makefile"),
            ("md", "Markdown"),
            ("py", "Python"),
            ("rs", "Rust"),
            ("sql", "SQL"),
            ("sh", "Bourne Again Shell (bash)"),
            ("xml", "XML"),
            ("yaml", "YAML"),
            ("dockerfile", "Dockerfile"),
            ("kt", "Kotlin"),
            ("swift", "Swift"),
            ("toml", "TOML"),
            ("ts", "TypeScript"),
            ("tsx", "TypeScriptReact"),
            ("zig", "Zig"),
        ];
        for (key, expected_name) in check {
            let index = CuratedSyntaxIndex::from(key)
                .0
                .expect("fast-path entry exists");
            assert_eq!(syntaxes.syntaxes()[index].name, expected_name, "key {key}");
        }
    }

    #[cfg(feature = "full-syntaxes")]
    #[test]
    fn full_syntaxes_feature_exposes_extended_two_face_pack() {
        let syntaxes = GrammarPack::default().0;
        assert!(syntaxes.syntaxes().len() > 150);
        assert_eq!(
            ResolvedGrammar::from(Path::new("Main.hs")).0.name,
            "Haskell"
        );
    }
}
