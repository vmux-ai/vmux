use std::error::Error;

use proc_macro2::{Group, LineColumn, Span, TokenStream, TokenTree};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ImplItem, Item, Meta, Token, TraitItem};

use super::condition::{ConditionEvaluation, PlatformMeta, PortableCondition};
use crate::Result;

pub(super) struct Source {
    tokens: TokenStream,
    excluded: Vec<Range>,
    platform: Vec<Range>,
}

impl TryFrom<&str> for Source {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(text: &str) -> Result<Self> {
        let tokens: TokenStream = text
            .parse::<TokenStream>()
            .map_err(|error| error.to_string())?;
        let file: syn::File = syn::parse2(tokens.clone())?;
        let mut collector = Collector::default();
        collector.extend([(file.attrs.as_slice(), file.span())]);
        collector.visit_file(&file);
        Ok(Self {
            tokens,
            excluded: collector.excluded,
            platform: collector.platform,
        })
    }
}

impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        FilteredTokens::from((self.tokens.clone(), self.excluded.as_slice(), false))
            .0
            .to_string()
            == FilteredTokens::from((other.tokens.clone(), other.excluded.as_slice(), false))
                .0
                .to_string()
            && FilteredTokens::from((self.tokens.clone(), self.platform.as_slice(), true))
                .0
                .to_string()
                == FilteredTokens::from((other.tokens.clone(), other.platform.as_slice(), true))
                    .0
                    .to_string()
    }
}

struct Range {
    start: LineColumn,
    end: LineColumn,
}

impl From<Span> for Range {
    fn from(span: Span) -> Self {
        Self {
            start: span.start(),
            end: span.end(),
        }
    }
}

struct FilteredTokens(TokenStream);

impl From<(TokenStream, &[Range], bool)> for FilteredTokens {
    fn from((tokens, ranges, retain): (TokenStream, &[Range], bool)) -> Self {
        let mut result = TokenStream::new();
        for token in tokens {
            let span = token.span();
            let included = ranges
                .iter()
                .any(|range| range.start <= span.start() && span.end() <= range.end);
            if included {
                if retain {
                    result.extend([token]);
                }
                continue;
            }
            if let TokenTree::Group(group) = token {
                let inner = Self::from((group.stream(), ranges, retain)).0;
                if retain && inner.is_empty() {
                    continue;
                }
                let mut replacement = Group::new(group.delimiter(), inner);
                replacement.set_span(group.span());
                result.extend([TokenTree::Group(replacement)]);
            } else if !retain {
                result.extend([token]);
            }
        }
        Self(result)
    }
}

#[derive(Default)]
struct Collector {
    excluded: Vec<Range>,
    platform: Vec<Range>,
}

