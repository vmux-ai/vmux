use vmux_http::seo::{PageSeoMetadata, RobotsPolicy, RobotsTxt, SitemapEntry, SitemapXml};

use crate::i18n::Locale;

pub const OG_IMAGE: &str = "https://vmux.ai/og-v2.jpg";
pub const SITEMAP_URL: &str = "https://vmux.ai/sitemap.xml";
pub const SITEMAP_ROUTES: &[(&str, f32)] = &[
    ("/", 1.0),
    ("/use-cases", 0.9),
    ("/products", 0.8),
    ("/features", 0.9),
    ("/sdk", 0.9),
    ("/sdk/crates", 0.8),
    ("/ui", 0.8),
    ("/privacy", 0.3),
    ("/support", 0.5),
];

pub struct RouteSeoInput<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub base_path: &'a str,
    pub locale: Locale,
}

impl From<RouteSeoInput<'_>> for PageSeoMetadata {
    fn from(input: RouteSeoInput<'_>) -> Self {
        let mut alternates = Vec::with_capacity(Locale::ALL.len() + 1);
        alternates.push((
            String::from("x-default"),
            Locale::EnUs.canonical_url(input.base_path),
        ));
        for &alt_locale in Locale::ALL {
            alternates.push((
                String::from(alt_locale.code()),
                alt_locale.canonical_url(input.base_path),
            ));
        }
        Self {
            title: Some(String::from(input.title)),
            description: Some(String::from(input.description)),
            canonical_url: Some(input.locale.canonical_url(input.base_path)),
            og_title: Some(String::from(input.title)),
            og_description: Some(String::from(input.description)),
            og_image: Some(String::from(OG_IMAGE)),
            twitter_card: Some(String::from("summary_large_image")),
            robots: Some(String::from("index, follow")),
            locale: Some(String::from(input.locale.code())),
            alternates,
        }
    }
}

pub struct WebsiteSitemap;

impl From<WebsiteSitemap> for Vec<SitemapEntry> {
    fn from(_: WebsiteSitemap) -> Self {
        let mut entries = Vec::with_capacity(SITEMAP_ROUTES.len() * Locale::ALL.len());
        for &(base_path, priority) in SITEMAP_ROUTES {
            let mut alternates = Vec::with_capacity(Locale::ALL.len() + 1);
            alternates.push((
                String::from("x-default"),
                Locale::EnUs.canonical_url(base_path),
            ));
            for &alt_locale in Locale::ALL {
                alternates.push((
                    String::from(alt_locale.code()),
                    alt_locale.canonical_url(base_path),
                ));
            }
            for &locale in Locale::ALL {
                entries.push(SitemapEntry {
                    loc: locale.canonical_url(base_path),
                    lastmod: None,
                    changefreq: None,
                    priority: Some(priority),
                    alternates: alternates.clone(),
                });
            }
        }
        entries
    }
}

impl From<WebsiteSitemap> for SitemapXml {
    fn from(sitemap: WebsiteSitemap) -> Self {
        let entries = Vec::<SitemapEntry>::from(sitemap);
        Self::from(entries.as_slice())
    }
}

pub struct WebsiteRobots;

impl From<WebsiteRobots> for RobotsPolicy {
    fn from(_: WebsiteRobots) -> Self {
        Self {
            user_agent: None,
            allow: vec![String::from("/")],
            disallow: Vec::new(),
            sitemaps: vec![String::from(SITEMAP_URL)],
        }
    }
}

