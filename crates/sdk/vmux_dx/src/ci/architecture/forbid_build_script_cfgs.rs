use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::str;

use crate::Result;

use super::scope::PathScopeMatch;
use super::spec::{ForbidBuildScriptCfgsRule, LayerSpec, PathScope};
use super::walk::{RelativePath, WorkspaceWalker};

pub struct ForbidBuildScriptCfgsScanner<'a> {
    root: &'a Path,
    scope: PathScope,
    forbid_cfgs: &'a [String],
}

impl<'a> TryFrom<(&'a Path, &'a LayerSpec, &'a ForbidBuildScriptCfgsRule)>
    for ForbidBuildScriptCfgsScanner<'a>
{
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (root, layers, rule): (&'a Path, &'a LayerSpec, &'a ForbidBuildScriptCfgsRule),
    ) -> Result<Self> {
        let scope = PathScope::try_from((
            layers,
            rule.crate_globs.as_slice(),
            rule.layers.as_slice(),
            rule.exclude_globs.as_slice(),
        ))?;
        Ok(Self {
            root,
            scope,
            forbid_cfgs: &rule.forbid_cfgs,
        })
    }
}

impl From<&ForbidBuildScriptCfgsScanner<'_>> for BTreeSet<String> {
    fn from(scanner: &ForbidBuildScriptCfgsScanner<'_>) -> Self {
        let scripts = Vec::<PathBuf>::from(WorkspaceWalker::BuildScripts(scanner.root));
        let mut found = BTreeSet::new();
        for path in scripts {
            let rel = String::from(RelativePath(scanner.root, &path));
            if !bool::from(PathScopeMatch(&scanner.scope, &rel)) {
                continue;
            }
            let Ok(source) =
                vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            else {
                continue;
            };
            if bool::from(BuildScriptCfgDetector {
                source: &source,
                forbid_cfgs: scanner.forbid_cfgs,
            }) {
                found.insert(rel);
            }
        }
        found
    }
}

struct BuildScriptCfgDetector<'a> {
    source: &'a str,
    forbid_cfgs: &'a [String],
}

impl From<BuildScriptCfgDetector<'_>> for bool {
    fn from(detector: BuildScriptCfgDetector<'_>) -> Self {
        let bytes = detector.source.as_bytes();
        for cfg_name in detector.forbid_cfgs {
            let needle = format!("rustc-cfg={cfg_name}");
            for (pos, _) in detector.source.match_indices(&needle) {
                let end = pos + needle.len();
                let next_is_ident = bytes
                    .get(end)
                    .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
                if !next_is_ident {
                    return true;
                }
            }
        }
        let mut tokens = RustByteCursor { bytes, pos: 0 }.peekable();
        while let Some(token) = tokens.next() {
            if token != RustToken::Ident("cfg_aliases") {
                continue;
            }
            if tokens.peek() != Some(&RustToken::Bang) {
                continue;
            }
            tokens.next();
            if tokens.peek() != Some(&RustToken::Open) {
                continue;
            }
            tokens.next();
            let mut depth: usize = 1;
            while depth > 0 {
                let Some(inner) = tokens.next() else {
                    break;
                };
                match inner {
                    RustToken::Open => depth += 1,
                    RustToken::Close => depth -= 1,
                    RustToken::Ident(ident)
                        if depth == 1
                            && detector.forbid_cfgs.iter().any(|name| name == ident)
                            && tokens.peek() == Some(&RustToken::Colon) =>
                    {
                        return true;
                    }
                    _ => {}
                }
            }
        }
        false
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RustToken<'a> {
    Ident(&'a str),
    Bang,
    Colon,
    DoubleColon,
    Open,
    Close,
    Other,
}

struct RustByteCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Iterator for RustByteCursor<'a> {
    type Item = RustToken<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let byte = *self.bytes.get(self.pos)?;
            if byte.is_ascii_whitespace() {
                self.pos += 1;
                continue;
            }
            if byte == b'/' && self.bytes.get(self.pos + 1) == Some(&b'/') {
                self.pos += 2;
                while let Some(&ch) = self.bytes.get(self.pos) {
                    if ch == b'\n' {
                        break;
                    }
                    self.pos += 1;
                }
                continue;
            }
            if byte == b'/' && self.bytes.get(self.pos + 1) == Some(&b'*') {
                self.pos += 2;
                let mut nesting = 1usize;
                while self.pos < self.bytes.len() && nesting > 0 {
                    if self.bytes.get(self.pos) == Some(&b'/')
                        && self.bytes.get(self.pos + 1) == Some(&b'*')
                    {
                        nesting += 1;
                        self.pos += 2;
                    } else if self.bytes.get(self.pos) == Some(&b'*')
                        && self.bytes.get(self.pos + 1) == Some(&b'/')
                    {
                        nesting -= 1;
                        self.pos += 2;
                    } else {
                        self.pos += 1;
                    }
                }
                continue;
            }
            if byte == b'"' {
                self.pos += 1;
                while let Some(&ch) = self.bytes.get(self.pos) {
                    self.pos += 1;
                    if ch == b'\\' {
                        self.pos = self.pos.saturating_add(1).min(self.bytes.len());
                    } else if ch == b'"' {
                        break;
                    }
                }
                continue;
            }
            if byte.is_ascii_alphabetic() || byte == b'_' {
                let start = self.pos;
                while let Some(&ch) = self.bytes.get(self.pos) {
                    if ch.is_ascii_alphanumeric() || ch == b'_' {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                let ident = str::from_utf8(&self.bytes[start..self.pos]).unwrap_or("");
                return Some(RustToken::Ident(ident));
            }
            if byte == b':' && self.bytes.get(self.pos + 1) == Some(&b':') {
                self.pos += 2;
                return Some(RustToken::DoubleColon);
            }
            self.pos += 1;
            return Some(match byte {
                b'!' => RustToken::Bang,
                b':' => RustToken::Colon,
                b'{' | b'(' | b'[' => RustToken::Open,
                b'}' | b')' | b']' => RustToken::Close,
                _ => RustToken::Other,
            });
        }
    }
}
