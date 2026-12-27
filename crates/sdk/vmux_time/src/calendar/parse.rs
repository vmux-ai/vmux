use std::str::FromStr;

use super::{CivilDate, EpochDays, SECS_PER_DAY, UnixEpoch};

impl FromStr for UnixEpoch {
    type Err = &'static str;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let bytes = input.as_bytes();
        let date_len = if bytes.first() == Some(&b'-') { 11 } else { 10 };
        let date_bytes = bytes.get(..date_len).ok_or("timestamp too short")?;
        let date = CivilDate::try_from(date_bytes)?;
        let sep = *bytes.get(date_len).ok_or("missing date/time separator")?;
        if !matches!(sep, b'T' | b't' | b' ') {
            return Err("invalid date/time separator");
        }
        let rest = bytes.get(date_len + 1..).ok_or("missing time component")?;
        if rest.len() < 9 {
            return Err("time component too short");
        }
        let tz_start = rest
            .iter()
            .enumerate()
            .skip(8)
            .find_map(|(idx, &byte)| matches!(byte, b'Z' | b'z' | b'+' | b'-').then_some(idx))
            .ok_or("missing timezone offset")?;
        let time = CivilTimeOfDay::try_from(rest.get(..tz_start).ok_or("invalid time slice")?)?;
        let offset = UtcOffsetSecs::try_from(rest.get(tz_start..).ok_or("invalid offset slice")?)?;
        let tod =
            i64::from(time.hour) * 3_600 + i64::from(time.minute) * 60 + i64::from(time.second);
        let secs = EpochDays::from(date)
            .0
            .checked_mul(SECS_PER_DAY)
            .and_then(|base| base.checked_add(tod))
            .and_then(|local| local.checked_sub(offset.0))
            .ok_or("timestamp overflow")?;
        Ok(Self {
            secs,
            nanos: time.nanos,
        })
    }
}

impl TryFrom<&[u8]> for CivilDate {
    type Error = &'static str;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        let (negative, rest) = if bytes.first() == Some(&b'-') {
            (true, bytes.get(1..).ok_or("invalid date")?)
        } else {
            (false, bytes)
        };
        if rest.len() != 10 || rest.get(4) != Some(&b'-') || rest.get(7) != Some(&b'-') {
            return Err("invalid YYYY-MM-DD date");
        }
        let year_abs = AsciiDigits::try_from(rest.get(0..4).ok_or("invalid year")?)?.0;
        let year_abs = i32::try_from(year_abs).map_err(|_| "year overflow")?;
        let year = if negative { -year_abs } else { year_abs };
        let month = AsciiDigits::try_from(rest.get(5..7).ok_or("invalid month")?)?.0 as u8;
        let day = AsciiDigits::try_from(rest.get(8..10).ok_or("invalid day")?)?.0 as u8;
        Self::try_from((year, month, day))
    }
}

impl FromStr for CivilDate {
    type Err = &'static str;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::try_from(input.as_bytes())
    }
}

#[derive(Clone, Copy)]
struct AsciiDigits(u32);

impl TryFrom<&[u8]> for AsciiDigits {
    type Error = &'static str;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if bytes.is_empty() {
            return Err("empty digit sequence");
        }
        let mut value = 0u32;
        for &byte in bytes {
            if !byte.is_ascii_digit() {
                return Err("non-ASCII digit");
            }
            value = value
                .checked_mul(10)
                .and_then(|v| v.checked_add(u32::from(byte - b'0')))
                .ok_or("digit overflow")?;
        }
        Ok(Self(value))
    }
}

#[derive(Clone, Copy)]
struct CivilTimeOfDay {
    hour: u8,
    minute: u8,
    second: u8,
    nanos: u32,
}

impl TryFrom<&[u8]> for CivilTimeOfDay {
    type Error = &'static str;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if bytes.len() < 8 || bytes.get(2) != Some(&b':') || bytes.get(5) != Some(&b':') {
            return Err("invalid HH:MM:SS time");
        }
        let hour = AsciiDigits::try_from(bytes.get(0..2).ok_or("invalid hour")?)?.0 as u8;
        let minute = AsciiDigits::try_from(bytes.get(3..5).ok_or("invalid minute")?)?.0 as u8;
        let second = AsciiDigits::try_from(bytes.get(6..8).ok_or("invalid second")?)?.0 as u8;
        if hour > 23 || minute > 59 || second > 60 {
            return Err("time field out of range");
        }
        let nanos = match bytes.get(8) {
            None => 0,
            Some(&b'.') => {
                let frac = bytes.get(9..).ok_or("missing fractional digits")?;
                if frac.is_empty() {
                    return Err("empty fractional seconds");
                }
                let (mut count, mut value) = (0u32, 0u32);
                for &byte in frac {
                    if !byte.is_ascii_digit() {
                        return Err("invalid fractional digit");
                    }
                    if count < 9 {
                        value = value * 10 + u32::from(byte - b'0');
                    }
                    count += 1;
                }
                value * 10u32.pow(9u32.saturating_sub(count))
            }
            Some(_) => return Err("unexpected trailing character in time"),
        };
        Ok(Self {
            hour,
            minute,
            second,
            nanos,
        })
    }
}

#[derive(Clone, Copy)]
struct UtcOffsetSecs(i64);

impl TryFrom<&[u8]> for UtcOffsetSecs {
    type Error = &'static str;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        match bytes {
            [b'Z'] | [b'z'] => Ok(Self(0)),
            [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
                let hours = i64::from(AsciiDigits::try_from(&[*h1, *h2][..])?.0);
                let minutes = i64::from(AsciiDigits::try_from(&[*m1, *m2][..])?.0);
                if hours > 23 || minutes > 59 {
                    return Err("timezone offset out of range");
                }
                let factor = if *sign == b'-' { -1 } else { 1 };
                Ok(Self(factor * (hours * 3_600 + minutes * 60)))
            }
            _ => Err("invalid timezone offset"),
        }
    }
}
