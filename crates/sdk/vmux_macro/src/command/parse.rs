use proc_macro2::TokenStream;
use quote::ToTokens;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Attribute, Expr, Field, Ident, LitStr, Path, Token, braced};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandKind {
    UnitBinding,
    ManualBinding,
    ManualMessage,
    SingleMessage,
    DirectMapping,
    FieldMapping,
}

pub(super) struct CommandKey {
    literal: Option<LitStr>,
    path: Option<Path>,
}

impl CommandKey {
    pub(super) fn from_literal(literal: LitStr) -> Self {
        Self {
            literal: Some(literal),
            path: None,
        }
    }

    pub(super) fn from_path(path: Path) -> Self {
        Self {
            literal: None,
            path: Some(path),
        }
    }
}

impl ToTokens for CommandKey {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        if let Some(literal) = &self.literal {
            literal.to_tokens(tokens);
        } else if let Some(path) = &self.path {
            path.to_tokens(tokens);
        }
    }
}

pub(super) struct MappingArm {
    pub(super) id: CommandKey,
    pub(super) expr: Expr,
}

impl Parse for MappingArm {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let id = if input.peek(LitStr) {
            CommandKey::from_literal(input.parse()?)
        } else {
            CommandKey::from_path(input.parse()?)
        };
        input.parse::<Token![=>]>()?;
        let expr: Expr = input.parse()?;
        Ok(Self { id, expr })
    }
}

pub(super) struct Args {
    pub(super) kind: CommandKind,
    pub(super) id: Option<LitStr>,
    pub(super) owner: Option<Path>,
    pub(super) decode: bool,
    pub(super) single: Option<CommandKey>,
    pub(super) field: Option<Ident>,
    pub(super) arms: Vec<MappingArm>,
}

impl Args {
    fn set_kind(&mut self, next: CommandKind, span: proc_macro2::Span) -> syn::Result<()> {
        if self.kind == CommandKind::UnitBinding || self.kind == next {
            self.kind = next;
            return Ok(());
        }
        Err(syn::Error::new(span, "conflicting command attribute forms"))
    }

    fn parse_keyword_item(&mut self, input: ParseStream<'_>) -> syn::Result<()> {
        let key: Ident = input.parse()?;
        if key == "message" && !input.peek(Token![=]) {
            return self.set_kind(CommandKind::ManualMessage, key.span());
        }
        if key == "binding" && !input.peek(Token![=]) {
            return self.set_kind(CommandKind::ManualBinding, key.span());
        }
        if key == "decode" && !input.peek(Token![=]) {
            if self.decode {
                return Err(syn::Error::new_spanned(key, "duplicate `decode` option"));
            }
            self.decode = true;
            return Ok(());
        }
        if !input.peek(Token![=]) {
            let span = key.span();
            self.set_kind(CommandKind::SingleMessage, span)?;
            if self.single.is_some() {
                return Err(syn::Error::new(span, "duplicate command id"));
            }
            self.single = Some(CommandKey::from_path(Path::from(key)));
            return Ok(());
        }
        input.parse::<Token![=]>()?;
        if key == "id" {
            self.id = Some(input.parse()?);
            return Ok(());
        }
        if key == "owner" {
            self.owner = Some(input.parse()?);
            return Ok(());
        }
        if input.peek(syn::token::Brace) {
            let content;
            braced!(content in input);
            let parsed: Punctuated<MappingArm, Token![,]> =
                content.parse_terminated(MappingArm::parse, Token![,])?;
            if parsed.is_empty() {
                return Err(syn::Error::new_spanned(
                    key,
                    "command field mapping must have at least one arm",
                ));
            }
            self.set_kind(CommandKind::FieldMapping, key.span())?;
            if self.field.is_some() {
                return Err(syn::Error::new_spanned(
                    key,
                    "only one mapped command field is supported",
                ));
            }
            self.field = Some(key);
            self.arms = parsed.into_iter().collect();
            return Ok(());
        }
        Err(syn::Error::new_spanned(key, "unknown command option"))
    }
}

