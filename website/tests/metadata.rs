use std::fs;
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

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn read_bits(&mut self, count: usize) -> u32 {
        let mut value = 0u32;
        for i in 0..count {
            let byte = self.data[self.bit_pos / 8];
            let bit = (byte >> (self.bit_pos % 8)) & 1;
            value |= u32::from(bit) << i;
            self.bit_pos += 1;
        }
        value
    }

    fn align_byte(&mut self) {
        let rem = self.bit_pos % 8;
        if rem != 0 {
            self.bit_pos += 8 - rem;
        }
    }

    fn read_u16_le(&mut self) -> u16 {
        self.align_byte();
        let idx = self.bit_pos / 8;
        self.bit_pos += 16;
        u16::from_le_bytes([self.data[idx], self.data[idx + 1]])
    }
}

struct HuffmanTree {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffmanTree {
    fn from_lengths(lengths: &[u8]) -> Self {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 0 {
                counts[usize::from(len)] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..16 {
            offsets[bits] = total;
            total += counts[bits];
        }
        let mut symbols = vec![0u16; usize::from(total)];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let slot = usize::from(offsets[usize::from(len)]);
                symbols[slot] = sym as u16;
                offsets[usize::from(len)] += 1;
            }
        }
        Self { counts, symbols }
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> u16 {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for bits in 1..16 {
            code |= reader.read_bits(1) as i32;
            let count = i32::from(self.counts[bits]);
            if code - count < first {
                return self.symbols[(index + (code - first)) as usize];
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        panic!("invalid Huffman code in PNG IDAT stream");
    }
}

fn read_dynamic_trees(reader: &mut BitReader<'_>) -> (HuffmanTree, HuffmanTree) {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = reader.read_bits(5) as usize + 257;
    let hdist = reader.read_bits(5) as usize + 1;
    let hclen = reader.read_bits(4) as usize + 4;
    let mut cl_lengths = [0u8; 19];
    for i in 0..hclen {
        cl_lengths[ORDER[i]] = reader.read_bits(3) as u8;
    }
    let cl_tree = HuffmanTree::from_lengths(&cl_lengths);
    let mut lengths = Vec::with_capacity(hlit + hdist);
    while lengths.len() < hlit + hdist {
        match cl_tree.decode(reader) {
            sym @ 0..=15 => lengths.push(sym as u8),
            16 => {
                let prev = *lengths
                    .last()
                    .expect("repeat length without previous value");
                let repeat = reader.read_bits(2) as usize + 3;
                lengths.resize(lengths.len() + repeat, prev);
            }
            17 => {
                let repeat = reader.read_bits(3) as usize + 3;
                lengths.resize(lengths.len() + repeat, 0);
            }
            18 => {
                let repeat = reader.read_bits(7) as usize + 11;
                lengths.resize(lengths.len() + repeat, 0);
            }
            other => panic!("unexpected code-length symbol {other}"),
        }
    }
    (
        HuffmanTree::from_lengths(&lengths[..hlit]),
        HuffmanTree::from_lengths(&lengths[hlit..]),
    )
}

fn inflate_huffman_block(
    reader: &mut BitReader<'_>,
    lit_tree: &HuffmanTree,
    dist_tree: &HuffmanTree,
    out: &mut Vec<u8>,
) {
    const LEN_BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [usize; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [usize; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [usize; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    loop {
        let sym = usize::from(lit_tree.decode(reader));
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            break;
        } else {
            let len_idx = sym - 257;
            let len = LEN_BASE[len_idx] + reader.read_bits(LEN_EXTRA[len_idx]) as usize;
            let dist_idx = usize::from(dist_tree.decode(reader));
            let dist = DIST_BASE[dist_idx] + reader.read_bits(DIST_EXTRA[dist_idx]) as usize;
            for _ in 0..len {
                let byte = out[out.len() - dist];
                out.push(byte);
            }
        }
    }
}

fn inflate_zlib(zlib: &[u8]) -> Vec<u8> {
    assert!(zlib.len() >= 6);
    assert_eq!(zlib[0] & 0x0f, 8);
    let mut reader = BitReader {
        data: &zlib[2..],
        bit_pos: 0,
    };
    let mut out = Vec::new();
    loop {
        let bfinal = reader.read_bits(1);
        match reader.read_bits(2) {
            0 => {
                let len = usize::from(reader.read_u16_le());
                let _nlen = reader.read_u16_le();
                let start = reader.bit_pos / 8;
                out.extend_from_slice(&reader.data[start..start + len]);
                reader.bit_pos += len * 8;
            }
            1 => {
                let mut lit = [0u8; 288];
                lit[..144].fill(8);
                lit[144..256].fill(9);
                lit[256..280].fill(7);
                lit[280..288].fill(8);
                let dist = [5u8; 32];
                let lit_tree = HuffmanTree::from_lengths(&lit);
                let dist_tree = HuffmanTree::from_lengths(&dist);
                inflate_huffman_block(&mut reader, &lit_tree, &dist_tree, &mut out);
            }
            2 => {
                let (lit_tree, dist_tree) = read_dynamic_trees(&mut reader);
                inflate_huffman_block(&mut reader, &lit_tree, &dist_tree, &mut out);
            }
            other => panic!("invalid deflate block type {other}"),
        }
        if bfinal == 1 {
            break;
        }
    }
    out
}

fn decode_rgba_png(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let (width, height, color_type) = png_header(bytes);
    assert_eq!(color_type, 6, "expected 8-bit RGBA PNG");
    let mut idat = Vec::new();
    let mut pos = 8;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        if kind == b"IDAT" {
            idat.extend_from_slice(&bytes[pos + 8..pos + 8 + len]);
        }
        pos += 12 + len;
    }
    let raw = inflate_zlib(&idat);
    let stride = width as usize * 4;
    let mut pixels = vec![0u8; height as usize * stride];
    for y in 0..height as usize {
        let row_start = y * (stride + 1);
        let filter = raw[row_start];
        let src = &raw[row_start + 1..row_start + 1 + stride];
        let dst_off = y * stride;
        for x in 0..stride {
            let a = if x >= 4 { pixels[dst_off + x - 4] } else { 0 };
            let b = if y > 0 {
                pixels[dst_off - stride + x]
            } else {
                0
            };
            let c = if x >= 4 && y > 0 {
                pixels[dst_off - stride + x - 4]
            } else {
                0
            };
            let pred = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => {
                    let p = i32::from(a) + i32::from(b) - i32::from(c);
                    let pa = (p - i32::from(a)).abs();
                    let pb = (p - i32::from(b)).abs();
                    let pc = (p - i32::from(c)).abs();
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                other => panic!("unsupported PNG filter {other}"),
            };
            pixels[dst_off + x] = src[x].wrapping_add(pred);
        }
    }
    (width, height, pixels)
}

fn rgba_pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = (y as usize * width as usize + x as usize) * 4;
    pixels[idx..idx + 4].try_into().unwrap()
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
        "rel=\"icon\" href=\"/favicon.ico?v=4\" sizes=\"32x32\"",
        "rel=\"icon\" id=\"vmux-favicon-svg\" type=\"image/svg+xml\" href=\"/favicon.svg?v=4\"",
        "rel=\"apple-touch-icon\" sizes=\"180x180\" href=\"/apple-touch-icon.png?v=4\"",
        "/favicon-dark.png?v=4",
        "/favicon.png?v=4",
    ] {
        assert!(
            html.contains(required),
            "website/index.html missing required static metadata: {required}"
        );
    }
    assert!(
        !html.contains("media=\"(prefers-color-scheme: light)\"")
            || !html.contains("rel=\"icon\" type=\"image/png\""),
        "website/index.html must not rely on static media-filtered PNG icon links ignored by Safari"
    );

    let app_rs = include_str!("../src/app.rs");
    assert!(
        !app_rs.contains("rel: \"icon\""),
        "website/src/app.rs must not emit duplicate icon links that override index.html favicon selection"
    );
}

#[test]
fn og_and_favicon_assets_match_dimensions_and_whatsapp_size_budget() {
    let public = Path::new(env!("CARGO_MANIFEST_DIR")).join("public");

    let og_jpg = fs::read(public.join("og-v2.jpg")).expect("missing public/og-v2.jpg");
    assert_eq!(jpeg_dimensions(&og_jpg), (1200, 630));
    assert!(
        og_jpg.len() < 200 * 1024,
        "public/og-v2.jpg is {} bytes; must stay under 200 KB for WhatsApp previews",
        og_jpg.len()
    );

    let og_png = fs::read(public.join("og.png")).expect("missing public/og.png");
    assert_eq!(png_dimensions(&og_png), (1200, 630));

    let apple_touch =
        fs::read(public.join("apple-touch-icon.png")).expect("missing public/apple-touch-icon.png");
    assert_eq!(png_header(&apple_touch), (180, 180, 2));

    let favicon_png = fs::read(public.join("favicon.png")).expect("missing public/favicon.png");
    assert_eq!(png_header(&favicon_png), (64, 64, 6));
    let (w, h, light_pixels) = decode_rgba_png(&favicon_png);
    for (cx, cy) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
        assert_eq!(
            rgba_pixel(&light_pixels, w, cx, cy)[3],
            0,
            "favicon.png corner ({cx}, {cy}) must be transparent"
        );
    }

