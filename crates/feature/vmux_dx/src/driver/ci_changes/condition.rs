use syn::punctuated::Punctuated;
use syn::{Attribute, Meta, Token};

pub(super) struct Condition;

impl Condition {
    pub(super) fn of(meta: &Meta) -> Option<bool> {
        Self::evaluate(meta, false)
    }

    fn evaluate(meta: &Meta, linux_tests: bool) -> Option<bool> {
        match meta {
            Meta::Path(path) if path.is_ident("test") => Some(linux_tests),
            Meta::Path(path) if linux_tests && (path.is_ident("unix") || path.is_ident("host")) => {
                Some(true)
            }
            Meta::List(list) => {
                let Ok(parts) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                else {
                    return None;
                };
                if list.path.is_ident("not") && parts.len() == 1 {
                    return Self::evaluate(&parts[0], linux_tests).map(|value| !value);
                }
                let all = list.path.is_ident("all");
                if !all && !list.path.is_ident("any") {
                    return None;
                }
                let mut unknown = false;
                for part in parts {
                    match Self::evaluate(&part, linux_tests) {
                        Some(false) if all => return Some(false),
                        Some(true) if !all => return Some(true),
                        None => unknown = true,
                        _ => {}
                    }
                }
                if unknown { None } else { Some(all) }
            }
            _ => None,
        }
    }

    pub(super) fn portable(meta: &Meta) -> bool {
        match meta {
            Meta::Path(path) => path.is_ident("test") || path.is_ident("unix"),
            Meta::List(list)
                if list.path.is_ident("all")
                    || list.path.is_ident("any")
                    || list.path.is_ident("not") =>
            {
                let Ok(parts) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                else {
                    return false;
                };
                for part in parts {
                    if !Self::portable(&part) {
                        return false;
                    }
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn platform_attribute(meta: &Meta) -> bool {
        let Meta::List(list) = meta else {
            return meta.path().is_ident("path");
        };
        if !list.path.is_ident("cfg") && !list.path.is_ident("cfg_attr") {
            return list.path.is_ident("path");
        }
        let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            return true;
        };
        let Some(condition) = parts.first() else {
            return true;
        };
        if list.path.is_ident("cfg") && parts.len() != 1 {
            return true;
        }
        if !Self::portable(condition) {
            return true;
        }
        if list.path.is_ident("cfg_attr") {
            for attribute in parts.iter().skip(1) {
                if Self::platform_attribute(attribute) {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn linux_attributes(attributes: &[Attribute]) -> bool {
        for attribute in attributes {
            if !Self::linux_attribute(&attribute.meta) {
                return false;
            }
        }
        true
    }

    fn linux_attribute(meta: &Meta) -> bool {
        let Meta::List(list) = meta else {
            return !meta.path().is_ident("path");
        };
        if !list.path.is_ident("cfg") && !list.path.is_ident("cfg_attr") {
            return !list.path.is_ident("path");
        }
        let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            return false;
        };
        let Some(condition) = parts.first() else {
            return false;
        };
        let value = Self::evaluate(condition, true);
        if list.path.is_ident("cfg") {
            return parts.len() == 1 && value == Some(true);
        }
        match value {
            Some(false) => return true,
            None => return false,
            Some(true) => {}
        }
        for attribute in parts.iter().skip(1) {
            if !Self::linux_attribute(attribute) {
                return false;
            }
        }
        true
    }

    pub(super) fn module_path_unknown(attributes: &[Attribute]) -> bool {
        for attribute in attributes {
            let path = attribute.path();
            if path.is_ident("path") {
                return true;
            }
            if path.is_ident("cfg_attr") {
                let Meta::List(list) = &attribute.meta else {
                    return true;
                };
                let Ok(parts) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                else {
                    return true;
                };
                for emitted in parts.iter().skip(1) {
                    if Self::path_attribute(emitted) {
                        return true;
                    }
                }
            } else if !path.is_ident("cfg")
                && !path.is_ident("allow")
                && !path.is_ident("warn")
                && !path.is_ident("deny")
                && !path.is_ident("forbid")
                && !path.is_ident("doc")
                && !path.is_ident("deprecated")
            {
                return true;
            }
        }
        false
    }

    fn path_attribute(meta: &Meta) -> bool {
        if meta.path().is_ident("path") {
            return true;
        }
        if let Meta::List(list) = meta
            && list.path.is_ident("cfg_attr")
        {
            let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                return true;
            };
            for emitted in parts.iter().skip(1) {
                if Self::path_attribute(emitted) {
                    return true;
                }
            }
        }
        false
    }
}
