use std::fmt::{self, Display, Formatter};
use std::ops::Add;

use web_time::{SystemTime, UNIX_EPOCH};

pub use format::{
    CompactMillisStamp, CompactNanosStamp, FileTimestamp, HourMinute, UtcDateTimeLabel,
};

use crate::platform::{
    LocalDateTimeParts, LocalEpochSecs, LocalMidnightEpochSecs, LocalMidnightRequest,
};

mod format;
mod parse;
#[cfg(test)]
mod tests;

pub(super) const SECS_PER_DAY: i64 = 86_400;
const NANOS_PER_SEC: u32 = 1_000_000_000;
pub(super) const NANOS_PER_MILLI: u32 = 1_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WallClock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Utc<T>(pub T);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Local<T>(pub T);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochSecs(pub i64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochMillis(pub i64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpochDays(pub i64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalMidnightMillis(pub i64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnixEpoch {
    pub secs: i64,
    pub nanos: u32,
}

impl From<SystemTime> for UnixEpoch {
    fn from(time: SystemTime) -> Self {
        match time.duration_since(UNIX_EPOCH) {
            Ok(duration) => Self {
                secs: i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
                nanos: duration.subsec_nanos(),
            },
            Err(error) => {
                let duration = error.duration();
                let secs = i64::try_from(duration.as_secs()).unwrap_or(i64::MAX);
                let nanos = duration.subsec_nanos();
                if nanos == 0 {
                    Self {
                        secs: secs.saturating_neg(),
                        nanos: 0,
                    }
                } else {
                    Self {
                        secs: secs.saturating_neg().saturating_sub(1),
                        nanos: NANOS_PER_SEC - nanos,
                    }
                }
            }
        }
    }
}

impl From<WallClock> for UnixEpoch {
    fn from(_: WallClock) -> Self {
        Self::from(SystemTime::now())
    }
}

impl From<EpochSecs> for UnixEpoch {
    fn from(epoch_secs: EpochSecs) -> Self {
        Self {
            secs: epoch_secs.0,
            nanos: 0,
        }
    }
}

impl From<EpochMillis> for UnixEpoch {
    fn from(epoch_millis: EpochMillis) -> Self {
        let secs = epoch_millis.0.div_euclid(1_000);
        let rem_millis = epoch_millis.0.rem_euclid(1_000) as u32;
        Self {
            secs,
            nanos: rem_millis * NANOS_PER_MILLI,
        }
    }
}

impl From<UnixEpoch> for EpochMillis {
    fn from(epoch: UnixEpoch) -> Self {
        Self(
            epoch
                .secs
                .saturating_mul(1_000)
                .saturating_add(i64::from(epoch.nanos / NANOS_PER_MILLI)),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CivilDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl TryFrom<(i32, u8, u8)> for CivilDate {
    type Error = &'static str;

    fn try_from((year, month, day): (i32, u8, u8)) -> Result<Self, Self::Error> {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let max_day = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                if leap {
                    29
                } else {
                    28
                }
            }
            _ => return Err("month out of range"),
        };
        if day < 1 || day > max_day {
            return Err("day out of range");
        }
        Ok(Self { year, month, day })
    }
}

impl TryFrom<EpochDays> for CivilDate {
    type Error = &'static str;

    fn try_from(days: EpochDays) -> Result<Self, Self::Error> {
        let z = days.0.checked_add(719_468).ok_or("epoch day overflow")?;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
        let year = i32::try_from(y + i64::from(month <= 2)).map_err(|_| "year out of range")?;
        Ok(Self { year, month, day })
    }
}

impl From<CivilDate> for EpochDays {
    fn from(date: CivilDate) -> Self {
        let y = i64::from(date.year) - i64::from(date.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(date.month);
        let d = i64::from(date.day);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        Self(era * 146_097 + doe - 719_468)
    }
}

impl From<CivilDateTime> for CivilDate {
    fn from(dt: CivilDateTime) -> Self {
        Self {
            year: dt.year,
            month: dt.month,
            day: dt.day,
        }
    }
}

impl Add<i64> for CivilDate {
    type Output = Option<Self>;

    fn add(self, delta_days: i64) -> Self::Output {
        let target = EpochDays::from(self).0.checked_add(delta_days)?;
        Self::try_from(EpochDays(target)).ok()
    }
}

impl Display for CivilDate {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if self.year < 0 {
            write!(
                f,
                "-{:04}-{:02}-{:02}",
                self.year.unsigned_abs(),
                self.month,
                self.day
            )
        } else {
            write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
        }
    }
}

impl TryFrom<CivilDate> for LocalMidnightMillis {
    type Error = &'static str;

    fn try_from(date: CivilDate) -> Result<Self, Self::Error> {
        let secs = LocalMidnightEpochSecs::try_from(LocalMidnightRequest {
            year: date.year,
            month: date.month,
            day: date.day,
        })?;
        secs.0
            .checked_mul(1_000)
            .map(Self)
            .ok_or("local midnight millis overflow")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CivilDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub nanosecond: u32,
    pub utc_offset_secs: i32,
}

impl Default for CivilDateTime {
    fn default() -> Self {
        Self {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            nanosecond: 0,
            utc_offset_secs: 0,
        }
    }
}

impl TryFrom<Utc<UnixEpoch>> for CivilDateTime {
    type Error = &'static str;

    fn try_from(input: Utc<UnixEpoch>) -> Result<Self, Self::Error> {
        let epoch = input.0;
        let days = epoch.secs.div_euclid(SECS_PER_DAY);
        let tod = epoch.secs.rem_euclid(SECS_PER_DAY) as u32;
        let date = CivilDate::try_from(EpochDays(days))?;
        Ok(Self {
            year: date.year,
            month: date.month,
            day: date.day,
            hour: (tod / 3_600) as u8,
            minute: ((tod % 3_600) / 60) as u8,
            second: (tod % 60) as u8,
            nanosecond: epoch.nanos.min(NANOS_PER_SEC - 1),
            utc_offset_secs: 0,
        })
    }
}

impl TryFrom<Utc<EpochSecs>> for CivilDateTime {
    type Error = &'static str;

    fn try_from(input: Utc<EpochSecs>) -> Result<Self, Self::Error> {
        Self::try_from(Utc(UnixEpoch::from(input.0)))
    }
}

impl TryFrom<Utc<EpochMillis>> for CivilDateTime {
    type Error = &'static str;

    fn try_from(input: Utc<EpochMillis>) -> Result<Self, Self::Error> {
        Self::try_from(Utc(UnixEpoch::from(input.0)))
    }
}

impl From<Utc<WallClock>> for CivilDateTime {
    fn from(_: Utc<WallClock>) -> Self {
        Self::try_from(Utc(UnixEpoch::from(WallClock))).unwrap_or_default()
    }
}

impl TryFrom<Local<UnixEpoch>> for CivilDateTime {
    type Error = &'static str;

    fn try_from(input: Local<UnixEpoch>) -> Result<Self, Self::Error> {
        let epoch = input.0;
        let parts = LocalDateTimeParts::try_from(LocalEpochSecs(epoch.secs))?;
        Ok(Self {
            year: parts.year,
            month: parts.month,
            day: parts.day,
            hour: parts.hour,
            minute: parts.minute,
            second: parts.second,
            nanosecond: epoch.nanos.min(NANOS_PER_SEC - 1),
            utc_offset_secs: parts.utc_offset_secs,
        })
    }
}

impl TryFrom<Local<EpochSecs>> for CivilDateTime {
    type Error = &'static str;

    fn try_from(input: Local<EpochSecs>) -> Result<Self, Self::Error> {
        Self::try_from(Local(UnixEpoch::from(input.0)))
    }
}

impl TryFrom<Local<EpochMillis>> for CivilDateTime {
    type Error = &'static str;

    fn try_from(input: Local<EpochMillis>) -> Result<Self, Self::Error> {
        Self::try_from(Local(UnixEpoch::from(input.0)))
    }
}

impl From<Local<WallClock>> for CivilDateTime {
    fn from(_: Local<WallClock>) -> Self {
        let now = UnixEpoch::from(WallClock);
        Self::try_from(Local(now))
            .or_else(|_| Self::try_from(Utc(now)))
            .unwrap_or_default()
    }
}

impl Display for CivilDateTime {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}T{:02}:{:02}:{:02}",
            CivilDate::from(*self),
            self.hour,
            self.minute,
            self.second
        )?;
        if self.nanosecond != 0 {
            if self.nanosecond.is_multiple_of(NANOS_PER_MILLI) {
                write!(f, ".{:03}", self.nanosecond / NANOS_PER_MILLI)?;
            } else if self.nanosecond.is_multiple_of(1_000) {
                write!(f, ".{:06}", self.nanosecond / 1_000)?;
            } else {
                write!(f, ".{:09}", self.nanosecond)?;
            }
        }
        if self.utc_offset_secs == 0 {
            f.write_str("Z")
        } else {
            let sign = if self.utc_offset_secs < 0 { '-' } else { '+' };
            let abs = self.utc_offset_secs.unsigned_abs();
            let hours = abs / 3_600;
            let minutes = (abs % 3_600) / 60;
            write!(f, "{sign}{hours:02}:{minutes:02}")
        }
    }
}
