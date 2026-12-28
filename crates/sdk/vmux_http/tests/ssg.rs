#![cfg(feature = "server")]

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_http::{
    AssetEntry, AssetInput, AssetManifest, AssetManifestLookup, HtmlDocumentInput, IslandHydration,
    IslandMarker, PageSeoMetadata, PrerenderCompleted, PrerenderHtml, PrerenderRequest,
    PrerenderRoute, PrerenderedDocument, RenderedIsland, SsgPlugin, SsgSet,
};

#[derive(Resource, Default)]
struct CapturedCompletions(Vec<PrerenderCompleted>);

fn capture_completions(
    mut reader: MessageReader<PrerenderCompleted>,
    mut captured: ResMut<CapturedCompletions>,
) {
    for msg in reader.read() {
        captured.0.push(msg.clone());
    }
}

#[test]
fn html_document_renders_seo_head_xss_escaped_and_hashed_assets() {
    let css = AssetEntry::from(AssetInput {
        logical_path: "/assets/style.css",
        bytes: b"body{color:#111}",
        content_type: "text/css; charset=utf-8",
    });
    let js = AssetEntry::from(AssetInput {
        logical_path: "/assets/islands.js",
        bytes: b"export const boot = () => {};",
        content_type: "application/javascript; charset=utf-8",
    });
    let manifest = AssetManifest::from(vec![css.clone(), js.clone()]);

    let seo = PageSeoMetadata {
        title: Some(String::from("Vmux <SSG> & \"Islands\"")),
        description: Some(String::from("Zero-JS default & <fast> 'static'")),
        canonical_url: Some(String::from("https://vmux.ai/docs?v=1&lang=en")),
        og_title: Some(String::from("OG <Vmux>")),
        og_description: Some(String::from("OG 'Desc'")),
        og_image: Some(String::from("https://vmux.ai/og.png")),
        twitter_card: Some(String::from("summary_large_image")),
        robots: Some(String::from("index, follow")),
        locale: Some(String::from("en_US")),
        alternates: vec![
            (String::from("ja"), String::from("https://vmux.ai/ja/docs")),
            (
                String::from("fr"),
                String::from("https://vmux.ai/fr/docs?a=1&b=2"),
            ),
        ],
    };

    let stylesheets = vec![
        String::from("/assets/style.css"),
        String::from("/unmapped/extra.css?x=\"1\""),
    ];
    let scripts = vec![String::from("/assets/islands.js")];
    let rendered = PrerenderHtml::from(HtmlDocumentInput {
        lang: "en\" onclick=\"evil()",
        seo: &seo,
        stylesheets: &stylesheets,
        scripts: &scripts,
        body_html: "<main><h1>Hello Vmux</h1></main>",
        assets: Some(&manifest),
    });
    let html = rendered.as_ref();

    assert!(html.starts_with("<!DOCTYPE html>\n"));
    assert!(html.contains("<html lang=\"en&quot; onclick=&quot;evil()\">"));
    assert!(html.contains("<meta charset=\"utf-8\">"));
    assert!(html.contains("<title>Vmux &lt;SSG&gt; &amp; &quot;Islands&quot;</title>"));
    assert!(html.contains(
        "<meta name=\"description\" content=\"Zero-JS default &amp; &lt;fast&gt; &#x27;static&#x27;\">"
    ));
    assert!(
        html.contains("<link rel=\"canonical\" href=\"https://vmux.ai/docs?v=1&amp;lang=en\">")
    );
    assert!(html.contains("<meta property=\"og:title\" content=\"OG &lt;Vmux&gt;\">"));
    assert!(html.contains("<meta property=\"og:description\" content=\"OG &#x27;Desc&#x27;\">"));
    assert!(html.contains("<meta property=\"og:image\" content=\"https://vmux.ai/og.png\">"));
    assert!(html.contains("<meta name=\"twitter:card\" content=\"summary_large_image\">"));
    assert!(
        html.contains("<link rel=\"alternate\" hreflang=\"ja\" href=\"https://vmux.ai/ja/docs\">")
    );
    assert!(html.contains(
        "<link rel=\"alternate\" hreflang=\"fr\" href=\"https://vmux.ai/fr/docs?a=1&amp;b=2\">"
    ));
    assert!(html.contains(&format!(
        "<link rel=\"stylesheet\" href=\"{}\">",
        css.hashed_path
    )));
    assert!(
        html.contains("<link rel=\"stylesheet\" href=\"/unmapped/extra.css?x=&quot;1&quot;\">")
    );
    assert!(html.contains(&format!(
        "<script type=\"module\" src=\"{}\"></script>",
        js.hashed_path
    )));
    assert!(html.contains("</head>\n<body><main><h1>Hello Vmux</h1></main></body>\n</html>"));

    let empty_lang = PrerenderHtml::from(HtmlDocumentInput {
        lang: "",
        seo: &PageSeoMetadata::default(),
        stylesheets: &[],
        scripts: &[],
        body_html: "<p>ok</p>",
        assets: None,
    });
    assert!(empty_lang.as_ref().contains("<html lang=\"en\">"));
}

