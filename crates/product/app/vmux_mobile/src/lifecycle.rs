#[cfg(target_os = "ios")]
pub(crate) use platform::LifecycleGuard;
#[cfg(not(target_os = "ios"))]
pub(crate) use platform::LifecycleGuard;

#[cfg(target_os = "ios")]
mod platform {
    use bevy_ecs::entity::Entity;
    use bevy_window::AppLifecycle;
    use objc2::rc::Retained;
    use objc2::runtime::NSObjectProtocol;
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSObject};
    use objc2_ui_kit::{
        UIApplicationDidBecomeActiveNotification, UIApplicationDidEnterBackgroundNotification,
        UIApplicationWillEnterForegroundNotification,
    };
    use vmux_ecs::EntityTarget;
    use vmux_remote::client::{MobileRoute, RuntimeHandle};

    pub(crate) struct LifecycleGuard {
        observer: Option<Retained<LifecycleObserver>>,
    }

    impl Drop for LifecycleGuard {
        fn drop(&mut self) {
            let Some(observer) = self.observer.take() else {
                return;
            };
            unsafe {
                NSNotificationCenter::defaultCenter().removeObserver(&observer);
            }
        }
    }

    impl From<&RuntimeHandle> for LifecycleGuard {
        fn from(runtime: &RuntimeHandle) -> Self {
            let Some(mtm) = MainThreadMarker::new() else {
                tracing::error!(
                    "runtime: the lifecycle observer must be installed on the main thread"
                );
                return Self { observer: None };
            };
            let observer = {
                let this = LifecycleObserver::alloc(mtm).set_ivars((
                    EntityTarget::<MobileRoute>::new(Entity::PLACEHOLDER),
                    runtime.clone(),
                ));
                let observer: Retained<LifecycleObserver> = unsafe { msg_send![super(this), init] };
                observer
            };
            let center = NSNotificationCenter::defaultCenter();
            unsafe {
                center.addObserver_selector_name_object(
                    &observer,
                    sel!(didEnterBackground:),
                    Some(UIApplicationDidEnterBackgroundNotification),
                    None,
                );
                center.addObserver_selector_name_object(
                    &observer,
                    sel!(willEnterForeground:),
                    Some(UIApplicationWillEnterForegroundNotification),
                    None,
                );
                center.addObserver_selector_name_object(
                    &observer,
                    sel!(didBecomeActive:),
                    Some(UIApplicationDidBecomeActiveNotification),
                    None,
                );
            }
            tracing::info!("runtime: lifecycle observer installed");
            Self {
                observer: Some(observer),
            }
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "VmuxLifecycleObserver"]
        #[ivars = (EntityTarget<MobileRoute>, RuntimeHandle)]
        struct LifecycleObserver;

        impl LifecycleObserver {
            #[unsafe(method(didEnterBackground:))]
            fn did_enter_background(&self, _notification: &NSNotification) {
                let _ = RuntimeHandle::from((AppLifecycle::WillSuspend, &self.ivars().1));
            }

            #[unsafe(method(willEnterForeground:))]
            fn will_enter_foreground(&self, _notification: &NSNotification) {
                let _ = RuntimeHandle::from((AppLifecycle::WillResume, &self.ivars().1));
            }

            #[unsafe(method(didBecomeActive:))]
            fn did_become_active(&self, _notification: &NSNotification) {
                let _ = RuntimeHandle::from((AppLifecycle::Running, &self.ivars().1));
            }
        }

        unsafe impl NSObjectProtocol for LifecycleObserver {}
    );
}

#[cfg(not(target_os = "ios"))]
mod platform {
    use bevy_window::AppLifecycle;
    use vmux_remote::client::RuntimeHandle;

    #[derive(Clone, Copy)]
    pub(crate) struct LifecycleGuard(());

    impl From<&RuntimeHandle> for LifecycleGuard {
        fn from(runtime: &RuntimeHandle) -> Self {
            let _ = RuntimeHandle::from((AppLifecycle::Running, runtime));
            Self(())
        }
    }
}
