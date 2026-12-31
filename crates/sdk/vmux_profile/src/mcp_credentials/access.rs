use std::convert::Infallible;
use std::error::Error;
use std::fmt;
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpCredentialAccessError<E = Infallible> {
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

impl<E: fmt::Debug + fmt::Display> Error for McpCredentialAccessError<E> {}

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

pub struct McpCredentialRead<T>(pub T);

impl<T, E, F: FnOnce() -> Result<T, E>> TryFrom<(&McpCredentialAccess, F)>
    for McpCredentialRead<T>
{
    type Error = McpCredentialAccessError<E>;

    fn try_from((access, operation): (&McpCredentialAccess, F)) -> Result<Self, Self::Error> {
        let _serial = SerialPermit::try_from(&access.serial)
            .map_err(McpCredentialAccessError::LockPoisoned)?;
        let _access = access
            .transaction
            .lock()
            .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
        operation()
            .map(Self)
            .map_err(McpCredentialAccessError::Operation)
    }
}

pub struct McpCredentialWrite<T>(pub T);

impl<T, E, F: FnOnce() -> Result<T, E>> TryFrom<(&McpCredentialAccess, F)>
    for McpCredentialWrite<T>
{
    type Error = McpCredentialAccessError<E>;

    fn try_from((access, operation): (&McpCredentialAccess, F)) -> Result<Self, Self::Error> {
        let _serial = SerialPermit::try_from(&access.serial)
            .map_err(McpCredentialAccessError::LockPoisoned)?;
        let _access = access
            .transaction
            .lock()
            .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
        access.revision.fetch_add(1, Ordering::AcqRel);
        let result = operation()
            .map(Self)
            .map_err(McpCredentialAccessError::Operation);
        access.revision.fetch_add(1, Ordering::AcqRel);
        result
    }
}

pub struct McpCredentialTransactionFuture(
    Pin<
        Box<dyn Future<Output = Result<McpCredentialTransaction, McpCredentialAccessError>> + Send>,
    >,
);

impl From<&McpCredentialAccess> for McpCredentialTransactionFuture {
    fn from(access: &McpCredentialAccess) -> Self {
        let access = access.clone();
        Self(Box::pin(async move {
            let guard = Arc::clone(&access.serial)
                .acquire_owned()
                .await
                .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
            drop(
                access
                    .transaction
                    .lock()
                    .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?,
            );
            access.revision.fetch_add(1, Ordering::AcqRel);
            Ok(McpCredentialTransaction {
                access,
                _guard: guard,
            })
        }))
    }
}

impl Future for McpCredentialTransactionFuture {
    type Output = Result<McpCredentialTransaction, McpCredentialAccessError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        self.0.as_mut().poll(context)
    }
}

pub struct McpCredentialRefresh<T>(pub T);

impl<T, E, F: FnOnce() -> Result<T, E>> TryFrom<(&McpCredentialAccess, F)>
    for McpCredentialRefresh<T>
{
    type Error = McpCredentialAccessError<E>;

    fn try_from((access, operation): (&McpCredentialAccess, F)) -> Result<Self, Self::Error> {
        let _access = access
            .refresh
            .lock()
            .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
        operation()
            .map(Self)
            .map_err(McpCredentialAccessError::Operation)
    }
}

pub struct McpCredentialRevision(pub u64);

impl From<&McpCredentialAccess> for McpCredentialRevision {
    fn from(access: &McpCredentialAccess) -> Self {
        Self(access.revision.load(Ordering::Acquire))
    }
}

pub struct McpCredentialStableRevision(pub u64);

impl TryFrom<&McpCredentialAccess> for McpCredentialStableRevision {
    type Error = McpCredentialAccessError;

    fn try_from(access: &McpCredentialAccess) -> Result<Self, Self::Error> {
        let _serial = SerialPermit::try_from(&access.serial)
            .map_err(McpCredentialAccessError::LockPoisoned)?;
        let _access = access
            .transaction
            .lock()
            .map_err(|error| McpCredentialAccessError::LockPoisoned(error.to_string()))?;
        Ok(Self(McpCredentialRevision::from(access).0))
    }
}

pub struct McpCredentialRevisionCheck<T>(pub Option<T>);

