use std::collections::VecDeque;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, Weak};
use std::task::Waker;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelSendErrorKind {
    Full,
    Closed,
}

#[derive(PartialEq, Eq)]
pub struct ChannelSendError<T> {
    kind: ChannelSendErrorKind,
    value: T,
}

impl<T> ChannelSendError<T> {
    pub fn kind(&self) -> ChannelSendErrorKind {
        self.kind
    }

    pub fn into_inner(self) -> T {
        self.value
    }
}

impl<T> fmt::Debug for ChannelSendError<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChannelSendError")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl<T> fmt::Display for ChannelSendError<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.kind {
            ChannelSendErrorKind::Full => "async channel is full",
            ChannelSendErrorKind::Closed => "async channel is closed",
        })
    }
}

impl<T> std::error::Error for ChannelSendError<T> {}

#[allow(unknown_lints, vmux_ecs_ownership)]
pub(crate) struct Channel<T> {
    state: Mutex<Queue<T>>,
    wake: Mutex<WakeState>,
}

struct Queue<T> {
    items: VecDeque<T>,
    capacity: Option<usize>,
    senders: usize,
    closed: bool,
}

struct WakeState {
    waker: Option<Waker>,
    custom: bool,
}

impl<T> Channel<T> {
    pub(crate) fn open(
        capacity: Option<usize>,
        waker: Option<Waker>,
    ) -> (RawSender<T>, RawReceiver<T>) {
        let custom = waker.is_some();
        let channel = Arc::new(Self {
            state: Mutex::new(Queue {
                items: VecDeque::new(),
                capacity,
                senders: 1,
                closed: false,
            }),
            wake: Mutex::new(WakeState { waker, custom }),
        });
        (
            RawSender(SenderGuard(Arc::clone(&channel))),
            RawReceiver(ReceiverGuard(channel)),
        )
    }

    fn wake(&self) {
        let waker = {
            let Ok(wake) = self.wake.lock() else {
                return;
            };
            wake.waker.clone()
        };
        if let Some(waker) = waker {
            let _ = catch_unwind(AssertUnwindSafe(|| waker.wake()));
        }
    }

    fn has_pending_work(&self) -> bool {
        let Ok(queue) = self.state.lock() else {
            return false;
        };
        !queue.items.is_empty() || queue.senders == 0
    }

    fn clear_waker(&self) {
        let previous = {
            let Ok(mut wake) = self.wake.lock() else {
                return;
            };
            wake.waker.take()
        };
        drop(previous);
    }

    fn bind_custom_waker(&self, waker: Waker) {
        let previous = {
            let Ok(mut wake) = self.wake.lock() else {
                return;
            };
            let previous = wake.waker.replace(waker);
            wake.custom = true;
            previous
        };
        drop(previous);
        if self.has_pending_work() {
            self.wake();
        }
    }

    fn bind_auto_waker(&self, waker: &Waker) {
        let (updated, previous) = {
            let Ok(mut wake) = self.wake.lock() else {
                return;
            };
            if wake.custom {
                return;
            }
            if wake
                .waker
                .as_ref()
                .is_some_and(|current| current.will_wake(waker))
            {
                (false, None)
            } else {
                (true, wake.waker.replace(waker.clone()))
            }
        };
        drop(previous);
        if updated && self.has_pending_work() {
            self.wake();
        }
    }
}

struct SenderGuard<T>(Arc<Channel<T>>);

impl<T> Clone for SenderGuard<T> {
    fn clone(&self) -> Self {
        if let Ok(mut queue) = self.0.state.lock() {
            queue.senders = queue.senders.saturating_add(1);
        }
        Self(Arc::clone(&self.0))
    }
}

impl<T> Drop for SenderGuard<T> {
    fn drop(&mut self) {
        let disconnected = {
            let Ok(mut queue) = self.0.state.lock() else {
                return;
            };
            queue.senders = queue.senders.saturating_sub(1);
            queue.senders == 0
        };
        if disconnected {
            self.0.wake();
        }
    }
}

pub(crate) struct RawSender<T>(SenderGuard<T>);

impl<T> Clone for RawSender<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> RawSender<T> {
    pub(crate) fn send(&self, value: T) -> Result<(), ChannelSendError<T>> {
        let result = {
            let Ok(mut queue) = self.0.0.state.lock() else {
                return Err(ChannelSendError {
                    kind: ChannelSendErrorKind::Closed,
                    value,
                });
            };
            if queue.closed {
                Err(ChannelSendError {
                    kind: ChannelSendErrorKind::Closed,
                    value,
                })
            } else if queue
                .capacity
                .is_some_and(|capacity| queue.items.len() >= capacity)
            {
                Err(ChannelSendError {
                    kind: ChannelSendErrorKind::Full,
                    value,
                })
            } else {
                queue.items.push_back(value);
                Ok(())
            }
        };
        if result.is_ok() {
            self.0.0.wake();
        }
        result
    }

    pub(crate) fn is_closed(&self) -> bool {
        let Ok(queue) = self.0.0.state.lock() else {
            return true;
        };
        queue.closed
    }

    pub(crate) fn bind_custom_waker(&self, waker: Waker) {
        self.0.0.bind_custom_waker(waker);
    }
}

struct ReceiverGuard<T>(Arc<Channel<T>>);

impl<T> Drop for ReceiverGuard<T> {
    fn drop(&mut self) {
        self.0.clear_waker();
        let cleared = {
            let Ok(mut queue) = self.0.state.lock() else {
                return;
            };
            queue.closed = true;
            std::mem::take(&mut queue.items)
        };
        drop(cleared);
    }
}

pub(crate) struct RawReceiver<T>(ReceiverGuard<T>);

impl<T> RawReceiver<T> {
    pub(crate) fn downgrade(&self) -> Weak<Channel<T>> {
        Arc::downgrade(&self.0.0)
    }

    pub(crate) fn same_channel(&self, other: &Arc<Channel<T>>) -> bool {
        Arc::ptr_eq(&self.0.0, other)
    }

    pub(crate) fn try_recv(&self) -> Option<T> {
        let Ok(mut queue) = self.0.0.state.lock() else {
            return None;
        };
        queue.items.pop_front()
    }

    pub(crate) fn drain_all(&self) -> (Vec<T>, bool) {
        let Ok(mut queue) = self.0.0.state.lock() else {
            return (Vec::new(), true);
        };
        let items = queue.items.drain(..).collect();
        let disconnected = queue.senders == 0;
        (items, disconnected)
    }

    pub(crate) fn close(&self) {
        if let Ok(mut queue) = self.0.0.state.lock() {
            queue.closed = true;
        }
    }

    pub(crate) fn close_and_clear(&self) {
        let cleared = {
            let Ok(mut queue) = self.0.0.state.lock() else {
                return;
            };
            queue.closed = true;
            std::mem::take(&mut queue.items)
        };
        drop(cleared);
    }

    pub(crate) fn is_disconnected(&self) -> bool {
        let Ok(queue) = self.0.0.state.lock() else {
            return true;
        };
        queue.senders == 0 && queue.items.is_empty()
    }

    pub(crate) fn bind_auto_waker(&self, waker: &Waker) {
        self.0.0.bind_auto_waker(waker);
    }
}
