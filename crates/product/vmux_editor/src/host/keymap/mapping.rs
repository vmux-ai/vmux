use vmux_api::editor::KeyMapping;

use crate::edit::command::EditMode;
use crate::keymap::{KeyInput, Mods};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct MapScope {
    normal: bool,
    insert: bool,
    visual: bool,
}

impl From<&str> for MapScope {
    fn from(spec: &str) -> Self {
        let spec = spec.trim();
        if spec.is_empty() {
            return Self {
                normal: true,
                insert: false,
                visual: true,
            };
        }
        Self {
            normal: spec.contains('n'),
            insert: spec.contains('i'),
            visual: spec.contains('v') || spec.contains('x'),
        }
    }
}

impl From<&str> for KeyInput {
    fn from(key: &str) -> Self {
        Self {
            key: key.to_string(),
            mods: Mods::default(),
            repeat: false,
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Mapping {
    scope: MapScope,
    lhs: Vec<KeyInput>,
    rhs: Vec<KeyInput>,
}

pub(crate) enum MatchResult {
    Pending,
    Expand(Vec<KeyInput>),
    Miss,
}

#[derive(Clone, Default)]
pub(crate) struct Mappings {
    entries: Vec<Mapping>,
}

impl From<(&[KeyMapping], &str)> for Mappings {
    fn from((specs, leader): (&[KeyMapping], &str)) -> Self {
        let mut leader_keys: Vec<KeyInput> = Vec::new();
        let mut parsed_pairs: Vec<Vec<KeyInput>> = Vec::with_capacity(specs.len() * 2);
        let mut inputs: Vec<(&str, bool)> = Vec::with_capacity(1 + specs.len() * 2);
        inputs.push((leader, false));
        for spec in specs {
            inputs.push((&spec.lhs, true));
            inputs.push((&spec.rhs, true));
        }
        for (index, (notation, expand_leader)) in inputs.into_iter().enumerate() {
            let mut keys = Vec::new();
            let mut rest = notation;
            while !rest.is_empty() {
                if let Some(after) = rest.strip_prefix('<')
                    && let Some((name, tail)) = after.split_once('>')
                {
                    if expand_leader && name.eq_ignore_ascii_case("leader") {
                        keys.extend(leader_keys.iter().cloned());
                        rest = tail;
                        continue;
                    }
                    let lower = name.to_ascii_lowercase();
                    let named = if let Some(body) = lower.strip_prefix("c-") {
                        let mut key = KeyInput::from(body);
                        key.mods.ctrl = true;
                        Some(key)
                    } else if let Some(body) = lower.strip_prefix("a-").or(lower.strip_prefix("m-"))
                    {
                        let mut key = KeyInput::from(body);
                        key.mods.alt = true;
                        Some(key)
                    } else if let Some(body) = lower.strip_prefix("d-") {
                        let mut key = KeyInput::from(body);
                        key.mods.meta = true;
                        Some(key)
                    } else if let Some(body) = name.strip_prefix("S-").or(name.strip_prefix("s-")) {
                        let mut key = KeyInput::from(body.to_ascii_uppercase().as_str());
                        key.mods.shift = true;
                        Some(key)
                    } else {
                        match lower.as_str() {
                            "esc" => Some(KeyInput::from("Escape")),
                            "cr" | "enter" | "return" => Some(KeyInput::from("Enter")),
                            "tab" => Some(KeyInput::from("Tab")),
                            "space" => Some(KeyInput::from(" ")),
                            "bs" => Some(KeyInput::from("Backspace")),
                            "del" => Some(KeyInput::from("Delete")),
                            "up" => Some(KeyInput::from("ArrowUp")),
                            "down" => Some(KeyInput::from("ArrowDown")),
                            "left" => Some(KeyInput::from("ArrowLeft")),
                            "right" => Some(KeyInput::from("ArrowRight")),
                            "lt" => Some(KeyInput::from("<")),
                            "bar" => Some(KeyInput::from("|")),
                            "nop" => Some(KeyInput::from("")),
                            _ => None,
                        }
                    };
                    if let Some(key) = named {
                        keys.push(key);
                        rest = tail;
                        continue;
                    }
                }
                let mut chars = rest.chars();
                let Some(character) = chars.next() else {
                    break;
                };
                keys.push(KeyInput::from(character.to_string().as_str()));
                rest = chars.as_str();
            }
            if index == 0 {
                leader_keys = keys;
            } else {
                parsed_pairs.push(keys);
            }
        }
        let mut iter = parsed_pairs.into_iter();
        let mut entries = Vec::new();
        for spec in specs {
            let lhs = iter.next().unwrap_or_default();
            let rhs = iter.next().unwrap_or_default();
            if !lhs.is_empty() {
                entries.push(Mapping {
                    scope: MapScope::from(spec.mode.as_str()),
                    lhs,
                    rhs,
                });
            }
        }
        Self { entries }
    }
}

impl From<(&Mappings, EditMode, &[KeyInput])> for MatchResult {
    fn from((mappings, mode, pending): (&Mappings, EditMode, &[KeyInput])) -> Self {
        let mut longer = false;
        for entry in &mappings.entries {
            let covered = match mode {
                EditMode::Normal => entry.scope.normal,
                EditMode::Insert | EditMode::Replace => entry.scope.insert,
                EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock => {
                    entry.scope.visual
                }
                _ => false,
            };
            if !covered
                || entry.lhs.len() < pending.len()
                || !entry
                    .lhs
                    .iter()
                    .zip(pending)
                    .all(|(left, right)| left == right)
            {
                continue;
            }
            if entry.lhs.len() == pending.len() {
                return Self::Expand(entry.rhs.clone());
            }
            longer = true;
        }
        if longer { Self::Pending } else { Self::Miss }
    }
}

impl From<&Mappings> for bool {
    fn from(mappings: &Mappings) -> Self {
        !mappings.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Mappings {
        fn spec(mode: &str, lhs: &str, rhs: &str) -> KeyMapping {
            KeyMapping {
                mode: mode.into(),
                lhs: lhs.into(),
                rhs: rhs.into(),
            }
        }

        fn parse(notation: &str, leader: &str) -> Vec<KeyInput> {
            Self::from((&[Self::spec("n", notation, "")][..], leader))
                .entries
                .pop()
                .map(|entry| entry.lhs)
                .unwrap_or_default()
        }
    }

    #[test]
    fn notation_expands_leader_and_named_keys() {
        let keys = Mappings::parse("<leader>w", " ");
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].key, " ");
        assert_eq!(keys[1].key, "w");

        let esc = Mappings::parse("<Esc>", "");
        assert_eq!(esc[0].key, "Escape");
    }

    #[test]
    fn modifier_notation_sets_mods() {
        let keys = Mappings::parse("<C-x>", "");
        assert!(keys[0].mods.ctrl);
        assert_eq!(keys[0].key, "x");
    }

    #[test]
    fn an_exact_match_expands_and_a_prefix_pends() {
        let maps = Mappings::from((
            &[
                Mappings::spec("n", "gh", "^"),
                Mappings::spec("n", "ghi", "$"),
            ][..],
            " ",
        ));
        let g = Mappings::parse("g", "");
        assert!(matches!(
            MatchResult::from((&maps, EditMode::Normal, g.as_slice())),
            MatchResult::Pending
        ));
        let gh = Mappings::parse("gh", "");
        assert!(matches!(
            MatchResult::from((&maps, EditMode::Normal, gh.as_slice())),
            MatchResult::Expand(_)
        ));
        let zz = Mappings::parse("zz", "");
        assert!(matches!(
            MatchResult::from((&maps, EditMode::Normal, zz.as_slice())),
            MatchResult::Miss
        ));
    }

    #[test]
    fn scope_limits_which_mode_sees_a_mapping() {
        let maps = Mappings::from((&[Mappings::spec("i", "jk", "<Esc>")][..], " "));
        let j = Mappings::parse("j", "");
        assert!(matches!(
            MatchResult::from((&maps, EditMode::Insert, j.as_slice())),
            MatchResult::Pending
        ));
        assert!(matches!(
            MatchResult::from((&maps, EditMode::Normal, j.as_slice())),
            MatchResult::Miss
        ));
    }

    #[test]
    fn an_empty_mode_spec_covers_normal_and_visual() {
        let scope = MapScope::from("");
        assert!(scope.normal);
        assert!(scope.visual);
        assert!(!scope.insert);
    }
}
