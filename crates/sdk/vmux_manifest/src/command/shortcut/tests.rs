use super::*;
use crate::command::CommandDefinition;
use vmux_api::input::{KeyClaimLookup, KeyClaimsUiState, KeyStroke};

struct KeymapFixture;

impl KeymapFixture {
    const STACK_CLOSE: &str = "stack_close";
    const PANE_CLOSE: &str = "close_pane";
    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        shift: false,
        alt: false,
        super_key: false,
    };
    const SHIFT: Modifiers = Modifiers {
        ctrl: false,
        shift: true,
        alt: false,
        super_key: false,
    };

    fn combo(key: KeyCode) -> KeyCombo {
        KeyCombo {
            key,
            modifiers: Modifiers::default(),
        }
    }

    fn binding(command: &str, when: Option<&str>) -> Binding {
        Binding {
            shortcut: Shortcut::Direct(Self::combo(KeyCode::KeyX)),
            command: command.to_string(),
            when: when.and_then(When::parse),
            repeatable: false,
        }
    }

    fn context(keys: &[&str]) -> KeyContext {
        keys.iter().map(|key| key.to_string()).collect()
    }

    fn modified(key: KeyCode, modifiers: Modifiers) -> KeyCombo {
        KeyCombo { key, modifiers }
    }

    fn space_keymap() -> Keymap {
        let definitions = vec![
            CommandDefinition {
                hidden: true,
                ..CommandDefinition::new("space_next", "Next Space", "Layout > Space")
            }
            .direct_when("ArrowDown", Some("spaces"))
            .direct_when("Ctrl+n", Some("spaces"))
            .direct_when("Ctrl+j", Some("spaces")),
            CommandDefinition {
                hidden: true,
                ..CommandDefinition::new("space_previous", "Previous Space", "Layout > Space")
            }
            .direct_when("ArrowUp", Some("spaces"))
            .direct_when("Ctrl+p", Some("spaces"))
            .direct_when("Ctrl+k", Some("spaces")),
            CommandDefinition {
                hidden: true,
                ..CommandDefinition::new("space_attach", "Open Selected Space", "Layout > Space")
            }
            .direct_when("Enter", Some("spaces")),
            CommandDefinition {
                hidden: true,
                ..CommandDefinition::new("space_delete", "Delete Selected Space", "Layout > Space")
            }
            .direct_when("Delete", Some("spaces"))
            .direct_when("Backspace", Some("spaces")),
        ];
        Keymap::defaults_with(&definitions)
    }
}

#[test]
fn bare_escape_is_escape_with_no_modifier_but_shift() {
    let super_key = Modifiers {
        super_key: true,
        ..Default::default()
    };

    assert!(KeymapFixture::combo(KeyCode::Escape).is_bare_escape());
    assert!(KeymapFixture::modified(KeyCode::Escape, KeymapFixture::SHIFT).is_bare_escape());
    assert!(!KeymapFixture::modified(KeyCode::Escape, KeymapFixture::CTRL).is_bare_escape());
    assert!(!KeymapFixture::modified(KeyCode::Escape, super_key).is_bare_escape());
    assert!(!KeymapFixture::combo(KeyCode::KeyH).is_bare_escape());
}

#[test]
fn a_configured_binding_outranks_the_default_on_the_same_key() {
    let mut keymap = Keymap::default();
    keymap.register([KeymapFixture::STACK_CLOSE, KeymapFixture::PANE_CLOSE]);
    keymap.extend(
        Source::Default,
        [KeymapFixture::binding(KeymapFixture::STACK_CLOSE, None)],
    );
    keymap.extend(
        Source::Settings,
        [KeymapFixture::binding(KeymapFixture::PANE_CLOSE, None)],
    );

    assert_eq!(
        keymap.direct(&KeymapFixture::combo(KeyCode::KeyX)),
        Some(KeymapFixture::PANE_CLOSE.to_string())
    );
}

#[test]
fn the_default_still_loses_when_it_arrives_last() {
    let mut keymap = Keymap::default();
    keymap.register([KeymapFixture::STACK_CLOSE, KeymapFixture::PANE_CLOSE]);
    keymap.extend(
        Source::Settings,
        [KeymapFixture::binding(KeymapFixture::PANE_CLOSE, None)],
    );
    keymap.extend(
        Source::Default,
        [KeymapFixture::binding(KeymapFixture::STACK_CLOSE, None)],
    );

    assert_eq!(
        keymap.direct(&KeymapFixture::combo(KeyCode::KeyX)),
        Some(KeymapFixture::PANE_CLOSE.to_string())
    );
}