impl Parse for Args {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self {
            kind: CommandKind::UnitBinding,
            id: None,
            owner: None,
            decode: false,
            single: None,
            field: None,
            arms: Vec::new(),
        };
        while !input.is_empty() {
            if input.peek(LitStr) {
                let literal: LitStr = input.parse()?;
                let span = literal.span();
                if input.peek(Token![=>]) {
                    input.parse::<Token![=>]>()?;
                    let expr: Expr = input.parse()?;
                    args.set_kind(CommandKind::DirectMapping, span)?;
                    args.arms.push(MappingArm {
                        id: CommandKey::from_literal(literal),
                        expr,
                    });
                } else {
                    args.set_kind(CommandKind::SingleMessage, span)?;
                    if args.single.is_some() {
                        return Err(syn::Error::new(span, "duplicate command id"));
                    }
                    args.single = Some(CommandKey::from_literal(literal));
                }
            } else if input.peek(Ident) && !input.peek2(Token![::]) && !input.peek2(Token![=>]) {
                args.parse_keyword_item(input)?;
            } else {
                let path: Path = input.parse()?;
                let span = path
                    .segments
                    .first()
                    .map_or_else(proc_macro2::Span::call_site, |segment| segment.ident.span());
                if input.peek(Token![=>]) {
                    input.parse::<Token![=>]>()?;
                    let expr: Expr = input.parse()?;
                    args.set_kind(CommandKind::DirectMapping, span)?;
                    args.arms.push(MappingArm {
                        id: CommandKey::from_path(path),
                        expr,
                    });
                } else {
                    args.set_kind(CommandKind::SingleMessage, span)?;
                    if args.single.is_some() {
                        return Err(syn::Error::new(span, "duplicate command id"));
                    }
                    args.single = Some(CommandKey::from_path(path));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(args)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FieldKind {
    Caller,
    Value,
    Argument,
}

pub(super) struct FieldSpec {
    pub(super) kind: FieldKind,
    pub(super) has_attr: bool,
    pub(super) arg_name: Option<LitStr>,
    pub(super) value_expr: Option<Expr>,
    pub(super) has_default: bool,
    pub(super) default_expr: Option<Expr>,
}

impl FieldSpec {
    pub(super) fn parse(field: &mut Field) -> syn::Result<Self> {
        let mut spec = Self {
            kind: FieldKind::Argument,
            has_attr: false,
            arg_name: None,
            value_expr: None,
            has_default: false,
            default_expr: None,
        };
        let mut extracted: Vec<Attribute> = Vec::new();
        field.attrs.retain(|attr| {
            if attr.path().is_ident("command") {
                extracted.push(attr.clone());
                false
            } else {
                true
            }
        });
        for attr in extracted {
            spec.has_attr = true;
            attr.parse_args_with(|input: ParseStream<'_>| spec.parse_meta(input))?;
        }
        Ok(spec)
    }

    fn parse_meta(&mut self, input: ParseStream<'_>) -> syn::Result<()> {
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                "caller" if !input.peek(Token![=]) => {
                    if self.kind != FieldKind::Argument
                        || self.arg_name.is_some()
                        || self.has_default
                    {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`caller` cannot be combined with other field options",
                        ));
                    }
                    self.kind = FieldKind::Caller;
                }
                "value" => {
                    input.parse::<Token![=]>()?;
                    let expr: Expr = input.parse()?;
                    if self.kind != FieldKind::Argument
                        || self.arg_name.is_some()
                        || self.has_default
                    {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`value` cannot be combined with other field options",
                        ));
                    }
                    self.kind = FieldKind::Value;
                    self.value_expr = Some(expr);
                }
                "arg" => {
                    input.parse::<Token![=]>()?;
                    if self.kind != FieldKind::Argument {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`arg` cannot be combined with `caller` or `value`",
                        ));
                    }
                    self.arg_name = Some(input.parse()?);
                }
                "default" => {
                    if self.kind != FieldKind::Argument {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`default` cannot be combined with `caller` or `value`",
                        ));
                    }
                    self.has_default = true;
                    if input.peek(Token![=]) {
                        input.parse::<Token![=]>()?;
                        self.default_expr = Some(input.parse()?);
                    }
                }
                _ => return Err(syn::Error::new_spanned(key, "unknown command field option")),
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(())
    }
}
