use bevy_app::App;
use bevy_ecs::prelude::Component;

use crate::io::{IoTaskList, IoTaskRegistration};

impl<E: Send + Sync + 'static> IoTaskList<E> for () {
    fn register(_app: &mut App) {}
}

impl<E: Send + Sync + 'static, T0: Component> IoTaskList<E> for (T0,) {
    fn register(app: &mut App) {
        IoTaskRegistration(app).ensure::<T0, E>();
    }
}

impl<E: Send + Sync + 'static, T0: Component, T1: Component> IoTaskList<E> for (T0, T1) {
    fn register(app: &mut App) {
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
    }
}

impl<E: Send + Sync + 'static, T0: Component, T1: Component, T2: Component> IoTaskList<E>
    for (T0, T1, T2)
{
    fn register(app: &mut App) {
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
    }
}

impl<E: Send + Sync + 'static, T0: Component, T1: Component, T2: Component, T3: Component>
    IoTaskList<E> for (T0, T1, T2, T3)
{
    fn register(app: &mut App) {
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
        IoTaskRegistration(app).ensure::<T7, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
        IoTaskRegistration(app).ensure::<T7, E>();
        IoTaskRegistration(app).ensure::<T8, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
        IoTaskRegistration(app).ensure::<T7, E>();
        IoTaskRegistration(app).ensure::<T8, E>();
        IoTaskRegistration(app).ensure::<T9, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
        IoTaskRegistration(app).ensure::<T7, E>();
        IoTaskRegistration(app).ensure::<T8, E>();
        IoTaskRegistration(app).ensure::<T9, E>();
        IoTaskRegistration(app).ensure::<T10, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
        IoTaskRegistration(app).ensure::<T7, E>();
        IoTaskRegistration(app).ensure::<T8, E>();
        IoTaskRegistration(app).ensure::<T9, E>();
        IoTaskRegistration(app).ensure::<T10, E>();
        IoTaskRegistration(app).ensure::<T11, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
        IoTaskRegistration(app).ensure::<T7, E>();
        IoTaskRegistration(app).ensure::<T8, E>();
        IoTaskRegistration(app).ensure::<T9, E>();
        IoTaskRegistration(app).ensure::<T10, E>();
        IoTaskRegistration(app).ensure::<T11, E>();
        IoTaskRegistration(app).ensure::<T12, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
        IoTaskRegistration(app).ensure::<T7, E>();
        IoTaskRegistration(app).ensure::<T8, E>();
        IoTaskRegistration(app).ensure::<T9, E>();
        IoTaskRegistration(app).ensure::<T10, E>();
        IoTaskRegistration(app).ensure::<T11, E>();
        IoTaskRegistration(app).ensure::<T12, E>();
        IoTaskRegistration(app).ensure::<T13, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
        IoTaskRegistration(app).ensure::<T7, E>();
        IoTaskRegistration(app).ensure::<T8, E>();
        IoTaskRegistration(app).ensure::<T9, E>();
        IoTaskRegistration(app).ensure::<T10, E>();
        IoTaskRegistration(app).ensure::<T11, E>();
        IoTaskRegistration(app).ensure::<T12, E>();
        IoTaskRegistration(app).ensure::<T13, E>();
        IoTaskRegistration(app).ensure::<T14, E>();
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
        IoTaskRegistration(app).ensure::<T0, E>();
        IoTaskRegistration(app).ensure::<T1, E>();
        IoTaskRegistration(app).ensure::<T2, E>();
        IoTaskRegistration(app).ensure::<T3, E>();
        IoTaskRegistration(app).ensure::<T4, E>();
        IoTaskRegistration(app).ensure::<T5, E>();
        IoTaskRegistration(app).ensure::<T6, E>();
        IoTaskRegistration(app).ensure::<T7, E>();
        IoTaskRegistration(app).ensure::<T8, E>();
        IoTaskRegistration(app).ensure::<T9, E>();
        IoTaskRegistration(app).ensure::<T10, E>();
        IoTaskRegistration(app).ensure::<T11, E>();
        IoTaskRegistration(app).ensure::<T12, E>();
        IoTaskRegistration(app).ensure::<T13, E>();
        IoTaskRegistration(app).ensure::<T14, E>();
        IoTaskRegistration(app).ensure::<T15, E>();
    }
}
