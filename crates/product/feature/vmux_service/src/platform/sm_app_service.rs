use objc2_foundation::NSString;
use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub use crate::registry::SmError;

pub struct AppService(Option<String>);

impl AppService {
    pub fn main_app() -> Self {
        Self(None)
    }

    pub fn agent(plist_name: impl Into<String>) -> Self {
        Self(Some(plist_name.into()))
    }

    pub fn register(&self) -> Result<(), SmError> {
        let result = match &self.0 {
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

    pub fn unregister(&self) -> Result<(), SmError> {
        let result = match &self.0 {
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

    pub fn status(&self) -> Status {
        match &self.0 {
            Some(plist_name) => {
                let name = NSString::from_str(plist_name);
                let service = unsafe { SMAppService::agentServiceWithPlistName(&name) };
                Status::from(&*service)
            }
            None => {
                let service = unsafe { SMAppService::mainAppService() };
                Status::from(&*service)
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
