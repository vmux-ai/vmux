use super::*;

fn parse_rfc3339_millis(input: &str) -> Option<i64> {
    input
        .parse::<UnixEpoch>()
        .ok()
        .map(|epoch| EpochMillis::from(epoch).0)
}

#[test]
fn unix_epoch_zero_and_known_dates_convert_accurately() {
    let epoch = CivilDateTime::try_from(Utc(EpochSecs(0))).unwrap();
    assert_eq!(epoch, CivilDateTime::default());
    assert_eq!(epoch.to_string(), "1970-01-01T00:00:00Z");
    assert_eq!(CivilDate::from(epoch).to_string(), "1970-01-01");
    assert_eq!(HourMinute(epoch).to_string(), "00:00");
    assert_eq!(UtcDateTimeLabel(epoch).to_string(), "1970-01-01 00:00 UTC");
    assert_eq!(FileTimestamp(epoch).to_string(), "1970-01-01 00-00-00");
    assert_eq!(CompactMillisStamp(epoch).to_string(), "19700101-000000-000");
    assert_eq!(
        CompactNanosStamp(epoch).to_string(),
        "19700101-000000-000000000"
    );

    let known = CivilDateTime::try_from(Utc(EpochSecs(1_700_000_000))).unwrap();
    assert_eq!(known.year, 2023);
    assert_eq!(known.month, 11);
    assert_eq!(known.day, 14);
    assert_eq!(known.hour, 22);
    assert_eq!(known.minute, 13);
    assert_eq!(known.second, 20);
    assert_eq!(known.to_string(), "2023-11-14T22:13:20Z");
}

#[test]
fn leap_years_and_century_rules_are_exact() {
    assert!(CivilDate::try_from((2000, 2, 29)).is_ok());
    assert!(CivilDate::try_from((2024, 2, 29)).is_ok());
    assert!(CivilDate::try_from((1900, 2, 29)).is_err());
    assert!(CivilDate::try_from((2100, 2, 29)).is_err());
    assert!(CivilDate::try_from((2023, 2, 29)).is_err());
    assert!(CivilDate::try_from((2024, 4, 31)).is_err());
    assert!(CivilDate::try_from((2024, 0, 1)).is_err());
    assert!(CivilDate::try_from((2024, 13, 1)).is_err());
    assert!(CivilDate::try_from((2024, 1, 0)).is_err());

    let feb28_2000 = CivilDate::try_from((2000, 2, 28)).unwrap();
    assert_eq!(feb28_2000 + 1, CivilDate::try_from((2000, 2, 29)).ok());
    assert_eq!(feb28_2000 + 2, CivilDate::try_from((2000, 3, 1)).ok());

    let feb28_2100 = CivilDate::try_from((2100, 2, 28)).unwrap();
    assert_eq!(feb28_2100 + 1, CivilDate::try_from((2100, 3, 1)).ok());

    let feb28_2024 = CivilDate::try_from((2024, 2, 28)).unwrap();
    assert_eq!(feb28_2024 + 1, CivilDate::try_from((2024, 2, 29)).ok());
    assert_eq!(feb28_2024 + 2, CivilDate::try_from((2024, 3, 1)).ok());
}

#[test]
fn negative_dates_and_pre_epoch_millis_round_trip() {
    let minus_one_sec = CivilDateTime::try_from(Utc(EpochSecs(-1))).unwrap();
    assert_eq!(minus_one_sec.to_string(), "1969-12-31T23:59:59Z");

    let minus_one_ms = CivilDateTime::try_from(Utc(EpochMillis(-1))).unwrap();
    assert_eq!(minus_one_ms.to_string(), "1969-12-31T23:59:59.999Z");
    assert_eq!(parse_rfc3339_millis(&minus_one_ms.to_string()), Some(-1));

    let minus_500_ms = CivilDateTime::try_from(Utc(EpochMillis(-500))).unwrap();
    assert_eq!(minus_500_ms.to_string(), "1969-12-31T23:59:59.500Z");
    assert_eq!(parse_rfc3339_millis(&minus_500_ms.to_string()), Some(-500));

    let y1900 = CivilDate::try_from((1900, 1, 1)).unwrap();
    assert_eq!(CivilDate::try_from(EpochDays::from(y1900)), Ok(y1900));

    let year_zero = CivilDate::try_from((0, 1, 1)).unwrap();
    assert_eq!(
        CivilDate::try_from(EpochDays::from(year_zero)),
        Ok(year_zero)
    );

    let negative_year = CivilDate::try_from((-44, 3, 15)).unwrap();
    assert_eq!(
        CivilDate::try_from(EpochDays::from(negative_year)),
        Ok(negative_year)
    );
    assert_eq!(negative_year.to_string(), "-0044-03-15");
    assert_eq!("-0044-03-15".parse::<CivilDate>(), Ok(negative_year));
}

#[test]
fn day_arithmetic_crosses_month_and_year_boundaries() {
    let dec31 = CivilDate::try_from((2025, 12, 31)).unwrap();
    assert_eq!(dec31 + 1, CivilDate::try_from((2026, 1, 1)).ok());
    assert_eq!(dec31 + -1, CivilDate::try_from((2025, 12, 30)).ok());

    let jan1 = CivilDate::try_from((2024, 1, 1)).unwrap();
    assert_eq!(jan1 + -1, CivilDate::try_from((2023, 12, 31)).ok());
    assert_eq!(jan1 + 366, CivilDate::try_from((2025, 1, 1)).ok());
    assert_eq!((jan1 + 366).unwrap() + -366, Some(jan1));
}

