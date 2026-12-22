use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use uuid::Uuid;

/// An item, space or profile id. Written in upper case, as Swift's UUID writes it, so a file saved here
/// stays byte-comparable with one the Mac app saved.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(Uuid);

impl Id {
    /// Stands in for the space of a favorites container that no one space owns.
    pub const NIL: Id = Id(Uuid::nil());

    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Id(Uuid::new_v4())
    }

    pub fn parse(text: &str) -> Option<Self> {
        Uuid::parse_str(text).ok().map(Id)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:X}", self.0.hyphenated())
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Id::parse(&text).ok_or_else(|| de::Error::custom(format!("not an id: {text}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_upper_case_and_reads_either() {
        let id = Id::parse("d0000000-0000-0000-0000-00000000000a").unwrap();
        assert_eq!(id.to_string(), "D0000000-0000-0000-0000-00000000000A");
        assert_eq!(Id::parse(&id.to_string()), Some(id));
        assert_eq!(Id::parse("nope"), None);
    }
}