#[test]
fn island_markers_render_all_four_hydration_modes_and_escape_attributes() {
    let load = RenderedIsland::from(&IslandMarker {
        id: String::from("hero-1"),
        component: String::from("HeroCounter"),
        hydration: IslandHydration::Load,
        props_json: String::from("{\"count\":0,\"label\":\"<Click>&'Go'\"}"),
        fallback_html: String::from("<button>0</button>"),
    });
    assert_eq!(
        load.as_ref(),
        "<vmux-island data-id=\"hero-1\" data-island=\"HeroCounter\" data-hydrate=\"load\" data-props=\"{&quot;count&quot;:0,&quot;label&quot;:&quot;&lt;Click&gt;&amp;&#x27;Go&#x27;&quot;}\"><button>0</button></vmux-island>"
    );

    let visible = RenderedIsland::from(&IslandMarker {
        id: String::from("chart-2"),
        component: String::from("MetricsChart"),
        hydration: IslandHydration::Visible,
        props_json: String::from("{\"series\":[1,2,3]}"),
        fallback_html: String::from("<div class=\"skeleton\"></div>"),
    });
    assert!(visible.as_ref().contains("data-hydrate=\"visible\""));
    assert!(visible.as_ref().contains("data-island=\"MetricsChart\""));
    assert!(
        visible
            .as_ref()
            .ends_with("<div class=\"skeleton\"></div></vmux-island>")
    );

    let idle = RenderedIsland::from(&IslandMarker {
        id: String::from("search-3"),
        component: String::from("SearchBox"),
        hydration: IslandHydration::Idle,
        props_json: String::from("{}"),
        fallback_html: String::from("<input placeholder=\"Search\">"),
    });
    assert!(idle.as_ref().contains("data-hydrate=\"idle\""));

    let media = RenderedIsland::from(&IslandMarker {
        id: String::from("nav\"4"),
        component: String::from("Mobile<Nav>"),
        hydration: IslandHydration::Media(String::from("(max-width: 768px) & \"touch\"")),
        props_json: String::from("{\"open\":false}"),
        fallback_html: String::from("<nav></nav>"),
    });
    assert_eq!(
        media.as_ref(),
        "<vmux-island data-id=\"nav&quot;4\" data-island=\"Mobile&lt;Nav&gt;\" data-hydrate=\"media:(max-width: 768px) &amp; &quot;touch&quot;\" data-props=\"{&quot;open&quot;:false}\"><nav></nav></vmux-island>"
    );
}

