use std::collections::BTreeSet;
use std::path::Path;

use crate::Result;

use super::spec::{ForbidBuildScriptCfgsRule, LayerSpec, PathScope};
use super::walk::WorkspaceWalker;

pub struct ForbidBuildScriptCfgsScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    forbid_cfgs: &'a [String],
}

impl<'a> ForbidBuildScriptCfgsScanner<'a> {
    pub fn new(
        root: &'a Path,
        layers: &'a LayerSpec,
        rule: &'a ForbidBuildScriptCfgsRule,
    ) -> Result<Self> {
        let scope = PathScope::new(layers, &rule.crate_globs, &rule.layers, &rule.exclude_globs)?;
        Ok(Self {
            root,
            scope,
            forbid_cfgs: &rule.forbid_cfgs,
        })
    }

    pub fn scan(&self) -> BTreeSet<String> {
        let scripts = WorkspaceWalker::new(self.root).collect_build_scripts();
        let mut found = BTreeSet::new();
        for path in scripts {
            let rel = WorkspaceWalker::new(self.root).rel_path(&path);
            if !self.scope.matches(&rel) {
                continue;
            }
            let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            else {
                continue;
            };
            if self.scan_source(&source) {
                found.insert(rel);
            }
        }
        found
    }

    pub fn scan_source(&self, source: &str) -> bool {
        let detector = BuildScriptCfgDetector {
            source,
            forbid_cfgs: self.forbid_cfgs,
        };
        detector.emits_forbidden_cfg()
    }
}

struct BuildScriptCfgDetector<'a> {
    source: &'a str,
    forbid_cfgs: &'a [String],
}

impl BuildScriptCfgDetector<'_> {
    fn emits_forbidden_cfg(&self) -> bool {
        for cfg_name in self.forbid_cfgs {
            let needle = format!("rustc-cfg={cfg_name}");
            if self.contains_cfg_directive(&needle) {
                return true;
            }
        }
        let mut scanner = CfgAliasesBlockScanner {
            cursor: RustByteCursor {
                bytes: self.source.as_bytes(),
                pos: 0,
            },
            forbid_cfgs: self.forbid_cfgs,
        };
        scanner.scan()
    }

    fn contains_cfg_directive(&self, needle: &str) -> bool {
        let bytes = self.source.as_bytes();
        for (pos, _) in self.source.match_indices(needle) {
            let end = pos + needle.len();
            let next_is_ident = bytes
                .get(end)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
            if !next_is_ident {
                return true;
            }
        }
        false
    }
}

struct CfgAliasesBlockScanner<'a> {
    cursor: RustByteCursor<'a>,
    forbid_cfgs: &'a [String],
}

impl CfgAliasesBlockScanner<'_> {
    fn scan(&mut self) -> bool {
        while !self.cursor.is_eof() {
            if self.cursor.skip_trivia() {
                continue;
            }
            if let Some(ident) = self.cursor.read_ident() {
                if ident == "cfg_aliases" && self.cursor.consume_bang() && self.scan_macro_body() {
                    return true;
                }
            } else {
                self.cursor.advance();
            }
        }
        false
    }

    fn scan_macro_body(&mut self) -> bool {
        let Some(open) = self.cursor.peek() else {
            return false;
        };
        if !matches!(open, b'{' | b'(' | b'[') {
            return false;
        }
        self.cursor.advance();
        let mut depth: usize = 1;
        while !self.cursor.is_eof() && depth > 0 {
            if self.cursor.skip_trivia() {
                continue;
            }
            match self.cursor.peek() {
                Some(b'{' | b'(' | b'[') => {
                    depth += 1;
                    self.cursor.advance();
                }
                Some(b'}' | b')' | b']') => {
                    depth -= 1;
                    self.cursor.advance();
                }
                Some(_) => {
                    if let Some(ident) = self.cursor.read_ident() {
                        if depth == 1
                            && self.forbid_cfgs.iter().any(|name| name == &ident)
                            && self.cursor.peek_single_colon()
                        {
                            return true;
                        }
                    } else {
                        self.cursor.advance();
                    }
                }
                None => break,
            }
        }
        false
    }
}

struct RustByteCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl RustByteCursor<'_> {
    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn advance(&mut self) {
        self.pos = self.pos.saturating_add(1).min(self.bytes.len());
    }

    fn consume_bang(&mut self) -> bool {
        while self.skip_trivia() {}
        if self.peek() == Some(b'!') {
            self.advance();
            while self.skip_trivia() {}
            return true;
        }
        false
    }

    fn peek_single_colon(&mut self) -> bool {
        let saved = self.pos;
        while self.skip_trivia() {}
        let is_single = self.peek() == Some(b':') && self.bytes.get(self.pos + 1) != Some(&b':');
        self.pos = saved;
        is_single
    }

    fn read_ident(&mut self) -> Option<String> {
        let first = self.peek()?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        let mut out = String::new();
        while let Some(byte) = self.peek() {
            if byte.is_ascii_alphanumeric() || byte == b'_' {
                out.push(char::from(byte));
                self.advance();
            } else {
                break;
            }
        }
        Some(out)
    }

    fn skip_trivia(&mut self) -> bool {
        let Some(byte) = self.peek() else {
            return false;
        };
        if byte.is_ascii_whitespace() {
            self.advance();
            return true;
        }
        if byte == b'/' && self.bytes.get(self.pos + 1) == Some(&b'/') {
            self.pos += 2;
            while !self.is_eof() && self.peek() != Some(b'\n') {
                self.advance();
            }
            return true;
        }
        if byte == b'/' && self.bytes.get(self.pos + 1) == Some(&b'*') {
            self.pos += 2;
            let mut nesting = 1usize;
            while !self.is_eof() && nesting > 0 {
                if self.peek() == Some(b'/') && self.bytes.get(self.pos + 1) == Some(&b'*') {
                    nesting += 1;
                    self.pos += 2;
                } else if self.peek() == Some(b'*') && self.bytes.get(self.pos + 1) == Some(&b'/') {
                    nesting -= 1;
                    self.pos += 2;
                } else {
                    self.advance();
                }
            }
            return true;
        }
        if byte == b'"' {
            self.advance();
            while let Some(ch) = self.peek() {
                self.advance();
                if ch == b'\\' {
                    self.advance();
                } else if ch == b'"' {
                    break;
                }
            }
            return true;
        }
        false
    }
}
