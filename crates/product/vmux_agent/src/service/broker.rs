use std::collections::HashMap;
use std::future::{Future, IntoFuture};
use std::hash::Hash;
use std::pin::Pin;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::time;
use vmux_api::browser::AgentOpenBrowser;
use vmux_api::protocol::{
    AGENT_QUERY_TIMEOUT, AGENT_REQUEST_TIMEOUT, AgentCommandResult, AgentPayload, AgentRequest,
    AgentRequestId, ProcessId, ServiceMessage,
};

pub type AgentCommandResponses = PendingResponses<AgentRequestId, AgentCommandResult>;
pub type AgentQueryResponses = PendingResponses<AgentRequestId, ServiceMessage>;
pub type AgentToolResponses = PendingResponses<AgentRequestId, (String, bool)>;

type ClientTx = mpsc::UnboundedSender<ServiceMessage>;
type Ack = oneshot::Sender<()>;
type BrowserClientMap = (RecipientList, HashMap<String, RecipientList>);
type BrowserLookupReply = oneshot::Sender<Result<ClientTx, String>>;

const NO_AGENT_SUBSCRIBER: &str = "no desktop subscribed to agent commands";

pub struct PendingResponses<K, V> {
    register: mpsc::UnboundedSender<(K, oneshot::Sender<V>, oneshot::Sender<()>)>,
    cancel: mpsc::UnboundedSender<K>,
    resolve: mpsc::UnboundedSender<(K, V, oneshot::Sender<bool>)>,
}

impl<K, V> Clone for PendingResponses<K, V> {
    fn clone(&self) -> Self {
        Self {
            register: self.register.clone(),
            cancel: self.cancel.clone(),
            resolve: self.resolve.clone(),
        }
    }
}

