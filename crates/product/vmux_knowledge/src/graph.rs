use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;

use index::KnowledgeIndexPlugin;

pub(crate) use index::{MatchedAnchorLine, MissingLinkResolution, ResolvedNoteEntity};
pub(crate) use model::{
    Anchor, IncomingLinks, KnowledgeNote, LinkTarget, Lookup, NoteLink, NoteText, TermMention,
};
pub use model::{
    KnowledgeIndex, KnowledgeReady, LiveKnowledge, MaterializeKnowledge, RetireKnowledge,
};

mod index;
mod model;
#[cfg(test)]
mod tests;

pub struct KnowledgeGraphPlugin;

impl Plugin for KnowledgeGraphPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(KnowledgeIndexPlugin);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeResolvedLink {
    pub path: PathBuf,
    pub title: String,
    pub line: Option<u32>,
    pub exists: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeSearchHit {
    pub path: PathBuf,
    pub title: String,
    pub line: u32,
    pub preview: String,
    pub score: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeBacklink {
    pub path: PathBuf,
    pub title: String,
    pub line: u32,
    pub preview: String,
    pub unlinked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeBrokenLink {
    pub target: String,
    pub line: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct UnlinkedMentions<'a> {
    pub(crate) canonical_path: &'a Path,
    pub(crate) limit: usize,
    pub(crate) linked: &'a HashSet<PathBuf>,
    pub(crate) target_note: &'a KnowledgeNote,
    pub(crate) target_name: &'a Name,
    pub(crate) ordered: &'a [(u32, &'a KnowledgeNote, &'a Name)],
}

impl From<UnlinkedMentions<'_>> for Vec<KnowledgeBacklink> {
    fn from(input: UnlinkedMentions<'_>) -> Self {
        let mut terms = vec![input.target_name.as_str().to_string()];
        terms.extend(input.target_note.aliases.clone());
        terms.retain(|term| term.chars().count() >= 3);
        let mut ordered = input.ordered.to_vec();
        ordered.sort_by_key(|(order, _, _)| *order);
        let mut results = Vec::new();
        for (_, note, name) in ordered {
            if note.path == input.canonical_path || input.linked.contains(&note.path) {
                continue;
            }
            for (line, value) in note.text.lines().enumerate() {
                if terms
                    .iter()
                    .any(|term| bool::from(TermMention(value, term)))
                {
                    results.push(KnowledgeBacklink {
                        path: note.path.clone(),
                        title: name.as_str().to_string(),
                        line: line as u32,
                        preview: value.trim().chars().take(240).collect(),
                        unlinked: true,
                    });
                    break;
                }
            }
            if results.len() >= input.limit {
                break;
            }
        }
        results
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SearchMatcher<'a> {
    pub(crate) query: &'a str,
    pub(crate) terms: &'a [&'a str],
}

#[derive(Clone, Copy)]
pub(crate) struct SearchMatch<'a>(
    pub(crate) SearchMatcher<'a>,
    pub(crate) &'a KnowledgeNote,
    pub(crate) &'a Name,
);

impl From<SearchMatch<'_>> for Option<KnowledgeSearchHit> {
    fn from(SearchMatch(matcher, note, name): SearchMatch<'_>) -> Self {
        let title = name.as_str().to_lowercase();
        let relative = note.relative.to_lowercase();
        let aliases = note
            .aliases
            .iter()
            .map(|alias| alias.to_lowercase())
            .collect::<Vec<_>>();
        if !matcher.terms.iter().all(|term| {
            title.contains(term)
                || relative.contains(term)
                || aliases.iter().any(|alias| alias.contains(term))
                || note.lowercase_text.contains(term)
        }) {
            return None;
        }
        let mut score = if title == matcher.query {
            1000
        } else if title.starts_with(matcher.query) {
            750
        } else if title.contains(matcher.query) {
            600
        } else if aliases.iter().any(|alias| alias == matcher.query) {
            550
        } else if relative.contains(matcher.query) {
            400
        } else {
            100
        };
        let mut line = 0;
        let mut preview = name.as_str().to_string();
        for (index, value) in note.text.lines().enumerate() {
            let lower = value.to_lowercase();
            if matcher.terms.iter().all(|term| lower.contains(term)) {
                line = index as u32;
                preview = value.trim().chars().take(240).collect();
                score += 100;
                break;
            }
        }
        Some(KnowledgeSearchHit {
            path: note.path.clone(),
            title: name.as_str().to_string(),
            line,
            preview,
            score,
        })
    }
}
