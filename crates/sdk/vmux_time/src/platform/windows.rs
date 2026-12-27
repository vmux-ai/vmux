use std::ffi::c_void;
use std::ptr;

use crate::calendar::{CivilDate, CivilDateTime, EpochDays, EpochSecs, Utc};
use crate::platform::{
    LocalDateTimeParts, LocalEpochSecs, LocalMidnightEpochSecs, LocalMidnightRequest,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SystemTimeToTzSpecificLocalTime(
        time_zone: *const c_void,
        universal_time: *const SystemTime,
        local_time: *mut SystemTime,
    ) -> i32;

    fn TzSpecificLocalTimeToSystemTime(
        time_zone: *const c_void,
        local_time: *const SystemTime,
        universal_time: *mut SystemTime,
    ) -> i32;
}

impl TryFrom<LocalEpochSecs> for LocalDateTimeParts {
    type Error = &'static str;

    fn try_from(input: LocalEpochSecs) -> Result<Self, Self::Error> {
        let epoch_secs = input.0;
        let utc = CivilDateTime::try_from(Utc(EpochSecs(epoch_secs)))?;
        let Ok(year) = u16::try_from(utc.year) else {
            return Ok(Self {
                year: utc.year,
                month: utc.month,
                day: utc.day,
                hour: utc.hour,
                minute: utc.minute,
                second: utc.second,
                utc_offset_secs: 0,
            });
        };
        if !(1601..=30_827).contains(&year) {
            return Ok(Self {
                year: utc.year,
                month: utc.month,
                day: utc.day,
                hour: utc.hour,
                minute: utc.minute,
                second: utc.second,
                utc_offset_secs: 0,
            });
        }
        let utc_st = SystemTime {
            year,
            month: u16::from(utc.month),
            day_of_week: 0,
            day: u16::from(utc.day),
            hour: u16::from(utc.hour),
            minute: u16::from(utc.minute),
            second: u16::from(utc.second),
            milliseconds: 0,
        };
        let mut local_st = SystemTime::default();
        let ok = unsafe { SystemTimeToTzSpecificLocalTime(ptr::null(), &utc_st, &mut local_st) };
        if ok == 0 {
            return Err("SystemTimeToTzSpecificLocalTime failed");
        }
        let local_year = i32::from(local_st.year);
        let local_month = u8::try_from(local_st.month).map_err(|_| "local month out of range")?;
        let local_day = u8::try_from(local_st.day).map_err(|_| "local day out of range")?;
        let local_hour = u8::try_from(local_st.hour).map_err(|_| "local hour out of range")?;
        let local_minute =
            u8::try_from(local_st.minute).map_err(|_| "local minute out of range")?;
        let local_second =
            u8::try_from(local_st.second.min(59)).map_err(|_| "local second out of range")?;
        let local_date = CivilDate::try_from((local_year, local_month, local_day))?;
        let local_secs = EpochDays::from(local_date)
            .0
            .checked_mul(86_400)
            .and_then(|secs| {
                secs.checked_add(
                    i64::from(local_hour) * 3_600
                        + i64::from(local_minute) * 60
                        + i64::from(local_second),
                )
            })
            .ok_or("local timestamp overflow")?;
        let utc_offset_secs = local_secs
            .checked_sub(epoch_secs)
            .and_then(|offset| i32::try_from(offset).ok())
            .ok_or("utc offset overflow")?;
        Ok(Self {
            year: local_year,
            month: local_month,
            day: local_day,
            hour: local_hour,
            minute: local_minute,
            second: local_second,
            utc_offset_secs,
        })
    }
}

impl TryFrom<LocalMidnightRequest> for LocalMidnightEpochSecs {
    type Error = &'static str;

    fn try_from(request: LocalMidnightRequest) -> Result<Self, Self::Error> {
        let date = CivilDate::try_from((request.year, request.month, request.day))?;
        let Ok(win_year) = u16::try_from(request.year) else {
            return EpochDays::from(date)
                .0
                .checked_mul(86_400)
                .map(Self)
                .ok_or("epoch overflow");
        };
        if !(1601..=30_827).contains(&win_year) {
            return EpochDays::from(date)
                .0
                .checked_mul(86_400)
                .map(Self)
                .ok_or("epoch overflow");
        }
        let local_st = SystemTime {
            year: win_year,
            month: u16::from(request.month),
            day_of_week: 0,
            day: u16::from(request.day),
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        let mut utc_st = SystemTime::default();
        let ok = unsafe { TzSpecificLocalTimeToSystemTime(ptr::null(), &local_st, &mut utc_st) };
        if ok == 0 {
            return Err("TzSpecificLocalTimeToSystemTime failed");
        }
        let utc_date = CivilDate::try_from((
            i32::from(utc_st.year),
            u8::try_from(utc_st.month).map_err(|_| "utc month out of range")?,
            u8::try_from(utc_st.day).map_err(|_| "utc day out of range")?,
        ))?;
        let secs = EpochDays::from(utc_date)
            .0
            .checked_mul(86_400)
            .and_then(|secs| {
                secs.checked_add(
                    i64::from(utc_st.hour) * 3_600
                        + i64::from(utc_st.minute) * 60
                        + i64::from(utc_st.second.min(59)),
                )
            })
            .ok_or("utc timestamp overflow")?;
        Ok(Self(secs))
    }
}