#[test]
fn rfc3339_parses_z_offsets_fractions_and_rejects_invalid_inputs() {
    assert_eq!(parse_rfc3339_millis("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_rfc3339_millis("1970-01-01t00:00:00z"), Some(0));
    assert_eq!(parse_rfc3339_millis("1970-01-01 00:00:00+00:00"), Some(0));
    assert_eq!(parse_rfc3339_millis("1970-01-01T02:30:00+02:30"), Some(0));
    assert_eq!(parse_rfc3339_millis("1969-12-31T19:00:00-05:00"), Some(0));
    assert_eq!(parse_rfc3339_millis("1970-01-01T00:00:01.5Z"), Some(1_500));
    assert_eq!(parse_rfc3339_millis("1970-01-01T00:00:01.05Z"), Some(1_050));
    assert_eq!(
        parse_rfc3339_millis("1970-01-01T00:00:01.123987654Z"),
        Some(1_123)
    );
    assert_eq!(
        parse_rfc3339_millis("2026-06-16T14:30:00+02:00"),
        parse_rfc3339_millis("2026-06-16T12:30:00Z")
    );

    for invalid in [
        "",
        "2026-06-16",
        "2026-06-16T12:00:00",
        "2026-02-29T00:00:00Z",
        "2026-13-01T00:00:00Z",
        "2026-06-16T24:00:00Z",
        "2026-06-16T12:60:00Z",
        "2026-06-16T12:00:61Z",
        "2026-06-16T12:00:00.Z",
        "2026-06-16T12:00:00+24:00",
        "2026-06-16T12:00:00+00:60",
        "2026-06-16T12:00:00Zextra",
        "not-a-timestamp",
    ] {
        assert_eq!(
            parse_rfc3339_millis(invalid),
            None,
            "expected invalid RFC-3339: {invalid:?}"
        );
    }
}

#[test]
fn rfc3339_formatting_handles_offsets_and_subsecond_precision() {
    let with_offset = CivilDateTime {
        year: 2026,
        month: 4,
        day: 9,
        hour: 15,
        minute: 4,
        second: 5,
        nanosecond: 123_000_000,
        utc_offset_secs: -4 * 3_600,
    };
    assert_eq!(with_offset.to_string(), "2026-04-09T15:04:05.123-04:00");
    assert_eq!(
        parse_rfc3339_millis(&with_offset.to_string()),
        parse_rfc3339_millis("2026-04-09T19:04:05.123Z")
    );

    let with_micros = CivilDateTime {
        nanosecond: 123_456_000,
        utc_offset_secs: 5 * 3_600 + 30 * 60,
        ..with_offset
    };
    assert_eq!(with_micros.to_string(), "2026-04-09T15:04:05.123456+05:30");

    let with_nanos = CivilDateTime {
        nanosecond: 123_456_789,
        utc_offset_secs: 0,
        ..with_offset
    };
    assert_eq!(with_nanos.to_string(), "2026-04-09T15:04:05.123456789Z");
    assert_eq!(
        CompactMillisStamp(with_nanos).to_string(),
        "20260409-150405-123"
    );
    assert_eq!(
        CompactNanosStamp(with_nanos).to_string(),
        "20260409-150405-123456789"
    );
}

#[test]
fn parse_ymd_validates_format_and_bounds() {
    assert_eq!(
        "2024-02-29".parse::<CivilDate>(),
        CivilDate::try_from((2024, 2, 29))
    );
    assert_eq!(
        "2026-04-09".parse::<CivilDate>(),
        CivilDate::try_from((2026, 4, 9))
    );
    assert!("2100-02-29".parse::<CivilDate>().is_err());
    assert!("2026-04-09T00:00:00Z".parse::<CivilDate>().is_err());
    assert!("2026-4-9".parse::<CivilDate>().is_err());
}

#[test]
fn local_conversions_and_midnight_round_trip_consistently() {
    let now_epoch = UnixEpoch::from(WallClock);
    assert!(now_epoch.secs > 1_700_000_000);
    assert!(EpochMillis::from(UnixEpoch::from(WallClock)).0 >= EpochMillis::from(now_epoch).0);

    let local_now = CivilDateTime::from(Local(WallClock));
    let parsed = parse_rfc3339_millis(&local_now.to_string()).unwrap();
    assert!((parsed - EpochMillis::from(UnixEpoch::from(WallClock)).0).abs() < 60_000);

    let sample = 1_718_541_000_123i64;
    let local = CivilDateTime::try_from(Local(EpochMillis(sample))).unwrap();
    assert_eq!(parse_rfc3339_millis(&local.to_string()), Some(sample));

    let date = CivilDate::try_from((2025, 6, 15)).unwrap();
    let midnight_ms = LocalMidnightMillis::try_from(date).unwrap().0;
    let midnight = CivilDateTime::try_from(Local(EpochMillis(midnight_ms))).unwrap();
    assert_eq!(CivilDate::from(midnight), date);
    assert_eq!(midnight.hour, 0);
    assert_eq!(midnight.minute, 0);
    assert_eq!(midnight.second, 0);
    assert_eq!(midnight.nanosecond, 0);

    let next_date = (date + 1).unwrap();
    let next_midnight_ms = LocalMidnightMillis::try_from(next_date).unwrap().0;
    let span_ms = next_midnight_ms - midnight_ms;
    assert!(
        (82_800_000..=90_000_000).contains(&span_ms),
        "unexpected local day length: {span_ms}ms"
    );
}
