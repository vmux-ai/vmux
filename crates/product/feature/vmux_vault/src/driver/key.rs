use std::task::Waker;

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, TaskPool, futures_lite::future};
use zeroize::Zeroizing;

use crate::storage::keys::KeyWriteReceipt;

pub(crate) struct NativeCall<T: Send + 'static> {
    task: Option<Task<Result<T, String>>>,
}

impl<T: Send + 'static> NativeCall<T> {
    pub(crate) fn spawn(
        wake: Option<Waker>,
        call: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Self {
        let task = IoTaskPool::get_or_init(TaskPool::new).spawn(async move {
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)) {
                Ok(result) => result,
                Err(_) => Err("Vault native key worker failed".to_string()),
            };
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        Self { task: Some(task) }
    }
}

pub(crate) fn poll_call<T: Send + 'static>(call: &mut NativeCall<T>) -> Option<Result<T, String>> {
    let task = call.task.as_mut()?;
    let result = future::block_on(future::poll_once(task))?;
    call.task = None;
    Some(result)
}

impl<T: Send + 'static> Drop for NativeCall<T> {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            let _ = future::block_on(task);
        }
    }
}

#[derive(Component)]
pub(crate) struct ReadTask(pub(crate) NativeCall<Zeroizing<Vec<u8>>>);

#[derive(Component)]
pub(crate) struct ObserveTask(pub(crate) NativeCall<Option<Zeroizing<Vec<u8>>>>);

#[derive(Component)]
pub(crate) struct GenerateTask(pub(crate) NativeCall<Zeroizing<Vec<u8>>>);

#[derive(Component)]
pub(crate) struct StoreTask(pub(crate) NativeCall<KeyWriteReceipt>);
