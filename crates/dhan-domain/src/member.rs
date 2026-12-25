use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::DomainError;

/// A Permanent Account Number: five letters, four digits, one letter, upper case.
///
/// Parsing trims and upper-cases first, as the Python members API does (ASCII only: Python's
/// Unicode-aware `upper()` also turns `ı` or `ſ` into a letter; such input is refused here).
///
/// There is deliberately no `Display`, so `{pan}` in a log line does not compile. `Debug` is
/// masked. Use [`Pan::as_str`] where the whole PAN is needed (the API, an ITR file) and
/// [`Pan::masked`] anywhere else. `Serialize` writes the whole PAN: only API and ITR types
/// should serialise one.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct Pan(String);

impl Pan {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The PAN with all but the last four characters hidden, for logs and messages.
    pub fn masked(&self) -> String {
        format!("XXXXXX{}", &self.0[6..])
    }
}

impl FromStr for Pan {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let pan = s.trim().to_ascii_uppercase();
        let b = pan.as_bytes();
        let valid = b.len() == 10
            && b[..5].iter().all(u8::is_ascii_uppercase)
            && b[5..9].iter().all(u8::is_ascii_digit)
            && b[9].is_ascii_uppercase();
        if valid {
            Ok(Pan(pan))
        } else {
            Err(DomainError::InvalidPan)
        }
    }
}

impl<'de> Deserialize<'de> for Pan {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Debug output never shows a whole PAN, so it cannot leak into logs by accident.
impl fmt::Debug for Pan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Pan({})", self.masked())
    }
}

/// A household member, identified by PAN. The API sends members through its own types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: i64,
    pub pan: Pan,
    pub name: String,
    /// The member figures and the summary email default to.
    pub is_default: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn accepts_and_normalises() {
        assert_eq!(
            " abcpe1234f ".parse::<Pan>().unwrap().as_str(),
            "ABCPE1234F"
        );
        assert_eq!("ABCDE1234F".parse::<Pan>().unwrap().as_str(), "ABCDE1234F");
    }

    #[test]
    fn rejects_wrong_shapes() {
        for bad in [
            "",
            "ABCDE1234",
            "ABCDE12345",
            "ABCD11234F",
            "ABCDE1234FF",
            "ABCDE12E4F",
            "ÄBCDE1234F",
        ] {
            assert_eq!(bad.parse::<Pan>(), Err(DomainError::InvalidPan), "{bad}");
        }
    }

    #[test]
    fn debug_and_mask_hide_the_pan() {
        let pan: Pan = "ABCPE1234F".parse().unwrap();
        assert_eq!(pan.masked(), "XXXXXX234F");
        assert!(!format!("{pan:?}").contains("ABCPE"));
    }

    #[test]
    fn deserialising_validates() {
        assert!(serde_json::from_str::<Pan>("\"abcpe1234f\"").is_ok());
        assert!(serde_json::from_str::<Pan>("\"nope\"").is_err());
    }

    proptest! {
        #[test]
        fn any_well_formed_pan_parses(s in "[A-Z]{5}[0-9]{4}[A-Z]") {
            let pan = s.parse::<Pan>().unwrap();
            prop_assert_eq!(pan.as_str(), s.as_str());
        }
    }
}
