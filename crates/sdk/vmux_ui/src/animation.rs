use crate::motion::Motion;
use crate::transport::HostEffect;

pub struct Height<'a>(pub &'a str);

pub struct Movement<'a>(pub &'a str);

impl From<Movement<'_>> for bool {
    fn from(movement: Movement<'_>) -> Self {
        let duration_ms = Motion::LAYOUT_MS.min(Motion::MAX_MS);
        Self::from(HostEffect::AnimateLayout {
            element: movement.0.to_string(),
            duration_ms,
        })
    }
}

impl From<Height<'_>> for bool {
    fn from(height: Height<'_>) -> Self {
        let duration_ms = Motion::LAYOUT_MS.min(Motion::MAX_MS);
        Self::from(HostEffect::AnimateHeight {
            element: height.0.to_string(),
            duration_ms,
        })
    }
}
