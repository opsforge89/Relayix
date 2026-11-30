//! UTC timestamps with the existing JSON contract and PostgreSQL TIMESTAMPTZ encoding.
use crate::*;
use std::ops::{Add, AddAssign, Sub};
use time::{
    format_description::well_known::{Rfc2822, Rfc3339},
    OffsetDateTime, UtcOffset,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, sqlx::Type)]
#[sqlx(transparent)]
pub struct Timestamp(OffsetDateTime);

impl Timestamp {
    pub fn now() -> Self {
        Self(OffsetDateTime::now_utc())
    }

    pub fn parse(value: &str) -> Result<Self> {
        Ok(Self(
            OffsetDateTime::parse(value, &Rfc3339)?.to_offset(UtcOffset::UTC),
        ))
    }

    pub fn parse_http_date(value: &str) -> Result<Self> {
        Ok(Self(
            OffsetDateTime::parse(value, &Rfc2822)?.to_offset(UtcOffset::UTC),
        ))
    }

    pub fn from_unix_timestamp(seconds: i64) -> Result<Self> {
        Ok(Self(OffsetDateTime::from_unix_timestamp(seconds)?))
    }

    pub fn unix_timestamp(self) -> i64 {
        self.0.unix_timestamp()
    }

    pub fn second(self) -> u8 {
        self.0.second()
    }

    pub fn nanosecond(self) -> u32 {
        self.0.nanosecond()
    }
}

impl Serialize for Timestamp {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let utc = self.0.to_offset(UtcOffset::UTC);
        let mut value = utc
            .format(time::macros::format_description!(
                "[year]-[month]-[day]T[hour]:[minute]:[second]"
            ))
            .map_err(serde::ser::Error::custom)?;
        // Preserve the previous 0/3/6/9-digit fractional-second representation.
        let nanos = utc.nanosecond();
        if nanos != 0 {
            if nanos.is_multiple_of(1_000_000) {
                value.push_str(&format!(".{:03}", nanos / 1_000_000));
            } else if nanos.is_multiple_of(1_000) {
                value.push_str(&format!(".{:06}", nanos / 1_000));
            } else {
                value.push_str(&format!(".{nanos:09}"));
            }
        }
        value.push('Z');
        serializer.serialize_str(&value)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

impl Add<time::Duration> for Timestamp {
    type Output = Self;
    fn add(self, duration: time::Duration) -> Self {
        Self(self.0 + duration)
    }
}

impl AddAssign<time::Duration> for Timestamp {
    fn add_assign(&mut self, duration: time::Duration) {
        self.0 += duration;
    }
}

impl Sub<time::Duration> for Timestamp {
    type Output = Self;
    fn sub(self, duration: time::Duration) -> Self {
        Self(self.0 - duration)
    }
}

impl Sub for Timestamp {
    type Output = time::Duration;
    fn sub(self, other: Self) -> time::Duration {
        self.0 - other.0
    }
}

pub fn valid_local_filter(value: &str) -> bool {
    let bytes = value.as_bytes();
    matches!(bytes.len(), 16 | 19)
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b'T'
        && bytes[13] == b':'
        && value.parse::<jiff::civil::DateTime>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_preserve_utc_strings_precision_and_legacy_offsets() {
        for (input, expected) in [
            ("2026-11-30T17:00:00+03:00", "2026-11-30T14:00:00Z"),
            ("2026-11-30T14:00:00Z", "2026-11-30T14:00:00Z"),
            ("2026-11-30T14:00:00.1Z", "2026-11-30T14:00:00.100Z"),
            ("2026-11-30T14:00:00.1234Z", "2026-11-30T14:00:00.123400Z"),
            (
                "2026-11-30T14:00:00.1234567Z",
                "2026-11-30T14:00:00.123456700Z",
            ),
        ] {
            let value: Timestamp = serde_json::from_value(json!(input)).unwrap();
            assert_eq!(serde_json::to_value(value).unwrap(), expected);
            assert_eq!(Timestamp::parse(expected).unwrap(), value);
        }
        assert!(serde_json::from_value::<Timestamp>(json!(1234)).is_err());
        assert!(serde_json::from_value::<Timestamp>(json!("2026-11-30T14:00:00")).is_err());
    }

    #[test]
    fn saved_local_filters_remain_strict_and_validate_calendar_dates() {
        for value in [
            "2026-11-30T17:00",
            "2026-11-30T17:00:01",
            "2028-02-29T12:00",
        ] {
            assert!(valid_local_filter(value));
        }
        for value in [
            "2026-02-29T12:00",
            "2026-11-30 17:00",
            "2026-11-30T24:00",
            "2026-11-30T17:00Z",
            "2026-11-30T17:00:00.1",
        ] {
            assert!(!valid_local_filter(value));
        }
    }

    #[test]
    fn postgres_type_and_binary_encoding_preserve_existing_timestamps() {
        use sqlx::{encode::Encode, postgres::PgArgumentBuffer, Type};
        assert_eq!(
            <Timestamp as Type<sqlx::Postgres>>::type_info(),
            <OffsetDateTime as Type<sqlx::Postgres>>::type_info()
        );
        for value in [
            "1970-01-01T00:00:00Z",
            "1999-12-31T23:59:59.123456Z",
            "2026-11-30T17:00:00.123456+03:00",
        ] {
            let value = Timestamp::parse(value).unwrap();
            let mut actual = PgArgumentBuffer::default();
            let mut expected = PgArgumentBuffer::default();
            let _ =
                <Timestamp as Encode<sqlx::Postgres>>::encode_by_ref(&value, &mut actual).unwrap();
            let _ =
                <OffsetDateTime as Encode<sqlx::Postgres>>::encode_by_ref(&value.0, &mut expected)
                    .unwrap();
            assert_eq!(&actual[..], &expected[..]);
        }
    }
}
