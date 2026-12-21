use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use vmux_ecs::Disabled;

pub struct DatePickerPlugin;

impl Plugin for DatePickerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<DatePickerSetOpenRequest>()
            .add_message::<DatePickerNavigateMonthRequest>()
            .add_message::<DatePickerSelectDateRequest>()
            .add_message::<DatePickerClearRequest>()
            .configure_sets(Update, DatePickerSet::Apply)
            .add_systems(
                Update,
                (set_open, navigate_month, select_date, clear)
                    .chain()
                    .in_set(DatePickerSet::Apply),
            );
    }
}

#[vmux_ecs::system_set]
pub enum DatePickerSet {
    Apply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DatePickerEntry {
    pub id: String,
    pub open: bool,
    pub range_mode: bool,
    pub view_year: i32,
    pub view_month: u8,
    pub selected: Option<CalendarDate>,
    pub range_end: Option<CalendarDate>,
    pub min_date: Option<CalendarDate>,
    pub max_date: Option<CalendarDate>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DatePickerSetOpenRequest {
    pub id: String,
    pub open: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DatePickerNavigateMonthRequest {
    pub id: String,
    pub delta_months: i32,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DatePickerSelectDateRequest {
    pub id: String,
    pub date: CalendarDate,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DatePickerClearRequest {
    pub id: String,
}

fn set_open(
    mut requests: MessageReader<DatePickerSetOpenRequest>,
    mut pickers: Query<(&mut DatePickerEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut entry, disabled) in &mut pickers {
            if entry.id == request.id {
                entry.open = !disabled && request.open;
            }
        }
    }
}

fn navigate_month(
    mut requests: MessageReader<DatePickerNavigateMonthRequest>,
    mut pickers: Query<(&mut DatePickerEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut entry, disabled) in &mut pickers {
            if disabled || entry.id != request.id {
                continue;
            }
            let current_month = i64::from(entry.view_month.clamp(1, 12)) - 1;
            let total =
                i64::from(entry.view_year) * 12 + current_month + i64::from(request.delta_months);
            let next_year = total
                .div_euclid(12)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            let next_month = (total.rem_euclid(12) + 1) as u8;
            entry.view_year = next_year;
            entry.view_month = next_month;
        }
    }
}

fn select_date(
    mut requests: MessageReader<DatePickerSelectDateRequest>,
    mut pickers: Query<(&mut DatePickerEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        let d = request.date;
        if !(1..=12).contains(&d.month) {
            continue;
        }
        let is_leap = (d.year % 4 == 0 && d.year % 100 != 0) || (d.year % 400 == 0);
        let max_day = match d.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if is_leap => 29,
            2 => 28,
            _ => continue,
        };
        if d.day < 1 || d.day > max_day {
            continue;
        }
        for (mut entry, disabled) in &mut pickers {
            if disabled || entry.id != request.id {
                continue;
            }
            if entry.min_date.is_some_and(|min| d < min)
                || entry.max_date.is_some_and(|max| d > max)
            {
                continue;
            }
            entry.view_year = d.year;
            entry.view_month = d.month;
            if entry.range_mode {
                match (entry.selected, entry.range_end) {
                    (Some(start), None) => {
                        if d < start {
                            entry.selected = Some(d);
                            entry.range_end = Some(start);
                        } else {
                            entry.range_end = Some(d);
                        }
                        entry.open = false;
                    }
                    _ => {
                        entry.selected = Some(d);
                        entry.range_end = None;
                    }
                }
            } else {
                entry.selected = Some(d);
                entry.range_end = None;
                entry.open = false;
            }
        }
    }
}

fn clear(
    mut requests: MessageReader<DatePickerClearRequest>,
    mut pickers: Query<(&mut DatePickerEntry, Has<Disabled>)>,
) {
    for request in requests.read() {
        for (mut entry, disabled) in &mut pickers {
            if !disabled && entry.id == request.id {
                entry.selected = None;
                entry.range_end = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_picker_validates_calendar_bounds_navigates_months_and_orders_range() {
        let mut app = App::new();
        app.add_plugins(DatePickerPlugin);

        let entity = app
            .world_mut()
            .spawn(DatePickerEntry {
                id: "sprint".into(),
                open: true,
                range_mode: true,
                view_year: 2026,
                view_month: 12,
                selected: None,
                range_end: None,
                min_date: Some(CalendarDate {
                    year: 2026,
                    month: 12,
                    day: 5,
                }),
                max_date: None,
            })
            .id();

        app.world_mut()
            .write_message(DatePickerNavigateMonthRequest {
                id: "sprint".into(),
                delta_months: 1,
            });
        app.update();
        let state = app.world().get::<DatePickerEntry>(entity).unwrap();
        assert_eq!((state.view_year, state.view_month), (2027, 1));

        app.world_mut().write_message(DatePickerSelectDateRequest {
            id: "sprint".into(),
            date: CalendarDate {
                year: 2026,
                month: 12,
                day: 2,
            },
        });
        app.update();
        assert!(
            app.world()
                .get::<DatePickerEntry>(entity)
                .unwrap()
                .selected
                .is_none()
        );

        app.world_mut().write_message(DatePickerSelectDateRequest {
            id: "sprint".into(),
            date: CalendarDate {
                year: 2026,
                month: 12,
                day: 20,
            },
        });
        app.world_mut().write_message(DatePickerSelectDateRequest {
            id: "sprint".into(),
            date: CalendarDate {
                year: 2026,
                month: 12,
                day: 10,
            },
        });
        app.update();
        let state = app.world().get::<DatePickerEntry>(entity).unwrap();
        assert_eq!(state.selected.unwrap().day, 10);
        assert_eq!(state.range_end.unwrap().day, 20);
        assert!(!state.open);
    }
}
