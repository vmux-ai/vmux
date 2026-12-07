use super::ChatProjection;

impl ChatProjection {
    pub(super) fn prepare(&mut self, preparation: &crate::Preparation) {
        if preparation.phase == crate::PreparationPhase::Inactive {
            return;
        }
        self.snapshot.status = if preparation.phase == crate::PreparationPhase::Installing {
            "installing"
        } else {
            "preparing"
        }
        .into();
        self.snapshot.error = preparation.detail.clone();
        self.snapshot.install_percent = preparation.percent;
    }

    pub(super) fn authenticate(&mut self, authentication: &crate::Authentication) {
        if !authentication.active {
            return;
        }
        self.snapshot.status = "authentication".into();
        self.snapshot.authentication_methods = authentication.methods.clone();
        self.snapshot.authentication_pending = authentication.pending;
    }
}
