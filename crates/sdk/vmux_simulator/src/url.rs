use std::cmp::Ordering;
use std::error::Error;
use std::fmt;

use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IosVersion(String);

impl TryFrom<&str> for IosVersion {
    type Error = InvalidRoute;

    fn try_from(segment: &str) -> Result<Self, Self::Error> {
        if segment.is_empty() {
            return Err(InvalidRoute);
        }
        let valid = segment
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
        valid.then(|| Self(segment.to_string())).ok_or(InvalidRoute)
    }
}

impl AsRef<str> for IosVersion {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Ord for IosVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .split('.')
            .map(|part| part.parse::<u32>().unwrap_or(0))
            .cmp(
                other
                    .0
                    .split('.')
                    .map(|part| part.parse::<u32>().unwrap_or(0)),
            )
            .then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for IosVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for IosVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Route {
    pub version: Option<IosVersion>,
    pub device_name: Option<String>,
}

impl Route {
    pub const PLATFORM: &'static str = "ios";
}

impl From<&Route> for String {
    fn from(route: &Route) -> Self {
        let Some(version) = &route.version else {
            return "/".to_string();
        };
        let mut path = format!("/{}/{version}", Route::PLATFORM);
        if let Some(device_name) = &route.device_name {
            path.push('/');
            path.push_str(&utf8_percent_encode(device_name, NON_ALPHANUMERIC).to_string());
        }
        path
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidRoute;

impl fmt::Display for InvalidRoute {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid simulator route")
    }
}

impl Error for InvalidRoute {}

impl TryFrom<&str> for Route {
    type Error = InvalidRoute;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let without_fragment = raw.split('#').next().unwrap_or(raw);
        let without_query = without_fragment
            .split('?')
            .next()
            .unwrap_or(without_fragment);
        let path = match without_query.split_once("://") {
            Some((_, rest)) => rest.split_once('/').map_or("", |(_, tail)| tail),
            None => without_query,
        };
        if path.trim_matches('/').is_empty() {
            return Ok(Self::default());
        }
        let mut segments = path.split('/').filter(|s| !s.is_empty());
        if !segments
            .next()
            .is_some_and(|segment| segment.eq_ignore_ascii_case(Self::PLATFORM))
        {
            return Err(InvalidRoute);
        }
        let Some(version) = segments.next() else {
            return Ok(Self::default());
        };
        let version = IosVersion::try_from(version)?;
        let device_name = match segments.next() {
            Some(segment) => {
                let decoded = percent_decode_str(segment)
                    .decode_utf8()
                    .map_err(|_| InvalidRoute)?
                    .into_owned();
                if decoded.is_empty() {
                    return Err(InvalidRoute);
                }
                Some(decoded)
            }
            None => None,
        };
        if segments.next().is_some() {
            return Err(InvalidRoute);
        }
        Ok(Self {
            version: Some(version),
            device_name,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_platform_path_is_unpinned() {
        assert_eq!(Route::try_from("/ios"), Ok(Route::default()));
        assert_eq!(Route::try_from("/ios/"), Ok(Route::default()));
        assert_eq!(Route::try_from("/iOS"), Ok(Route::default()));
        assert_eq!(Route::try_from("/"), Ok(Route::default()));
        assert_eq!(Route::try_from(""), Ok(Route::default()));
    }

    #[test]
    fn a_version_segment_pins_the_runtime() {
        let route = Route::try_from("/ios/27.0").expect("route");

        assert_eq!(route.version.as_ref().map(IosVersion::as_ref), Some("27.0"));
        assert_eq!(route.device_name, None);
    }

    #[test]
    fn paths_outside_the_platform_do_not_route_here() {
        assert!(Route::try_from("/android/15").is_err());
        assert!(Route::try_from("/ios/latest").is_err());
        assert!(Route::try_from("/ios/27.0/iPhone/extra").is_err());
        assert!(Route::try_from("/ios/27.x").is_err());
    }

    #[test]
    fn query_strings_and_full_urls_extract_the_route_path() {
        assert_eq!(
            Route::try_from("https://example.test/ios"),
            Ok(Route::default())
        );
        assert_eq!(
            Route::try_from("https://example.test/ios/27.0?logs=1")
                .ok()
                .and_then(|r| r.version.as_ref().map(|v| v.as_ref().to_string())),
            Some("27.0".to_string())
        );
    }

    #[test]
    fn versions_sort_numerically() {
        let older = IosVersion::try_from("9.5").expect("version");
        let newer = IosVersion::try_from("10.0").expect("version");

        assert!(newer > older);
    }

    #[test]
    fn a_parsed_version_round_trips_through_its_path() {
        let version = IosVersion::try_from("27.0").expect("version");
        let path = String::from(&Route {
            version: Some(version.clone()),
            device_name: None,
        });
        let route = Route::try_from(path.as_str()).expect("route");

        assert_eq!(
            route,
            Route {
                version: Some(version),
                device_name: None,
            }
        );
        assert_eq!(path, "/ios/27.0");
    }

    #[test]
    fn a_device_name_round_trips_through_its_path() {
        let version = IosVersion::try_from("27.0").expect("version");
        let path = String::from(&Route {
            version: Some(version.clone()),
            device_name: Some("iPhone 17 Pro".to_string()),
        });

        let route = Route::try_from(path.as_str()).expect("route");

        assert_eq!(path, "/ios/27.0/iPhone%2017%20Pro");
        assert_eq!(route.device_name.as_deref(), Some("iPhone 17 Pro"));
    }
}