#[test]
fn a_scoped_binding_wins_only_inside_its_context() {
    let mut keymap = Keymap::default();
    keymap.register([KeymapFixture::STACK_CLOSE, KeymapFixture::PANE_CLOSE]);
    keymap.extend(
        Source::Settings,
        [
            KeymapFixture::binding(KeymapFixture::STACK_CLOSE, None),
            KeymapFixture::binding(KeymapFixture::PANE_CLOSE, Some("chat.selector")),
        ],
    );

    let pressed = KeymapFixture::combo(KeyCode::KeyX);
    let direct_in = |context: &KeyContext| {
        (&keymap.in_context(context))
            .into_iter()
            .find_map(|binding| match &binding.shortcut {
                Shortcut::Direct(combo)
                    if *combo == pressed && keymap.registered.contains(&binding.command) =>
                {
                    Some(binding.command.clone())
                }
                _ => None,
            })
    };
    assert_eq!(
        direct_in(&KeymapFixture::context(&["chat.selector"])),
        Some(KeymapFixture::PANE_CLOSE.to_string())
    );
    assert_eq!(
        direct_in(&KeymapFixture::context(&["chat"])),
        Some(KeymapFixture::STACK_CLOSE.to_string())
    );
}

#[test]
fn a_scoped_binding_never_matches_an_absent_context() {
    let mut keymap = Keymap::default();
    keymap.register([KeymapFixture::PANE_CLOSE]);
    keymap.extend(
        Source::Settings,
        [KeymapFixture::binding(
            KeymapFixture::PANE_CLOSE,
            Some("chat.selector"),
        )],
    );

    assert_eq!(keymap.direct(&KeymapFixture::combo(KeyCode::KeyX)), None);
}

#[test]
fn an_explicit_second_stroke_modifier_wins_before_inherited_modifier_normalization() {
    let mut keymap = Keymap::default();
    keymap.register(["resize_pane_left", "select_pane_left"]);
    keymap.extend(
        Source::Default,
        [
            Binding {
                shortcut: Shortcut::Chord(
                    KeymapFixture::modified(KeyCode::KeyB, KeymapFixture::CTRL),
                    KeymapFixture::modified(KeyCode::ArrowLeft, KeymapFixture::CTRL),
                ),
                command: "resize_pane_left".to_string(),
                when: None,
                repeatable: true,
            },
            Binding {
                shortcut: Shortcut::Chord(
                    KeymapFixture::modified(KeyCode::KeyB, KeymapFixture::CTRL),
                    KeymapFixture::modified(KeyCode::KeyH, KeymapFixture::CTRL),
                ),
                command: "select_pane_left".to_string(),
                when: None,
                repeatable: false,
            },
        ],
    );
    let prefix = KeymapFixture::modified(KeyCode::KeyB, KeymapFixture::CTRL);

    assert_eq!(
        keymap.chord(
            &prefix,
            &KeymapFixture::modified(KeyCode::ArrowLeft, KeymapFixture::CTRL)
        ),
        Some("resize_pane_left".to_string())
    );
    assert_eq!(
        keymap.chord(
            &prefix,
            &KeymapFixture::modified(KeyCode::KeyH, KeymapFixture::CTRL)
        ),
        Some("select_pane_left".to_string())
    );
}

#[test]
fn every_term_must_hold_and_a_negated_term_inverts() {
    let when = When::parse("chat && !chat.approval").unwrap();
    let matches = |keys: &[&str]| {
        let context = KeymapFixture::context(keys);
        when.0
            .iter()
            .all(|term| context.0.contains(&term.key) != term.negated)
    };
    assert_eq!(when.0.len(), 2);
    assert!(matches(&["chat"]));
    assert!(!matches(&["chat", "chat.approval"]));
    assert!(!matches(&["chat.approval"]));
}

#[test]
fn a_condition_naming_no_terms_is_not_a_condition() {
    assert_eq!(When::parse(""), None);
    assert_eq!(When::parse("   "), None);
    assert_eq!(When::parse("chat && "), None);
    assert_eq!(When::parse("!"), None);
}

