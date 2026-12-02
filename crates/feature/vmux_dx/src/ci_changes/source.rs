use proc_macro2::{Group, LineColumn, Span, TokenStream, TokenTree};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Attribute, Expr, ImplItem, Item, Meta, Token, TraitItem};

use super::condition::{AttributeMeta, Condition};
use crate::Result;

pub(super) struct Source {
    tokens: TokenStream,
    excluded: Vec<Range>,
    platform: Vec<Range>,
}

impl Source {
    pub(super) fn parse(text: &str) -> Result<Self> {
        let tokens: TokenStream = text
            .parse::<TokenStream>()
            .map_err(|error| error.to_string())?;
        let file: syn::File = syn::parse2(tokens.clone())?;
        let mut collector = Collector::default();
        collector.inspect(&file.attrs, file.span());
        collector.visit_file(&file);
        Ok(Self {
            tokens,
            excluded: collector.excluded,
            platform: collector.platform,
        })
    }

    pub(super) fn changed(&self, other: &Self) -> bool {
        self.filtered(&self.excluded, false) != other.filtered(&other.excluded, false)
            || self.filtered(&self.platform, true) != other.filtered(&other.platform, true)
    }

    fn filtered(&self, ranges: &[Range], retain: bool) -> String {
        Range::filter(self.tokens.clone(), ranges, retain).to_string()
    }
}

struct Range {
    start: LineColumn,
    end: LineColumn,
}

impl Range {
    fn of(span: Span) -> Self {
        Self {
            start: span.start(),
            end: span.end(),
        }
    }

    fn contains(&self, span: Span) -> bool {
        self.start <= span.start() && span.end() <= self.end
    }

    fn filter(tokens: TokenStream, ranges: &[Self], retain: bool) -> TokenStream {
        let mut result = TokenStream::new();
        for token in tokens {
            let included = ranges.iter().any(|range| range.contains(token.span()));
            if included {
                if retain {
                    result.extend([token]);
                }
                continue;
            }
            if let TokenTree::Group(group) = token {
                let inner = Self::filter(group.stream(), ranges, retain);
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
        result
    }
}

#[derive(Default)]
struct Collector {
    excluded: Vec<Range>,
    platform: Vec<Range>,
}

impl Collector {
    fn inspect(&mut self, attributes: &[Attribute], span: Span) {
        for attribute in attributes {
            if !attribute.path().is_ident("cfg") && !attribute.path().is_ident("cfg_attr") {
                continue;
            }
            if AttributeMeta::new(&attribute.meta).is_platform() {
                self.platform.push(Range::of(span));
            }
            let Meta::List(list) = &attribute.meta else {
                continue;
            };
            let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                continue;
            };
            let Some(condition) = parts.first() else {
                continue;
            };
            if attribute.path().is_ident("cfg")
                && parts.len() == 1
                && Condition::new(condition).of() == Some(false)
            {
                self.excluded.push(Range::of(span));
            }
        }
    }
}

impl<'ast> Visit<'ast> for Collector {
    fn visit_block(&mut self, node: &'ast syn::Block) {
        let mut predicates = Predicates::default();
        predicates.visit_block(node);
        if predicates.platform {
            self.platform.push(Range::of(node.span()));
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
        self.inspect(attributes, node.span());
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
        self.inspect(attributes, node.span());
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
        self.inspect(attributes, node.span());
        visit::visit_trait_item(self, node);
    }

    fn visit_field(&mut self, node: &'ast syn::Field) {
        self.inspect(&node.attrs, node.span());
        visit::visit_field(self, node);
    }

    fn visit_variant(&mut self, node: &'ast syn::Variant) {
        self.inspect(&node.attrs, node.span());
        visit::visit_variant(self, node);
    }

    fn visit_local(&mut self, node: &'ast syn::Local) {
        self.inspect(&node.attrs, node.span());
        visit::visit_local(self, node);
    }

    fn visit_arm(&mut self, node: &'ast syn::Arm) {
        self.inspect(&node.attrs, node.span());
        visit::visit_arm(self, node);
    }

    fn visit_stmt_macro(&mut self, node: &'ast syn::StmtMacro) {
        self.inspect(&node.attrs, node.span());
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
        self.inspect(attributes, node.span());
        visit::visit_expr(self, node);
    }
}

#[derive(Clone, Copy, Default)]
struct Predicates {
    platform: bool,
}

impl Predicates {
    fn condition(&mut self, tokens: TokenStream) {
        match syn::parse2::<Meta>(tokens) {
            Ok(meta) => self.platform |= !Condition::new(&meta).portable(),
            Err(_) => self.platform = true,
        }
    }

    fn nested(&mut self, tokens: TokenStream) {
        let mut tokens = tokens.into_iter().peekable();
        while let Some(token) = tokens.next() {
            match token {
                TokenTree::Group(group) => self.nested(group.stream()),
                TokenTree::Ident(ident) if ident == "cfg" => {
                    if !matches!(tokens.peek(), Some(TokenTree::Punct(punct)) if punct.as_char() == '!')
                    {
                        continue;
                    }
                    tokens.next();
                    if let Some(TokenTree::Group(group)) = tokens.next() {
                        self.condition(group.stream());
                    }
                }
                _ => {}
            }
        }
    }
}

impl<'ast> Visit<'ast> for Predicates {
    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if node
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "cfg")
        {
            self.condition(node.tokens.clone());
        }
        self.nested(node.tokens.clone());
        visit::visit_macro(self, node);
    }
}