    let favicon_dark_png =
        fs::read(public.join("favicon-dark.png")).expect("missing public/favicon-dark.png");
    assert_eq!(png_header(&favicon_dark_png), (64, 64, 6));
    let (dw, dh, dark_pixels) = decode_rgba_png(&favicon_dark_png);
    for (cx, cy) in [(0, 0), (dw - 1, 0), (0, dh - 1), (dw - 1, dh - 1)] {
        assert_eq!(
            rgba_pixel(&dark_pixels, dw, cx, cy)[3],
            0,
            "favicon-dark.png corner ({cx}, {cy}) must be transparent"
        );
    }
    assert_ne!(light_pixels, dark_pixels);

    let favicon_ico = fs::read(public.join("favicon.ico")).expect("missing public/favicon.ico");
    assert_eq!(ico_sizes(&favicon_ico), vec![(16, 16), (32, 32), (48, 48)]);
    let ico_32_off =
        u32::from_le_bytes(favicon_ico[6 + 16 + 12..6 + 16 + 16].try_into().unwrap()) as usize;
    let ico_32_len =
        u32::from_le_bytes(favicon_ico[6 + 16 + 8..6 + 16 + 12].try_into().unwrap()) as usize;
    let (iw, ih, ico_pixels) = decode_rgba_png(&favicon_ico[ico_32_off..ico_32_off + ico_32_len]);
    for (cx, cy) in [(0, 0), (iw - 1, 0), (0, ih - 1), (iw - 1, ih - 1)] {
        assert_eq!(
            rgba_pixel(&ico_pixels, iw, cx, cy)[3],
            0,
            "favicon.ico corner ({cx}, {cy}) must be transparent"
        );
    }
    let opaque_ico_luma: Vec<u16> = ico_pixels
        .chunks_exact(4)
        .filter(|px| px[3] > 200)
        .map(|px| (u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2])) / 3)
        .collect();
    assert!(!opaque_ico_luma.is_empty());
    let avg_ico_luma = opaque_ico_luma.iter().copied().sum::<u16>() / opaque_ico_luma.len() as u16;
    assert!(
        (80..=170).contains(&avg_ico_luma),
        "favicon.ico average opaque luminance {avg_ico_luma} must stay mid-gray for both light and dark surfaces"
    );

    let favicon_svg =
        fs::read_to_string(public.join("favicon.svg")).expect("missing public/favicon.svg");
    assert!(!favicon_svg.contains("<rect"));
    assert!(favicon_svg.contains("@media (prefers-color-scheme: dark)"));
    assert!(favicon_svg.contains("#09090b"));
    assert!(favicon_svg.contains("#f4f4f5"));
    assert!(favicon_svg.contains("opacity=\"0.5\""));
}
