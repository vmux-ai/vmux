use std::cmp::Ordering;
use std::error::Error;
use std::fmt;

use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use vmux_api::VmuxRoute;
use vmux_manifest::PageBinding;
use vmux_manifest::manifest::Page;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IosVersion(String);

impl TryFrom<&str> for IosVersion {
    type Error = InvalidSimulatorRoute;

    fn try_from(segment: &str) -> Result<Self, Self::Error> {
        if segment.is_empty() {
            return Err(InvalidSimulatorRoute);
        }
        let valid = segment
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
        valid
            .then(|| Self(segment.to_string()))
            .ok_or(InvalidSimulatorRoute)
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
pub struct SimulatorRoute {
    pub version: Option<IosVersion>,
    pub device_name: Option<String>,
}

impl SimulatorRoute {
    pub const PLATFORM: &'static str = "ios";
}

impl From<&SimulatorRoute> for String {
    fn from(route: &SimulatorRoute) -> Self {
        let binding = PageBinding {
            declaration: crate::Feature::MANIFEST,
            selector: None,
        };
        let root = <&'static Page>::try_from(&binding)
            .ok()
            .map(|page| page.url.as_str())
            .unwrap_or("vmux://simulator");
        let root = root.trim_end_matches('/');
        let Some(version) = &route.version else {
            return root.to_string();
        };
        let mut url = format!("{root}/{}/{version}", SimulatorRoute::PLATFORM);
        if let Some(device_name) = &route.device_name {
            url.push('/');
            url.push_str(&utf8_percent_encode(device_name, NON_ALPHANUMERIC).to_string());
        }
        url
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidSimulatorRoute;

impl fmt::Display for InvalidSimulatorRoute {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid simulator route")
    }
}

impl Error for InvalidSimulatorRoute {}

impl TryFrom<&str> for SimulatorRoute {
    type Error = InvalidSimulatorRoute;

    fn try_from(url: &str) -> Result<Self, Self::Error> {
        let binding = PageBinding {
            declaration: crate::Feature::MANIFEST,
            selector: None,
        };
        let root_url = <&'static Page>::try_from(&binding)
            .ok()
            .map(|page| page.url.as_str())
            .ok_or(InvalidSimulatorRoute)?;
        let root = VmuxRoute::try_from(root_url).map_err(|_| InvalidSimulatorRoute)?;
        let route = VmuxRoute::try_from(url).map_err(|_| InvalidSimulatorRoute)?;
        if route.as_ref().host_str() != root.as_ref().host_str() {
            return Err(InvalidSimulatorRoute);
        }
        let path = route.as_ref().path();
        if path.trim_matches('/').is_empty() {
            return Ok(Self::default());
        }
        let mut segments = path.split('/').filter(|s| !s.is_empty());
        if !segments
            .next()
            .is_some_and(|segment| segment.eq_ignore_ascii_case(Self::PLATFORM))
        {
            return Err(InvalidSimulatorRoute);
        }
        let Some(version) = segments.next() else {
            return Ok(Self::default());
        };
        let version = IosVersion::try_from(version)?;
        let device_name = match segments.next() {
            Some(segment) => {
                let decoded = percent_decode_str(segment)
                    .decode_utf8()
                    .map_err(|_| InvalidSimulatorRoute)?
                    .into_owned();
                if decoded.is_empty() {
                    return Err(InvalidSimulatorRoute);
                }
                Some(decoded)
            }
            None => None,
        };
        if segments.next().is_some() {
            return Err(InvalidSimulatorRoute);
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
        assert_eq!(
            SimulatorRoute::try_from("vmux://simulator/ios"),
            Ok(SimulatorRoute::default())
        );
        assert_eq!(
            SimulatorRoute::try_from("vmux://simulator/ios/"),
            Ok(SimulatorRoute::default())
        );
        assert_eq!(
            SimulatorRoute::try_from("vmux://simulator/iOS"),
            Ok(SimulatorRoute::default())
        );
    }

    #[test]
    fn a_version_segment_pins_the_runtime() {
        let route = SimulatorRoute::try_from("vmux://simulator/ios/27.0").expect("route");

        assert_eq!(route.version.as_ref().map(IosVersion::as_ref), Some("27.0"));
        assert_eq!(route.device_name, None);
    }

    #[test]
    fn paths_outside_the_platform_do_not_route_here() {
        assert!(SimulatorRoute::try_from("vmux://simulator/android/15").is_err());
        assert!(SimulatorRoute::try_from("vmux://simulator/ios/latest").is_err());
        assert!(SimulatorRoute::try_from("vmux://simulator/ios/27.0/iPhone/extra").is_err());
        assert!(SimulatorRoute::try_from("vmux://simulator/ios/27.x").is_err());
    }

    #[test]
    fn whole_urls_route_here_only_for_this_host() {
        assert_eq!(
            SimulatorRoute::try_from("vmux://simulator/ios"),
            Ok(SimulatorRoute::default())
        );
        assert_eq!(
            SimulatorRoute::try_from("vmux://simulator/ios/27.0")
                .ok()
                .and_then(|r| r.version.as_ref().map(|v| v.as_ref().to_string())),
            Some("27.0".to_string())
        );
        assert!(SimulatorRoute::try_from("vmux://simulator/ios/27.0?x=1").is_ok());
    }

    #[test]
    fn bare_simulator_urls_are_unpinned() {
        assert_eq!(
            SimulatorRoute::try_from("vmux://simulator/"),
            Ok(SimulatorRoute::default())
        );
        assert_eq!(
            SimulatorRoute::try_from("vmux://simulator"),
            Ok(SimulatorRoute::default())
        );
    }

    #[test]
    fn another_host_does_not_route_here() {
        assert!(SimulatorRoute::try_from("vmux://terminal/ios").is_err());
        assert!(SimulatorRoute::try_from("vmux://simulator/android/15").is_err());
        assert!(SimulatorRoute::try_from("https://simulator/ios").is_err());
    }

    #[test]
    fn versions_sort_numerically() {
        let older = IosVersion::try_from("9.5").expect("version");
        let newer = IosVersion::try_from("10.0").expect("version");

        assert!(newer > older);
    }

    #[test]
    fn a_parsed_version_round_trips_through_its_url() {
        let version = IosVersion::try_from("27.0").expect("version");
        let url = String::from(&SimulatorRoute {
            version: Some(version.clone()),
            device_name: None,
        });
        let route = SimulatorRoute::try_from(url.as_str()).expect("route");

        assert_eq!(
            route,
            SimulatorRoute {
                version: Some(version),
                device_name: None,
            }
        );
        assert_eq!(url, "vmux://simulator/ios/27.0");
    }

    #[test]
    fn a_device_name_round_trips_through_its_url() {
        let version = IosVersion::try_from("27.0").expect("version");
        let url = String::from(&SimulatorRoute {
            version: Some(version.clone()),
            device_name: Some("iPhone 17 Pro".to_string()),
        });

        let route = SimulatorRoute::try_from(url.as_str()).expect("route");

        assert_eq!(url, "vmux://simulator/ios/27.0/iPhone%2017%20Pro");
        assert_eq!(route.device_name.as_deref(), Some("iPhone 17 Pro"));
    }
}
