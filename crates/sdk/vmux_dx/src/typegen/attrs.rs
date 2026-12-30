use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::token::Paren;
use syn::{Attribute, Expr, Field, LitInt, LitStr, Meta, MetaList, Path, Token, parenthesized};

use crate::typegen::case::CaseConvention;
use crate::typegen::schema::TypegenError;
use crate::typegen::serde_meta::SerdeMetaScanner;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum EnumTagging {
    #[default]
    External,
    Internal {
        tag: String,
    },
    Adjacent {
        tag: String,
        content: String,
    },
    Untagged,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CfgGuard {
    pub(crate) is_test_only: bool,
}

impl From<&Meta> for CfgGuard {
    fn from(meta: &Meta) -> Self {
        if meta.path().is_ident("test") {
            return Self { is_test_only: true };
        }
        let Meta::List(list) = meta else {
            return Self {
                is_test_only: false,
            };
        };
        if list.path.is_ident("not") {
            return Self {
                is_test_only: false,
            };
        }
        let Ok(items) = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(list.tokens.clone())
        else {
            return Self {
                is_test_only: false,
            };
        };
        let is_test_only = if list.path.is_ident("all") {
            items.iter().any(|item| Self::from(item).is_test_only)
        } else if list.path.is_ident("any") {
            !items.is_empty() && items.iter().all(|item| Self::from(item).is_test_only)
        } else {
            false
        };
        Self { is_test_only }
    }
}

impl From<&[Attribute]> for CfgGuard {
    fn from(attrs: &[Attribute]) -> Self {
        let is_test_only = attrs.iter().any(|attr| {
            if !attr.path().is_ident("cfg") {
                return false;
            }
            let Meta::List(list) = &attr.meta else {
                return false;
            };
            let Ok(items) =
                Punctuated::<Meta, Token![,]>::parse_terminated.parse2(list.tokens.clone())
            else {
                return false;
            };
            items.len() == 1 && Self::from(&items[0]).is_test_only
        });
        Self { is_test_only }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EventMeta {
    pub(crate) explicit_id: Option<String>,
    pub(crate) version: u16,
}

impl Default for EventMeta {
    fn default() -> Self {
        Self {
            explicit_id: None,
            version: 1,
        }
    }
}

impl Parse for EventMeta {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut meta = Self::default();
        while !input.is_empty() {
            if input.peek(LitStr) {
                let lit: LitStr = input.parse()?;
                meta.explicit_id = Some(lit.value());
            } else {
                let path: Path = input.parse()?;
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    if path.is_ident("id") {
                        let lit: LitStr = input.parse()?;
                        meta.explicit_id = Some(lit.value());
                    } else if path.is_ident("version") {
                        let lit: LitInt = input.parse()?;
                        meta.version = lit.base10_parse()?;
                    } else {
                        let _: Expr = input.parse()?;
                    }
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(meta)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StateMeta {
    pub(crate) explicit_id: Option<String>,
    pub(crate) version: u16,
    pub(crate) patch_type: Option<String>,
}

impl Default for StateMeta {
    fn default() -> Self {
        Self {
            explicit_id: None,
            version: 1,
            patch_type: None,
        }
    }
}

impl Parse for StateMeta {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut meta = Self::default();
        while !input.is_empty() {
            if input.peek(LitStr) {
                let lit: LitStr = input.parse()?;
                meta.explicit_id = Some(lit.value());
            } else {
                let path: Path = input.parse()?;
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    if path.is_ident("id") {
                        let lit: LitStr = input.parse()?;
                        meta.explicit_id = Some(lit.value());
                    } else if path.is_ident("version") {
                        let lit: LitInt = input.parse()?;
                        meta.version = lit.base10_parse()?;
                    } else if path.is_ident("patch") {
                        let patch_path: Path = input.parse()?;
                        meta.patch_type = patch_path
                            .segments
                            .last()
                            .map(|segment| segment.ident.to_string());
                    } else {
                        let _: Expr = input.parse()?;
                    }
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(meta)
    }
}

#[derive(Clone)]
pub(crate) struct VariantsMeta {
    pub(crate) version: u16,
    pub(crate) shared_fields: Vec<Field>,
}

impl Default for VariantsMeta {
    fn default() -> Self {
        Self {
            version: 1,
            shared_fields: Vec::new(),
        }
    }
}

impl Parse for VariantsMeta {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut meta = Self::default();
        while !input.is_empty() {
            let path: Path = input.parse()?;
            if path.is_ident("shared") && input.peek(Paren) {
                let content;
                parenthesized!(content in input);
                let fields = content.parse_terminated(Field::parse_named, Token![,])?;
                meta.shared_fields.extend(fields);
            } else if path.is_ident("version") && input.peek(Token![=]) {
                input.parse::<Token![=]>()?;
                let lit: LitInt = input.parse()?;
                meta.version = lit.base10_parse()?;
            } else if input.peek(Token![=]) {
                input.parse::<Token![=]>()?;
                let _: Expr = input.parse()?;
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(meta)
    }
}

#[derive(Clone, Default)]
pub(crate) struct ContainerAttrs {
    pub(crate) rename_all: Option<CaseConvention>,
    pub(crate) rename_all_fields: Option<CaseConvention>,
    pub(crate) tagging: EnumTagging,
    pub(crate) transparent: bool,
    pub(crate) has_serialize: bool,
    pub(crate) is_contract: bool,
    pub(crate) is_test_only: bool,
    pub(crate) ui_event: Option<EventMeta>,
    pub(crate) ui_state: Option<StateMeta>,
    pub(crate) ui_event_variants: Option<VariantsMeta>,
}

impl From<&ContainerAttrs> for bool {
    fn from(attrs: &ContainerAttrs) -> Self {
        !attrs.is_test_only
            && (attrs.has_serialize
                || attrs.is_contract
                || attrs.ui_event.is_some()
                || attrs.ui_state.is_some()
                || attrs.ui_event_variants.is_some())
    }
}

impl TryFrom<&[Attribute]> for ContainerAttrs {
    type Error = TypegenError;

    fn try_from(attrs: &[Attribute]) -> Result<Self, Self::Error> {
        let mut parsed = Self {
            is_test_only: CfgGuard::from(attrs).is_test_only,
            ..Self::default()
        };
        let serde_scan = SerdeMetaScanner::try_from(attrs)?;
        let mut inspect_derive = |list: &MetaList| {
            let _ = list.parse_nested_meta(|meta| {
                let Some(last) = meta.path.segments.last() else {
                    return Ok(());
                };
                let is_serde = last.ident == "Serialize"
                    && (meta.path.segments.len() == 1
                        || meta
                            .path
                            .segments
                            .iter()
                            .any(|segment| segment.ident == "serde"));
                if is_serde {
                    parsed.has_serialize = true;
                }
                Ok(())
            });
        };
        for attr in attrs {
            if attr.path().is_ident("derive") {
                if let Meta::List(list) = &attr.meta {
                    inspect_derive(list);
                }
                continue;
            }
            if attr.path().is_ident("cfg_attr") {
                if let Meta::List(list) = &attr.meta
                    && let Ok(items) =
                        Punctuated::<Meta, Token![,]>::parse_terminated.parse2(list.tokens.clone())
                {
                    for item in items.iter().skip(1) {
                        if let Meta::List(inner) = item
                            && inner.path.is_ident("derive")
                        {
                            inspect_derive(inner);
                        }
                    }
                }
                continue;
            }
            let Some(last) = attr.path().segments.last() else {
                continue;
            };
            let is_vmux_or_bare = attr.path().segments.len() == 1
                || attr.path().segments.first().is_some_and(|first| {
                    matches!(first.ident.to_string().as_str(), "vmux_api" | "vmux_sdk")
                });
            if !is_vmux_or_bare {
                continue;
            }
            match last.ident.to_string().as_str() {
                "ui_event" => {
                    parsed.ui_event = Some(match &attr.meta {
                        Meta::List(list) => syn::parse2::<EventMeta>(list.tokens.clone())
                            .map_err(|e| TypegenError::from(format!("invalid ui_event: {e}")))?,
                        _ => EventMeta::default(),
                    });
                }
                "ui_state" => {
                    parsed.ui_state = Some(match &attr.meta {
                        Meta::List(list) => syn::parse2::<StateMeta>(list.tokens.clone())
                            .map_err(|e| TypegenError::from(format!("invalid ui_state: {e}")))?,
                        _ => StateMeta::default(),
                    });
                }
                "ui_event_variants" => {
                    parsed.ui_event_variants = Some(match &attr.meta {
                        Meta::List(list) => syn::parse2::<VariantsMeta>(list.tokens.clone())
                            .map_err(|e| {
                                TypegenError::from(format!("invalid ui_event_variants: {e}"))
                            })?,
                        _ => VariantsMeta::default(),
                    });
                }
                "contract" | "ui_state_patch" | "host_event" | "event" | "agent_request" => {
                    parsed.is_contract = true;
                }
                _ => {}
            }
        }
        parsed.rename_all = serde_scan.rename_all;
        parsed.rename_all_fields = serde_scan.rename_all_fields;
        parsed.transparent = serde_scan.transparent;
        parsed.tagging = if serde_scan.untagged {
            EnumTagging::Untagged
        } else {
            match (serde_scan.tag, serde_scan.content) {
                (Some(tag), Some(content)) => EnumTagging::Adjacent { tag, content },
                (Some(tag), None) => EnumTagging::Internal { tag },
                _ => EnumTagging::External,
            }
        };
        Ok(parsed)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct VariantAttrs {
    pub(crate) rename: Option<String>,
    pub(crate) rename_all: Option<CaseConvention>,
    pub(crate) skip: bool,
    pub(crate) untagged: bool,
}

impl TryFrom<&[Attribute]> for VariantAttrs {
    type Error = TypegenError;

    fn try_from(attrs: &[Attribute]) -> Result<Self, Self::Error> {
        let scanner = SerdeMetaScanner::try_from(attrs)?;
        Ok(Self {
            rename: scanner.rename,
            rename_all: scanner.rename_all,
            skip: scanner.skip,
            untagged: scanner.untagged,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FieldAttrs {
    pub(crate) rename: Option<String>,
    pub(crate) skip: bool,
    pub(crate) flatten: bool,
    pub(crate) optional_on_none: bool,
}

impl TryFrom<&[Attribute]> for FieldAttrs {
    type Error = TypegenError;

    fn try_from(attrs: &[Attribute]) -> Result<Self, Self::Error> {
        let scanner = SerdeMetaScanner::try_from(attrs)?;
        Ok(Self {
            rename: scanner.rename,
            skip: scanner.skip,
            flatten: scanner.flatten,
            optional_on_none: scanner.optional_on_none,
        })
    }
}
