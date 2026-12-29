use std::collections::HashMap;
use std::hash::Hash;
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

impl<K, V> PendingResponses<K, V>
where
    K: Copy + Eq + Hash,
{
    async fn request(
        &self,
        id: K,
        timeout: Duration,
        publish: impl FnOnce() -> bool,
        unavailable: &'static str,
        timed_out: &'static str,
    ) -> Result<V, String> {
        let (sender, receiver) = oneshot::channel();
        self.entries.lock().await.insert(id, sender);
        if !publish() {
            self.entries.lock().await.remove(&id);
            return Err(unavailable.to_string());
        }
        match time::timeout(timeout, receiver).await {
            Ok(Ok(response)) => Ok(response),
            _ => {
                self.entries.lock().await.remove(&id);
                Err(timed_out.to_string())
            }
        }
    }

    async fn request_broadcast(
        &self,
        outbound: &broadcast::Sender<ServiceMessage>,
        id: K,
        timeout: Duration,
        message: ServiceMessage,
        timed_out: &'static str,
    ) -> Result<V, String> {
        if outbound.receiver_count() == 0 {
            return Err(NO_AGENT_SUBSCRIBER.to_string());
        }
        self.request(
            id,
            timeout,
            || outbound.send(message).is_ok(),
            NO_AGENT_SUBSCRIBER,
            timed_out,
        )
        .await
    }

    async fn resolve(&self, id: K, response: V) -> bool {
        let Some(sender) = self.entries.lock().await.remove(&id) else {
            return false;
        };
        sender.send(response).is_ok()
    }
}

#[derive(Default)]
struct RecipientList(Vec<mpsc::WeakUnboundedSender<ServiceMessage>>);

impl RecipientList {
    fn add(&mut self, target: &mpsc::UnboundedSender<ServiceMessage>) {
        self.0
            .retain(|client| client.upgrade().is_some_and(|c| !c.is_closed()));
        if !self
            .0
            .iter()
            .any(|c| c.upgrade().is_some_and(|c| c.same_channel(target)))
        {
            self.0.push(target.downgrade());
        }
    }

    fn remove(&mut self, target: &mpsc::UnboundedSender<ServiceMessage>) {
        self.0.retain(|client| {
            client
                .upgrade()
                .is_some_and(|c| !c.is_closed() && !c.same_channel(target))
        });
    }

    fn pick(&mut self) -> Option<mpsc::UnboundedSender<ServiceMessage>> {
        self.0
            .retain(|client| client.upgrade().is_some_and(|c| !c.is_closed()));
        self.0.first()?.upgrade()
    }
}

#[derive(Clone, Default)]
struct BrowserClients(Arc<Mutex<BrowserClientMap>>);

impl BrowserClients {
    async fn subscribe(&self, outbound: &mpsc::UnboundedSender<ServiceMessage>) {
        let mut clients = self.0.lock().await;
        clients.0.add(outbound);
        clients
            .1
            .retain(|_, recipients| recipients.pick().is_some());
    }

    async fn attach(&self, sid: &str, outbound: &mpsc::UnboundedSender<ServiceMessage>) {
        let mut clients = self.0.lock().await;
        clients.1.entry(sid.to_string()).or_default().add(outbound);
    }

    async fn detach(&self, sid: &str, outbound: &mpsc::UnboundedSender<ServiceMessage>) {
        let mut browsers = self.0.lock().await;
        if let Some(recipients) = browsers.1.get_mut(sid) {
            recipients.remove(outbound);
        }
        browsers
            .1
            .retain(|_, recipients| recipients.pick().is_some());
    }