#[test]
fn web_code_round_trips_through_resolve_key() {
    for name in [
        "KeyA",
        "KeyG",
        "KeyZ",
        "Digit0",
        "Digit9",
        "Backquote",
        "Backslash",
        "BracketLeft",
        "BracketRight",
        "Comma",
        "Equal",
        "IntlBackslash",
        "IntlRo",
        "IntlYen",
        "Minus",
        "Period",
        "Quote",
        "Semicolon",
        "Slash",
        "Backspace",
        "CapsLock",
        "Enter",
        "Space",
        "Tab",
        "Delete",
        "End",
        "Home",
        "Insert",
        "PageDown",
        "PageUp",
        "ArrowDown",
        "ArrowLeft",
        "ArrowRight",
        "ArrowUp",
        "Escape",
        "F1",
        "F9",
        "F12",
    ] {
        let key = ResolvedKey::try_from(name).expect("table key resolves").key;
        assert_eq!(format!("{:?}", KeymapFixture::combo(key).key), name);
    }
}

#[test]
fn only_strokes_a_page_cannot_decide_for_itself_are_claimable() {
    assert!(ClaimedCombo::try_from((KeymapFixture::combo(KeyCode::KeyX), "test")).is_err());
    assert!(ClaimedCombo::try_from((KeymapFixture::combo(KeyCode::Space), "test")).is_err());
    assert!(ClaimedCombo::try_from((KeymapFixture::combo(KeyCode::Digit5), "test")).is_err());
    assert!(
        ClaimedCombo::try_from((
            KeymapFixture::modified(KeyCode::KeyX, KeymapFixture::SHIFT),
            "test",
        ))
        .is_err()
    );

    assert!(
        ClaimedCombo::try_from((
            KeymapFixture::modified(KeyCode::KeyX, KeymapFixture::CTRL),
            "test",
        ))
        .is_ok()
    );
    assert!(ClaimedCombo::try_from((KeymapFixture::combo(KeyCode::Escape), "test")).is_ok());
    assert!(ClaimedCombo::try_from((KeymapFixture::combo(KeyCode::Enter), "test")).is_ok());
    assert!(ClaimedCombo::try_from((KeymapFixture::combo(KeyCode::ArrowUp), "test")).is_ok());
    assert!(ClaimedCombo::try_from((KeymapFixture::combo(KeyCode::F5), "test")).is_ok());
}

#[test]
fn the_claimed_set_follows_the_context() {
    let mut keymap = Keymap::default();
    keymap.register([KeymapFixture::STACK_CLOSE, KeymapFixture::PANE_CLOSE]);
    keymap.extend(
        Source::Settings,
        [
            Binding {
                shortcut: Shortcut::Direct(KeymapFixture::modified(
                    KeyCode::KeyX,
                    KeymapFixture::CTRL,
                )),
                command: KeymapFixture::STACK_CLOSE.to_string(),
                when: None,
                repeatable: false,
            },
            Binding {
                shortcut: Shortcut::Direct(KeymapFixture::combo(KeyCode::Escape)),
                command: KeymapFixture::PANE_CLOSE.to_string(),
                when: When::parse("chat.selector"),
                repeatable: false,
            },
            Binding {
                shortcut: Shortcut::Chord(
                    KeymapFixture::modified(KeyCode::KeyG, KeymapFixture::CTRL),
                    KeymapFixture::combo(KeyCode::KeyS),
                ),
                command: KeymapFixture::PANE_CLOSE.to_string(),
                when: None,
                repeatable: false,
            },
        ],
    );

    let codes = |context: &KeyContext| -> Vec<String> {
        let mut codes: Vec<String> = KeyClaimsUiState::from(&keymap.in_context(context))
            .keys
            .into_iter()
            .map(|claimed| claimed.code)
            .collect();
        codes.sort();
        codes
    };

    assert_eq!(codes(KeyContext::NONE), vec!["KeyG", "KeyX"]);
    assert_eq!(
        codes(&KeymapFixture::context(&["chat.selector"])),
        vec!["Escape", "KeyG", "KeyX"]
    );
}

#[test]
fn a_binding_on_an_unknown_command_claims_nothing() {
    let mut keymap = Keymap::default();
    keymap.extend(
        Source::Settings,
        [Binding {
            shortcut: Shortcut::Direct(KeymapFixture::modified(KeyCode::KeyX, KeymapFixture::CTRL)),
            command: "no_such_command".to_string(),
            when: None,
            repeatable: false,
        }],
    );

    assert_eq!(
        KeyClaimsUiState::from(&keymap.in_context(KeyContext::NONE)).keys,
        vec![]
    );
}