impl<'a> Extend<(&'a [Attribute], Span)> for Collector {
    fn extend<T: IntoIterator<Item = (&'a [Attribute], Span)>>(&mut self, iter: T) {
        for (attributes, span) in iter {
            for attribute in attributes {
                if !attribute.path().is_ident("cfg") && !attribute.path().is_ident("cfg_attr") {
                    continue;
                }
                if PlatformMeta::from(&attribute.meta).0 {
                    self.platform.push(Range::from(span));
                }
                let Meta::List(list) = &attribute.meta else {
                    continue;
                };
                let Ok(parts) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                else {
                    continue;
                };
                let Some(condition) = parts.first() else {
                    continue;
                };
                if attribute.path().is_ident("cfg")
                    && parts.len() == 1
                    && ConditionEvaluation::from((condition, false)).0 == Some(false)
                {
                    self.excluded.push(Range::from(span));
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for Collector {
    fn visit_block(&mut self, node: &'ast syn::Block) {
        let mut predicates = Predicates::default();
        predicates.visit_block(node);
        if predicates.platform {
            self.platform.push(Range::from(node.span()));
        }
        visit::visit_block(self, node);
    }

    fn visit_item(&mut self, node: &'ast Item) {
        let attributes: &[Attribute] = match node {
            Item::Const(node) => &node.attrs,
            Item::Enum(node) => &node.attrs,
            Item::ExternCrate(node) => &node.attrs,
            Item::Fn(node) => &node.attrs,
            Item::ForeignMod(node) => &node.attrs,
            Item::Impl(node) => &node.attrs,
            Item::Macro(node) => &node.attrs,
            Item::Mod(node) => &node.attrs,
            Item::Static(node) => &node.attrs,
            Item::Struct(node) => &node.attrs,
            Item::Trait(node) => &node.attrs,
            Item::TraitAlias(node) => &node.attrs,
            Item::Type(node) => &node.attrs,
            Item::Union(node) => &node.attrs,
            Item::Use(node) => &node.attrs,
            _ => &[],
        };
        self.extend([(attributes, node.span())]);
        visit::visit_item(self, node);
    }

    fn visit_impl_item(&mut self, node: &'ast ImplItem) {
        let attributes: &[Attribute] = match node {
            ImplItem::Const(node) => &node.attrs,
            ImplItem::Fn(node) => &node.attrs,
            ImplItem::Type(node) => &node.attrs,
            ImplItem::Macro(node) => &node.attrs,
            _ => &[],
        };
        self.extend([(attributes, node.span())]);
        visit::visit_impl_item(self, node);
    }

    fn visit_trait_item(&mut self, node: &'ast TraitItem) {
        let attributes: &[Attribute] = match node {
            TraitItem::Const(node) => &node.attrs,
            TraitItem::Fn(node) => &node.attrs,
            TraitItem::Type(node) => &node.attrs,
            TraitItem::Macro(node) => &node.attrs,
            _ => &[],
        };
        self.extend([(attributes, node.span())]);
        visit::visit_trait_item(self, node);
    }

    fn visit_field(&mut self, node: &'ast syn::Field) {
        self.extend([(node.attrs.as_slice(), node.span())]);
        visit::visit_field(self, node);
    }

    fn visit_variant(&mut self, node: &'ast syn::Variant) {
        self.extend([(node.attrs.as_slice(), node.span())]);
        visit::visit_variant(self, node);
    }

    fn visit_local(&mut self, node: &'ast syn::Local) {
        self.extend([(node.attrs.as_slice(), node.span())]);
        visit::visit_local(self, node);
    }

    fn visit_arm(&mut self, node: &'ast syn::Arm) {
        self.extend([(node.attrs.as_slice(), node.span())]);
        visit::visit_arm(self, node);
    }

    fn visit_stmt_macro(&mut self, node: &'ast syn::StmtMacro) {
        self.extend([(node.attrs.as_slice(), node.span())]);
        visit::visit_stmt_macro(self, node);
    }

    fn visit_expr(&mut self, node: &'ast Expr) {
        let attributes: &[Attribute] = match node {
            Expr::Array(node) => &node.attrs,
            Expr::Assign(node) => &node.attrs,
            Expr::Async(node) => &node.attrs,
            Expr::Await(node) => &node.attrs,
            Expr::Binary(node) => &node.attrs,
            Expr::Block(node) => &node.attrs,
            Expr::Break(node) => &node.attrs,
            Expr::Call(node) => &node.attrs,
            Expr::Cast(node) => &node.attrs,
            Expr::Closure(node) => &node.attrs,
            Expr::Const(node) => &node.attrs,
            Expr::Continue(node) => &node.attrs,
            Expr::Field(node) => &node.attrs,
            Expr::ForLoop(node) => &node.attrs,
            Expr::Group(node) => &node.attrs,
            Expr::If(node) => &node.attrs,
            Expr::Index(node) => &node.attrs,
            Expr::Infer(node) => &node.attrs,
            Expr::Let(node) => &node.attrs,
            Expr::Lit(node) => &node.attrs,
            Expr::Loop(node) => &node.attrs,
            Expr::Macro(node) => &node.attrs,
            Expr::Match(node) => &node.attrs,
            Expr::MethodCall(node) => &node.attrs,
            Expr::Paren(node) => &node.attrs,
            Expr::Path(node) => &node.attrs,
            Expr::Range(node) => &node.attrs,
            Expr::RawAddr(node) => &node.attrs,
            Expr::Reference(node) => &node.attrs,
            Expr::Repeat(node) => &node.attrs,
            Expr::Return(node) => &node.attrs,
            Expr::Struct(node) => &node.attrs,
            Expr::Try(node) => &node.attrs,
            Expr::TryBlock(node) => &node.attrs,
            Expr::Tuple(node) => &node.attrs,
            Expr::Unary(node) => &node.attrs,
            Expr::Unsafe(node) => &node.attrs,
            Expr::While(node) => &node.attrs,
            Expr::Yield(node) => &node.attrs,
            _ => &[],
        };
        self.extend([(attributes, node.span())]);
        visit::visit_expr(self, node);
    }
}

#[derive(Clone, Copy, Default)]
struct Predicates {
    platform: bool,
}

impl<'ast> Visit<'ast> for Predicates {
    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        let mut check_condition = |tokens: TokenStream| match syn::parse2::<Meta>(tokens) {
            Ok(meta) => self.platform |= !PortableCondition::from(&meta).0,
            Err(_) => self.platform = true,
        };
        if node
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "cfg")
        {
            check_condition(node.tokens.clone());
        }
        let mut stack = vec![node.tokens.clone()];
        while let Some(stream) = stack.pop() {
            let mut tokens = stream.into_iter().peekable();
            while let Some(token) = tokens.next() {
                match token {
                    TokenTree::Group(group) => stack.push(group.stream()),
                    TokenTree::Ident(ident) if ident == "cfg" => {
                        if !matches!(tokens.peek(), Some(TokenTree::Punct(punct)) if punct.as_char() == '!')
                        {
                            continue;
                        }
                        tokens.next();
                        if let Some(TokenTree::Group(group)) = tokens.next() {
                            check_condition(group.stream());
                        }
                    }
                    _ => {}
                }
            }
        }
        visit::visit_macro(self, node);
    }
}
