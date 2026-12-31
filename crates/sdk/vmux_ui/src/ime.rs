use dioxus::prelude::*;

use crate::platform::Platform;

pub fn use_ime_guard() -> ImeGuard {
    use_hook(|| ImeGuard {
        state: CopyValue::new(ImeState::default()),
    })
}

#[derive(Clone, Copy, PartialEq)]
pub struct ImeGuard {
    state: CopyValue<ImeState>,
}

const COMMIT_GRACE_MS: i64 = 60;

pub struct ImeInput(pub Option<String>);

impl From<(ImeGuard, String)> for ImeInput {
    fn from((mut guard, value): (ImeGuard, String)) -> Self {
        let mut state = guard.state.write();
        if state.composition.active {
            state.pending_input = Some(value);
            return Self(None);
        }
        state.pending_input = None;
        Self(Some(value))
    }
}

impl From<ImeGuard> for ImeInput {
    fn from(mut guard: ImeGuard) -> Self {
        let mut state = guard.state.write();
        state.composition = Composition {
            active: false,
            committed_at: Some(i64::from(Platform::Now)),
        };
        Self(state.pending_input.take())
    }
}

impl From<ImeGuard> for bool {
    fn from(guard: ImeGuard) -> Self {
        guard.state.peek().composition.active
    }
}

pub struct ImeComposition;

impl From<(ImeGuard, bool)> for ImeComposition {
    fn from((mut guard, active): (ImeGuard, bool)) -> Self {
        let mut state = guard.state.write();
        state.composition = Composition {
            active,
            committed_at: (!active).then(|| i64::from(Platform::Now)),
        };
        state.pending_input = None;
        Self
    }
}

pub struct ImeKeyHandled(pub bool);

impl From<(ImeGuard, &Event<KeyboardData>)> for ImeKeyHandled {
    fn from((mut guard, event): (ImeGuard, &Event<KeyboardData>)) -> Self {
        let data = event.data();
        let mut state = guard.state.write();
        let verdict = ImeVerdict::from((
            &mut state.composition,
            &data.key(),
            data.is_composing(),
            i64::from(Platform::Now),
        ));
        Self(match verdict {
            ImeVerdict::Editor => false,
            ImeVerdict::Composing => true,
            ImeVerdict::Committed => {
                event.prevent_default();
                true
            }
        })
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct ImeState {
    composition: Composition,
    pending_input: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ImeVerdict {
    Editor,
    Composing,
    Committed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Composition {
    active: bool,
    committed_at: Option<i64>,
}

impl From<(&mut Composition, &Key, bool, i64)> for ImeVerdict {
    fn from((composition, key, composing, at): (&mut Composition, &Key, bool, i64)) -> Self {
        if composing {
            *composition = Composition {
                active: true,
                committed_at: None,
            };
            return Self::Composing;
        }
        let candidate = match key {
            Key::Character(text) => text == " ",
            Key::Enter
            | Key::Escape
            | Key::Tab
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::Accept
            | Key::Convert
            | Key::NonConvert
            | Key::Process => true,
            _ => false,
        };
        if composition.active {
            *composition = Composition::default();
            return match candidate {
                true => Self::Committed,
                false => Self::Editor,
            };
        }
        let Some(committed_at) = composition.committed_at else {
            return Self::Editor;
        };
        *composition = Composition::default();
        if candidate && (0..=COMMIT_GRACE_MS).contains(&at.saturating_sub(committed_at)) {
            return Self::Committed;
        }
        Self::Editor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started() -> Composition {
        Composition {
            active: true,
            committed_at: None,
        }
    }

    fn after_commit(at: i64) -> Composition {
        Composition {
            active: false,
            committed_at: Some(at),
        }
    }

    fn saw(
        mut composition: Composition,
        key: &Key,
        composing: bool,
        at: i64,
    ) -> (Composition, ImeVerdict) {
        let verdict = ImeVerdict::from((&mut composition, key, composing, at));
        (composition, verdict)
    }

    #[test]
    fn the_enter_that_confirms_a_conversion_never_reaches_the_editor() {
        let composed = after_commit(1_000);

        assert_eq!(
            saw(composed, &Key::Enter, false, 1_010).1,
            ImeVerdict::Committed,
            "macOS reports compositionend before the Enter that caused it, so the key arrives \
             claiming no composition is in flight and would otherwise break the line"
        );
        assert_eq!(
            saw(started(), &Key::Enter, true, 1_000).1,
            ImeVerdict::Composing
        );
    }

    #[test]
    fn one_commit_absorbs_one_key_and_no_more() {
        let (next, verdict) = saw(after_commit(1_000), &Key::Enter, false, 1_005);

        assert_eq!(verdict, ImeVerdict::Committed);
        assert_eq!(
            saw(next, &Key::Enter, false, 1_006).1,
            ImeVerdict::Editor,
            "a reader who commits a conversion and then wants a new line presses Enter twice"
        );
    }

    #[test]
    fn a_key_the_candidate_window_never_took_goes_straight_through() {
        let composed = after_commit(1_000);

        assert_eq!(
            saw(composed, &Key::Character("a".to_string()), false, 1_005).1,
            ImeVerdict::Editor
        );
        assert_eq!(
            saw(composed, &Key::Backspace, false, 1_005).1,
            ImeVerdict::Editor
        );
        assert_eq!(
            saw(composed, &Key::Character(" ".to_string()), false, 1_005).1,
            ImeVerdict::Committed,
            "space walks the candidate list on every Japanese IME"
        );
    }

    #[test]
    fn a_key_arriving_after_the_grace_window_is_the_readers_own() {
        assert_eq!(
            saw(
                after_commit(1_000),
                &Key::Enter,
                false,
                1_000 + COMMIT_GRACE_MS + 1
            )
            .1,
            ImeVerdict::Editor
        );
    }

    #[test]
    fn a_composition_that_never_ends_clears_on_the_next_ordinary_key() {
        let (next, verdict) = saw(started(), &Key::Character("a".to_string()), false, 1_000);

        assert_eq!(
            verdict,
            ImeVerdict::Editor,
            "a missed compositionend must not swallow ordinary typing forever"
        );
        assert_eq!(next, Composition::default());
        assert_eq!(saw(next, &Key::Enter, false, 1_001).1, ImeVerdict::Editor);
    }

    #[test]
    fn a_key_seen_while_composing_repairs_a_missed_start() {
        let (next, verdict) = saw(Composition::default(), &Key::ArrowDown, true, 1_000);

        assert_eq!(verdict, ImeVerdict::Composing);
        assert!(next.active);
    }

    #[test]
    fn a_fresh_page_routes_every_key_to_the_editor() {
        for key in [Key::Enter, Key::Escape, Key::Tab, Key::ArrowUp] {
            assert_eq!(
                saw(Composition::default(), &key, false, 1_000).1,
                ImeVerdict::Editor
            );
        }
    }

    #[component]
    fn ImeGuardProbe() -> Element {
        let guard = use_ime_guard();
        let _ = ImeComposition::from((guard, true));
        assert_eq!(ImeInput::from((guard, "あ".to_string())).0, None);
        assert_eq!(ImeInput::from((guard, "あい".to_string())).0, None);
        assert_eq!(ImeInput::from(guard).0, Some("あい".to_string()));
        assert_eq!(
            ImeInput::from((guard, "hello".to_string())).0,
            Some("hello".to_string())
        );
        rsx! {}
    }

    #[test]
    fn composing_input_waits_for_the_browser_to_commit_it() {
        let mut dom = VirtualDom::new(ImeGuardProbe);
        dom.rebuild_in_place();
    }
}
