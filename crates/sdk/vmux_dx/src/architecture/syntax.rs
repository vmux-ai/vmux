use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, Meta, Token};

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
