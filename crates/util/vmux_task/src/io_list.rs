use bevy_app::App;
use bevy_ecs::prelude::Component;

use crate::io::{IoTaskList, RegisteredTask};

impl<E: Send + Sync + 'static> IoTaskList<E> for () {
    fn register(_app: &mut App) {}
}

impl<E: Send + Sync + 'static, T0: Component> IoTaskList<E> for (T0,) {
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
    }
}

impl<E: Send + Sync + 'static, T0: Component, T1: Component> IoTaskList<E> for (T0, T1) {
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
    }
}

impl<E: Send + Sync + 'static, T0: Component, T1: Component, T2: Component> IoTaskList<E>
    for (T0, T1, T2)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
    }
}

impl<E: Send + Sync + 'static, T0: Component, T1: Component, T2: Component, T3: Component>
    IoTaskList<E> for (T0, T1, T2, T3)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4, T5)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4, T5, T6)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
    T7: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4, T5, T6, T7)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
        RegisteredTask::<T7, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
    T7: Component,
    T8: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4, T5, T6, T7, T8)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
        RegisteredTask::<T7, E>::ensure(app);
        RegisteredTask::<T8, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
    T7: Component,
    T8: Component,
    T9: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
        RegisteredTask::<T7, E>::ensure(app);
        RegisteredTask::<T8, E>::ensure(app);
        RegisteredTask::<T9, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
    T7: Component,
    T8: Component,
    T9: Component,
    T10: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
        RegisteredTask::<T7, E>::ensure(app);
        RegisteredTask::<T8, E>::ensure(app);
        RegisteredTask::<T9, E>::ensure(app);
        RegisteredTask::<T10, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
    T7: Component,
    T8: Component,
    T9: Component,
    T10: Component,
    T11: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
        RegisteredTask::<T7, E>::ensure(app);
        RegisteredTask::<T8, E>::ensure(app);
        RegisteredTask::<T9, E>::ensure(app);
        RegisteredTask::<T10, E>::ensure(app);
        RegisteredTask::<T11, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
    T7: Component,
    T8: Component,
    T9: Component,
    T10: Component,
    T11: Component,
    T12: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
        RegisteredTask::<T7, E>::ensure(app);
        RegisteredTask::<T8, E>::ensure(app);
        RegisteredTask::<T9, E>::ensure(app);
        RegisteredTask::<T10, E>::ensure(app);
        RegisteredTask::<T11, E>::ensure(app);
        RegisteredTask::<T12, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
    T7: Component,
    T8: Component,
    T9: Component,
    T10: Component,
    T11: Component,
    T12: Component,
    T13: Component,
> IoTaskList<E> for (T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13)
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
        RegisteredTask::<T7, E>::ensure(app);
        RegisteredTask::<T8, E>::ensure(app);
        RegisteredTask::<T9, E>::ensure(app);
        RegisteredTask::<T10, E>::ensure(app);
        RegisteredTask::<T11, E>::ensure(app);
        RegisteredTask::<T12, E>::ensure(app);
        RegisteredTask::<T13, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
    T7: Component,
    T8: Component,
    T9: Component,
    T10: Component,
    T11: Component,
    T12: Component,
    T13: Component,
    T14: Component,
> IoTaskList<E>
    for (
        T0,
        T1,
        T2,
        T3,
        T4,
        T5,
        T6,
        T7,
        T8,
        T9,
        T10,
        T11,
        T12,
        T13,
        T14,
    )
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
        RegisteredTask::<T7, E>::ensure(app);
        RegisteredTask::<T8, E>::ensure(app);
        RegisteredTask::<T9, E>::ensure(app);
        RegisteredTask::<T10, E>::ensure(app);
        RegisteredTask::<T11, E>::ensure(app);
        RegisteredTask::<T12, E>::ensure(app);
        RegisteredTask::<T13, E>::ensure(app);
        RegisteredTask::<T14, E>::ensure(app);
    }
}

impl<
    E: Send + Sync + 'static,
    T0: Component,
    T1: Component,
    T2: Component,
    T3: Component,
    T4: Component,
    T5: Component,
    T6: Component,
    T7: Component,
    T8: Component,
    T9: Component,
    T10: Component,
    T11: Component,
    T12: Component,
    T13: Component,
    T14: Component,
    T15: Component,
> IoTaskList<E>
    for (
        T0,
        T1,
        T2,
        T3,
        T4,
        T5,
        T6,
        T7,
        T8,
        T9,
        T10,
        T11,
        T12,
        T13,
        T14,
        T15,
    )
{
    fn register(app: &mut App) {
        RegisteredTask::<T0, E>::ensure(app);
        RegisteredTask::<T1, E>::ensure(app);
        RegisteredTask::<T2, E>::ensure(app);
        RegisteredTask::<T3, E>::ensure(app);
        RegisteredTask::<T4, E>::ensure(app);
        RegisteredTask::<T5, E>::ensure(app);
        RegisteredTask::<T6, E>::ensure(app);
        RegisteredTask::<T7, E>::ensure(app);
        RegisteredTask::<T8, E>::ensure(app);
        RegisteredTask::<T9, E>::ensure(app);
        RegisteredTask::<T10, E>::ensure(app);
        RegisteredTask::<T11, E>::ensure(app);
        RegisteredTask::<T12, E>::ensure(app);
        RegisteredTask::<T13, E>::ensure(app);
        RegisteredTask::<T14, E>::ensure(app);
        RegisteredTask::<T15, E>::ensure(app);
    }
}
