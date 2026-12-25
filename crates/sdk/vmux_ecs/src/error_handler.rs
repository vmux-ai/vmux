use bevy_app::{App, Plugin};
use bevy_ecs::error::{BevyError, ErrorContext, ErrorHandler};

#[derive(Clone, Copy, Debug)]
pub struct ErrorHandlerPlugin {
    handler: ErrorHandler,
}

impl Default for ErrorHandlerPlugin {
    fn default() -> Self {
        Self::warn()
    }
}

impl ErrorHandlerPlugin {
    pub const fn warn() -> Self {
        Self {
            handler: Self::log_error,
        }
    }

    pub const fn panic() -> Self {
        Self {
            handler: bevy_ecs::error::panic,
        }
    }

    pub const fn custom(handler: ErrorHandler) -> Self {
        Self { handler }
    }

    pub const fn handler(&self) -> ErrorHandler {
        self.handler
    }

    #[cfg(any(feature = "clipboard", feature = "watch", feature = "headless-host"))]
    fn log_error(mut error: BevyError, ctx: ErrorContext) {
        if let Some(payload) = error.take_payload() {
            std::panic::resume_unwind(payload);
        }
        tracing::warn!(
            ecs_kind = ctx.kind(),
            ecs_name = %ctx.name(),
            error = %error,
            "ECS error handled"
        );
    }

    #[cfg(not(any(feature = "clipboard", feature = "watch", feature = "headless-host")))]
    fn log_error(mut error: BevyError, ctx: ErrorContext) {
        if let Some(payload) = error.take_payload() {
            std::panic::resume_unwind(payload);
        }
        bevy_ecs::error::warn(error, ctx);
    }
}

impl Plugin for ErrorHandlerPlugin {
    fn build(&self, app: &mut App) {
        if app.get_error_handler().is_none() {
            app.set_error_handler(self.handler);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bevy_app::Update;
    use bevy_ecs::error::{FallbackErrorHandler, Result as EcsResult};

    use super::*;

    static CUSTOM_CALLS: AtomicUsize = AtomicUsize::new(0);
    static CUSTOM_LAST: Mutex<Option<(String, String, String)>> = Mutex::new(None);
    static PRESERVED_CALLS: AtomicUsize = AtomicUsize::new(0);

    fn record_custom(error: BevyError, ctx: ErrorContext) {
        CUSTOM_CALLS.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut last) = CUSTOM_LAST.lock() {
            *last = Some((
                ctx.kind().to_string(),
                ctx.name().to_string(),
                error.to_string(),
            ));
        }
    }

    fn record_preserved(_error: BevyError, _ctx: ErrorContext) {
        PRESERVED_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    fn fail_update() -> EcsResult {
        Err("boom".into())
    }

    fn panic_update() {
        panic!("system panic");
    }

    #[test]
    fn custom_error_handler_receives_fallible_system_errors() {
        CUSTOM_CALLS.store(0, Ordering::SeqCst);
        if let Ok(mut last) = CUSTOM_LAST.lock() {
            *last = None;
        }
        let mut app = App::new();
        app.add_plugins(ErrorHandlerPlugin::custom(record_custom))
            .add_systems(Update, fail_update);
        app.update();

        assert!(app.world().contains_resource::<FallbackErrorHandler>());
        assert_eq!(CUSTOM_CALLS.load(Ordering::SeqCst), 1);
        let captured = CUSTOM_LAST.lock().ok().and_then(|guard| guard.clone());
        let (kind, name, message) = captured.expect("error handler should record system error");
        assert_eq!(kind, "system");
        assert!(!name.is_empty());
        assert!(message.contains("boom"));
    }

    #[test]
    fn default_warn_handler_handles_fallible_system_without_panicking() {
        let mut app = App::new();
        app.add_plugins(ErrorHandlerPlugin::default())
            .add_systems(Update, fail_update);
        app.update();

        assert!(app.world().contains_resource::<FallbackErrorHandler>());
    }

    #[test]
    #[should_panic(expected = "system panic")]
    fn default_warn_handler_resumes_system_panics() {
        let mut app = App::new();
        app.add_plugins(ErrorHandlerPlugin::default())
            .add_systems(Update, panic_update);
        app.update();
    }

    #[test]
    #[should_panic(expected = "boom")]
    fn panic_handler_panics_on_fallible_system_error() {
        let mut app = App::new();
        app.add_plugins(ErrorHandlerPlugin::panic())
            .add_systems(Update, fail_update);
        app.update();
    }

    #[test]
    fn preserves_existing_app_error_handler() {
        PRESERVED_CALLS.store(0, Ordering::SeqCst);
        let mut app = App::new();
        app.set_error_handler(record_preserved)
            .add_plugins(ErrorHandlerPlugin::default())
            .add_systems(Update, fail_update);
        app.update();

        assert_eq!(PRESERVED_CALLS.load(Ordering::SeqCst), 1);
    }
}
