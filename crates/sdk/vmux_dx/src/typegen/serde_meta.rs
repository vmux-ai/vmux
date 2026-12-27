use syn::meta::ParseNestedMeta;
use syn::{Attribute, Expr, Lit, Token};

use crate::typegen::case::CaseConvention;
use crate::typegen::schema::TypegenError;

struct SerdeMetaValue {
    text: Option<String>,
}

impl TryFrom<&ParseNestedMeta<'_>> for SerdeMetaValue {
    type Error = TypegenError;

    fn try_from(meta: &ParseNestedMeta<'_>) -> Result<Self, Self::Error> {
        if meta.input.peek(Token![=]) {
            let value = meta
                .value()
                .and_then(|stream| stream.parse::<Lit>())
                .map_err(|error| TypegenError::new(format!("invalid serde literal: {error}")))?;
            let text = match value {
                Lit::Str(lit) => Some(lit.value()),
                _ => None,
            };
            return Ok(Self { text });
        }
        if meta.input.peek(syn::token::Paren) {
            let mut text = None;
            meta.parse_nested_meta(|nested| {
                if nested.path.is_ident("serialize")
                    && nested.input.peek(Token![=])
                    && let Ok(Lit::Str(lit)) = nested.value()?.parse::<Lit>()
                {
                    text = Some(lit.value());
                } else if nested.input.peek(Token![=]) {
                    let _ = nested.value()?.parse::<Expr>();
                }
                Ok(())
            })
            .map_err(|error| TypegenError::new(format!("invalid serde nested meta: {error}")))?;
            return Ok(Self { text });
        }
        Ok(Self { text: None })
    }
}

#[derive(Default)]
pub(crate) struct SerdeMetaScanner {
    pub(crate) rename: Option<String>,
    pub(crate) rename_all: Option<CaseConvention>,
    pub(crate) rename_all_fields: Option<CaseConvention>,
    pub(crate) tag: Option<String>,
    pub(crate) content: Option<String>,
    pub(crate) untagged: bool,
    pub(crate) transparent: bool,
    pub(crate) skip: bool,
    pub(crate) flatten: bool,
    pub(crate) optional_on_none: bool,
}

impl SerdeMetaScanner {
    fn scan_meta(&mut self, meta: &ParseNestedMeta<'_>) -> Result<(), TypegenError> {
        if meta.path.is_ident("rename") {
            if let Some(value) = SerdeMetaValue::try_from(meta)?.text {
                self.rename = Some(value);
            }
            return Ok(());
        }
        if meta.path.is_ident("rename_all") {
            if let Some(value) = SerdeMetaValue::try_from(meta)?.text {
                self.rename_all = Some(CaseConvention::try_from(value.as_str())?);
            }
            return Ok(());
        }
        if meta.path.is_ident("rename_all_fields") {
            if let Some(value) = SerdeMetaValue::try_from(meta)?.text {
                self.rename_all_fields = Some(CaseConvention::try_from(value.as_str())?);
            }
            return Ok(());
        }
        if meta.path.is_ident("tag") {
            self.tag = SerdeMetaValue::try_from(meta)?.text;
            return Ok(());
        }
        if meta.path.is_ident("content") {
            self.content = SerdeMetaValue::try_from(meta)?.text;
            return Ok(());
        }
        if meta.path.is_ident("untagged") {
            self.untagged = true;
            return Ok(());
        }
        if meta.path.is_ident("transparent") {
            self.transparent = true;
            return Ok(());
        }
        if meta.path.is_ident("skip") || meta.path.is_ident("skip_serializing") {
            self.skip = true;
            return Ok(());
        }
        if meta.path.is_ident("flatten") {
            self.flatten = true;
            return Ok(());
        }
        if meta.path.is_ident("skip_serializing_if") {
            if let Some(path_str) = SerdeMetaValue::try_from(meta)?.text
                && path_str.contains("is_none")
            {
                self.optional_on_none = true;
            }
            return Ok(());
        }
        if meta.input.peek(Token![=]) {
            let _ = meta
                .value()
                .and_then(|stream| stream.parse::<Expr>())
                .map_err(|error| TypegenError::new(format!("invalid serde value: {error}")))?;
        } else if meta.input.peek(syn::token::Paren) {
            meta.parse_nested_meta(|nested| {
                if nested.input.peek(Token![=]) {
                    let _ = nested.value()?.parse::<Expr>();
                }
                Ok(())
            })
            .map_err(|error| TypegenError::new(format!("invalid serde list: {error}")))?;
        }
        Ok(())
    }
}

impl TryFrom<&[Attribute]> for SerdeMetaScanner {
    type Error = TypegenError;

    fn try_from(attrs: &[Attribute]) -> Result<Self, Self::Error> {
        let mut scanner = Self::default();
        for attr in attrs {
            if !attr.path().is_ident("serde") {
                continue;
            }
            let mut parse_error: Option<TypegenError> = None;
            let result = attr.parse_nested_meta(|meta| {
                if let Err(err) = scanner.scan_meta(&meta) {
                    parse_error = Some(err);
                }
                Ok(())
            });
            if let Some(err) = parse_error {
                return Err(err);
            }
            result
                .map_err(|error| TypegenError::new(format!("invalid serde attribute: {error}")))?;
        }
        Ok(scanner)
    }
}
