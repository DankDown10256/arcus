use chrono::{DateTime, Local, NaiveDate, SecondsFormat, TimeDelta, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// A date in Cra's files: ISO 8601 in UTC with whole seconds. Swift's `.iso8601` strategy refuses
/// fractions of a second, so none is ever written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp(DateTime<Utc>);

impl Timestamp {
    pub fn now() -> Self {
        Timestamp(Utc::now())
    }

    pub fn parse(text: &str) -> Option<Self> {
        DateTime::parse_from_rfc3339(text).ok().map(|date| Timestamp(date.with_timezone(&Utc)))
    }

    /// Seconds from `earlier` to this date, negative when `earlier` is later.
    pub fn seconds_since(self, earlier: Timestamp) -> i64 {
        (self.0 - earlier.0).num_seconds()
    }

    pub fn plus_seconds(self, seconds: i64) -> Self {
        Timestamp(self.0 + TimeDelta::seconds(seconds))
    }

    /// The day it was where the computer is.
    pub fn day(self) -> NaiveDate {
        self.0.with_timezone(&Local).date_naive()
    }

    /// "14:05", where the computer is.
    pub fn time_of_day(self) -> String {
        self.0.with_timezone(&Local).format("%H:%M").to_string()
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_rfc3339_opts(SecondsFormat::Secs, true))
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Timestamp::parse(&text).ok_or_else(|| de::Error::custom(format!("not a date: {text}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_whole_seconds() {
        let date = Timestamp::parse("2026-10-01T10:00:00.750+02:00").unwrap();
        assert_eq!(serde_json::to_string(&date).unwrap(), "\"2026-10-01T08:00:00Z\"");
    }
}