#[test]
fn asset_manifest_computes_deterministic_sha256_hashed_paths_and_resolves_lookups() {
    let empty = AssetEntry::from(AssetInput {
        logical_path: "/style.css",
        bytes: b"",
        content_type: "text/css",
    });
    assert_eq!(
        empty.hash_hex,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(empty.hashed_path, "/style.e3b0c44298fc.css");
    assert_eq!(empty.byte_len, 0);

    let abc = AssetEntry::from(AssetInput {
        logical_path: "/assets/v1.0/app.min.js",
        bytes: b"abc",
        content_type: "application/javascript",
    });
    assert_eq!(
        abc.hash_hex,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(abc.hashed_path, "/assets/v1.0/app.min.ba7816bf8f01.js");
    assert_eq!(abc.byte_len, 3);

    let no_ext = AssetEntry::from(AssetInput {
        logical_path: "/assets/v1.0/LICENSE",
        bytes: b"abc",
        content_type: "text/plain",
    });
    assert_eq!(no_ext.hashed_path, "/assets/v1.0/LICENSE.ba7816bf8f01");

    let hidden = AssetEntry::from(AssetInput {
        logical_path: "/assets/.well-known",
        bytes: b"abc",
        content_type: "text/plain",
    });
    assert_eq!(hidden.hashed_path, "/assets/.well-known.ba7816bf8f01");

    let manifest = AssetManifest::from([empty.clone(), abc.clone()].as_slice());
    assert_eq!(
        String::from(AssetManifestLookup {
            manifest: &manifest,
            logical_path: "/style.css",
        }),
        "/style.e3b0c44298fc.css"
    );
    assert_eq!(
        String::from(AssetManifestLookup {
            manifest: &manifest,
            logical_path: "/missing.css",
        }),
        "/missing.css"
    );

    let json = serde_json::to_string(&manifest).expect("serialize asset manifest");
    let decoded: AssetManifest = serde_json::from_str(&json).expect("deserialize asset manifest");
    assert_eq!(decoded, manifest);
}

#[test]
fn ssg_plugin_prerenders_multiple_routes_with_islands_and_emits_completions() {
    let mut app = App::new();
    app.init_resource::<CapturedCompletions>()
        .add_plugins((SsgPlugin, SsgPlugin))
        .add_systems(Update, capture_completions.after(SsgSet::Emit));

    let css = AssetEntry::from(AssetInput {
        logical_path: "/app.css",
        bytes: b"html{margin:0}",
        content_type: "text/css",
    });
    let js = AssetEntry::from(AssetInput {
        logical_path: "/hydrate.js",
        bytes: b"console.log('hydrate')",
        content_type: "application/javascript",
    });
    let site = app
        .world_mut()
        .spawn(AssetManifest::from(vec![css.clone(), js.clone()]))
        .id();

    let island_html = RenderedIsland::from(&IslandMarker {
        id: String::from("demo-1"),
        component: String::from("InteractiveDemo"),
        hydration: IslandHydration::Visible,
        props_json: String::from("{\"theme\":\"light\"}"),
        fallback_html: String::from("<div>Preview</div>"),
    });

    let home = app
        .world_mut()
        .spawn((
            ChildOf(site),
            PrerenderRoute {
                path: String::from("/"),
                lang: String::from("en"),
                stylesheets: vec![String::from("/app.css")],
                scripts: vec![String::from("/hydrate.js")],
                body_html: format!("<section>{island_html}</section>"),
            },
            PageSeoMetadata {
                title: Some(String::from("Vmux Home")),
                description: Some(String::from("Native ECS platform")),
                canonical_url: Some(String::from("https://vmux.ai/")),
                ..Default::default()
            },
        ))
        .id();

    let pricing = app
        .world_mut()
        .spawn(PrerenderRoute {
            path: String::from("/pricing"),
            lang: String::from("ja"),
            stylesheets: vec![String::from("/app.css")],
            scripts: Vec::new(),
            body_html: String::from("<h1>Pricing</h1>"),
        })
        .id();

    let unrelated = app.world_mut().spawn_empty().id();

    app.world_mut()
        .write_message(PrerenderRequest { route: home });
    app.world_mut()
        .write_message(PrerenderRequest { route: pricing });
    app.world_mut()
        .write_message(PrerenderRequest { route: unrelated });
    app.update();

    let home_doc = app
        .world()
        .get::<PrerenderedDocument>(home)
        .expect("home prerendered");
    assert_eq!(home_doc.path, "/");
    assert_eq!(home_doc.byte_len, home_doc.html.len());
    assert!(home_doc.html.contains("<title>Vmux Home</title>"));
    assert!(home_doc.html.contains(&css.hashed_path));
    assert!(home_doc.html.contains(&js.hashed_path));
    assert!(home_doc.html.contains("<vmux-island data-id=\"demo-1\""));

    let pricing_doc = app
        .world()
        .get::<PrerenderedDocument>(pricing)
        .expect("pricing prerendered");
    assert_eq!(pricing_doc.path, "/pricing");
    assert!(pricing_doc.html.contains("<html lang=\"ja\">"));
    assert!(pricing_doc.html.contains(&css.hashed_path));
    assert!(pricing_doc.html.contains("<h1>Pricing</h1>"));

    assert!(app.world().get::<PrerenderedDocument>(unrelated).is_none());

    let completions = &app.world().resource::<CapturedCompletions>().0;
    assert_eq!(completions.len(), 2);
    assert!(
        completions
            .iter()
            .any(|c| { c.route == home && c.path == "/" && c.byte_len == home_doc.byte_len })
    );
    assert!(completions.iter().any(|c| {
        c.route == pricing && c.path == "/pricing" && c.byte_len == pricing_doc.byte_len
    }));

    app.update();
    assert_eq!(app.world().resource::<CapturedCompletions>().0.len(), 2);

    if let Some(mut route) = app.world_mut().get_mut::<PrerenderRoute>(pricing) {
        route.body_html = String::from("<h1>Pricing v2</h1>");
    }
    app.world_mut()
        .write_message(PrerenderRequest { route: pricing });
    app.update();

    let updated = app
        .world()
        .get::<PrerenderedDocument>(pricing)
        .expect("pricing re-rendered");
    assert!(updated.html.contains("<h1>Pricing v2</h1>"));
    assert_eq!(app.world().resource::<CapturedCompletions>().0.len(), 3);
}
