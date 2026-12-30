#[cfg(feature = "server")]
use bevy_app::{App, Update};
#[cfg(feature = "server")]
use bevy_ecs::prelude::*;
#[cfg(feature = "server")]
use http::header::CONTENT_TYPE;
#[cfg(feature = "server")]
use http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
#[cfg(feature = "server")]
use tokio::sync::oneshot::Receiver;
#[cfg(feature = "server")]
use vmux_http::{
    Call, HttpServerSet, MiddlewarePlugin, OutboundResponse, ReplyChannel, Request, Responder,
    Response, RouteScope, SeoPlugin,
};
use vmux_http::{PageSeoMetadata, RobotsPolicy, RobotsTxt, SitemapEntry, SitemapXml};

#[cfg(feature = "server")]
fn spawn_request(app: &mut App, server: Entity, method: Method, uri: &str) -> Receiver<Response> {
    let channel = ReplyChannel::default();
    let request = Request {
        method,
        uri: uri.parse::<Uri>().expect("valid uri"),
        headers: HeaderMap::new(),
        body: Vec::new(),
        remote_addr: None,
    };
    app.world_mut()
        .spawn((ChildOf(server), Call(request), channel.responder));
    channel.receiver
}

#[cfg(feature = "server")]
fn page_handler(
    requests: Query<(Entity, &Call, &Responder), Without<OutboundResponse>>,
    mut commands: Commands,
) {
    for (entity, call, responder) in &requests {
        if responder.tx.is_none() {
            continue;
        }
        if call.uri.path() == "/about" {
            let html = "<!doctype html><html><head><meta charset=\"utf-8\"></head><body><h1>About</h1></body></html>";
            commands
                .entity(entity)
                .insert(OutboundResponse(Response::from((
                    StatusCode::OK,
                    "text/html; charset=utf-8",
                    html.to_string(),
                ))));
        } else if call.uri.path() == "/api/data" {
            let resp = Response::from((
                StatusCode::OK,
                "application/json",
                "{\"ok\":true}".to_string(),
            ));
            commands.entity(entity).insert(OutboundResponse(resp));
        }
    }
}

#[test]
fn page_seo_metadata_escapes_html_and_renders_all_tags() {
    let meta = PageSeoMetadata {
        title: Some(String::from("Vmux <script>&\"'")),
        description: Some(String::from("Fast \"ECS\" & <native>")),
        canonical_url: Some(String::from("https://vmux.ai/docs?a=1&b=2")),
        og_title: Some(String::from("OG <Title>")),
        og_description: Some(String::from("OG 'Desc'")),
        og_image: Some(String::from("https://vmux.ai/og.png")),
        twitter_card: Some(String::from("summary_large_image")),
        robots: Some(String::from("index, follow")),
        locale: Some(String::from("en_US")),
        alternates: vec![
            (String::from("ja"), String::from("https://vmux.ai/ja/docs")),
            (
                String::from("de"),
                String::from("https://vmux.ai/de/docs?x=1&y=2"),
            ),
        ],
    };
    let rendered = String::from(&meta);
    assert!(rendered.contains("<title>Vmux &lt;script&gt;&amp;&quot;&#x27;</title>"));
    assert!(rendered.contains(
        "<meta name=\"description\" content=\"Fast &quot;ECS&quot; &amp; &lt;native&gt;\">"
    ));
    assert!(
        rendered.contains("<link rel=\"canonical\" href=\"https://vmux.ai/docs?a=1&amp;b=2\">")
    );
    assert!(rendered.contains("<meta name=\"robots\" content=\"index, follow\">"));
    assert!(rendered.contains("<meta property=\"og:title\" content=\"OG &lt;Title&gt;\">"));
    assert!(
        rendered.contains("<meta property=\"og:description\" content=\"OG &#x27;Desc&#x27;\">")
    );
    assert!(rendered.contains("<meta property=\"og:image\" content=\"https://vmux.ai/og.png\">"));
    assert!(rendered.contains("<meta property=\"og:locale\" content=\"en_US\">"));
    assert!(rendered.contains("<meta name=\"twitter:card\" content=\"summary_large_image\">"));
    assert!(
        rendered
            .contains("<link rel=\"alternate\" hreflang=\"ja\" href=\"https://vmux.ai/ja/docs\">")
    );
    assert!(rendered.contains(
        "<link rel=\"alternate\" hreflang=\"de\" href=\"https://vmux.ai/de/docs?x=1&amp;y=2\">"
    ));
}

