use syn::punctuated::Punctuated;
use syn::{Attribute, Meta, Token};

pub(super) struct Condition<'a>(&'a Meta);

impl<'a> Condition<'a> {
    pub(super) fn new(meta: &'a Meta) -> Self {
        Self(meta)
    }

    pub(super) fn of(&self) -> Option<bool> {
        self.evaluate(false)
    }

    pub(super) fn evaluate(&self, linux_tests: bool) -> Option<bool> {
        match self.0 {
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
                    return Condition::new(&parts[0])
                        .evaluate(linux_tests)
                        .map(|value| !value);
                }
                let all = list.path.is_ident("all");
                if !all && !list.path.is_ident("any") {
                    return None;
                }
                let mut unknown = false;
                for part in &parts {
                    match Condition::new(part).evaluate(linux_tests) {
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

    pub(super) fn portable(&self) -> bool {
        match self.0 {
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
                for part in &parts {
                    if !Condition::new(part).portable() {
                        return false;
                    }
                }
                true
            }
            _ => false,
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
        if !Condition::new(condition).portable() {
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
        let value = Condition::new(condition).evaluate(true);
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

pub(super) struct ModuleAttributes<'a>(&'a [Attribute]);

impl<'a> ModuleAttributes<'a> {
    pub(super) fn new(attributes: &'a [Attribute]) -> Self {
        Self(attributes)
    }

    pub(super) fn linux_covered(&self) -> bool {
        for attribute in self.0 {
            if !LinuxMeta::from(&attribute.meta).0 {
                return false;
            }
        }
        true
    }

    pub(super) fn path_unknown(&self) -> bool {
        for attribute in self.0 {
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
                    if PathMeta::from(emitted).0 {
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
}