    async fn send_command(
        &self,
        commands: &AgentCommandResponses,
        source: Option<&str>,
        request_id: AgentRequestId,
        anchor: Option<ProcessId>,
        request: AgentRequest,
    ) -> Result<AgentCommandResult, String> {
        let target = {
            let mut browsers = self.0.lock().await;
            if let Some(source) = source {
                browsers
                    .1
                    .get_mut(source)
                    .and_then(RecipientList::pick)
                    .ok_or_else(|| {
                        "browser source conversation is not attached to a desktop".to_string()
                    })?
            } else {
                browsers
                    .0
                    .pick()
                    .ok_or_else(|| NO_AGENT_SUBSCRIBER.to_string())?
            }
        };
        commands
            .request(
                request_id,
                AGENT_REQUEST_TIMEOUT,
                || {
                    target
                        .send(ServiceMessage::AgentRequest {
                            request_id,
                            anchor,
                            request,
                        })
                        .is_ok()
                },
                "browser client disconnected",
                "browser opening timed out",
            )
            .await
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

impl AgentBroker {
    pub fn new(
        outbound: broadcast::Sender<ServiceMessage>,
        commands: AgentCommandResponses,
        queries: AgentQueryResponses,
        tools: AgentToolResponses,
    ) -> Self {
        Self {
            outbound,
            commands,
            queries,
            tools,
            browsers: BrowserClients::default(),
        }
    }

    pub async fn subscribe_browser(&self, outbound: &mpsc::UnboundedSender<ServiceMessage>) {
        self.browsers.subscribe(outbound).await;
    }

    pub async fn attach_browser(
        &self,
        sid: &str,
        outbound: &mpsc::UnboundedSender<ServiceMessage>,
    ) {
        self.browsers.attach(sid, outbound).await;
    }

    pub async fn detach_browser(
        &self,
        sid: &str,
        outbound: &mpsc::UnboundedSender<ServiceMessage>,
    ) {
        self.browsers.detach(sid, outbound).await;
    }

    pub async fn command(
        &self,
        request_id: AgentRequestId,
        anchor: Option<ProcessId>,
        request: AgentRequest,
    ) -> Result<AgentCommandResult, String> {
        if let Some(browser) = AgentPayload::<Option<AgentOpenBrowser>>::try_from(&request)?.0 {
            return self
                .browsers
                .send_command(
                    &self.commands,
                    browser.source.as_deref(),
                    request_id,
                    anchor,
                    request,
                )
                .await;
        }
        self.commands
            .request_broadcast(
                &self.outbound,
                request_id,
                AGENT_REQUEST_TIMEOUT,
                ServiceMessage::AgentRequest {
                    request_id,
                    anchor,
                    request,
                },
                "agent command timed out",
            )
            .await
    }

    pub async fn query(
        &self,
        request_id: AgentRequestId,
        query: AgentRequest,
    ) -> Result<ServiceMessage, String> {
        self.queries
            .request_broadcast(
                &self.outbound,
                request_id,
                AGENT_QUERY_TIMEOUT,
                ServiceMessage::AgentQuery { request_id, query },
                "agent query timed out",
            )
            .await
    }

    pub async fn resolve_command(
        &self,
        request_id: AgentRequestId,
        result: AgentCommandResult,
    ) -> bool {
        self.commands.resolve(request_id, result).await
    }

    pub async fn resolve_query(&self, request_id: AgentRequestId, result: ServiceMessage) -> bool {
        self.queries.resolve(request_id, result).await
    }

    pub async fn resolve_tool(&self, request_id: AgentRequestId, content: String, is_error: bool) {
        self.tools.resolve(request_id, (content, is_error)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl AgentBroker {
        fn start() -> Self {
            let (outbound, _) = broadcast::channel(16);
            Self::new(
                outbound,
                Default::default(),
                Default::default(),
                Default::default(),
            )
        }
    }

    #[tokio::test]
    async fn browser_request_goes_only_to_a_source_owner_and_preserves_its_error() {
        let broker = AgentBroker::start();
        let (other, mut other_receiver) = mpsc::unbounded_channel();
        let (owner, mut owner_receiver) = mpsc::unbounded_channel();
        broker.subscribe_browser(&other).await;
        broker.subscribe_browser(&owner).await;
        broker.attach_browser("source", &owner).await;
        let request_id = AgentRequestId::new();
        let request = AgentRequest::try_from(AgentPayload(&AgentOpenBrowser {
            url: "https://example.test/auth".into(),
            source: Some("source".into()),
        }))
        .unwrap();
        let sender = broker.clone();
        let task = tokio::spawn(async move { sender.command(request_id, None, request).await });
        let received = owner_receiver.recv().await.unwrap();
        assert!(
            matches!(received, ServiceMessage::AgentRequest { request_id: received, .. } if received == request_id)
        );
        assert!(other_receiver.try_recv().is_err());
        assert!(
            broker
                .resolve_command(
                    request_id,
                    AgentCommandResult::Error("owner rejected the page".into())
                )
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
        broker.subscribe_browser(&other).await;
        let request = AgentRequest::try_from(AgentPayload(&AgentOpenBrowser {
            url: "https://example.test/auth".into(),
            source: Some("missing".into()),
        }))
        .unwrap();
        let result = broker.command(AgentRequestId::new(), None, request).await;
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
        broker.subscribe_browser(&first).await;
        broker.subscribe_browser(&second).await;
        broker.attach_browser("source", &first).await;
        broker.attach_browser("source", &second).await;
        broker.detach_browser("source", &first).await;
        let request_id = AgentRequestId::new();
        let request = AgentRequest::try_from(AgentPayload(&AgentOpenBrowser {
            url: "https://example.test/auth".into(),
            source: Some("source".into()),
        }))
        .unwrap();
        let sender = broker.clone();
        let task = tokio::spawn(async move { sender.command(request_id, None, request).await });
        assert!(
            matches!(second_receiver.recv().await.unwrap(), ServiceMessage::AgentRequest { request_id: received, .. } if received == request_id)
        );
        assert!(first_receiver.try_recv().is_err());
        assert!(!first.is_closed());
        broker
            .resolve_command(request_id, AgentCommandResult::Ok)
            .await;
        assert!(matches!(task.await.unwrap(), Ok(AgentCommandResult::Ok)));
    }
}
