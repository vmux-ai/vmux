#[cfg(feature = "ui")]
pub use callbacks::{Callbacks, DiffCallbacks};
#[cfg(feature = "ui")]
pub use root::Page;
#[cfg(feature = "ui")]
pub use shared::{DiffView, GitFooter};

#[cfg(feature = "ui")]
mod branches;
#[cfg(feature = "ui")]
mod callbacks;
#[cfg(feature = "ui")]
mod changes;
#[cfg(feature = "ui")]
mod dashboard;
#[cfg(feature = "ui")]
mod diff;
#[cfg(feature = "ui")]
mod empty;
#[cfg(feature = "ui")]
mod history;
#[cfg(feature = "ui")]
mod model;
#[cfg(feature = "ui")]
mod operation;
#[cfg(feature = "ui")]
mod review;
#[cfg(feature = "ui")]
mod root;
#[cfg(feature = "ui")]
mod shared;
#[cfg(feature = "ui")]
mod shortcuts;
pub mod state;
#[cfg(feature = "ui")]
mod status;
