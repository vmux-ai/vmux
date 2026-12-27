use std::io;
use std::path::Path;

use bevy_app::{App, Plugin};
use bevy_asset::io::Reader;
use bevy_asset::{AssetApp, AssetLoader, Handle, LoadContext};
use bevy_ecs::prelude::Component;
use bevy_reflect::{Reflect, TypePath};

use crate::core::prelude::CefResponse;

pub(super) struct LocalSchemeAssetLoaderPlugin;

impl Plugin for LocalSchemeAssetLoaderPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<CefResponse>()
            .register_type::<CefResponseHandle>()
            .init_asset::<CefResponse>()
            .init_asset_loader::<CefResponseAssetLoader>();
    }
}

#[derive(Component, Reflect, Debug, Clone)]
#[reflect(Debug)]
pub struct CefResponseHandle(pub Handle<CefResponse>);

#[derive(Default, TypePath)]
pub struct CefResponseAssetLoader;

impl AssetLoader for CefResponseAssetLoader {
    type Asset = CefResponse;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut body = Vec::new();
        let mime_type = get_mime_type(load_context.path().path())
            .unwrap_or("text/html")
            .to_string();
        reader.read_to_end(&mut body).await?;
        Ok(CefResponse {
            mime_type,
            status_code: 200,
            data: body,
        })
    }

    fn extensions(&self) -> &[&str] {
        EXTENSIONS
    }
}

const EXTENSION_MAP: &[(&[&str], &str)] = &[
    (&["htm", "html"], "text/html"),
    (&["txt"], "text/plain"),
    (&["css"], "text/css"),
    (&["csv"], "text/csv"),
    (&["js"], "text/javascript"),
    (&["jpeg", "jpg"], "image/jpeg"),
    (&["png"], "image/png"),
    (&["gif"], "image/gif"),
    (&["bmp"], "image/bmp"),
    (&["svg"], "image/svg+xml"),
    (&["json"], "application/json"),
    (&["pdf"], "application/pdf"),
    (&["zip"], "application/zip"),
    (&["lzh"], "application/x-lzh"),
    (&["tar"], "application/x-tar"),
    (&["wasm"], "application/wasm"),
    (&["mp3"], "audio/mp3"),
    (&["mp4"], "video/mp4"),
    (&["mpeg", "mpg"], "video/mpeg"),
    (&["ogg"], "audio/ogg"),
    (&["opus"], "audio/opus"),
    (&["webm"], "video/webm"),
    (&["flac"], "audio/flac"),
    (&["wav"], "audio/wav"),
    (&["m4a"], "audio/mp4"),
    (&["mov"], "video/quicktime"),
    (&["wmv"], "video/x-ms-wmv"),
    (&["aac"], "audio/aac"),
    (&["abw"], "application/x-abiword"),
    (&["arc"], "application/x-freearc"),
    (&["avi"], "video/m-msvideo"),
    (&["azw"], "application/vnd.amazon.ebook"),
    (&["bin"], "application/octet-stream"),
    (&["bz"], "application/x-bzip"),
    (&["bz2"], "application/x-bzip2"),
    (&["csh"], "application/x-csh"),
    (&["doc"], "application/msword"),
    (
        &["docx"],
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (&["eot"], "application/vnd.ms-fontobject"),
    (&["epub"], "application/epub+zip"),
    (&["gz"], "application/gzip"),
    (&["ico"], "image/vnd.microsoft.icon"),
    (&["ics"], "text/calendar"),
    (&["jar"], "application/java-archive"),
    (&["mid", "midi"], "audio/midi"),
    (&["mpkg"], "application/vnd.apple.installer+xml"),
    (&["odp"], "application/vnd.oasis.opendocument.presentation"),
    (&["ods"], "application/vnd.oasis.opendocument.spreadsheet"),
    (&["odt"], "application/vnd.oasis.opendocument.text"),
    (&["oga"], "audio/ogg"),
    (&["ogv"], "video/ogg"),
    (&["ogx"], "application/ogg"),
    (&["otf"], "font/otf"),
    (&["ppt"], "application/vnd.ms-powerpoint"),
    (
        &["pptx"],
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    (&["rar"], "application/vnd.rar"),
    (&["rtf"], "application/rtf"),
    (&["sh"], "application/x-sh"),
    (&["swf"], "application/x-shockwave-flash"),
    (&["tif", "tiff"], "image/tiff"),
    (&["ttf"], "font/ttf"),
    (&["vsd"], "application/vnd.visio"),
    (&["weba"], "audio/webm"),
    (&["woff"], "font/woff"),
    (&["woff2"], "font/woff2"),
    (&["xhtml"], "application/xhtml+xml"),
    (&["xls"], "application/vnd.ms-excel"),
    (
        &["xlsx"],
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    (&["xml"], "application/xml"),
    (&["xul"], "application/vnd.mozilla.xul+xml"),
    (&["7z"], "application/x-7z-compressed"),
];

const EXTENSIONS: &[&str] = &[
    "htm", "html", "txt", "css", "csv", "js", "jpeg", "jpg", "png", "gif", "bmp", "svg", "json",
    "pdf", "zip", "lzh", "tar", "wasm", "mp3", "mp4", "mpeg", "mpg", "ogg", "opus", "webm", "flac",
    "wav", "m4a", "mov", "wmv", "aac", "abw", "arc", "avi", "azw", "bin", "bz", "bz2", "csh",
    "doc", "docx", "eot", "epub", "gz", "ico", "ics", "jar", "mid", "midi", "mpkg", "odp", "ods",
    "odt", "oga", "ogv", "ogx", "otf", "ppt", "pptx", "rar", "rtf", "sh", "swf", "tif", "tiff",
    "ttf", "vsd", "weba", "woff", "woff2", "xhtml", "xls", "xlsx", "xml", "xul", "7z",
];

fn get_mime_type(path: &Path) -> Option<&str> {
    let ext = path.extension()?.to_str()?;
    EXTENSION_MAP
        .iter()
        .find(|(extensions, _)| extensions.iter().any(|e| e == &ext))
        .map(|(_, mime)| *mime)
}
