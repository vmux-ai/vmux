use crate::calendar::{CivilDate, CivilDateTime, EpochDays, EpochSecs, Utc};
use crate::platform::{
    LocalDateTimeParts, LocalEpochSecs, LocalMidnightEpochSecs, LocalMidnightRequest,
};

impl TryFrom<LocalEpochSecs> for LocalDateTimeParts {
    type Error = &'static str;

    fn try_from(input: LocalEpochSecs) -> Result<Self, Self::Error> {
        let utc = CivilDateTime::try_from(Utc(EpochSecs(input.0)))?;
        Ok(Self {
            year: utc.year,
            month: utc.month,
            day: utc.day,
            hour: utc.hour,
            minute: utc.minute,
            second: utc.second,
            utc_offset_secs: 0,
        })
    }
}

impl TryFrom<LocalMidnightRequest> for LocalMidnightEpochSecs {
    type Error = &'static str;

    fn try_from(request: LocalMidnightRequest) -> Result<Self, Self::Error> {
        let date = CivilDate::try_from((request.year, request.month, request.day))?;
        EpochDays::from(date)
            .0
            .checked_mul(86_400)
            .map(Self)
            .ok_or("epoch overflow")
    }
}