impl From<WebsiteRobots> for RobotsTxt {
    fn from(robots: WebsiteRobots) -> Self {
        let policy = RobotsPolicy::from(robots);
        Self::from(&policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_seo_metadata_escapes_html_and_sets_canonical_and_alternates() {
        let meta = PageSeoMetadata::from(RouteSeoInput {
            title: "Vmux <SDK> & \"Tools\" 'Rust'",
            description: "Build <native> & \"web\" apps 'fast'",
            base_path: "/sdk",
            locale: Locale::Ja,
        });
        assert_eq!(
            meta.canonical_url.as_deref(),
            Some("https://vmux.ai/ja/sdk")
        );
        assert_eq!(meta.locale.as_deref(), Some("ja"));
        assert_eq!(meta.alternates.len(), Locale::ALL.len() + 1);
        assert_eq!(
            meta.alternates[0],
            (
                String::from("x-default"),
                String::from("https://vmux.ai/sdk")
            )
        );
        assert!(
            meta.alternates
                .contains(&(String::from("en-US"), String::from("https://vmux.ai/sdk")))
        );
        assert!(meta.alternates.contains(&(
            String::from("pt-BR"),
            String::from("https://vmux.ai/pt-br/sdk")
        )));
        assert!(meta.alternates.contains(&(
            String::from("zh-Hans"),
            String::from("https://vmux.ai/zh-hans/sdk")
        )));

        let html = String::from(&meta);
        assert!(
            html.contains(
                "<title>Vmux &lt;SDK&gt; &amp; &quot;Tools&quot; &#x27;Rust&#x27;</title>"
            )
        );
        assert!(html.contains(
            "<meta name=\"description\" content=\"Build &lt;native&gt; &amp; &quot;web&quot; apps &#x27;fast&#x27;\">"
        ));
        assert!(html.contains("<meta name=\"robots\" content=\"index, follow\">"));
        assert!(html.contains(
            "<meta property=\"og:title\" content=\"Vmux &lt;SDK&gt; &amp; &quot;Tools&quot; &#x27;Rust&#x27;\">"
        ));
        assert!(
            html.contains("<meta property=\"og:image\" content=\"https://vmux.ai/og-v2.jpg\">")
        );
        assert!(html.contains("<meta property=\"og:locale\" content=\"ja\">"));
        assert!(html.contains("<meta name=\"twitter:card\" content=\"summary_large_image\">"));
        assert!(html.contains("<link rel=\"canonical\" href=\"https://vmux.ai/ja/sdk\">"));
        assert!(html.contains(
            "<link rel=\"alternate\" hreflang=\"x-default\" href=\"https://vmux.ai/sdk\">"
        ));
        assert!(
            html.contains(
                "<link rel=\"alternate\" hreflang=\"ja\" href=\"https://vmux.ai/ja/sdk\">"
            )
        );
        assert!(
            html.contains(
                "<link rel=\"alternate\" hreflang=\"ar\" href=\"https://vmux.ai/ar/sdk\">"
            )
        );
    }

    #[test]
    fn sitemap_xml_matches_committed_public_sitemap_and_covers_all_locales() {
        let generated = SitemapXml::from(WebsiteSitemap);
        let xml = generated.as_ref();
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"));
        assert!(xml.contains(
            "<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">"
        ));
        let expected_urls = SITEMAP_ROUTES.len() * Locale::ALL.len();
        assert_eq!(xml.matches("<url>").count(), expected_urls);
        assert_eq!(xml.matches("<loc>").count(), expected_urls);
        for &(base_path, _) in SITEMAP_ROUTES {
            for &locale in Locale::ALL {
                let loc = format!("<loc>{}</loc>", locale.canonical_url(base_path));
                assert!(xml.contains(&loc), "sitemap missing {loc}");
            }
            let x_default = format!(
                "<xhtml:link rel=\"alternate\" hreflang=\"x-default\" href=\"{}\" />",
                Locale::EnUs.canonical_url(base_path)
            );
            assert!(xml.contains(&x_default), "sitemap missing {x_default}");
        }
        assert!(!xml.contains("/framework</loc>"));
        let committed = include_str!("../public/sitemap.xml");
        assert_eq!(
            committed, xml,
            "website/public/sitemap.xml is out of sync with vmux_http::seo"
        );
    }

    #[test]
    fn robots_txt_matches_committed_public_robots() {
        let generated = RobotsTxt::from(WebsiteRobots);
        let txt = generated.as_ref();
        assert_eq!(
            txt,
            "User-agent: *\nAllow: /\n\nSitemap: https://vmux.ai/sitemap.xml\n"
        );
        let committed = include_str!("../public/robots.txt");
        assert_eq!(
            committed, txt,
            "website/public/robots.txt is out of sync with vmux_http::seo"
        );
    }
}
