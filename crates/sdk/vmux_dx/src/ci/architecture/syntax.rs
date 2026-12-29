use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, ImplItem, Item, Meta, Path as SynPath, Token};

#[derive(Clone, Copy)]
pub(super) enum CfgTestCheck<'a> {
    TestOnly(&'a [Attribute]),
    TestAttr(&'a [Attribute]),
    MetaRequiresTest(&'a Meta),
}

impl From<CfgTestCheck<'_>> for bool {
    fn from(check: CfgTestCheck<'_>) -> Self {
        match check {
            CfgTestCheck::TestOnly(attrs) => attrs.iter().any(|attr| {
                if !attr.path().is_ident("cfg") {
                    return false;
                }
                let Meta::List(list) = &attr.meta else {
                    return false;
                };
                let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
                let Ok(items) = parser.parse2(list.tokens.clone()) else {
                    return false;
                };
                items.len() == 1 && bool::from(CfgTestCheck::MetaRequiresTest(&items[0]))
            }),
            CfgTestCheck::TestAttr(attrs) => attrs.iter().any(|attr| {
                attr.path()
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "test")
            }),
            CfgTestCheck::MetaRequiresTest(meta) => {
                if meta.path().is_ident("test") {
                    return true;
                }
                let Meta::List(list) = meta else {
                    return false;
                };
                if list.path.is_ident("not") {
                    return false;
                }
                let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
                let Ok(items) = parser.parse2(list.tokens.clone()) else {
                    return false;
                };
                if list.path.is_ident("all") {
                    return items
                        .iter()
                        .any(|item| bool::from(CfgTestCheck::MetaRequiresTest(item)));
                }
                if list.path.is_ident("any") {
                    return !items.is_empty()
                        && items
                            .iter()
                            .all(|item| bool::from(CfgTestCheck::MetaRequiresTest(item)));
                }
                false
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum DeriveCheck<'a> {
    Attrs(&'a [Attribute], &'a [&'a str]),
    Meta(&'a Meta, &'a [&'a str]),
}

impl From<DeriveCheck<'_>> for bool {
    fn from(check: DeriveCheck<'_>) -> Self {
        match check {
            DeriveCheck::Attrs(attrs, targets) => attrs
                .iter()
                .any(|attr| bool::from(DeriveCheck::Meta(&attr.meta, targets))),
            DeriveCheck::Meta(meta, targets) => {
                let Meta::List(list) = meta else {
                    return false;
                };
                if list.path.is_ident("cfg_attr") {
                    let parser = Punctuated::<Meta, Token![,]>::parse_terminated;
                    let Ok(items) = parser.parse2(list.tokens.clone()) else {
                        return false;
                    };
                    let Some(condition) = items.first() else {
                        return false;
                    };
                    if bool::from(CfgTestCheck::MetaRequiresTest(condition)) {
                        return false;
                    }
                    return items
                        .iter()
                        .skip(1)
                        .any(|nested| bool::from(DeriveCheck::Meta(nested, targets)));
                }
                if !list.path.is_ident("derive") {
                    return false;
                }
                let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
                let Ok(paths) = parser.parse2(list.tokens.clone()) else {
                    return false;
                };
                paths.iter().any(|path| {
                    path.segments.last().is_some_and(|segment| {
                        targets.contains(&segment.ident.to_string().as_str())
                    })
                })
            }
        }
    }
}

pub(super) struct ItemAttrs<'a>(pub(super) &'a Item);

impl<'a> From<ItemAttrs<'a>> for &'a [Attribute] {
    fn from(ItemAttrs(item): ItemAttrs<'a>) -> Self {
        match item {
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
        }
    }
}

pub(super) struct ImplItemAttrs<'a>(pub(super) &'a ImplItem);

impl<'a> From<ImplItemAttrs<'a>> for &'a [Attribute] {
    fn from(ImplItemAttrs(item): ImplItemAttrs<'a>) -> Self {
        match item {
            ImplItem::Const(node) => &node.attrs,
            ImplItem::Fn(node) => &node.attrs,
            ImplItem::Type(node) => &node.attrs,
            ImplItem::Macro(node) => &node.attrs,
            _ => &[],
        }
    }
}
