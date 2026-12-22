use crate::HistoryDirection;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleUpdate {
    Mounted,
    Ready(u64),
    Remounted,
    Navigated(u64),
    FramePending,
    FrameDelivered(u64),
    FrameApplied(u64),
    FramePainted(u64),
    FrameFailed(u64),
    UiEventHandled,
    HostEventDelivered,
    ListenerRegistered,
    ListenersCleared,
    DropdownOpened,
    PageInteracted,
    HistoryRequested(HistoryDirection),
    MeasurementStarted,
    MeasurementFinished,
    MeasurementsCleared,
}
