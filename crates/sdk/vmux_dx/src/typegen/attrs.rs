use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::token::Paren;
use syn::{Attribute, Expr, Field, LitInt, LitStr, Meta, Path, Token, parenthesized};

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

impl CfgGuard {
    fn meta_requires_test(meta: &Meta) -> bool {
        if meta.path().is_ident("test") {
            return true;
        }
        let Meta::List(list) = meta else {
            return false;
        };
        if list.path.is_ident("not") {
            return false;
        }
        let Ok(items) = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(list.tokens.clone())
        else {
            return false;
        };
        if list.path.is_ident("all") {
            return items.iter().any(Self::meta_requires_test);
        }
        if list.path.is_ident("any") {
            return !items.is_empty() && items.iter().all(Self::meta_requires_test);
        }
        false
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
            items.len() == 1 && Self::meta_requires_test(&items[0])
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

impl ContainerAttrs {
    pub(crate) fn should_extract(&self) -> bool {
        !self.is_test_only
            && (self.has_serialize
                || self.is_contract
                || self.ui_event.is_some()
                || self.ui_state.is_some()
                || self.ui_event_variants.is_some())
    }

    fn inspect_derive_list(&mut self, list: &syn::MetaList) {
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
                self.has_serialize = true;
            }
            Ok(())
        });
    }

    fn apply_vmux_attr(&mut self, attr: &Attribute, last: &str) -> Result<(), TypegenError> {
        match last {
            "ui_event" => {
                let parsed = match &attr.meta {
                    Meta::List(list) => syn::parse2::<EventMeta>(list.tokens.clone())
                        .map_err(|error| TypegenError::new(format!("invalid ui_event: {error}")))?,
                    _ => EventMeta::default(),
                };
                self.ui_event = Some(parsed);
            }
            "ui_state" => {
                let parsed = match &attr.meta {
                    Meta::List(list) => syn::parse2::<StateMeta>(list.tokens.clone())
                        .map_err(|error| TypegenError::new(format!("invalid ui_state: {error}")))?,
                    _ => StateMeta::default(),
                };
                self.ui_state = Some(parsed);
            }
            "ui_event_variants" => {
                let parsed = match &attr.meta {
                    Meta::List(list) => {
                        syn::parse2::<VariantsMeta>(list.tokens.clone()).map_err(|error| {
                            TypegenError::new(format!("invalid ui_event_variants: {error}"))
                        })?
                    }
                    _ => VariantsMeta::default(),
                };
                self.ui_event_variants = Some(parsed);
            }
            "contract" | "ui_state_patch" | "host_event" | "event" | "agent_request" => {
                self.is_contract = true;
            }
            _ => {}
        }
        Ok(())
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
        for attr in attrs {
            if attr.path().is_ident("derive") {
                if let Meta::List(list) = &attr.meta {
                    parsed.inspect_derive_list(list);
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
                            parsed.inspect_derive_list(inner);
                        }
                    }
                }
                continue;
            }
            if let Some(last) = attr.path().segments.last() {
                let name = last.ident.to_string();
                let is_vmux_or_bare = attr.path().segments.len() == 1
                    || attr.path().segments.first().is_some_and(|first| {
                        matches!(first.ident.to_string().as_str(), "vmux_api" | "vmux_sdk")
                    });
                if is_vmux_or_bare {
                    parsed.apply_vmux_attr(attr, &name)?;
                }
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
