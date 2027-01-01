use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use bevy_input::keyboard::KeyCode;
use vmux_i18n::{DEFAULT_LOCALE, Locale};

use super::tree::{FlattenedMenu, TreeInsert, TreeLocales, TreeNode};
use super::{
    CommandContext, MenuContribution, MenuResolveInput, ResolvedMenu, ResolvedMenuItem,
    ResolvedMenuItemKind,
};
use crate::command::definition::CommandDefinition;
use crate::command::descriptor::LocalizedCommandName;
use crate::command::shortcut::{Binding, KeyCombo, KeymapTable, Shortcut, Source};

impl From<MenuResolveInput<'_>> for ResolvedMenu {
    fn from(input: MenuResolveInput<'_>) -> Self {
        let mut definitions = HashMap::with_capacity(input.definitions.len());
        for &definition in input.definitions {
            definitions
                .entry(definition.id.as_str())
                .or_insert(definition);
        }
        let candidates = CandidatePool::from((&input, &definitions)).0;
        let english = Locale::from(DEFAULT_LOCALE);
        let locales = TreeLocales {
            english: &english,
            locale: input.locale,
        };
        let mut inserts = Vec::with_capacity(candidates.len());

        for candidate in &candidates {
            let definition = definitions
                .get(candidate.contribution.command_id.as_str())
                .copied();
            let resolved =
                ResolvedCommandItem::from((&candidate.contribution, definition, &input)).0;
            inserts.push((
                TreeInsert {
                    surface: input.surface,
                    path: &candidate.contribution.path,
                    path_message_ids: &candidate.contribution.path_message_ids,
                    section: candidate.contribution.section.clone(),
                    order: candidate.contribution.order,
                    sequence: candidate.sequence,
                },
                resolved,
            ));
        }
        let root = TreeNode::from((locales, inserts));

        Self {
            surface: Some(input.surface),
            scope: input.scope.to_string(),
            items: FlattenedMenu::from(root).0,
        }
    }
}

struct Candidate {
    contribution: MenuContribution,
    explicit: bool,
    sequence: usize,
}

struct CandidatePool(Vec<Candidate>);

