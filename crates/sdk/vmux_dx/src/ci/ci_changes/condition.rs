use syn::punctuated::Punctuated;
use syn::{Attribute, Meta, Token};

pub(super) struct ConditionEvaluation(pub(super) Option<bool>);

impl From<(&Meta, bool)> for ConditionEvaluation {
    fn from((meta, linux_tests): (&Meta, bool)) -> Self {
        match meta {
            Meta::Path(path) if path.is_ident("test") => Self(Some(linux_tests)),
            Meta::Path(path) if linux_tests && (path.is_ident("unix") || path.is_ident("host")) => {
                Self(Some(true))
            }
            Meta::List(list) => {
                let Ok(parts) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                else {
                    return Self(None);
                };
                if list.path.is_ident("not") && parts.len() == 1 {
                    return Self(Self::from((&parts[0], linux_tests)).0.map(|value| !value));
                }
                let all = list.path.is_ident("all");
                if !all && !list.path.is_ident("any") {
                    return Self(None);
                }
                let mut unknown = false;
                for part in &parts {
                    match Self::from((part, linux_tests)).0 {
                        Some(false) if all => return Self(Some(false)),
                        Some(true) if !all => return Self(Some(true)),
                        None => unknown = true,
                        _ => {}
                    }
                }
                if unknown { Self(None) } else { Self(Some(all)) }
            }
            _ => Self(None),
        }
    }
}

pub(super) struct PortableCondition(pub(super) bool);

impl From<&Meta> for PortableCondition {
    fn from(meta: &Meta) -> Self {
        match meta {
            Meta::Path(path) => Self(path.is_ident("test") || path.is_ident("unix")),
            Meta::List(list)
                if list.path.is_ident("all")
                    || list.path.is_ident("any")
                    || list.path.is_ident("not") =>
            {
                let Ok(parts) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                else {
                    return Self(false);
                };
                for part in &parts {
                    if !Self::from(part).0 {
                        return Self(false);
                    }
                }
                Self(true)
            }
            _ => Self(false),
        }
    }
}

pub(super) struct PlatformMeta(pub(super) bool);

impl From<&Meta> for PlatformMeta {
    fn from(meta: &Meta) -> Self {
        let Meta::List(list) = meta else {
            return Self(meta.path().is_ident("path"));
        };
        if !list.path.is_ident("cfg") && !list.path.is_ident("cfg_attr") {
            return Self(list.path.is_ident("path"));
        }
        let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            return Self(true);
        };
        let Some(condition) = parts.first() else {
            return Self(true);
        };
        if list.path.is_ident("cfg") && parts.len() != 1 {
            return Self(true);
        }
        if !PortableCondition::from(condition).0 {
            return Self(true);
        }
        if list.path.is_ident("cfg_attr") {
            for attribute in parts.iter().skip(1) {
                if Self::from(attribute).0 {
                    return Self(true);
                }
            }
        }
        Self(false)
    }
}

struct LinuxMeta(bool);

impl From<&Meta> for LinuxMeta {
    fn from(meta: &Meta) -> Self {
        let Meta::List(list) = meta else {
            return Self(!meta.path().is_ident("path"));
        };
        if !list.path.is_ident("cfg") && !list.path.is_ident("cfg_attr") {
            return Self(!list.path.is_ident("path"));
        }
        let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        else {
            return Self(false);
        };
        let Some(condition) = parts.first() else {
            return Self(false);
        };
        let value = ConditionEvaluation::from((condition, true)).0;
        if list.path.is_ident("cfg") {
            return Self(parts.len() == 1 && value == Some(true));
        }
        match value {
            Some(false) => return Self(true),
            None => return Self(false),
            Some(true) => {}
        }
        for attribute in parts.iter().skip(1) {
            if !Self::from(attribute).0 {
                return Self(false);
            }
        }
        Self(true)
    }
}

struct PathMeta(bool);

impl From<&Meta> for PathMeta {
    fn from(meta: &Meta) -> Self {
        if meta.path().is_ident("path") {
            return Self(true);
        }
        if let Meta::List(list) = meta
            && list.path.is_ident("cfg_attr")
        {
            let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                return Self(true);
            };
            for emitted in parts.iter().skip(1) {
                if Self::from(emitted).0 {
                    return Self(true);
                }
            }
        }
        Self(false)
    }
}

pub(super) struct LinuxCovered(pub(super) bool);

impl From<&[Attribute]> for LinuxCovered {
    fn from(attributes: &[Attribute]) -> Self {
        for attribute in attributes {
            if !LinuxMeta::from(&attribute.meta).0 {
                return Self(false);
            }
        }
        Self(true)
    }
}

pub(super) struct PathUnknown(pub(super) bool);

impl From<&[Attribute]> for PathUnknown {
    fn from(attributes: &[Attribute]) -> Self {
        for attribute in attributes {
            let path = attribute.path();
            if path.is_ident("path") {
                return Self(true);
            }
            if path.is_ident("cfg_attr") {
                let Meta::List(list) = &attribute.meta else {
                    return Self(true);
                };
                let Ok(parts) =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                else {
                    return Self(true);
                };
                for emitted in parts.iter().skip(1) {
                    if PathMeta::from(emitted).0 {
                        return Self(true);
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
                return Self(true);
            }
        }
        Self(false)
    }
}
