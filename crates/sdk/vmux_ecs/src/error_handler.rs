use std::panic;

use bevy_app::{App, Plugin};
use bevy_ecs::error::{self, BevyError, ErrorContext, ErrorHandler, Severity};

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

    pub const fn match_severity() -> Self {
        Self {
            handler: error::match_severity,
        }
    }

    pub const fn panic() -> Self {
        Self {
            handler: error::panic,
        }
    }

    pub const fn custom(handler: ErrorHandler) -> Self {
        Self { handler }
    }

    pub const fn handler(&self) -> ErrorHandler {
        self.handler
    }

    fn log_error(mut error: BevyError, ctx: ErrorContext) {
        if let Some(payload) = error.take_payload() {
            panic::resume_unwind(payload);
        }
        let severity = error.severity();
        let kind = ctx.kind();
        let name = ctx.name();
        let system = match &ctx {
            ErrorContext::RunCondition { system, .. } => Some(&**system),
            _ => None,
        };
        match severity {
            Severity::Ignore => {}
            Severity::Trace => tracing::trace!(
                ecs_kind = kind,
                ecs_name = %name,
                ecs_system = system,
                severity = ?severity,
                error = %error,
                "ECS error handled"
            ),
            Severity::Debug => tracing::debug!(
                ecs_kind = kind,
                ecs_name = %name,
                ecs_system = system,
                severity = ?severity,
                error = %error,
                "ECS error handled"
            ),
            Severity::Info => tracing::info!(
                ecs_kind = kind,
                ecs_name = %name,
                ecs_system = system,
                severity = ?severity,
                error = %error,
                "ECS error handled"
            ),
            Severity::Warning => tracing::warn!(
                ecs_kind = kind,
                ecs_name = %name,
                ecs_system = system,
                severity = ?severity,
                error = %error,
                "ECS error handled"
            ),
            Severity::Error | Severity::Panic => tracing::error!(
                ecs_kind = kind,
                ecs_name = %name,
                ecs_system = system,
                severity = ?severity,
                error = %error,
                "ECS error handled"
            ),
        }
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
    use std::fmt::Debug;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use bevy_app::Update;
    use bevy_ecs::error::{
        ContextExt, FallbackErrorHandler, Result as EcsResult, ResultSeverityExt,
    };
    use bevy_ecs::schedule::IntoScheduleConfigs;
    use tracing::field::{Field, Visit};
    use tracing::span::{Attributes, Id, Record};
    use tracing::subscriber::with_default;
    use tracing::{Event, Level, Metadata, Subscriber};

    use super::*;

    static CUSTOM_CALLS: AtomicUsize = AtomicUsize::new(0);
    static CUSTOM_LAST: Mutex<Option<(String, String, String)>> = Mutex::new(None);
    static PRESERVED_CALLS: AtomicUsize = AtomicUsize::new(0);

    #[derive(Clone, Debug)]
    struct RecordedEvent {
        level: Level,
        ecs_kind: Option<String>,
        ecs_name: Option<String>,
        ecs_system: Option<String>,
        severity: Option<String>,
        error: Option<String>,
    }

    #[derive(Default)]
    struct FieldCollector {
        ecs_kind: Option<String>,
        ecs_name: Option<String>,
        ecs_system: Option<String>,
        severity: Option<String>,
        error: Option<String>,
    }

    impl Visit for FieldCollector {
        fn record_str(&mut self, field: &Field, value: &str) {
            match field.name() {
                "ecs_kind" => self.ecs_kind = Some(value.to_string()),
                "ecs_name" => self.ecs_name = Some(value.to_string()),
                "ecs_system" => self.ecs_system = Some(value.to_string()),
                "severity" => self.severity = Some(value.to_string()),
                "error" => self.error = Some(value.to_string()),
                _ => {}
            }
        }

        fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
            self.record_str(field, &format!("{value:?}"));
        }
    }

    struct CaptureSubscriber {
        events: Arc<Mutex<Vec<RecordedEvent>>>,
    }

    impl Subscriber for CaptureSubscriber {
        fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _span: &Attributes<'_>) -> Id {
            Id::from_u64(1)
        }

        fn record(&self, _span: &Id, _values: &Record<'_>) {}

        fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

        fn event(&self, event: &Event<'_>) {
            let mut fields = FieldCollector::default();
            event.record(&mut fields);
            if let Ok(mut guard) = self.events.lock() {
                guard.push(RecordedEvent {
                    level: *event.metadata().level(),
                    ecs_kind: fields.ecs_kind,
                    ecs_name: fields.ecs_name,
                    ecs_system: fields.ecs_system,
                    severity: fields.severity,
                    error: fields.error,
                });
            }
        }

        fn enter(&self, _span: &Id) {}

        fn exit(&self, _span: &Id) {}
    }

    fn capture_events(run: impl FnOnce()) -> Vec<RecordedEvent> {
        let events = Arc::new(Mutex::new(Vec::new()));
        let subscriber = CaptureSubscriber {
            events: Arc::clone(&events),
        };
        with_default(subscriber, run);
        events.lock().map(|guard| guard.clone()).unwrap_or_default()
    }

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

    fn fail_with_context() -> EcsResult {
        let _: usize = "not-a-number"
            .parse()
            .with_context(|| "parsing pilot count")
            .warn()?;
        Ok(())
    }

    fn fail_severity_ignore() -> EcsResult {
        Err(BevyError::ignore("ignored failure"))
    }

    fn fail_severity_trace() -> EcsResult {
        Err(BevyError::trace("trace failure"))
    }

    fn fail_severity_debug() -> EcsResult {
        Err(BevyError::debug("debug failure"))
    }

    fn fail_severity_info() -> EcsResult {
        Err(BevyError::info("info failure"))
    }

    fn fail_severity_warning() -> EcsResult {
        Err(BevyError::warning("warning failure"))
    }

    fn fail_severity_error() -> EcsResult {
        Err(BevyError::error("error failure"))
    }

    fn fail_run_condition() -> EcsResult<bool> {
        Err(BevyError::warning("condition failed"))
    }

    fn gated_noop() {}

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
    fn default_handler_routes_every_severity_to_matching_tracing_level_without_panicking() {
        let events = capture_events(|| {
            let mut app = App::new();
            app.add_plugins((
                crate::ScheduleExecutorPlugin::default(),
                ErrorHandlerPlugin::default(),
            ))
            .add_systems(
                Update,
                (
                    fail_severity_ignore,
                    fail_severity_trace,
                    fail_severity_debug,
                    fail_severity_info,
                    fail_severity_warning,
                    fail_severity_error,
                    fail_update,
                )
                    .chain(),
            );
            app.update();
            assert!(app.world().contains_resource::<FallbackErrorHandler>());
        });

        let levels: Vec<Level> = events.iter().map(|event| event.level).collect();
        assert_eq!(
            levels,
            vec![
                Level::TRACE,
                Level::DEBUG,
                Level::INFO,
                Level::WARN,
                Level::ERROR,
                Level::ERROR,
            ]
        );
        assert!(
            events
                .iter()
                .all(|event| event.ecs_kind.as_deref() == Some("system"))
        );
        assert!(
            events[5]
                .error
                .as_deref()
                .is_some_and(|message| message.contains("boom"))
        );
        assert_eq!(events[5].severity.as_deref(), Some("Panic"));
    }

    #[test]
    fn default_handler_preserves_context_and_run_condition_metadata() {
        let events = capture_events(|| {
            let mut app = App::new();
            app.add_plugins((
                crate::ScheduleExecutorPlugin::default(),
                ErrorHandlerPlugin::default(),
            ))
            .add_systems(
                Update,
                (fail_with_context, gated_noop.run_if(fail_run_condition)).chain(),
            );
            app.update();
        });

        assert_eq!(events.len(), 2);
        assert_eq!(events[0].level, Level::WARN);
        assert_eq!(events[0].ecs_kind.as_deref(), Some("system"));
        assert!(
            events[0]
                .ecs_name
                .as_deref()
                .is_some_and(|name| !name.is_empty())
        );
        assert!(events[0].ecs_system.is_none());
        assert!(
            events[0]
                .error
                .as_deref()
                .is_some_and(|message| message.contains("parsing pilot count"))
        );
        assert_eq!(events[1].level, Level::WARN);
        assert_eq!(events[1].ecs_kind.as_deref(), Some("run condition"));
        assert!(
            events[1]
                .ecs_name
                .as_deref()
                .is_some_and(|name| !name.is_empty())
        );
        assert!(
            events[1]
                .ecs_system
                .as_deref()
                .is_some_and(|name| !name.is_empty())
        );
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
    fn match_severity_handler_allows_warnings_without_panicking() {
        let mut app = App::new();
        app.add_plugins(ErrorHandlerPlugin::match_severity())
            .add_systems(Update, fail_severity_warning);
        app.update();
    }

    #[test]
    #[should_panic(expected = "boom")]
    fn match_severity_handler_panics_on_panic_severity() {
        let mut app = App::new();
        app.add_plugins(ErrorHandlerPlugin::match_severity())
            .add_systems(Update, fail_update);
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
