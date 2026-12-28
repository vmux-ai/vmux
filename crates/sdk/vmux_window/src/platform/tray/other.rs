use vmux_ecs::channel::MessageSender;

use super::{TrayIconImageApplied, TrayRemoved, TrayUpdated};
use crate::tray::model::{IconImage, InjectTrayMenuClick, TrayHandleGuard, TrayIcon};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Handle;

impl
    From<(
        &TrayIcon,
        Option<&IconImage>,
        &MessageSender<InjectTrayMenuClick>,
    )> for TrayHandleGuard
{
    fn from(
        _: (
            &TrayIcon,
            Option<&IconImage>,
            &MessageSender<InjectTrayMenuClick>,
        ),
    ) -> Self {
        Self { handle: None }
    }
}

impl From<(&mut Handle, &TrayIcon, Option<&IconImage>)> for TrayUpdated {
    fn from(_: (&mut Handle, &TrayIcon, Option<&IconImage>)) -> Self {
        Self(())
    }
}

impl From<(&mut Handle, &IconImage)> for TrayIconImageApplied {
    fn from(_: (&mut Handle, &IconImage)) -> Self {
        Self(())
    }
}

impl From<Handle> for TrayRemoved {
    fn from(_handle: Handle) -> Self {
        Self(())
    }
}
