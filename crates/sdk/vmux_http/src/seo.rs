use std::fmt::{self, Write};
use std::slice;
#[cfg(feature = "server")]
use std::str;

#[cfg(feature = "server")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "server")]
use bevy_ecs::prelude::*;
#[cfg(feature = "server")]
use bytes::Bytes;
#[cfg(feature = "server")]
use http::header::CONTENT_TYPE;
#[cfg(feature = "server")]
use http::{HeaderValue, Method, StatusCode};

#[cfg(feature = "server")]
use crate::middleware::RouteMatch;
#[cfg(feature = "server")]
use crate::{
    Call, HttpServerSet, MiddlewareSet, OutboundResponse, Responder, Response, ResponseCacheSet,
    RouteScope,
};

#[cfg(feature = "server")]
pub struct SeoPlugin;

#[cfg(feature = "server")]
impl Plugin for SeoPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<SeoInstalled>() {
            return;
        }
        app.init_resource::<SeoInstalled>()
            .configure_sets(
                Update,
                SeoSet::Serve
                    .after(ResponseCacheSet::Lookup)
                    .before(HttpServerSet::Serve),
            )
            .configure_sets(
                Update,
                SeoSet::Inject
                    .after(HttpServerSet::Serve)
                    .before(MiddlewareSet::Egress),
            )
            .add_systems(Update, (serve_sitemap, serve_robots).in_set(SeoSet::Serve))
            .add_systems(Update, inject_page_metadata.in_set(SeoSet::Inject));
    }
}

#[cfg(feature = "server")]
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SeoInstalled;

#[cfg(feature = "server")]
#[vmux_ecs::system_set]
pub enum SeoSet {
    Serve,
    Inject,
}

#[cfg_attr(feature = "server", derive(Component))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageSeoMetadata {
    pub title: Option<String>,
    pub description: Option<String>,
    pub canonical_url: Option<String>,
    pub og_title: Option<String>,
    pub og_description: Option<String>,
    pub og_image: Option<String>,
    pub twitter_card: Option<String>,
    pub robots: Option<String>,
    pub locale: Option<String>,
    pub alternates: Vec<(String, String)>,
}

#[cfg_attr(feature = "server", derive(Component))]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SitemapEntry {
    pub loc: String,
    pub lastmod: Option<String>,
    pub changefreq: Option<String>,
    pub priority: Option<f32>,
    pub alternates: Vec<(String, String)>,
}

#[cfg_attr(feature = "server", derive(Component))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RobotsPolicy {
    pub user_agent: Option<String>,
    pub allow: Vec<String>,
    pub disallow: Vec<String>,
    pub sitemaps: Vec<String>,
}

#[cfg_attr(feature = "server", derive(Component))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SitemapXml(pub String);

#[cfg_attr(feature = "server", derive(Component))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RobotsTxt(pub String);

impl From<&PageSeoMetadata> for String {
    fn from(meta: &PageSeoMetadata) -> Self {
        let push_html = |out: &mut Self, text: &str| {
            for ch in text.chars() {
                match ch {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    '\'' => out.push_str("&#x27;"),
                    _ => out.push(ch),
                }
            }
        };
        let mut out = Self::new();
        if let Some(title) = &meta.title {
            out.push_str("<title>");
            push_html(&mut out, title);
            out.push_str("</title>\n");
        }
        for (attr, name, value) in [
            ("name", "description", meta.description.as_deref()),
            ("name", "robots", meta.robots.as_deref()),
            ("property", "og:title", meta.og_title.as_deref()),
            ("property", "og:description", meta.og_description.as_deref()),
            ("property", "og:image", meta.og_image.as_deref()),
            ("property", "og:locale", meta.locale.as_deref()),
            ("name", "twitter:card", meta.twitter_card.as_deref()),
        ] {
            if let Some(content) = value {
                let _ = write!(out, "<meta {attr}=\"{name}\" content=\"");
                push_html(&mut out, content);
                out.push_str("\">\n");
            }
        }
        if let Some(canonical) = &meta.canonical_url {
            out.push_str("<link rel=\"canonical\" href=\"");
            push_html(&mut out, canonical);
            out.push_str("\">\n");
        }
        for (hreflang, href) in &meta.alternates {
            out.push_str("<link rel=\"alternate\" hreflang=\"");
            push_html(&mut out, hreflang);
            out.push_str("\" href=\"");
            push_html(&mut out, href);
            out.push_str("\">\n");
        }
        out
    }
}

