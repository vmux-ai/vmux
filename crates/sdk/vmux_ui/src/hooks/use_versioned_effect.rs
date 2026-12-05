use dioxus::prelude::*;

pub fn use_versioned_effect<T: 'static>(
    read: impl Fn() -> Option<(u64, T)> + 'static,
    on_fire: impl FnMut(T) + 'static,
) {
    use_versioned_effect_from_current(0, read, on_fire);
}

pub fn use_versioned_effect_from_current<T: 'static>(
    initial: u64,
    read: impl Fn() -> Option<(u64, T)> + 'static,
    mut on_fire: impl FnMut(T) + 'static,
) {
    let mut observed = use_signal(move || initial);
    use_effect(move || {
        let Some((revision, value)) = read() else {
            return;
        };
        if revision <= *observed.peek() {
            return;
        }
        observed.set(revision);
        on_fire(value);
    });
}

pub fn use_keyed_versioned_effect<K, T>(
    initial: Option<(K, u64)>,
    read: impl Fn() -> Option<(K, u64, T)> + 'static,
    mut on_fire: impl FnMut(T) + 'static,
) where
    K: PartialEq + 'static,
    T: 'static,
{
    let mut observed = use_signal(move || initial);
    use_effect(move || {
        let Some((key, revision, value)) = read() else {
            return;
        };
        if observed
            .peek()
            .as_ref()
            .is_some_and(|(prev_key, prev_revision)| *prev_key == key && revision <= *prev_revision)
        {
            return;
        }
        observed.set(Some((key, revision)));
        on_fire(value);
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    type KeyedValue = (u64, u64, String);
    type SignalSlot<T> = Rc<RefCell<Option<Signal<T>>>>;

    #[derive(Clone)]
    struct Harness {
        revision: SignalSlot<(u64, String)>,
        keyed: SignalSlot<Option<KeyedValue>>,
        fired: Rc<RefCell<Vec<String>>>,
        keyed_fired: Rc<RefCell<Vec<String>>>,
        from_current_fired: Rc<RefCell<Vec<String>>>,
    }

    impl Harness {
        fn new() -> Self {
            Self {
                revision: Rc::new(RefCell::new(None)),
                keyed: Rc::new(RefCell::new(None)),
                fired: Rc::new(RefCell::new(Vec::new())),
                keyed_fired: Rc::new(RefCell::new(Vec::new())),
                from_current_fired: Rc::new(RefCell::new(Vec::new())),
            }
        }
    }

    #[component]
    fn Probe() -> Element {
        let harness = use_context::<Harness>();
        let revision = use_signal(|| (0u64, String::new()));
        let keyed = use_signal(|| Some((1u64, 5u64, "initial".to_string())));
        let from_current_signal = use_signal(|| (3u64, "seed".to_string()));
        use_hook({
            let harness = harness.clone();
            move || {
                *harness.revision.borrow_mut() = Some(revision);
                *harness.keyed.borrow_mut() = Some(keyed);
            }
        });
        let fired = harness.fired.clone();
        use_versioned_effect(
            move || {
                let (rev, val) = revision();
                (rev != 0).then_some((rev, val))
            },
            move |val| fired.borrow_mut().push(val),
        );
        let from_current_fired = harness.from_current_fired.clone();
        use_versioned_effect_from_current(
            from_current_signal.peek().0,
            move || Some(from_current_signal()),
            move |val| from_current_fired.borrow_mut().push(val),
        );
        let keyed_fired = harness.keyed_fired.clone();
        let initial_key = keyed.peek().as_ref().map(|(k, r, _)| (*k, *r));
        use_keyed_versioned_effect(
            initial_key,
            move || keyed.cloned(),
            move |val| {
                keyed_fired.borrow_mut().push(val);
            },
        );
        rsx! {}
    }

    #[test]
    fn versioned_effects_fire_only_on_strictly_newer_revisions_or_new_keys() {
        let harness = Harness::new();
        let mut dom = VirtualDom::new(Probe);
        dom.provide_root_context(harness.clone());
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();

        assert!(harness.fired.borrow().is_empty());
        assert!(harness.from_current_fired.borrow().is_empty());
        assert!(harness.keyed_fired.borrow().is_empty());

        let mut rev = harness.revision.borrow().unwrap();
        rev.set((1, "first".to_string()));
        dom.render_immediate_to_vec();
        rev.set((1, "duplicate".to_string()));
        dom.render_immediate_to_vec();
        rev.set((2, "second".to_string()));
        dom.render_immediate_to_vec();
        assert_eq!(*harness.fired.borrow(), ["first", "second"]);

        let mut keyed = harness.keyed.borrow().unwrap();
        keyed.set(Some((1, 5, "stale".to_string())));
        dom.render_immediate_to_vec();
        keyed.set(Some((1, 6, "next".to_string())));
        dom.render_immediate_to_vec();
        keyed.set(Some((2, 1, "new-owner".to_string())));
        dom.render_immediate_to_vec();
        assert_eq!(*harness.keyed_fired.borrow(), ["next", "new-owner"]);
    }
}