impl<T, F: FnOnce() -> T> TryFrom<(&McpCredentialAccess, u64, F)>
    for McpCredentialRevisionCheck<T>
{
    type Error = McpCredentialAccessError;

    fn try_from(
        (access, revision, operation): (&McpCredentialAccess, u64, F),
    ) -> Result<Self, Self::Error> {
        let Ok(_serial) = Arc::clone(&access.serial).try_acquire_owned() else {
            return Ok(Self(None));
        };
        let _access = match access.transaction.try_lock() {
            Ok(access) => access,
            Err(TryLockError::WouldBlock) => return Ok(Self(None)),
            Err(TryLockError::Poisoned(error)) => {
                return Err(McpCredentialAccessError::LockPoisoned(error.to_string()));
            }
        };
        if McpCredentialRevision::from(access).0 != revision || !revision.is_multiple_of(2) {
            return Ok(Self(None));
        }
        Ok(Self(Some(operation())))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn writes_invalidate_prepared_launches() {
        let access = McpCredentialAccess::default();
        let revision = McpCredentialStableRevision::try_from(&access).unwrap().0;
        assert_eq!(
            McpCredentialRevisionCheck::try_from((&access, revision, || "current"))
                .unwrap()
                .0,
            Some("current")
        );

        McpCredentialWrite::try_from((&access, || Ok::<_, String>(()))).unwrap();

        assert_eq!(
            McpCredentialRevisionCheck::try_from((&access, revision, || "stale"))
                .unwrap()
                .0,
            None
        );

        let revision = McpCredentialStableRevision::try_from(&access).unwrap().0;
        let result: Result<McpCredentialWrite<()>, McpCredentialAccessError<String>> =
            McpCredentialWrite::try_from((&access, || Err("possibly changed".to_string())));
        assert!(result.is_err());
        assert_eq!(
            McpCredentialRevisionCheck::try_from((&access, revision, || "current"))
                .unwrap()
                .0,
            None
        );
    }

    #[test]
    fn launch_validation_does_not_wait_for_writes() {
        let access = McpCredentialAccess::default();
        let revision = McpCredentialStableRevision::try_from(&access).unwrap().0;
        let (started_tx, started_rx) = mpsc::channel();
        let (finish_tx, finish_rx) = mpsc::channel();
        let writer_access = access.clone();
        let writer = thread::spawn(move || {
            McpCredentialWrite::try_from((&writer_access, || {
                started_tx.send(()).unwrap();
                finish_rx.recv().unwrap();
                Ok::<_, String>(())
            }))
            .unwrap();
        });
        started_rx.recv().unwrap();

        assert_eq!(
            McpCredentialRevisionCheck::try_from((&access, revision, || "stale"))
                .unwrap()
                .0,
            None
        );

        finish_tx.send(()).unwrap();
        writer.join().unwrap();
    }
    #[test]
    fn owned_transaction_retains_exclusion_and_invalidates_prior_revisions_until_release() {
        let access = McpCredentialAccess::default();
        let before = McpCredentialStableRevision::try_from(&access).unwrap().0;
        let transaction = thread::scope(|threads| {
            threads
                .spawn(|| {
                    let mut future = pin!(McpCredentialTransactionFuture::from(&access));
                    let waker = Waker::noop();
                    let mut context = Context::from_waker(waker);
                    match Future::poll(future.as_mut(), &mut context) {
                        Poll::Ready(result) => result.unwrap(),
                        Poll::Pending => {
                            panic!("uncontended transaction was not admitted")
                        }
                    }
                })
                .join()
                .unwrap()
        });
        assert_eq!(
            McpCredentialRevisionCheck::try_from((&access, before, || "stale"))
                .unwrap()
                .0,
            None
        );
        let (started, entered) = mpsc::channel();
        let (finished, result) = mpsc::channel();
        let reader_access = access.clone();
        let reader = thread::spawn(move || {
            started.send(()).unwrap();
            let value =
                McpCredentialRead::try_from((&reader_access, || Ok::<_, String>("released")))
                    .map(|read| read.0);
            finished.send(value).unwrap();
        });
        entered.recv().unwrap();
        assert!(result.recv_timeout(Duration::from_millis(30)).is_err());
        drop(transaction);
        assert_eq!(
            result
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap(),
            "released"
        );
        reader.join().unwrap();
        let after = McpCredentialStableRevision::try_from(&access).unwrap().0;
        assert!(after > before);
        assert_eq!(
            McpCredentialRevisionCheck::try_from((&access, before, || "old"))
                .unwrap()
                .0,
            None
        );
        assert_eq!(
            McpCredentialRevisionCheck::try_from((&access, after, || "current"))
                .unwrap()
                .0,
            Some("current")
        );
    }
}
