pub struct Height<'a>(&'a str);

pub struct Movement<'a>(&'a str);

impl<'a> Movement<'a> {
    pub fn transition(element: &'a str) {
        let duration_ms = crate::motion::Motion::LAYOUT_MS.min(crate::motion::Motion::MAX_MS);
        crate::transport::HostBinding::emit_effect(crate::transport::HostEffect::AnimateLayout {
            element: Self(element).0.to_string(),
            duration_ms,
        });
    }
}

impl<'a> Height<'a> {
    pub fn transition(element: &'a str) {
        let duration_ms = crate::motion::Motion::LAYOUT_MS.min(crate::motion::Motion::MAX_MS);
        crate::transport::HostBinding::emit_effect(crate::transport::HostEffect::AnimateHeight {
            element: Self(element).0.to_string(),
            duration_ms,
        });
    }
}
