use std::collections::HashMap;
use std::future::{Future, IntoFuture};
use std::hash::Hash;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex, broadcast, mpsc, oneshot};
use tokio::time;
use vmux_api::browser::AgentOpenBrowser;
use vmux_api::protocol::{
    AGENT_QUERY_TIMEOUT, AGENT_REQUEST_TIMEOUT, AgentCommandResult, AgentPayload, AgentRequest,
    AgentRequestId, ProcessId, ServiceMessage,
};

pub type AgentCommandResponses = PendingResponses<AgentRequestId, AgentCommandResult>;
pub type AgentQueryResponses = PendingResponses<AgentRequestId, ServiceMessage>;
pub type AgentToolResponses = PendingResponses<AgentRequestId, (String, bool)>;

type BrowserClientMap = (RecipientList, HashMap<String, RecipientList>);

const NO_AGENT_SUBSCRIBER: &str = "no desktop subscribed to agent commands";

pub struct PendingResponses<K, V> {
    entries: Arc<Mutex<HashMap<K, oneshot::Sender<V>>>>,
}

impl<K, V> Clone for PendingResponses<K, V> {
    fn clone(&self) -> Self {
        Self {
            entries: Arc::clone(&self.entries),
        }
    }
}

impl<K, V> Default for PendingResponses<K, V> {
    fn default() -> Self {
        Self {
            entries: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

struct PendingRequest<K, V, F> {
    pending: PendingResponses<K, V>,
    id: K,
    timeout: Duration,
    publish: F,
    unavailable: &'static str,
    timed_out: &'static str,
}

impl<K, V, F> IntoFuture for PendingRequest<K, V, F>
where
    K: Copy + Eq + Hash + Send + 'static,
    V: Send + 'static,
    F: FnOnce() -> bool + Send + 'static,
{
    type Output = Result<V, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (sender, receiver) = oneshot::channel();
            self.pending.entries.lock().await.insert(self.id, sender);
            if !(self.publish)() {
                self.pending.entries.lock().await.remove(&self.id);
                return Err(self.unavailable.to_string());
            }
            match time::timeout(self.timeout, receiver).await {
                Ok(Ok(response)) => Ok(response),
                _ => {
                    self.pending.entries.lock().await.remove(&self.id);
                    Err(self.timed_out.to_string())
                }
            }
        })
    }
}

struct BroadcastRequest<K, V> {
    pending: PendingResponses<K, V>,
    outbound: broadcast::Sender<ServiceMessage>,
    id: K,
    timeout: Duration,
    message: ServiceMessage,
    timed_out: &'static str,
}

impl<K, V> IntoFuture for BroadcastRequest<K, V>
where
    K: Copy + Eq + Hash + Send + 'static,
    V: Send + 'static,
{
    type Output = Result<V, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            if self.outbound.receiver_count() == 0 {
                return Err(NO_AGENT_SUBSCRIBER.to_string());
            }
            let outbound = self.outbound;
            let message = self.message;
            PendingRequest {
                pending: self.pending,
                id: self.id,
                timeout: self.timeout,
                publish: move || outbound.send(message).is_ok(),
                unavailable: NO_AGENT_SUBSCRIBER,
                timed_out: self.timed_out,
            }
            .await
        })
    }
}

struct ResolvePending<K, V> {
    pending: PendingResponses<K, V>,
    id: K,
    response: V,
}

impl<K, V> IntoFuture for ResolvePending<K, V>
where
    K: Copy + Eq + Hash + Send + 'static,
    V: Send + 'static,
{
    type Output = bool;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let Some(sender) = self.pending.entries.lock().await.remove(&self.id) else {
                return false;
            };
            sender.send(self.response).is_ok()
        })
    }
}

#[derive(Default)]
struct RecipientList(Vec<mpsc::WeakUnboundedSender<ServiceMessage>>);

impl From<&mut RecipientList> for Option<mpsc::UnboundedSender<ServiceMessage>> {
    fn from(list: &mut RecipientList) -> Self {
        list.0
            .retain(|client| client.upgrade().is_some_and(|c| !c.is_closed()));
        list.0.first()?.upgrade()
    }
}

#[derive(Clone, Default)]
struct BrowserClients(Arc<Mutex<BrowserClientMap>>);

#[derive(Clone)]
pub struct AgentBroker {
    outbound: broadcast::Sender<ServiceMessage>,
    commands: AgentCommandResponses,
    queries: AgentQueryResponses,
    tools: AgentToolResponses,
    browsers: BrowserClients,
}

impl
    From<(
        broadcast::Sender<ServiceMessage>,
        AgentCommandResponses,
        AgentQueryResponses,
        AgentToolResponses,
    )> for AgentBroker
{
    fn from(
        (outbound, commands, queries, tools): (
            broadcast::Sender<ServiceMessage>,
            AgentCommandResponses,
            AgentQueryResponses,
            AgentToolResponses,
        ),
    ) -> Self {
        Self {
            outbound,
            commands,
            queries,
            tools,
            browsers: BrowserClients::default(),
        }
    }
}

pub(super) struct DispatchQuery {
    pub(super) broker: AgentBroker,
    pub(super) request_id: AgentRequestId,
    pub(super) query: AgentRequest,
}