impl From<(&MenuResolveInput<'_>, &HashMap<&str, &CommandDefinition>)> for CandidatePool {
    fn from(
        (input, definitions): (&MenuResolveInput<'_>, &HashMap<&str, &CommandDefinition>),
    ) -> Self {
        let mut candidates = Vec::new();
        let mut explicit_ids = HashSet::new();
        let mut sequence = 0usize;

        for &contribution in input.contributions {
            if contribution.surface != input.surface || contribution.scope != input.scope {
                continue;
            }
            if !contribution.command_id.is_empty() {
                explicit_ids.insert(contribution.command_id.as_str());
            }
            if !CandidateVisibility::from((contribution, input, definitions)).0 {
                continue;
            }
            candidates.push(Candidate {
                contribution: contribution.clone(),
                explicit: true,
                sequence,
            });
            sequence += 1;
        }

        if input.include_default_definitions {
            for &definition in input.definitions {
                if explicit_ids.contains(definition.id.as_str()) {
                    continue;
                }
                let Ok(contribution) = MenuContribution::try_from((definition, input.surface))
                else {
                    continue;
                };
                if !CandidateVisibility::from((&contribution, input, definitions)).0 {
                    continue;
                }
                candidates.push(Candidate {
                    contribution,
                    explicit: false,
                    sequence,
                });
                sequence += 1;
            }
        }

        let mut winners: HashMap<String, Candidate> = HashMap::new();
        let mut anonymous = Vec::new();
        for candidate in candidates {
            if candidate.contribution.command_id.is_empty() {
                anonymous.push(candidate);
                continue;
            }
            let key = candidate.contribution.command_id.clone();
            let outranks = match winners.get(&key) {
                None => true,
                Some(existing) => {
                    let rank = |entry: &Candidate| {
                        (
                            entry.explicit,
                            entry
                                .contribution
                                .when
                                .as_ref()
                                .map_or(0, |when| when.0.len()),
                            Reverse(entry.contribution.section.order),
                            Reverse(entry.contribution.order),
                            Reverse(entry.sequence),
                        )
                    };
                    rank(&candidate) > rank(existing)
                }
            };
            if outranks {
                winners.insert(key, candidate);
            }
        }
        let mut result: Vec<Candidate> = winners.into_values().chain(anonymous).collect();
        result.sort_by_key(|candidate| candidate.sequence);
        Self(result)
    }
}

struct CandidateVisibility(bool);

impl
    From<(
        &MenuContribution,
        &MenuResolveInput<'_>,
        &HashMap<&str, &CommandDefinition>,
    )> for CandidateVisibility
{
    fn from(
        (contribution, input, definitions): (
            &MenuContribution,
            &MenuResolveInput<'_>,
            &HashMap<&str, &CommandDefinition>,
        ),
    ) -> Self {
        if !contribution.command_id.is_empty()
            && input
                .excluded_command_ids
                .contains(&contribution.command_id.as_str())
        {
            return Self(false);
        }
        if let Some(when) = &contribution.when
            && !when
                .0
                .iter()
                .all(|term| input.context.keys.contains(&term.key) != term.negated)
        {
            return Self(false);
        }
        Self(
            contribution.label_override.is_some()
                || definitions.contains_key(contribution.command_id.as_str()),
        )
    }
}

struct ResolvedCommandItem(ResolvedMenuItem);

impl
    From<(
        &MenuContribution,
        Option<&CommandDefinition>,
        &MenuResolveInput<'_>,
    )> for ResolvedCommandItem
{
    fn from(
        (contribution, definition, input): (
            &MenuContribution,
            Option<&CommandDefinition>,
            &MenuResolveInput<'_>,
        ),
    ) -> Self {
        let (label, full_label) = match (&contribution.label_override, definition) {
            (Some(override_label), _) => (override_label.clone(), override_label.clone()),
            (None, Some(definition)) => {
                let full = LocalizedCommandName::from((definition, input.locale.as_ref())).0;
                let leaf = full.rsplit(" > ").next().unwrap_or(&full).to_string();
                (leaf, full)
            }
            (None, None) => (
                contribution.command_id.clone(),
                contribution.command_id.clone(),
            ),
        };
        let shortcuts = ResolvedShortcuts::from((
            contribution.command_id.as_str(),
            definition,
            input.keymap,
            input.context,
        ));
        let icon = contribution
            .icon_override
            .or_else(|| definition.and_then(|def| def.toolbar.map(|toolbar| toolbar.icon)));
        let enabled = !contribution.disabled_when.as_ref().is_some_and(|when| {
            when.0
                .iter()
                .all(|term| input.context.keys.contains(&term.key) != term.negated)
        }) && !input
            .context
            .disabled_commands
            .contains(&contribution.command_id);
        let checked =
            if let Some(&value) = input.context.checked_commands.get(&contribution.command_id) {
                Some(value)
            } else if let Some(when) = &contribution.checked_when {
                Some(
                    when.0
                        .iter()
                        .all(|term| input.context.keys.contains(&term.key) != term.negated),
                )
            } else if contribution.checkable {
                Some(false)
            } else {
                None
            };

        Self(ResolvedMenuItem {
            kind: ResolvedMenuItemKind::Command,
            parent: None,
            command_id: contribution.command_id.clone(),
            label,
            full_label,
            message_id: None,
            accelerator: shortcuts.accelerator,
            shortcut_label: shortcuts.shortcut_label,
            icon,
            enabled,
            checked,
            section: contribution.section.group.clone(),
        })
    }
}

struct ResolvedShortcuts {
    accelerator: Option<String>,
    shortcut_label: String,
}

impl
    From<(
        &str,
        Option<&CommandDefinition>,
        Option<&KeymapTable>,
        &CommandContext,
    )> for ResolvedShortcuts
{
    fn from(
        (command_id, definition, keymap, context): (
            &str,
            Option<&CommandDefinition>,
            Option<&KeymapTable>,
            &CommandContext,
        ),
    ) -> Self {
        let mut settings_shortcut = None;
        let mut first_shortcut = None;
        let mut settings_direct = None;
        let mut first_direct = None;

        if let Some(keymap) = keymap {
            for (source, binding) in &keymap.bindings {
                let matches_id = binding.command == command_id
                    || definition.is_some_and(|def| {
                        def.aliases.iter().any(|alias| alias == &binding.command)
                    });
                if !matches_id {
                    continue;
                }
                if let Some(when) = &binding.when
                    && !when
                        .0
                        .iter()
                        .all(|term| context.keys.contains(&term.key) != term.negated)
                {
                    continue;
                }
                if first_shortcut.is_none() {
                    first_shortcut = Some(binding.shortcut.to_string());
                }
                if *source == Source::Settings && settings_shortcut.is_none() {
                    settings_shortcut = Some(binding.shortcut.to_string());
                }
                if let Shortcut::Direct(combo) = binding.shortcut {
                    if first_direct.is_none() {
                        first_direct = Some(AcceleratorString::from(combo).0);
                    }
                    if *source == Source::Settings && settings_direct.is_none() {
                        settings_direct = Some(AcceleratorString::from(combo).0);
                    }
                }
            }
        }

        let shortcut_label = settings_shortcut
            .or_else(|| definition.and_then(|def| def.shortcut_label.clone()))
            .or(first_shortcut)
            .or_else(|| {
                definition.map(|def| {
                    Vec::<Binding>::from(def)
                        .into_iter()
                        .next()
                        .map(|binding| binding.shortcut.to_string())
                        .unwrap_or_default()
                })
            })
            .unwrap_or_default();
        let definition_accelerator = definition.and_then(|def| {
            def.accelerator.clone().or_else(|| {
                def.shortcuts.iter().find_map(|shortcut| {
                    if shortcut.when.is_some() || shortcut.chord {
                        return None;
                    }
                    Some(shortcut.key.clone())
                })
            })
        });
        Self {
            accelerator: settings_direct.or(definition_accelerator).or(first_direct),
            shortcut_label,
        }
    }
}

struct AcceleratorString(String);

impl From<KeyCombo> for AcceleratorString {
    fn from(combo: KeyCombo) -> Self {
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if combo.modifiers.ctrl {
            parts.push("ctrl".to_string());
        }
        if combo.modifiers.alt {
            parts.push("alt".to_string());
        }
        if combo.modifiers.shift {
            parts.push("shift".to_string());
        }
        if combo.modifiers.super_key {
            parts.push("super".to_string());
        }
        let token = match combo.key {
            KeyCode::BracketLeft => "[".to_string(),
            KeyCode::BracketRight => "]".to_string(),
            KeyCode::Equal => "=".to_string(),
            KeyCode::Minus => "-".to_string(),
            KeyCode::Period => ".".to_string(),
            KeyCode::Comma => ",".to_string(),
            KeyCode::Slash => "/".to_string(),
            KeyCode::Backslash => "\\".to_string(),
            KeyCode::Semicolon => ";".to_string(),
            KeyCode::Quote => "'".to_string(),
            KeyCode::Backquote => "`".to_string(),
            other => {
                let debug = format!("{other:?}");
                if let Some(letter) = debug.strip_prefix("Key") {
                    letter.to_ascii_lowercase()
                } else if let Some(digit) = debug.strip_prefix("Digit") {
                    digit.to_string()
                } else {
                    debug
                }
            }
        };
        parts.push(token);
        Self(parts.join("+"))
    }
}
