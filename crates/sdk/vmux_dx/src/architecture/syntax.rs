use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, ImplItem, Item, Meta, Path as SynPath, Token};

pub(super) struct CfgTestCheck<'a>(pub(super) &'a [Attribute]);

impl CfgTestCheck<'_> {
    pub(super) fn is_test_only(&self) -> bool {
        self.0.iter().any(|attr| {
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
            items.len() == 1 && Self::meta_requires_test(&items[0])
        })
    }

    pub(super) fn has_test_attr(&self) -> bool {
        self.0.iter().any(|attr| {
            attr.path()
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "test")
        })
    }

    pub(super) fn meta_requires_test(meta: &Meta) -> bool {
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
            return items.iter().any(Self::meta_requires_test);
        }
        if list.path.is_ident("any") {
            return !items.is_empty() && items.iter().all(Self::meta_requires_test);
        }
        false
    }
}

pub(super) struct DeriveCheck<'a>(pub(super) &'a [Attribute]);

impl DeriveCheck<'_> {
    pub(super) fn derives_any(&self, targets: &[&str]) -> bool {
        self.0
            .iter()
            .any(|attr| Self::meta_derives_any(&attr.meta, targets))
    }

    fn meta_derives_any(meta: &Meta, targets: &[&str]) -> bool {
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
            if CfgTestCheck::meta_requires_test(condition) {
                return false;
            }
            return items
                .iter()
                .skip(1)
                .any(|nested| Self::meta_derives_any(nested, targets));
        }
        if !list.path.is_ident("derive") {
            return false;
        }
        let parser = Punctuated::<SynPath, Token![,]>::parse_terminated;
        let Ok(paths) = parser.parse2(list.tokens.clone()) else {
            return false;
        };
        paths.iter().any(|path| {
            path.segments
                .last()
                .is_some_and(|segment| targets.contains(&segment.ident.to_string().as_str()))
        })
    }
}

pub(super) struct ItemAttrs<'a>(pub(super) &'a Item);

impl<'a> ItemAttrs<'a> {
    pub(super) fn get(&self) -> &'a [Attribute] {
        match self.0 {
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

impl<'a> ImplItemAttrs<'a> {
    pub(super) fn get(&self) -> &'a [Attribute] {
        match self.0 {
            ImplItem::Const(node) => &node.attrs,
            ImplItem::Fn(node) => &node.attrs,
            ImplItem::Type(node) => &node.attrs,
            ImplItem::Macro(node) => &node.attrs,
            _ => &[],
        }
    }
}