impl IntoFuture for DispatchQuery {
    type Output = Result<ServiceMessage, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        BroadcastRequest {
            pending: self.broker.queries,
            outbound: self.broker.outbound,
            id: self.request_id,
            timeout: AGENT_QUERY_TIMEOUT,
            message: ServiceMessage::AgentQuery {
                request_id: self.request_id,
                query: self.query,
            },
            timed_out: "agent query timed out",
        }
        .into_future()
    }
}

pub(crate) struct DispatchCommand {
    pub(crate) broker: AgentBroker,
    pub(crate) request_id: AgentRequestId,
    pub(crate) anchor: Option<ProcessId>,
    pub(crate) request: AgentRequest,
}

impl IntoFuture for DispatchCommand {
    type Output = Result<AgentCommandResult, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            if let Some(browser) =
                AgentPayload::<Option<AgentOpenBrowser>>::try_from(&self.request)?.0
            {
                let target = {
                    let mut browsers = self.broker.browsers.0.lock().await;
                    if let Some(source) = browser.source.as_deref() {
                        browsers
                            .1
                            .get_mut(source)
                            .and_then(Option::<mpsc::UnboundedSender<ServiceMessage>>::from)
                            .ok_or_else(|| {
                                "browser source conversation is not attached to a desktop"
                                    .to_string()
                            })?
                    } else {
                        Option::<mpsc::UnboundedSender<ServiceMessage>>::from(&mut browsers.0)
                            .ok_or_else(|| NO_AGENT_SUBSCRIBER.to_string())?
                    }
                };
                return PendingRequest {
                    pending: self.broker.commands,
                    id: self.request_id,
                    timeout: AGENT_REQUEST_TIMEOUT,
                    publish: move || {
                        target
                            .send(ServiceMessage::AgentRequest {
                                request_id: self.request_id,
                                anchor: self.anchor,
                                request: self.request,
                            })
                            .is_ok()
                    },
                    unavailable: "browser client disconnected",
                    timed_out: "browser opening timed out",
                }
                .await;
            }
            BroadcastRequest {
                pending: self.broker.commands,
                outbound: self.broker.outbound,
                id: self.request_id,
                timeout: AGENT_REQUEST_TIMEOUT,
                message: ServiceMessage::AgentRequest {
                    request_id: self.request_id,
                    anchor: self.anchor,
                    request: self.request,
                },
                timed_out: "agent command timed out",
            }
            .await
        })
    }
}

pub(super) struct SubscribeBrowser {
    pub(super) broker: AgentBroker,
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl IntoFuture for SubscribeBrowser {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut clients = self.broker.browsers.0.lock().await;
            clients
                .0
                .0
                .retain(|client| client.upgrade().is_some_and(|c| !c.is_closed()));
            if !clients
                .0
                .0
                .iter()
                .any(|c| c.upgrade().is_some_and(|c| c.same_channel(&self.outbound)))
            {
                clients.0.0.push(self.outbound.downgrade());
            }
            clients.1.retain(|_, recipients| {
                Option::<mpsc::UnboundedSender<ServiceMessage>>::from(recipients).is_some()
            });
        })
    }
}

pub(super) struct AttachBrowser {
    pub(super) broker: AgentBroker,
    pub(super) sid: String,
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl IntoFuture for AttachBrowser {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut clients = self.broker.browsers.0.lock().await;
            let list = clients.1.entry(self.sid).or_default();
            list.0
                .retain(|client| client.upgrade().is_some_and(|c| !c.is_closed()));
            if !list
                .0
                .iter()
                .any(|c| c.upgrade().is_some_and(|c| c.same_channel(&self.outbound)))
            {
                list.0.push(self.outbound.downgrade());
            }
        })
    }
}

pub(super) struct DetachBrowser {
    pub(super) broker: AgentBroker,
    pub(super) sid: String,
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl IntoFuture for DetachBrowser {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut browsers = self.broker.browsers.0.lock().await;
            if let Some(recipients) = browsers.1.get_mut(&self.sid) {
                recipients.0.retain(|client| {
                    client
                        .upgrade()
                        .is_some_and(|c| !c.is_closed() && !c.same_channel(&self.outbound))
                });
            }
            browsers.1.retain(|_, recipients| {
                Option::<mpsc::UnboundedSender<ServiceMessage>>::from(recipients).is_some()
            });
        })
    }
}

pub(super) struct ResolveCommand {
    pub(super) broker: AgentBroker,
    pub(super) request_id: AgentRequestId,
    pub(super) result: AgentCommandResult,
}

impl IntoFuture for ResolveCommand {
    type Output = bool;
    type IntoFuture = Pin<Box<dyn Future<Output = bool> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        ResolvePending {
            pending: self.broker.commands,
            id: self.request_id,
            response: self.result,
        }
        .into_future()
    }
}

pub(super) struct ResolveQuery {
    pub(super) broker: AgentBroker,
    pub(super) request_id: AgentRequestId,
    pub(super) result: ServiceMessage,
}

