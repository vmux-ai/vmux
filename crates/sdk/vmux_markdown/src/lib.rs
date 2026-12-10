#[cfg(feature = "html")]
pub use driver::HtmlRenderer;
pub use driver::{
    Block, BlockAnchor, CodeBlock, DocumentLink, FrontmatterMetadata, FrontmatterProperty,
    FrontmatterSlot, Heading, Inline, InlineSource, InlineSpanKind, InlineSpanNode, LinkSyntax,
    ListItem, MarkdownDocument, MarkdownParser, PositionedBlock, PropertyKind, TableAlign,
};
pub use map::{
    MAP_VIEWPORT_HEIGHT, MAP_VIEWPORT_WIDTH, MapStop, MapTile, MapViewport, ProjectedPin,
};
#[cfg(feature = "html")]
pub use rich::RichHtml;

pub use url::{MarkdownUrl, RichLinkLabel, TextUrlParts};

mod driver;
mod map;
#[cfg(feature = "html")]
mod rich;
mod url;
