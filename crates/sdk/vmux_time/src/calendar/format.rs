use std::fmt::{self, Display, Formatter};

use super::{CivilDate, CivilDateTime, NANOS_PER_MILLI};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HourMinute(pub CivilDateTime);

impl Display for HourMinute {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.0.hour, self.0.minute)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UtcDateTimeLabel(pub CivilDateTime);

impl Display for UtcDateTimeLabel {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {:02}:{:02} UTC",
            CivilDate::from(self.0),
            self.0.hour,
            self.0.minute
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileTimestamp(pub CivilDateTime);

impl Display for FileTimestamp {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {:02}-{:02}-{:02}",
            CivilDate::from(self.0),
            self.0.hour,
            self.0.minute,
            self.0.second
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CompactMillisStamp(pub CivilDateTime);

impl Display for CompactMillisStamp {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let dt = self.0;
        write!(
            f,
            "{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}",
            dt.year,
            dt.month,
            dt.day,
            dt.hour,
            dt.minute,
            dt.second,
            dt.nanosecond / NANOS_PER_MILLI
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CompactNanosStamp(pub CivilDateTime);

impl Display for CompactNanosStamp {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let dt = self.0;
        write!(
            f,
            "{:04}{:02}{:02}-{:02}{:02}{:02}-{:09}",
            dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second, dt.nanosecond
        )
    }
}
