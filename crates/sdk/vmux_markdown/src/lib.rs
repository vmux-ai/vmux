#[cfg(feature = "html")]
pub use driver::HtmlRenderer;
pub use driver::{
    Block, BlockAnchor, CodeBlock, DocumentLink, FrontmatterMetadata, FrontmatterProperty,
    FrontmatterSlot, Heading, Inline, InlineSource, InlineSpanKind, InlineSpanNode, LinkSyntax,
    ListItem, MarkdownDocument, MarkdownParser, PositionedBlock, PropertyKind, TableAlign,
};

pub use url::MarkdownUrl;

mod driver;
mod url;
