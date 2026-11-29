use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;

use crate::{
    Job, JobReady, JobSet, JobsPlugin, accept, cancel, cleanup, collect, retire, submit, wake,
};

pub trait JobList: 'static {
    fn register(app: &mut App);
}

pub struct JobPlugin<J: JobList>(PhantomData<fn() -> J>);

impl<J: JobList> Default for JobPlugin<J> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<J: JobList> Plugin for JobPlugin<J> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<JobsPlugin>() {
            app.add_plugins(JobsPlugin);
        }
        J::register(app);
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Resource)]
struct RegisteredJob<J: Job>(PhantomData<fn() -> J>);

impl<J: Job> RegisteredJob<J> {
    fn ensure(app: &mut App) {
        if app.world().contains_resource::<Self>() {
            return;
        }
        app.insert_resource(Self(PhantomData))
            .add_message::<JobReady<J>>()
            .add_observer(retire::<J>)
            .add_systems(
                Update,
                (cancel::<J>, accept::<J>, submit::<J>)
                    .chain()
                    .in_set(JobSet::Submit),
            )
            .add_systems(Update, collect::<J>.in_set(JobSet::Collect))
            .add_systems(
                PostUpdate,
                (cancel::<J>, cleanup::<J>).chain().in_set(JobSet::Cleanup),
            )
            .add_systems(PostUpdate, wake::<J>.after(JobSet::Cleanup));
    }
}

impl<J: Job> JobList for J {
    fn register(app: &mut App) {
        RegisteredJob::<J>::ensure(app);
    }
}

impl JobList for () {
    fn register(_app: &mut App) {}
}

impl<J0: JobList> JobList for (J0,) {
    fn register(app: &mut App) {
        J0::register(app);
    }
}

impl<J0: JobList, J1: JobList> JobList for (J0, J1) {
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
    }
}

impl<J0: JobList, J1: JobList, J2: JobList> JobList for (J0, J1, J2) {
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
    }
}

impl<J0: JobList, J1: JobList, J2: JobList, J3: JobList> JobList for (J0, J1, J2, J3) {
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
        J3::register(app);
    }
}

impl<J0: JobList, J1: JobList, J2: JobList, J3: JobList, J4: JobList> JobList
    for (J0, J1, J2, J3, J4)
{
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
        J3::register(app);
        J4::register(app);
    }
}

impl<J0: JobList, J1: JobList, J2: JobList, J3: JobList, J4: JobList, J5: JobList> JobList
    for (J0, J1, J2, J3, J4, J5)
{
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
        J3::register(app);
        J4::register(app);
        J5::register(app);
    }
}

impl<J0: JobList, J1: JobList, J2: JobList, J3: JobList, J4: JobList, J5: JobList, J6: JobList>
    JobList for (J0, J1, J2, J3, J4, J5, J6)
{
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
        J3::register(app);
        J4::register(app);
        J5::register(app);
        J6::register(app);
    }
}

impl<
    J0: JobList,
    J1: JobList,
    J2: JobList,
    J3: JobList,
    J4: JobList,
    J5: JobList,
    J6: JobList,
    J7: JobList,
> JobList for (J0, J1, J2, J3, J4, J5, J6, J7)
{
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
        J3::register(app);
        J4::register(app);
        J5::register(app);
        J6::register(app);
        J7::register(app);
    }
}

impl<
    J0: JobList,
    J1: JobList,
    J2: JobList,
    J3: JobList,
    J4: JobList,
    J5: JobList,
    J6: JobList,
    J7: JobList,
    J8: JobList,
> JobList for (J0, J1, J2, J3, J4, J5, J6, J7, J8)
{
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
        J3::register(app);
        J4::register(app);
        J5::register(app);
        J6::register(app);
        J7::register(app);
        J8::register(app);
    }
}

impl<
    J0: JobList,
    J1: JobList,
    J2: JobList,
    J3: JobList,
    J4: JobList,
    J5: JobList,
    J6: JobList,
    J7: JobList,
    J8: JobList,
    J9: JobList,
> JobList for (J0, J1, J2, J3, J4, J5, J6, J7, J8, J9)
{
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
        J3::register(app);
        J4::register(app);
        J5::register(app);
        J6::register(app);
        J7::register(app);
        J8::register(app);
        J9::register(app);
    }
}

impl<
    J0: JobList,
    J1: JobList,
    J2: JobList,
    J3: JobList,
    J4: JobList,
    J5: JobList,
    J6: JobList,
    J7: JobList,
    J8: JobList,
    J9: JobList,
    J10: JobList,
> JobList for (J0, J1, J2, J3, J4, J5, J6, J7, J8, J9, J10)
{
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
        J3::register(app);
        J4::register(app);
        J5::register(app);
        J6::register(app);
        J7::register(app);
        J8::register(app);
        J9::register(app);
        J10::register(app);
    }
}

impl<
    J0: JobList,
    J1: JobList,
    J2: JobList,
    J3: JobList,
    J4: JobList,
    J5: JobList,
    J6: JobList,
    J7: JobList,
    J8: JobList,
    J9: JobList,
    J10: JobList,
    J11: JobList,
> JobList for (J0, J1, J2, J3, J4, J5, J6, J7, J8, J9, J10, J11)
{
    fn register(app: &mut App) {
        J0::register(app);
        J1::register(app);
        J2::register(app);
        J3::register(app);
        J4::register(app);
        J5::register(app);
        J6::register(app);
        J7::register(app);
        J8::register(app);
        J9::register(app);
        J10::register(app);
        J11::register(app);
    }
}