impl From<&[SitemapEntry]> for SitemapXml {
    fn from(entries: &[SitemapEntry]) -> Self {
        let push_xml = |out: &mut String, text: &str| {
            for ch in text.chars() {
                match ch {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    '\'' => out.push_str("&apos;"),
                    _ => out.push(ch),
                }
            }
        };
        let has_alternates = entries.iter().any(|entry| !entry.alternates.is_empty());
        let mut out = if has_alternates {
            String::from(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">\n",
            )
        } else {
            String::from(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
            )
        };
        for entry in entries {
            out.push_str("  <url>\n    <loc>");
            push_xml(&mut out, &entry.loc);
            out.push_str("</loc>\n");
            for (hreflang, href) in &entry.alternates {
                out.push_str("    <xhtml:link rel=\"alternate\" hreflang=\"");
                push_xml(&mut out, hreflang);
                out.push_str("\" href=\"");
                push_xml(&mut out, href);
                out.push_str("\" />\n");
            }
            if let Some(lastmod) = &entry.lastmod {
                out.push_str("    <lastmod>");
                push_xml(&mut out, lastmod);
                out.push_str("</lastmod>\n");
            }
            if let Some(changefreq) = &entry.changefreq {
                out.push_str("    <changefreq>");
                push_xml(&mut out, changefreq);
                out.push_str("</changefreq>\n");
            }
            if let Some(priority) = entry.priority {
                let clamped = priority.clamp(0.0, 1.0);
                let _ = writeln!(out, "    <priority>{clamped:.1}</priority>");
            }
            out.push_str("  </url>\n");
        }
        out.push_str("</urlset>\n");
        Self(out)
    }
}

impl From<SitemapXml> for String {
    fn from(xml: SitemapXml) -> Self {
        xml.0
    }
}

impl fmt::Display for SitemapXml {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for SitemapXml {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<&RobotsPolicy> for RobotsTxt {
    fn from(policy: &RobotsPolicy) -> Self {
        Self::from(slice::from_ref(policy))
    }
}

impl From<&[RobotsPolicy]> for RobotsTxt {
    fn from(policies: &[RobotsPolicy]) -> Self {
        let push_line = |out: &mut String, prefix: &str, text: &str| {
            out.push_str(prefix);
            for ch in text.chars() {
                if !matches!(ch, '\r' | '\n') {
                    out.push(ch);
                }
            }
            out.push('\n');
        };
        let mut out = String::new();
        let mut sitemaps: Vec<&str> = Vec::new();
        for (index, policy) in policies.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            let agent = policy.user_agent.as_deref().unwrap_or("*");
            push_line(&mut out, "User-agent: ", agent);
            for path in &policy.allow {
                push_line(&mut out, "Allow: ", path);
            }
            for path in &policy.disallow {
                push_line(&mut out, "Disallow: ", path);
            }
            for sitemap in &policy.sitemaps {
                if !sitemaps.contains(&sitemap.as_str()) {
                    sitemaps.push(sitemap.as_str());
                }
            }
        }
        if !sitemaps.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            for sitemap in sitemaps {
                push_line(&mut out, "Sitemap: ", sitemap);
            }
        }
        Self(out)
    }
}

impl From<RobotsTxt> for String {
    fn from(txt: RobotsTxt) -> Self {
        txt.0
    }
}

