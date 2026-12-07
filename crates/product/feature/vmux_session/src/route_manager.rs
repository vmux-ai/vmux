use crate::{AgentId, Route};

impl Route {
    pub fn manager_for_agent(agent: &AgentId) -> String {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("agent", &agent.0)
            .finish();
        format!("{}?{query}", Self::Manager.url())
    }

    pub fn manager_url(value: &str) -> Option<String> {
        if Self::parse(value) != Some(Self::Manager) {
            return None;
        }
        let mut url = url::Url::parse(value).ok()?;
        url.set_path("/inbox");
        Some(url.into())
    }

    pub fn manager_for_project(project: &str, status: &str) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        if !project.is_empty() {
            query.append_pair("project", project);
        }
        if !status.is_empty() {
            query.append_pair("status", status);
        }
        let query = query.finish();
        if query.is_empty() {
            return Self::Manager.url();
        }
        format!("{}?{query}", Self::Manager.url())
    }

    pub fn manager_filter(url: &str, key: &str) -> Option<String> {
        if Self::parse(url) != Some(Self::Manager) {
            return None;
        }
        let route = vmux_api::VmuxRoute::parse(url)?;
        for (name, value) in url::form_urlencoded::parse(route.query()?.as_bytes()) {
            if name == key && !value.is_empty() {
                return Some(value.into_owned());
            }
        }
        None
    }

    pub fn requested_agent(url: &str) -> Option<AgentId> {
        if Self::parse(url) != Some(Self::Manager) {
            return None;
        }
        let route = vmux_api::VmuxRoute::parse(url)?;
        url::form_urlencoded::parse(route.query()?.as_bytes()).find_map(|(key, value)| {
            (key == "agent" && !value.is_empty()).then(|| AgentId(value.into()))
        })
    }

    pub fn rejects_persisted_store(body: &str) -> bool {
        let mut in_page_metadata = false;
        for line in body.lines() {
            let line = line.trim();
            if line.starts_with("\"vmux_header::system::PageMetadata\":") {
                in_page_metadata = true;
                continue;
            }
            if !in_page_metadata {
                continue;
            }
            if let Some(value) = line.strip_prefix("url: \"")
                && let Some((url, _)) = value.split_once('"')
                && (url.starts_with("vmux://agent")
                    || (url.starts_with("vmux://sessions") && Self::parse(url).is_none()))
            {
                return true;
            }
            if line == ")," {
                in_page_metadata = false;
            }
        }
        false
    }
}
