use std::mem::{MaybeUninit, zeroed};

use libc::{localtime_r, mktime, time_t, tm};

use crate::calendar::{CivilDate, EpochDays};
use crate::platform::{
    LocalDateTimeParts, LocalEpochSecs, LocalMidnightEpochSecs, LocalMidnightRequest,
};

impl TryFrom<LocalEpochSecs> for LocalDateTimeParts {
    type Error = &'static str;

    fn try_from(input: LocalEpochSecs) -> Result<Self, Self::Error> {
        let epoch_secs = input.0;
        let raw_time = time_t::try_from(epoch_secs).map_err(|_| "epoch out of time_t range")?;
        let mut local = MaybeUninit::<tm>::zeroed();
        let result = unsafe { localtime_r(&raw_time, local.as_mut_ptr()) };
        if result.is_null() {
            return Err("localtime_r failed");
        }
        let local = unsafe { local.assume_init() };
        let year = local
            .tm_year
            .checked_add(1900)
            .ok_or("local year overflow")?;
        let month = local
            .tm_mon
            .checked_add(1)
            .and_then(|value| u8::try_from(value).ok())
            .ok_or("local month out of range")?;
        let day = u8::try_from(local.tm_mday).map_err(|_| "local day out of range")?;
        let hour = u8::try_from(local.tm_hour).map_err(|_| "local hour out of range")?;
        let minute = u8::try_from(local.tm_min).map_err(|_| "local minute out of range")?;
        let second =
            u8::try_from(local.tm_sec.clamp(0, 59)).map_err(|_| "local second out of range")?;
        let local_date = CivilDate::try_from((year, month, day))?;
        let local_secs = EpochDays::from(local_date)
            .0
            .checked_mul(86_400)
            .and_then(|secs| {
                secs.checked_add(
                    i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second),
                )
            })
            .ok_or("local timestamp overflow")?;
        let utc_offset_secs = local_secs
            .checked_sub(epoch_secs)
            .and_then(|offset| i32::try_from(offset).ok())
            .ok_or("utc offset overflow")?;
        Ok(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            utc_offset_secs,
        })
    }
}

impl TryFrom<LocalMidnightRequest> for LocalMidnightEpochSecs {
    type Error = &'static str;

    fn try_from(request: LocalMidnightRequest) -> Result<Self, Self::Error> {
        let _ = CivilDate::try_from((request.year, request.month, request.day))?;
        let mut local: tm = unsafe { zeroed() };
        local.tm_year = request
            .year
            .checked_sub(1900)
            .ok_or("year out of tm_year range")?;
        local.tm_mon = i32::from(request.month) - 1;
        local.tm_mday = i32::from(request.day);
        local.tm_hour = 0;
        local.tm_min = 0;
        local.tm_sec = 0;
        local.tm_isdst = -1;
        local.tm_wday = -1;
        let epoch = unsafe { mktime(&mut local) };
        if epoch == -1 && local.tm_wday < 0 {
            return Err("mktime failed");
        }
        Ok(Self(epoch as i64))
    }
}
