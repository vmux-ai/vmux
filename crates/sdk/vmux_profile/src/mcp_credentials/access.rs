use std::fmt;
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpCredentialAccessError<E = std::convert::Infallible> {
    LockPoisoned(String),
    Operation(E),
}

impl<E: fmt::Display> fmt::Display for McpCredentialAccessError<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LockPoisoned(detail) => formatter.write_str(detail),
            Self::Operation(error) => error.fmt(formatter),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for McpCredentialAccessError<E> {}

#[derive(Clone, Debug)]
pub struct McpCredentialAccess {
    transaction: Arc<Mutex<()>>,
    serial: Arc<Semaphore>,
    refresh: Arc<Mutex<()>>,
    revision: Arc<AtomicU64>,
}

impl Default for McpCredentialAccess {
    fn default() -> Self {
        Self {
            transaction: Arc::new(Mutex::new(())),
            serial: Arc::new(Semaphore::new(1)),
            refresh: Arc::new(Mutex::new(())),
            revision: Arc::new(AtomicU64::new(0)),
        }
    }
}

struct ThreadWake(Thread);

impl Wake for ThreadWake {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

struct SerialPermit {
    _permit: OwnedSemaphorePermit,
}

impl TryFrom<&Arc<Semaphore>> for SerialPermit {
    type Error = String;

    fn try_from(semaphore: &Arc<Semaphore>) -> Result<Self, Self::Error> {
        if let Ok(permit) = Arc::clone(semaphore).try_acquire_owned() {
            return Ok(Self { _permit: permit });
        }
        let mut future = pin!(Arc::clone(semaphore).acquire_owned());
        let waker = Waker::from(Arc::new(ThreadWake(thread::current())));
        let mut context = Context::from_waker(&waker);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(Ok(permit)) => return Ok(Self { _permit: permit }),
                Poll::Ready(Err(error)) => return Err(error.to_string()),
                Poll::Pending => thread::park(),
            }
        }
    }
}

pub struct McpCredentialTransaction {
    access: McpCredentialAccess,
    _guard: OwnedSemaphorePermit,
}

impl Drop for McpCredentialTransaction {
    fn drop(&mut self) {
        self.access.revision.fetch_add(1, Ordering::AcqRel);
    }
}

impl McpCredentialAccess {
    pub fn read<T, E>(
        &self,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, McpCredentialAccessError<E>> {
        let _serial =
            SerialPermit::try_from(&self.serial).map_err(McpCredentialAccessError::LockPoisoned)?;
        let _access = self
            .transaction
            .lock()
            .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
        operation().map_err(McpCredentialAccessError::Operation)
    }

    pub fn write<T, E>(
        &self,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, McpCredentialAccessError<E>> {
        let _serial =
            SerialPermit::try_from(&self.serial).map_err(McpCredentialAccessError::LockPoisoned)?;
        let _access = self
            .transaction
            .lock()
            .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
        self.revision.fetch_add(1, Ordering::AcqRel);
        let result = operation().map_err(McpCredentialAccessError::Operation);
        self.revision.fetch_add(1, Ordering::AcqRel);
        result
    }

    pub async fn transaction(&self) -> Result<McpCredentialTransaction, McpCredentialAccessError> {
        let guard = Arc::clone(&self.serial)
            .acquire_owned()
            .await
            .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
        drop(
            self.transaction
                .lock()
                .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?,
        );
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(McpCredentialTransaction {
            access: self.clone(),
            _guard: guard,
        })
    }

    pub fn refresh<T, E>(
        &self,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, McpCredentialAccessError<E>> {
        let _access = self
            .refresh
            .lock()
            .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
        operation().map_err(McpCredentialAccessError::Operation)
    }

    pub fn stable_revision(&self) -> Result<u64, McpCredentialAccessError> {
        let _serial =
            SerialPermit::try_from(&self.serial).map_err(McpCredentialAccessError::LockPoisoned)?;
        let _access = self
            .transaction
            .lock()
            .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
        Ok(self.revision())
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub fn with_revision<T>(
        &self,
        revision: u64,
        operation: impl FnOnce() -> T,
    ) -> Result<Option<T>, McpCredentialAccessError> {
        let Ok(_serial) = Arc::clone(&self.serial).try_acquire_owned() else {
            return Ok(None);
        };
        let _access = match self.transaction.try_lock() {
            Ok(access) => access,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(error)) => {
                return Err(McpCredentialAccessError::LockPoisoned(error.to_string()));
            }
        };
        if self.revision() != revision || !revision.is_multiple_of(2) {
            return Ok(None);
        }
        Ok(Some(operation()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::thread;

    #[test]
    fn writes_invalidate_prepared_launches() {
        let access = McpCredentialAccess::default();
        let revision = access.stable_revision().unwrap();
        assert_eq!(
            access.with_revision(revision, || "current").unwrap(),
            Some("current")
        );

        access.write(|| Ok::<_, String>(())).unwrap();

        assert_eq!(access.with_revision(revision, || "stale").unwrap(), None);

        let revision = access.stable_revision().unwrap();
        let result: Result<(), McpCredentialAccessError<String>> =
            access.write(|| Err("possibly changed".to_string()));
        assert!(result.is_err());
        assert_eq!(access.with_revision(revision, || "current").unwrap(), None);
    }

    #[test]
    fn launch_validation_does_not_wait_for_writes() {
        let access = McpCredentialAccess::default();
        let revision = access.stable_revision().unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let (finish_tx, finish_rx) = mpsc::channel();
        let writer_access = access.clone();
        let writer = thread::spawn(move || {
            writer_access
                .write(|| {
                    started_tx.send(()).unwrap();
                    finish_rx.recv().unwrap();
                    Ok::<_, String>(())
                })
                .unwrap();
        });
        started_rx.recv().unwrap();

        assert_eq!(access.with_revision(revision, || "stale").unwrap(), None);

        finish_tx.send(()).unwrap();
        writer.join().unwrap();
    }
    #[test]
    fn owned_transaction_retains_exclusion_and_invalidates_prior_revisions_until_release() {
        let access = McpCredentialAccess::default();
        let before = access.stable_revision().unwrap();
        let transaction = thread::scope(|threads| {
            threads
                .spawn(|| {
                    let mut future = std::pin::pin!(access.transaction());
                    let waker = std::task::Waker::noop();
                    let mut context = std::task::Context::from_waker(waker);
                    match std::future::Future::poll(future.as_mut(), &mut context) {
                        std::task::Poll::Ready(result) => result.unwrap(),
                        std::task::Poll::Pending => {
                            panic!("uncontended transaction was not admitted")
                        }
                    }
                })
                .join()
                .unwrap()
        });
        assert_eq!(access.with_revision(before, || "stale").unwrap(), None);
        let (started, entered) = mpsc::channel();
        let (finished, result) = mpsc::channel();
        let reader_access = access.clone();
        let reader = thread::spawn(move || {
            started.send(()).unwrap();
            let value = reader_access.read(|| Ok::<_, String>("released"));
            finished.send(value).unwrap();
        });
        entered.recv().unwrap();
        assert!(
            result
                .recv_timeout(std::time::Duration::from_millis(30))
                .is_err()
        );
        drop(transaction);
        assert_eq!(
            result
                .recv_timeout(std::time::Duration::from_secs(1))
                .unwrap()
                .unwrap(),
            "released"
        );
        reader.join().unwrap();
        let after = access.stable_revision().unwrap();
        assert!(after > before);
        assert_eq!(access.with_revision(before, || "old").unwrap(), None);
        assert_eq!(
            access.with_revision(after, || "current").unwrap(),
            Some("current")
        );
    }
}
