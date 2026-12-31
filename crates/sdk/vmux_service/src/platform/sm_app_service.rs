use objc2_foundation::NSString;
use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub use crate::host::registry::SmError;

#[derive(Default)]
pub struct AppService(Option<String>);

impl From<&str> for AppService {
    fn from(plist_name: &str) -> Self {
        Self(Some(plist_name.to_string()))
    }
}

impl TryFrom<&AppService> for () {
    type Error = SmError;

    fn try_from(service: &AppService) -> Result<Self, Self::Error> {
        let result = match &service.0 {
            Some(plist_name) => {
                let name = NSString::from_str(plist_name);
                let service = unsafe { SMAppService::agentServiceWithPlistName(&name) };
                unsafe { service.registerAndReturnError() }
            }
            None => {
                let service = unsafe { SMAppService::mainAppService() };
                unsafe { service.registerAndReturnError() }
            }
        };
        result.map_err(|error| SmError::Other(error.to_string()))
    }
}

impl TryFrom<AppService> for () {
    type Error = SmError;

    fn try_from(service: AppService) -> Result<Self, Self::Error> {
        let result = match &service.0 {
            Some(plist_name) => {
                let name = NSString::from_str(plist_name);
                let service = unsafe { SMAppService::agentServiceWithPlistName(&name) };
                unsafe { service.unregisterAndReturnError() }
            }
            None => {
                let service = unsafe { SMAppService::mainAppService() };
                unsafe { service.unregisterAndReturnError() }
            }
        };
        result.map_err(|error| SmError::Other(error.to_string()))
    }
}

impl From<&AppService> for Status {
    fn from(service: &AppService) -> Self {
        match &service.0 {
            Some(plist_name) => {
                let name = NSString::from_str(plist_name);
                let service = unsafe { SMAppService::agentServiceWithPlistName(&name) };
                Self::from(&*service)
            }
            None => {
                let service = unsafe { SMAppService::mainAppService() };
                Self::from(&*service)
            }
        }
    }
}

#[derive(Debug)]
pub enum Status {
    NotRegistered,
    Enabled,
    RequiresApproval,
    NotFound,
}

impl From<&SMAppService> for Status {
    fn from(service: &SMAppService) -> Self {
        match unsafe { service.status() } {
            SMAppServiceStatus::NotRegistered => Self::NotRegistered,
            SMAppServiceStatus::Enabled => Self::Enabled,
            SMAppServiceStatus::RequiresApproval => Self::RequiresApproval,
            SMAppServiceStatus::NotFound => Self::NotFound,
            _ => Self::NotFound,
        }
    }
}