impl IntoFuture for ResolveQuery {
    type Output = bool;
    type IntoFuture = Pin<Box<dyn Future<Output = bool> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        ResolvePending {
            pending: self.broker.queries,
            id: self.request_id,
            response: self.result,
        }
        .into_future()
    }
}

pub(super) struct ResolveTool {
    pub(super) broker: AgentBroker,
    pub(super) request_id: AgentRequestId,
    pub(super) content: String,
    pub(super) is_error: bool,
}

impl IntoFuture for ResolveTool {
    type Output = ();
    type IntoFuture = Pin<Box<dyn Future<Output = ()> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            ResolvePending {
                pending: self.broker.tools,
                id: self.request_id,
                response: (self.content, self.is_error),
            }
            .await;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl AgentBroker {
        fn start() -> Self {
            let (outbound, _) = broadcast::channel(16);
            Self::from((
                outbound,
                Default::default(),
                Default::default(),
                Default::default(),
            ))
        }
    }

    #[tokio::test]
    async fn browser_request_goes_only_to_a_source_owner_and_preserves_its_error() {
        let broker = AgentBroker::start();
        let (other, mut other_receiver) = mpsc::unbounded_channel();
        let (owner, mut owner_receiver) = mpsc::unbounded_channel();
        SubscribeBrowser {
            broker: broker.clone(),
            outbound: other.clone(),
        }
        .await;
        SubscribeBrowser {
            broker: broker.clone(),
            outbound: owner.clone(),
        }
        .await;
        AttachBrowser {
            broker: broker.clone(),
            sid: "source".into(),
            outbound: owner.clone(),
        }
        .await;
        let request_id = AgentRequestId::default();
        let request = AgentRequest::try_from(AgentPayload(&AgentOpenBrowser {
            url: "https://example.test/auth".into(),
            source: Some("source".into()),
        }))
        .unwrap();
        let sender = broker.clone();
        let task = tokio::spawn(async move {
            DispatchCommand {
                broker: sender,
                request_id,
                anchor: None,
                request,
            }
            .await
        });
        let received = owner_receiver.recv().await.unwrap();
        assert!(
            matches!(received, ServiceMessage::AgentRequest { request_id: received, .. } if received == request_id)
        );
        assert!(other_receiver.try_recv().is_err());
        assert!(
            ResolveCommand {
                broker: broker.clone(),
                request_id,
                result: AgentCommandResult::Error("owner rejected the page".into()),
            }
            .await
        );
        assert!(
            matches!(task.await.unwrap(), Ok(AgentCommandResult::Error(error)) if error == "owner rejected the page")
        );
    }

    #[tokio::test]
    async fn browser_source_without_a_desktop_fails_without_broadcasting() {
        let broker = AgentBroker::start();
        let (other, mut receiver) = mpsc::unbounded_channel();
        SubscribeBrowser {
            broker: broker.clone(),
            outbound: other.clone(),
        }
        .await;
        let request = AgentRequest::try_from(AgentPayload(&AgentOpenBrowser {
            url: "https://example.test/auth".into(),
            source: Some("missing".into()),
        }))
        .unwrap();
        let result = DispatchCommand {
            broker,
            request_id: AgentRequestId::default(),
            anchor: None,
            request,
        }
        .await;
        assert!(
            matches!(result, Err(error) if error == "browser source conversation is not attached to a desktop")
        );
        assert!(receiver.try_recv().is_err());
    }

    #[tokio::test]
    async fn browser_source_uses_another_attached_desktop_after_live_detach() {
        let broker = AgentBroker::start();
        let (first, mut first_receiver) = mpsc::unbounded_channel();
        let (second, mut second_receiver) = mpsc::unbounded_channel();
        SubscribeBrowser {
            broker: broker.clone(),
            outbound: first.clone(),
        }
        .await;
        SubscribeBrowser {
            broker: broker.clone(),
            outbound: second.clone(),
        }
        .await;
        AttachBrowser {
            broker: broker.clone(),
            sid: "source".into(),
            outbound: first.clone(),
        }
        .await;
        AttachBrowser {
            broker: broker.clone(),
            sid: "source".into(),
            outbound: second.clone(),
        }
        .await;
        DetachBrowser {
            broker: broker.clone(),
            sid: "source".into(),
            outbound: first.clone(),
        }
        .await;
        let request_id = AgentRequestId::default();
        let request = AgentRequest::try_from(AgentPayload(&AgentOpenBrowser {
            url: "https://example.test/auth".into(),
            source: Some("source".into()),
        }))
        .unwrap();
        let sender = broker.clone();
        let task = tokio::spawn(async move {
            DispatchCommand {
                broker: sender,
                request_id,
                anchor: None,
                request,
            }
            .await
        });
        assert!(
            matches!(second_receiver.recv().await.unwrap(), ServiceMessage::AgentRequest { request_id: received, .. } if received == request_id)
        );
        assert!(first_receiver.try_recv().is_err());
        assert!(!first.is_closed());
        ResolveCommand {
            broker: broker.clone(),
            request_id,
            result: AgentCommandResult::Ok,
        }
        .await;
        assert!(matches!(task.await.unwrap(), Ok(AgentCommandResult::Ok)));
    }
}
