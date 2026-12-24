use std::path::Path;

fn png_header(bytes: &[u8]) -> (u32, u32, u8) {
    assert!(bytes.len() >= 26);
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[12..16], b"IHDR");
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    let color_type = bytes[25];
    (width, height, color_type)
}

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    let (width, height, _) = png_header(bytes);
    (width, height)
}

fn jpeg_dimensions(bytes: &[u8]) -> (u32, u32) {
    assert!(bytes.len() >= 4);
    assert_eq!(&bytes[..2], &[0xff, 0xd8]);
    let mut idx = 2;
    while idx + 4 < bytes.len() {
        assert_eq!(bytes[idx], 0xff);
        while idx < bytes.len() && bytes[idx] == 0xff {
            idx += 1;
        }
        let marker = bytes[idx];
        idx += 1;
        if matches!(marker, 0xc0..=0xc2) {
            let height = u16::from_be_bytes(bytes[idx + 3..idx + 5].try_into().unwrap());
            let width = u16::from_be_bytes(bytes[idx + 5..idx + 7].try_into().unwrap());
            return (u32::from(width), u32::from(height));
        }
        let seg_len = usize::from(u16::from_be_bytes(bytes[idx..idx + 2].try_into().unwrap()));
        idx += seg_len;
    }
    panic!("JPEG SOF marker not found");
}

fn ico_sizes(bytes: &[u8]) -> Vec<(u32, u32)> {
    assert!(bytes.len() >= 6);
    assert_eq!(&bytes[..4], &[0, 0, 1, 0]);
    let count = usize::from(u16::from_le_bytes(bytes[4..6].try_into().unwrap()));
    let mut sizes = Vec::with_capacity(count);
    for i in 0..count {
        let off = 6 + i * 16;
        let w = if bytes[off] == 0 {
            256
        } else {
            u32::from(bytes[off])
        };
        let h = if bytes[off + 1] == 0 {
            256
        } else {
            u32::from(bytes[off + 1])
        };
        sizes.push((w, h));
    }
    sizes
}

#[test]
fn static_index_html_declares_og_twitter_and_theme_color_fallbacks() {
    let html = include_str!("../index.html");
    for required in [
        "name=\"theme-color\" content=\"#09090b\"",
        "name=\"description\"",
        "property=\"og:type\" content=\"website\"",
        "property=\"og:site_name\" content=\"Vmux\"",
        "property=\"og:title\" content=\"Vmux — Browser + Agent + Tools\"",
        "property=\"og:image\" content=\"https://vmux.ai/og-v2.jpg\"",
        "property=\"og:image:type\" content=\"image/jpeg\"",
        "property=\"og:image:width\" content=\"1200\"",
        "property=\"og:image:height\" content=\"630\"",
        "name=\"twitter:card\" content=\"summary_large_image\"",
        "name=\"twitter:image\" content=\"https://vmux.ai/og-v2.jpg\"",
        "rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg?v=2\"",
        "rel=\"icon\" href=\"/favicon.ico?v=2\" sizes=\"any\"",
        "rel=\"icon\" type=\"image/png\" sizes=\"64x64\" href=\"/favicon.png?v=2\"",
        "rel=\"apple-touch-icon\" sizes=\"180x180\" href=\"/apple-touch-icon.png?v=2\"",
    ] {
        assert!(
            html.contains(required),
            "website/index.html missing required static metadata: {required}"
        );
    }

    let app_rs = include_str!("../src/app.rs");
    for required in [
        "href: \"/favicon.svg?v=2\"",
        "href: \"/favicon.ico?v=2\"",
        "href: \"/favicon.png?v=2\"",
        "href: \"/apple-touch-icon.png?v=2\"",
    ] {
        assert!(
            app_rs.contains(required),
            "website/src/app.rs missing versioned favicon link: {required}"
        );
    }
}

#[test]
fn og_and_favicon_assets_match_dimensions_and_whatsapp_size_budget() {
    let public = Path::new(env!("CARGO_MANIFEST_DIR")).join("public");

    let og_jpg = std::fs::read(public.join("og-v2.jpg")).expect("missing public/og-v2.jpg");
    assert_eq!(jpeg_dimensions(&og_jpg), (1200, 630));
    assert!(
        og_jpg.len() < 200 * 1024,
        "public/og-v2.jpg is {} bytes; must stay under 200 KB for WhatsApp previews",
        og_jpg.len()
    );

    let og_png = std::fs::read(public.join("og.png")).expect("missing public/og.png");
    assert_eq!(png_dimensions(&og_png), (1200, 630));

    let apple_touch = std::fs::read(public.join("apple-touch-icon.png"))
        .expect("missing public/apple-touch-icon.png");
    assert_eq!(png_header(&apple_touch), (180, 180, 2));

    let favicon_png =
        std::fs::read(public.join("favicon.png")).expect("missing public/favicon.png");
    assert_eq!(png_header(&favicon_png), (64, 64, 6));

    let favicon_ico =
        std::fs::read(public.join("favicon.ico")).expect("missing public/favicon.ico");
    assert_eq!(ico_sizes(&favicon_ico), vec![(16, 16), (32, 32), (48, 48)]);

    let logo_dark_svg = std::fs::read_to_string(public.join("logo-dark.svg"))
        .expect("missing public/logo-dark.svg");
    let favicon_svg =
        std::fs::read_to_string(public.join("favicon.svg")).expect("missing public/favicon.svg");
    assert_eq!(favicon_svg, logo_dark_svg);
    assert!(favicon_svg.contains("fill=\"#09090b\""));
    assert!(favicon_svg.contains("stroke=\"#2e2e36\""));
    assert!(favicon_svg.contains("rx=\"22\""));
    assert!(favicon_svg.contains("opacity=\"0.5\""));
    assert!(!favicon_svg.contains("prefers-color-scheme"));
}
