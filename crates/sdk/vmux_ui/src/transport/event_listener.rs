use std::fmt;

use crate::transport::HostBinding;
use vmux_api::UiEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventListenerError {
    NoWindow,
    NoHostBridge,
    NoListenMethod,
    ListenNotCallable,
    NoEmitMethod,
    EmitNotCallable,
    SerializePayload,
    NoHost,
    Unsupported,
}

impl fmt::Display for EventListenerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoWindow => "no `window`",
            Self::NoHostBridge => "neither `window.cef` nor `window.vmuxWry` is injected",
            Self::NoListenMethod => "no `binListen` on the host bridge",
            Self::ListenNotCallable => "`binListen` is not a function",
            Self::NoEmitMethod => "no `binEmit` on the host bridge",
            Self::EmitNotCallable => "`binEmit` is not a function",
            Self::SerializePayload => "failed to serialize emit payload",
            Self::NoHost => "no page host installed",
            Self::Unsupported => "the host has no route for this event",
        })
    }
}

pub fn send<T>(payload: &T) -> Result<(), EventListenerError>
where
    T: UiEvent
        + for<'a> rkyv::Serialize<
            rkyv::api::high::HighSerializer<
                rkyv::util::AlignedVec,
                rkyv::ser::allocator::ArenaHandle<'a>,
                rkyv::rancor::Error,
            >,
        >,
{
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(payload)
        .map_err(|_| EventListenerError::SerializePayload)?;
    HostBinding::with_current(|host| host.send(T::id(), &bytes))?
}

pub trait UiEventExt {
    fn emit(&self);
}

impl<T> UiEventExt for T
where
    T: UiEvent
        + for<'a> rkyv::Serialize<
            rkyv::api::high::HighSerializer<
                rkyv::util::AlignedVec,
                rkyv::ser::allocator::ArenaHandle<'a>,
                rkyv::rancor::Error,
            >,
        >,
{
    fn emit(&self) {
        if let Err(error) = send(self) {
            tracing::warn!(event = T::id(), %error, "ui event send failed");
        }
    }
}

pub struct DeferredSend<'a, T>(&'a T);

impl<'a, T> DeferredSend<'a, T> {
    pub fn new(payload: &'a T) -> Self {
        Self(payload)
    }

    pub fn send(self) -> Result<(), EventListenerError>
    where
        T: UiEvent
            + for<'allocator> rkyv::Serialize<
                rkyv::api::high::HighSerializer<
                    rkyv::util::AlignedVec,
                    rkyv::ser::allocator::ArenaHandle<'allocator>,
                    rkyv::rancor::Error,
                >,
            >,
    {
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(self.0)
            .map_err(|_| EventListenerError::SerializePayload)?;
        HostBinding::with_current(|host| host.send_deferred(T::id(), &bytes))?
    }
}
