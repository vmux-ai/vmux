use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::future::Future;
use std::mem;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use dioxus_html::{MountedError, MountedResult};

use crate::webview::embed::{LifecycleSink, LifecycleUpdate};

pub(crate) type Measured = [f64; 4];

#[derive(Clone)]
pub(crate) struct PendingReads {
    slots: Rc<RefCell<HashMap<u64, Slot>>>,
    last_token: Rc<Cell<u64>>,
    lifecycle: LifecycleSink,
}

enum Slot {
    Asked(Option<Waker>),
    Answered(Option<Measured>),
}

impl PendingReads {
    pub(crate) fn new(lifecycle: LifecycleSink) -> Self {
        Self {
            slots: Rc::default(),
            last_token: Rc::default(),
            lifecycle,
        }
    }

    pub(crate) fn clear(&self) {
        let mut slots = self.slots.borrow_mut();
        if slots.is_empty() {
            return;
        }
        let mut wakers = Vec::new();
        for (_, slot) in slots.drain() {
            if let Slot::Asked(Some(waker)) = slot {
                wakers.push(waker);
            }
        }
        drop(slots);
        self.lifecycle.update(LifecycleUpdate::MeasurementsCleared);
        for waker in wakers {
            waker.wake();
        }
    }

    pub(crate) fn ask(&self) -> Measurement {
        self.allocate(true)
    }

    pub(crate) fn ask_watch(&self) -> Measurement {
        self.allocate(false)
    }

    fn allocate(&self, tracked: bool) -> Measurement {
        let token = self.last_token.get().wrapping_add(1);
        self.last_token.set(token);
        self.slots.borrow_mut().insert(token, Slot::Asked(None));
        if tracked {
            self.lifecycle.update(LifecycleUpdate::MeasurementStarted);
        }

        Measurement {
            token,
            reads: self.clone(),
            tracked,
        }
    }

    pub(crate) fn answer(&self, token: u64, measured: Option<Measured>) {
        let mut slots = self.slots.borrow_mut();
        let Some(slot) = slots.get_mut(&token) else {
            return;
        };
        let asked = mem::replace(slot, Slot::Answered(measured));
        drop(slots);

        if let Slot::Asked(Some(waker)) = asked {
            waker.wake();
        }
    }
}

pub(crate) struct Measurement {
    pub(crate) token: u64,
    reads: PendingReads,
    tracked: bool,
}

impl Future for Measurement {
    type Output = MountedResult<Measured>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let mut slots = self.reads.slots.borrow_mut();
        match slots.get_mut(&self.token) {
            Some(Slot::Answered(measured)) => {
                let measured = measured.take();
                slots.remove(&self.token);
                drop(slots);
                if self.tracked {
                    self.reads
                        .lifecycle
                        .update(LifecycleUpdate::MeasurementFinished);
                }

                Poll::Ready(measured.ok_or_else(|| MountedError::OperationFailed(Box::new(Gone))))
            }
            Some(slot) => {
                *slot = Slot::Asked(Some(context.waker().clone()));

                Poll::Pending
            }
            None => Poll::Ready(Err(MountedError::OperationFailed(Box::new(Gone)))),
        }
    }
}

impl Drop for Measurement {
    fn drop(&mut self) {
        if self.reads.slots.borrow_mut().remove(&self.token).is_some() && self.tracked {
            self.reads
                .lifecycle
                .update(LifecycleUpdate::MeasurementFinished);
        }
    }
}

impl Default for PendingReads {
    fn default() -> Self {
        Self::new(LifecycleSink::default())
    }
}

#[derive(Debug)]
struct Gone;

impl Display for Gone {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "the element was gone before the page could measure it")
    }
}

impl Error for Gone {}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;

    use super::*;

    fn poll_once(measurement: &mut Measurement) -> Poll<MountedResult<Measured>> {
        Pin::new(measurement).poll(&mut Context::from_waker(Waker::noop()))
    }

    #[test]
    fn an_answer_resolves_the_question_that_carried_its_token() {
        let reads = PendingReads::default();
        let mut first = reads.ask();
        let mut second = reads.ask();

        reads.answer(second.token, Some([1.0, 2.0, 3.0, 4.0]));

        assert!(matches!(poll_once(&mut first), Poll::Pending));
        assert!(matches!(
            poll_once(&mut second),
            Poll::Ready(Ok([1.0, 2.0, 3.0, 4.0]))
        ));
    }

    #[test]
    fn nothing_is_left_behind_once_a_question_is_dropped_or_resolved() {
        let reads = PendingReads::default();
        {
            let _abandoned = reads.ask();
        }
        let mut answered = reads.ask();
        reads.answer(answered.token, Some([0.0; 4]));
        let _ = poll_once(&mut answered);
        drop(answered);

        assert!(reads.slots.borrow().is_empty());
    }

    #[test]
    fn clearing_pending_reads_wakes_the_waiter() {
        struct WakeCount(AtomicUsize);

        impl Wake for WakeCount {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let reads = PendingReads::default();
        let mut measurement = reads.ask();
        let wakes = Arc::new(WakeCount(AtomicUsize::new(0)));
        let waker = Waker::from(wakes.clone());
        assert!(matches!(
            Pin::new(&mut measurement).poll(&mut Context::from_waker(&waker)),
            Poll::Pending
        ));

        reads.clear();

        assert_eq!(wakes.0.load(Ordering::SeqCst), 1);
        assert!(matches!(poll_once(&mut measurement), Poll::Ready(Err(_))));
    }

    #[test]
    fn poll_drops_slots_borrow_before_notifying_lifecycle_sink() {
        let holder: Rc<RefCell<Option<PendingReads>>> = Rc::new(RefCell::new(None));
        let holder_for_sink = holder.clone();
        let sink = LifecycleSink::new(move |update| {
            if matches!(update, LifecycleUpdate::MeasurementFinished)
                && let Some(reads) = holder_for_sink.borrow().as_ref()
            {
                reads.clear();
            }
        });
        let reads = PendingReads::new(sink);
        *holder.borrow_mut() = Some(reads.clone());

        let mut measurement = reads.ask();
        reads.answer(measurement.token, Some([1.0, 2.0, 3.0, 4.0]));
        assert!(matches!(
            poll_once(&mut measurement),
            Poll::Ready(Ok([1.0, 2.0, 3.0, 4.0]))
        ));
    }
}