#[test]
fn a_claim_matches_the_stroke_that_produced_it() {
    let claims = KeyClaimsUiState {
        keys: vec![
            ClaimedCombo::try_from((
                KeymapFixture::modified(KeyCode::KeyX, KeymapFixture::CTRL),
                "test",
            ))
            .unwrap()
            .0,
        ],
    };
    let stroke = |mods: KeyModifiers| KeyStroke {
        key: "x".to_string(),
        code: "KeyX".to_string(),
        mods,
        text: None,
        repeat: false,
    };

    assert!(bool::from(KeyClaimLookup(
        &claims,
        &stroke(KeyModifiers::from(KeymapFixture::CTRL)),
    )));
    assert!(!bool::from(KeyClaimLookup(
        &claims,
        &stroke(KeyModifiers::default()),
    )));
    assert!(!bool::from(KeyClaimLookup(
        &claims,
        &stroke(KeyModifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        }),
    )));
}

#[test]
fn the_spaces_page_resolves_every_chord_it_hands_over() {
    let keymap = KeymapFixture::space_keymap();
    let on_spaces = KeymapFixture::context(&["spaces"]);
    let table = [
        (KeymapFixture::combo(KeyCode::ArrowDown), "space_next"),
        (
            KeymapFixture::modified(KeyCode::KeyN, KeymapFixture::CTRL),
            "space_next",
        ),
        (
            KeymapFixture::modified(KeyCode::KeyJ, KeymapFixture::CTRL),
            "space_next",
        ),
        (KeymapFixture::combo(KeyCode::ArrowUp), "space_previous"),
        (
            KeymapFixture::modified(KeyCode::KeyP, KeymapFixture::CTRL),
            "space_previous",
        ),
        (
            KeymapFixture::modified(KeyCode::KeyK, KeymapFixture::CTRL),
            "space_previous",
        ),
        (KeymapFixture::combo(KeyCode::Enter), "space_attach"),
        (KeymapFixture::combo(KeyCode::Delete), "space_delete"),
        (KeymapFixture::combo(KeyCode::Backspace), "space_delete"),
    ];

    for (pressed, expected) in table {
        assert_eq!(
            keymap.in_context(&on_spaces).scoped(&pressed),
            Some(expected.to_string()),
            "{pressed:?}"
        );
        let claimed = ClaimedCombo::try_from((pressed, expected))
            .expect("a bound chord is claimable")
            .0;
        assert!(
            KeyClaimsUiState::from(&keymap.in_context(&on_spaces))
                .keys
                .contains(&claimed),
            "{pressed:?} is bound but never claimed, so the page would never hand it over"
        );
    }
}

#[test]
fn a_spaces_chord_means_nothing_off_the_spaces_page() {
    let keymap = KeymapFixture::space_keymap();

    for pressed in [
        KeymapFixture::combo(KeyCode::Backspace),
        KeymapFixture::combo(KeyCode::Delete),
        KeymapFixture::combo(KeyCode::Enter),
        KeymapFixture::combo(KeyCode::ArrowDown),
        KeymapFixture::modified(KeyCode::KeyJ, KeymapFixture::CTRL),
    ] {
        assert_eq!(
            keymap.in_context(KeyContext::NONE).scoped(&pressed),
            None,
            "{pressed:?}"
        );
    }
}

mod display_tests {
    use super::*;

    #[test]
    fn shortcut_display_uses_compact_mac_key_labels() {
        let shortcut = Shortcut::Chord(
            KeyCombo {
                key: KeyCode::KeyB,
                modifiers: Modifiers {
                    ctrl: true,
                    ..Default::default()
                },
            },
            KeyCombo {
                key: KeyCode::ArrowLeft,
                modifiers: Modifiers {
                    alt: true,
                    ..Default::default()
                },
            },
        );

        assert_eq!(shortcut.to_string(), "⌃B, ⌥←");
    }
}

#[test]
fn chord_lookup_returns_repeatable_metadata_and_recognizes_leader_double() {
    let mut keymap = Keymap::defaults();
    keymap.register(["close_pane", "send_prefix"]);
    let leader = KeymapFixture::modified(KeyCode::KeyB, KeymapFixture::CTRL);
    let key_k = KeymapFixture::combo(KeyCode::KeyK);
    keymap.extend(
        Source::Default,
        [
            Binding {
                shortcut: Shortcut::Chord(leader, key_k),
                command: "close_pane".to_string(),
                when: None,
                repeatable: true,
            },
            Binding {
                shortcut: Shortcut::Chord(leader, leader),
                command: "send_prefix".to_string(),
                when: None,
                repeatable: false,
            },
        ],
    );
    assert_eq!(
        ChordLookup::from((&keymap, leader, key_k)).0,
        Some(ChordMatch {
            command: "close_pane".to_string(),
            repeatable: true,
        })
    );
    assert_eq!(
        ChordLookup::from((&keymap, leader, leader)).0,
        Some(ChordMatch {
            command: "send_prefix".to_string(),
            repeatable: false,
        })
    );
}