impl fmt::Display for RobotsTxt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl AsRef<str> for RobotsTxt {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

#[cfg(feature = "server")]
fn serve_sitemap(
    overrides: Query<&SitemapXml>,
    entries: Query<(Option<&ChildOf>, &SitemapEntry)>,
    mut requests: Populated<(&ChildOf, &Call, &mut Responder)>,
) {
    for (child_of, call, mut responder) in &mut requests {
        if responder.tx.is_none()
            || !matches!(call.method, Method::GET | Method::HEAD)
            || call.uri.path() != "/sitemap.xml"
        {
            continue;
        }
        let server = child_of.parent();
        let xml = if let Ok(explicit) = overrides.get(server) {
            explicit.0.clone()
        } else {
            let mut collected: Vec<SitemapEntry> = entries
                .iter()
                .filter(|(parent, _)| parent.is_none_or(|p| p.parent() == server))
                .map(|(_, entry)| entry.clone())
                .collect();
            collected.sort_by(|a, b| a.loc.cmp(&b.loc));
            SitemapXml::from(collected.as_slice()).0
        };
        let mut response = Response::from(StatusCode::OK);
        response.headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/xml; charset=utf-8"),
        );
        if call.method == Method::GET {
            response.body = Bytes::from(xml);
        }
        if let Some(tx) = responder.tx.take() {
            let _ = tx.send(response);
        }
    }
}

#[cfg(feature = "server")]
fn serve_robots(
    overrides: Query<&RobotsTxt>,
    policies: Query<(Entity, Option<&ChildOf>, &RobotsPolicy)>,
    mut requests: Populated<(&ChildOf, &Call, &mut Responder)>,
) {
    for (child_of, call, mut responder) in &mut requests {
        if responder.tx.is_none()
            || !matches!(call.method, Method::GET | Method::HEAD)
            || call.uri.path() != "/robots.txt"
        {
            continue;
        }
        let server = child_of.parent();
        let body = if let Ok(explicit) = overrides.get(server) {
            explicit.0.clone()
        } else {
            let mut matched: Vec<RobotsPolicy> = policies
                .iter()
                .filter(|(entity, parent, _)| {
                    *entity == server || parent.is_some_and(|p| p.parent() == server)
                })
                .map(|(_, _, policy)| policy.clone())
                .collect();
            if matched.is_empty() {
                matched = policies
                    .iter()
                    .filter(|(_, parent, _)| parent.is_none())
                    .map(|(_, _, policy)| policy.clone())
                    .collect();
            }
            if matched.is_empty() {
                RobotsTxt::from(&RobotsPolicy::default()).0
            } else {
                RobotsTxt::from(matched.as_slice()).0
            }
        };
        let mut response = Response::from(StatusCode::OK);
        response.headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        if call.method == Method::GET {
            response.body = Bytes::from(body);
        }
        if let Some(tx) = responder.tx.take() {
            let _ = tx.send(response);
        }
    }
}

#[cfg(feature = "server")]
fn inject_page_metadata(
    routes: Query<(Option<&ChildOf>, &RouteScope, &PageSeoMetadata)>,
    mut responses: Populated<(
        &ChildOf,
        &Call,
        Option<&PageSeoMetadata>,
        &mut OutboundResponse,
    )>,
) {
    for (child_of, call, direct_meta, mut outbound) in &mut responses {
        let is_html = outbound
            .0
            .headers
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.to_ascii_lowercase().starts_with("text/html"));
        if !is_html {
            continue;
        }
        let server = child_of.parent();
        let metadata = direct_meta.or_else(|| {
            routes
                .iter()
                .filter(|(parent, scope, _)| {
                    parent.is_none_or(|p| p.parent() == server)
                        && bool::from(RouteMatch(scope, &call.method, call.uri.path()))
                })
                .max_by_key(|(_, scope, _)| scope.path_prefix.len())
                .map(|(_, _, meta)| meta)
        });
        let Some(metadata) = metadata else {
            continue;
        };
        let tags = String::from(metadata);
        if tags.is_empty() {
            continue;
        }
        let Ok(html) = str::from_utf8(&outbound.0.body) else {
            continue;
        };
        let lower = html.to_ascii_lowercase();
        let updated = if let Some(pos) = lower.find("</head>")
            && let Some((head, tail)) = html.split_at_checked(pos)
        {
            let mut out = String::with_capacity(html.len() + tags.len());
            out.push_str(head);
            out.push_str(&tags);
            out.push_str(tail);
            out
        } else {
            format!("{tags}{html}")
        };
        outbound.0.body = Bytes::from(updated);
    }
}