impl<K, V> From<&Handle> for PendingResponses<K, V>
where
    K: Copy + Eq + Hash + Send + 'static,
    V: Send + 'static,
{
    fn from(handle: &Handle) -> Self {
        let (register, mut register_rx) =
            mpsc::unbounded_channel::<(K, oneshot::Sender<V>, oneshot::Sender<()>)>();
        let (cancel, mut cancel_rx) = mpsc::unbounded_channel::<K>();
        let (resolve, mut resolve_rx) = mpsc::unbounded_channel::<(K, V, oneshot::Sender<bool>)>();
        handle.spawn(async move {
            let mut entries = HashMap::<K, oneshot::Sender<V>>::new();
            loop {
                tokio::select! {
                    Some((id, sender, ack)) = register_rx.recv() => {
                        entries.insert(id, sender);
                        let _ = ack.send(());
                    }
                    Some(id) = cancel_rx.recv() => {
                        entries.remove(&id);
                    }
                    Some((id, response, reply)) = resolve_rx.recv() => {
                        let delivered = entries
                            .remove(&id)
                            .is_some_and(|sender| sender.send(response).is_ok());
                        let _ = reply.send(delivered);
                    }
                    else => break,
                }
            }
        });
        Self {
            register,
            cancel,
            resolve,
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
            let (ack_tx, ack_rx) = oneshot::channel();
            if self
                .pending
                .register
                .send((self.id, sender, ack_tx))
                .is_err()
                || ack_rx.await.is_err()
            {
                return Err(self.unavailable.to_string());
            }
            if !(self.publish)() {
                let _ = self.pending.cancel.send(self.id);
                return Err(self.unavailable.to_string());
            }
            match time::timeout(self.timeout, receiver).await {
                Ok(Ok(response)) => Ok(response),
                _ => {
                    let _ = self.pending.cancel.send(self.id);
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
            let (reply_tx, reply_rx) = oneshot::channel();
            if self
                .pending
                .resolve
                .send((self.id, self.response, reply_tx))
                .is_err()
            {
                return false;
            }
            reply_rx.await.unwrap_or(false)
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

struct RegisteredRecipient<'a>(&'a mut RecipientList, &'a ClientTx);

impl From<RegisteredRecipient<'_>> for () {
    fn from(RegisteredRecipient(list, outbound): RegisteredRecipient<'_>) -> Self {
        list.0
            .retain(|client| client.upgrade().is_some_and(|c| !c.is_closed()));
        if !list
            .0
            .iter()
            .any(|c| c.upgrade().is_some_and(|c| c.same_channel(outbound)))
        {
            list.0.push(outbound.downgrade());
        }
    }
}

#[derive(Clone)]
struct BrowserClients {
    lookup: mpsc::UnboundedSender<(Option<String>, BrowserLookupReply)>,
    subscribe: mpsc::UnboundedSender<(ClientTx, Ack)>,
    attach: mpsc::UnboundedSender<(String, ClientTx, Ack)>,
    detach: mpsc::UnboundedSender<(String, ClientTx, Ack)>,
}

impl From<&Handle> for BrowserClients {
    fn from(handle: &Handle) -> Self {
        let (lookup, mut lookup_rx) =
            mpsc::unbounded_channel::<(Option<String>, BrowserLookupReply)>();
        let (subscribe, mut subscribe_rx) = mpsc::unbounded_channel::<(ClientTx, Ack)>();
        let (attach, mut attach_rx) = mpsc::unbounded_channel::<(String, ClientTx, Ack)>();
        let (detach, mut detach_rx) = mpsc::unbounded_channel::<(String, ClientTx, Ack)>();
        handle.spawn(async move {
            let mut clients = BrowserClientMap::default();
            loop {
                tokio::select! {
                    Some((source, reply)) = lookup_rx.recv() => {
                        let target = if let Some(source) = source.as_deref() {
                            clients
                                .1
                                .get_mut(source)
                                .and_then(Option::<ClientTx>::from)
                                .ok_or_else(|| {
                                    "browser source conversation is not attached to a desktop"
                                        .to_string()
                                })
                        } else {
                            Option::<ClientTx>::from(&mut clients.0)
                                .ok_or_else(|| NO_AGENT_SUBSCRIBER.to_string())
                        };
                        let _ = reply.send(target);
                    }
                    Some((outbound, ack)) = subscribe_rx.recv() => {
                        let () = RegisteredRecipient(&mut clients.0, &outbound).into();
                        clients
                            .1
                            .retain(|_, recipients| Option::<ClientTx>::from(recipients).is_some());
                        let _ = ack.send(());
                    }
                    Some((sid, outbound, ack)) = attach_rx.recv() => {
                        let list = clients.1.entry(sid).or_default();
                        let () = RegisteredRecipient(list, &outbound).into();
                        let _ = ack.send(());
                    }
                    Some((sid, outbound, ack)) = detach_rx.recv() => {
                        if let Some(recipients) = clients.1.get_mut(&sid) {
                            recipients.0.retain(|client| {
                                client
                                    .upgrade()
                                    .is_some_and(|c| !c.is_closed() && !c.same_channel(&outbound))
                            });
                        }
                        clients
                            .1
                            .retain(|_, recipients| Option::<ClientTx>::from(recipients).is_some());
                        let _ = ack.send(());
                    }
                    else => break,
                }
            }
        });
        Self {
            lookup,
            subscribe,
            attach,
            detach,
        }
    }
}

#[derive(Clone)]
pub struct AgentBroker {
    outbound: broadcast::Sender<ServiceMessage>,
    commands: AgentCommandResponses,
    queries: AgentQueryResponses,
    tools: AgentToolResponses,
    browsers: BrowserClients,
}

impl From<(&Handle, broadcast::Sender<ServiceMessage>)> for AgentBroker {
    fn from((handle, outbound): (&Handle, broadcast::Sender<ServiceMessage>)) -> Self {
        Self {
            outbound,
            commands: AgentCommandResponses::from(handle),
            queries: AgentQueryResponses::from(handle),
            tools: AgentToolResponses::from(handle),
            browsers: BrowserClients::from(handle),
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
                let (reply_tx, reply_rx) = oneshot::channel();
                self.broker
                    .browsers
                    .lookup
                    .send((browser.source, reply_tx))
                    .map_err(|_| NO_AGENT_SUBSCRIBER.to_string())?;
                let target = reply_rx
                    .await
                    .map_err(|_| NO_AGENT_SUBSCRIBER.to_string())??;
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
            let (ack_tx, ack_rx) = oneshot::channel();
            if self
                .broker
                .browsers
                .subscribe
                .send((self.outbound, ack_tx))
                .is_ok()
            {
                let _ = ack_rx.await;
            }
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
            let (ack_tx, ack_rx) = oneshot::channel();
            if self
                .broker
                .browsers
                .attach
                .send((self.sid, self.outbound, ack_tx))
                .is_ok()
            {
                let _ = ack_rx.await;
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
            let (ack_tx, ack_rx) = oneshot::channel();
            if self
                .broker
                .browsers
                .detach
                .send((self.sid, self.outbound, ack_tx))
                .is_ok()
            {
                let _ = ack_rx.await;
            }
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
            Self::from((&Handle::current(), outbound))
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