#[test]
fn user_source_outranks_settings_and_defaults() {
    let mut keymap = Keymap::default();
    keymap.register(["cmd_default", "cmd_settings", "cmd_user"]);
    keymap.extend(
        Source::Default,
        [KeymapFixture::binding("cmd_default", None)],
    );
    keymap.extend(
        Source::Settings,
        [KeymapFixture::binding("cmd_settings", None)],
    );
    keymap.extend(Source::User, [KeymapFixture::binding("cmd_user", None)]);

    assert_eq!(
        keymap.direct(&KeymapFixture::combo(KeyCode::KeyX)),
        Some("cmd_user".to_string())
    );
}

#[test]
fn conflicts_detect_same_scope_and_ignore_cross_scope() {
    let mut keymap = Keymap::default();
    keymap.register(["cmd_a", "cmd_b", "cmd_c", "cmd_d"]);
    let ctrl_k = KeymapFixture::modified(KeyCode::KeyK, KeymapFixture::CTRL);
    keymap.extend(
        Source::Default,
        [
            Binding {
                shortcut: Shortcut::Direct(ctrl_k),
                command: "cmd_a".to_string(),
                when: None,
                repeatable: false,
            },
            Binding {
                shortcut: Shortcut::Direct(ctrl_k),
                command: "cmd_b".to_string(),
                when: None,
                repeatable: false,
            },
            Binding {
                shortcut: Shortcut::Direct(ctrl_k),
                command: "cmd_c".to_string(),
                when: When::parse("editor"),
                repeatable: false,
            },
            Binding {
                shortcut: Shortcut::Direct(ctrl_k),
                command: "cmd_d".to_string(),
                when: When::parse("terminal"),
                repeatable: false,
            },
        ],
    );

    let conflicts = keymap.conflicts();
    assert_eq!(
        conflicts,
        vec![
            KeymapConflict {
                command_id: "cmd_a".to_string(),
                conflicting_command_id: "cmd_b".to_string(),
                chord: "⌃K".to_string(),
                scope: None,
            },
            KeymapConflict {
                command_id: "cmd_b".to_string(),
                conflicting_command_id: "cmd_a".to_string(),
                chord: "⌃K".to_string(),
                scope: None,
            },
        ]
    );
}

#[test]
fn conflicts_detect_normalized_scoped_and_prefix_overlaps() {
    let mut keymap = Keymap::default();
    keymap.register(["scoped_a", "scoped_b", "prefix_direct", "prefix_chord"]);
    let ctrl_k = KeymapFixture::modified(KeyCode::KeyK, KeymapFixture::CTRL);
    let ctrl_g = KeymapFixture::modified(KeyCode::KeyG, KeymapFixture::CTRL);
    let key_x = KeymapFixture::combo(KeyCode::KeyX);
    keymap.extend(
        Source::Default,
        [
            Binding {
                shortcut: Shortcut::Direct(ctrl_k),
                command: "scoped_a".to_string(),
                when: When::parse("editor && !readonly"),
                repeatable: false,
            },
            Binding {
                shortcut: Shortcut::Direct(ctrl_k),
                command: "scoped_b".to_string(),
                when: When::parse("!readonly && editor"),
                repeatable: false,
            },
            Binding {
                shortcut: Shortcut::Direct(ctrl_g),
                command: "prefix_direct".to_string(),
                when: None,
                repeatable: false,
            },
            Binding {
                shortcut: Shortcut::Chord(ctrl_g, key_x),
                command: "prefix_chord".to_string(),
                when: None,
                repeatable: false,
            },
        ],
    );

    let conflicts = keymap.conflicts();
    assert!(conflicts.contains(&KeymapConflict {
        command_id: "scoped_a".to_string(),
        conflicting_command_id: "scoped_b".to_string(),
        chord: "⌃K".to_string(),
        scope: Some("!readonly && editor".to_string()),
    }));
    assert!(conflicts.contains(&KeymapConflict {
        command_id: "prefix_direct".to_string(),
        conflicting_command_id: "prefix_chord".to_string(),
        chord: "⌃G".to_string(),
        scope: None,
    }));
    assert!(conflicts.contains(&KeymapConflict {
        command_id: "prefix_chord".to_string(),
        conflicting_command_id: "prefix_direct".to_string(),
        chord: "⌃G, X".to_string(),
        scope: None,
    }));
}
