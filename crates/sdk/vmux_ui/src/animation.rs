pub struct Height<'a>(&'a str);

pub struct Movement<'a>(&'a str);

impl<'a> Movement<'a> {
    pub fn transition(element: &'a str) {
        Self(element).animate();
    }

    fn animate(self) {
        let duration = crate::motion::Motion::LAYOUT_MS.min(crate::motion::Motion::MAX_MS);
        let _ = crate::transport::HostBinding::with_current(|host| {
            host.animate_layout(self.0, duration)
        });
    }
}

impl<'a> Height<'a> {
    pub fn transition(element: &'a str) {
        Self(element).animate();
    }

    fn animate(self) {
        let duration = crate::motion::Motion::LAYOUT_MS.min(crate::motion::Motion::MAX_MS);
        let _ = crate::transport::HostBinding::with_current(|host| {
            host.animate_height(self.0, duration)
        });
    }
}
