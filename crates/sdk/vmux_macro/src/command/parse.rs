use proc_macro2::TokenStream;
use quote::ToTokens;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::token::Brace;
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

impl From<LitStr> for CommandKey {
    fn from(literal: LitStr) -> Self {
        Self {
            literal: Some(literal),
            path: None,
        }
    }
}

impl From<Path> for CommandKey {
    fn from(path: Path) -> Self {
        Self {
            literal: None,
            path: Some(path),
        }
    }
}

impl Parse for CommandKey {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.peek(LitStr) {
            Ok(Self::from(input.parse::<LitStr>()?))
        } else {
            Ok(Self::from(input.parse::<Path>()?))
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
        let id: CommandKey = input.parse()?;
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
            let next_kind;
            let span;
            if input.peek(Ident) && !input.peek2(Token![::]) && !input.peek2(Token![=>]) {
                let key: Ident = input.parse()?;
                span = key.span();
                if !input.peek(Token![=]) {
                    if key == "message" {
                        next_kind = Some(CommandKind::ManualMessage);
                    } else if key == "binding" {
                        next_kind = Some(CommandKind::ManualBinding);
                    } else if key == "decode" {
                        if args.decode {
                            return Err(syn::Error::new_spanned(key, "duplicate `decode` option"));
                        }
                        args.decode = true;
                        next_kind = None;
                    } else {
                        if args.single.is_some() {
                            return Err(syn::Error::new(span, "duplicate command id"));
                        }
                        args.single = Some(CommandKey::from(Path::from(key)));
                        next_kind = Some(CommandKind::SingleMessage);
                    }
                } else {
                    input.parse::<Token![=]>()?;
                    if key == "id" {
                        args.id = Some(input.parse()?);
                        next_kind = None;
                    } else if key == "owner" {
                        args.owner = Some(input.parse()?);
                        next_kind = None;
                    } else if input.peek(Brace) {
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
                        if args.field.is_some() {
                            return Err(syn::Error::new_spanned(
                                key,
                                "only one mapped command field is supported",
                            ));
                        }
                        args.field = Some(key);
                        args.arms = parsed.into_iter().collect();
                        next_kind = Some(CommandKind::FieldMapping);
                    } else {
                        return Err(syn::Error::new_spanned(key, "unknown command option"));
                    }
                }
            } else {
                let key: CommandKey = input.parse()?;
                span = key.span();
                if input.peek(Token![=>]) {
                    input.parse::<Token![=>]>()?;
                    let expr: Expr = input.parse()?;
                    args.arms.push(MappingArm { id: key, expr });
                    next_kind = Some(CommandKind::DirectMapping);
                } else {
                    if args.single.is_some() {
                        return Err(syn::Error::new(span, "duplicate command id"));
                    }
                    args.single = Some(key);
                    next_kind = Some(CommandKind::SingleMessage);
                }
            }
            if let Some(next) = next_kind {
                if args.kind != CommandKind::UnitBinding && args.kind != next {
                    return Err(syn::Error::new(span, "conflicting command attribute forms"));
                }
                args.kind = next;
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

impl TryFrom<&mut Field> for FieldSpec {
    type Error = syn::Error;

    fn try_from(field: &mut Field) -> syn::Result<Self> {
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
            attr.parse_args_with(|input: ParseStream<'_>| {
                while !input.is_empty() {
                    let key: Ident = input.parse()?;
                    let name = key.to_string();
                    match name.as_str() {
                        "caller" if !input.peek(Token![=]) => {
                            if spec.kind != FieldKind::Argument
                                || spec.arg_name.is_some()
                                || spec.has_default
                            {
                                return Err(syn::Error::new_spanned(
                                    key,
                                    "`caller` cannot be combined with other field options",
                                ));
                            }
                            spec.kind = FieldKind::Caller;
                        }
                        "value" => {
                            input.parse::<Token![=]>()?;
                            let expr: Expr = input.parse()?;
                            if spec.kind != FieldKind::Argument
                                || spec.arg_name.is_some()
                                || spec.has_default
                            {
                                return Err(syn::Error::new_spanned(
                                    key,
                                    "`value` cannot be combined with other field options",
                                ));
                            }
                            spec.kind = FieldKind::Value;
                            spec.value_expr = Some(expr);
                        }
                        "arg" => {
                            input.parse::<Token![=]>()?;
                            if spec.kind != FieldKind::Argument {
                                return Err(syn::Error::new_spanned(
                                    key,
                                    "`arg` cannot be combined with `caller` or `value`",
                                ));
                            }
                            spec.arg_name = Some(input.parse()?);
                        }
                        "default" => {
                            if spec.kind != FieldKind::Argument {
                                return Err(syn::Error::new_spanned(
                                    key,
                                    "`default` cannot be combined with `caller` or `value`",
                                ));
                            }
                            spec.has_default = true;
                            if input.peek(Token![=]) {
                                input.parse::<Token![=]>()?;
                                spec.default_expr = Some(input.parse()?);
                            }
                        }
                        _ => {
                            return Err(syn::Error::new_spanned(
                                key,
                                "unknown command field option",
                            ));
                        }
                    }
                    if !input.is_empty() {
                        input.parse::<Token![,]>()?;
                    }
                }
                Ok(())
            })?;
        }
        Ok(spec)
    }
}
