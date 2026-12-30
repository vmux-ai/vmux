use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(crate) struct ListenerGuard {
    pub(crate) active: Rc<Cell<bool>>,
}

impl Clone for ListenerGuard {
    fn clone(&self) -> Self {
        Self {
            active: Rc::clone(&self.active),
        }
    }
}

pub(crate) struct GuardedListener<F> {
    pub(crate) guard: ListenerGuard,
    pub(crate) callback: Rc<RefCell<F>>,
}

impl<F> Clone for GuardedListener<F> {
    fn clone(&self) -> Self {
        Self {
            guard: self.guard.clone(),
            callback: Rc::clone(&self.callback),
        }
    }
}

impl<F> From<F> for GuardedListener<F> {
    fn from(callback: F) -> Self {
        Self {
            guard: ListenerGuard {
                active: Rc::new(Cell::new(true)),
            },
            callback: Rc::new(RefCell::new(callback)),
        }
    }
}

pub(crate) struct DeliveredEvent(pub(crate) bool);

impl<F, T> From<(&GuardedListener<F>, T)> for DeliveredEvent
where
    F: FnMut(T),
{
    fn from((listener, value): (&GuardedListener<F>, T)) -> Self {
        if !listener.guard.active.get() {
            return Self(false);
        }
        let Ok(mut callback) = listener.callback.try_borrow_mut() else {
            return Self(false);
        };
        callback(value);
        Self(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type U8Listener = GuardedListener<Box<dyn FnMut(u8)>>;
    type U8ListenerSlot = Rc<RefCell<Option<U8Listener>>>;

    #[test]
    fn inactive_listener_ignores_late_events() {
        let count = Rc::new(Cell::new(0));
        let count_for_listener = Rc::clone(&count);
        let listener = GuardedListener::from(move |_: ()| {
            count_for_listener.set(count_for_listener.get() + 1);
        });
        let guard = listener.guard.clone();

        assert!(DeliveredEvent::from((&listener, ())).0);
        guard.active.set(false);

        assert!(!DeliveredEvent::from((&listener, ())).0);
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn borrowed_listener_ignores_reentrant_events() {
        let count = Rc::new(Cell::new(0));
        let holder: U8ListenerSlot = Rc::new(RefCell::new(None));
        let count_for_listener = Rc::clone(&count);
        let holder_for_listener = Rc::clone(&holder);
        let listener = GuardedListener::from(Box::new(move |value| {
            count_for_listener.set(count_for_listener.get() + 1);
            if value == 1u8 {
                let nested = holder_for_listener.borrow();
                assert!(!DeliveredEvent::from((nested.as_ref().unwrap(), 2)).0);
            }
        }) as Box<dyn FnMut(u8)>);
        *holder.borrow_mut() = Some(listener.clone());

        assert!(DeliveredEvent::from((&listener, 1)).0);
        assert_eq!(count.get(), 1);
    }
}
