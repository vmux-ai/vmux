#[cfg(feature = "html")]
pub use driver::HtmlRenderer;
pub use driver::{
    Block, BlockAnchor, CodeBlock, DocumentLink, FrontmatterMetadata, FrontmatterProperty,
    FrontmatterSlot, Heading, Inline, InlineSource, InlineSpanKind, InlineSpanNode, LinkSyntax,
    ListItem, MarkdownDocument, MarkdownParser, PositionedBlock, PropertyKind, TableAlign,
};
#[cfg(feature = "html")]
pub use rich::RichHtml;

pub use url::{MarkdownUrl, RichLinkLabel, TextUrlParts};

mod driver;
#[cfg(feature = "html")]
mod rich;
mod url;
