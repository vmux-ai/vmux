use crate::backend::DisplaySnapshot;
use crate::platform::DisplayPlatform;

pub(crate) struct Host;

impl DisplayPlatform for Host {
    fn query_displays() -> Vec<DisplaySnapshot> {
        Vec::new()
    }
}