#[test]
fn sitemap_xml_and_robots_txt_conversions() {
    let entries = vec![
        SitemapEntry {
            loc: String::from("https://vmux.ai/?a=1&b='2'"),
            lastmod: Some(String::from("2026-12-27")),
            changefreq: Some(String::from("weekly")),
            priority: Some(1.5),
            alternates: Vec::new(),
        },
        SitemapEntry {
            loc: String::from("https://vmux.ai/features"),
            lastmod: None,
            changefreq: None,
            priority: Some(-0.2),
            alternates: Vec::new(),
        },
    ];
    let xml = SitemapXml::from(entries.as_slice());
    let text = xml.as_ref();
    assert!(text.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(text.contains("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">"));
    assert!(text.contains("<loc>https://vmux.ai/?a=1&amp;b=&apos;2&apos;</loc>"));
    assert!(text.contains("<lastmod>2026-12-27</lastmod>"));
    assert!(text.contains("<changefreq>weekly</changefreq>"));
    assert!(text.contains("<priority>1.0</priority>"));
    assert!(text.contains("<priority>0.0</priority>"));
    assert!(text.trim_end().ends_with("</urlset>"));

    let alt_entries = vec![SitemapEntry {
        loc: String::from("https://vmux.ai/"),
        priority: Some(1.0),
        alternates: vec![
            (String::from("x-default"), String::from("https://vmux.ai/")),
            (
                String::from("ja"),
                String::from("https://vmux.ai/ja?a=1&b=2"),
            ),
        ],
        ..Default::default()
    }];
    let alt_xml = SitemapXml::from(alt_entries.as_slice());
    let alt_text = alt_xml.as_ref();
    assert!(alt_text.contains(
        "<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">"
    ));
    assert!(alt_text.contains(
        "<xhtml:link rel=\"alternate\" hreflang=\"x-default\" href=\"https://vmux.ai/\" />"
    ));
    assert!(alt_text.contains(
        "<xhtml:link rel=\"alternate\" hreflang=\"ja\" href=\"https://vmux.ai/ja?a=1&amp;b=2\" />"
    ));

    let robots = RobotsTxt::from(&RobotsPolicy {
        user_agent: Some(String::from("Googlebot\r\nEvil")),
        allow: vec![String::from("/")],
        disallow: vec![String::from("/admin"), String::from("/private")],
        sitemaps: vec![String::from("https://vmux.ai/sitemap.xml")],
    });
    assert_eq!(
        robots.as_ref(),
        "User-agent: GooglebotEvil\nAllow: /\nDisallow: /admin\nDisallow: /private\n\nSitemap: https://vmux.ai/sitemap.xml\n"
    );
}

#[cfg(feature = "server")]
#[test]
fn seo_plugin_serves_sitemap_robots_and_injects_html_metadata() {
    let mut app = App::new();
    app.add_plugins((MiddlewarePlugin, SeoPlugin, SeoPlugin))
        .add_systems(Update, page_handler.in_set(HttpServerSet::Serve));

    let server = app
        .world_mut()
        .spawn(RobotsPolicy {
            user_agent: None,
            allow: vec![String::from("/")],
            disallow: vec![String::from("/internal")],
            sitemaps: vec![String::from("https://vmux.ai/sitemap.xml")],
        })
        .id();

    app.world_mut().spawn((
        ChildOf(server),
        SitemapEntry {
            loc: String::from("https://vmux.ai/z-page"),
            lastmod: None,
            changefreq: Some(String::from("monthly")),
            priority: Some(0.5),
            alternates: Vec::new(),
        },
    ));
    app.world_mut().spawn((
        ChildOf(server),
        SitemapEntry {
            loc: String::from("https://vmux.ai/a-page"),
            lastmod: Some(String::from("2026-12-27")),
            changefreq: Some(String::from("daily")),
            priority: Some(0.9),
            alternates: Vec::new(),
        },
    ));
    app.world_mut().spawn((
        ChildOf(server),
        RouteScope {
            path_prefix: String::from("/about"),
            methods: vec![Method::GET],
        },
        PageSeoMetadata {
            title: Some(String::from("About Vmux")),
            canonical_url: Some(String::from("https://vmux.ai/about")),
            ..Default::default()
        },
    ));

    let mut rx_sitemap = spawn_request(&mut app, server, Method::GET, "/sitemap.xml");
    let mut rx_sitemap_head = spawn_request(&mut app, server, Method::HEAD, "/sitemap.xml");
    let mut rx_robots = spawn_request(&mut app, server, Method::GET, "/robots.txt");
    let mut rx_about = spawn_request(&mut app, server, Method::GET, "/about");
    let mut rx_api = spawn_request(&mut app, server, Method::GET, "/api/data");
    app.update();

    let sitemap_resp = rx_sitemap.try_recv().expect("sitemap");
    assert_eq!(sitemap_resp.status, StatusCode::OK);
    assert_eq!(
        sitemap_resp.headers.get(CONTENT_TYPE),
        Some(&HeaderValue::from_static("application/xml; charset=utf-8"))
    );
    let sitemap_str = String::from_utf8(sitemap_resp.body.as_ref().to_vec()).expect("utf8");
    let pos_a = sitemap_str.find("https://vmux.ai/a-page").expect("a-page");
    let pos_z = sitemap_str.find("https://vmux.ai/z-page").expect("z-page");
    assert!(pos_a < pos_z);

    let head_resp = rx_sitemap_head.try_recv().expect("sitemap head");
    assert_eq!(head_resp.status, StatusCode::OK);
    assert!(head_resp.body.as_ref().is_empty());

    let robots_resp = rx_robots.try_recv().expect("robots");
    assert_eq!(robots_resp.status, StatusCode::OK);
    assert_eq!(
        robots_resp.headers.get(CONTENT_TYPE),
        Some(&HeaderValue::from_static("text/plain; charset=utf-8"))
    );
    let robots_str = String::from_utf8(robots_resp.body.as_ref().to_vec()).expect("utf8");
    assert!(robots_str.contains("User-agent: *\n"));
    assert!(robots_str.contains("Disallow: /internal\n"));
    assert!(robots_str.contains("Sitemap: https://vmux.ai/sitemap.xml\n"));

    let about_resp = rx_about.try_recv().expect("about");
    assert_eq!(about_resp.status, StatusCode::OK);
    let about_html = String::from_utf8(about_resp.body.as_ref().to_vec()).expect("utf8");
    assert!(about_html.contains("<title>About Vmux</title>"));
    assert!(about_html.contains("<link rel=\"canonical\" href=\"https://vmux.ai/about\">"));
    let title_pos = about_html.find("<title>About Vmux</title>").expect("title");
    let head_end = about_html.find("</head>").expect("head end");
    assert!(title_pos < head_end);

    let api_resp = rx_api.try_recv().expect("api");
    assert_eq!(api_resp.body.as_ref(), b"{\"ok\":true}");
}
