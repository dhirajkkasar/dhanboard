//! Small serde helpers for the rules files.

#![allow(clippy::option_option)] // see `present`

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use dhan_domain::Paise;
use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

/// For `Option<Option<T>>` fields: an absent key stays `None`, an explicit `null` becomes
/// `Some(None)`. The rules files use `null` to mean "slab rate", which is not "inherit".
pub(crate) fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// Whole or fractional rupees as written in a rules file, stored as paise. Never negative.
pub(crate) fn rupees<'de, D: Deserializer<'de>>(d: D) -> Result<Paise, D::Error> {
    let value = f64::deserialize(d)?;
    if value < 0.0 {
        return Err(D::Error::custom(format!("negative amount {value}")));
    }
    Paise::from_rupees_f64(value).map_err(D::Error::custom)
}

pub(crate) fn opt_rupees<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Paise>, D::Error> {
    #[derive(Deserialize)]
    struct Wrap(#[serde(deserialize_with = "rupees")] Paise);
    Ok(Option::<Wrap>::deserialize(d)?.map(|w| w.0))
}

/// For keys that may be absent but not `null`: `Option<T>` alone would read `null` as absent,
/// where the Python app reads it as `None` (or fails).
pub(crate) fn not_null<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// Rupees that may be absent but not `null`.
pub(crate) fn some_rupees<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Paise>, D::Error> {
    rupees(d).map(Some)
}

/// A map that refuses a repeated key, where a YAML reader would keep the last one silently.
#[derive(Debug)]
pub(crate) struct UniqueMap<V>(pub(crate) BTreeMap<String, V>);

impl<'de, V: Deserialize<'de>> Deserialize<'de> for UniqueMap<V> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Seen<V>(PhantomData<V>);
        impl<'de, V: Deserialize<'de>> Visitor<'de> for Seen<V> {
            type Value = UniqueMap<V>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = BTreeMap::new();
                while let Some((k, v)) = map.next_entry::<String, V>()? {
                    let shown = dhan_domain::echo(&k);
                    if out.insert(k, v).is_some() {
                        return Err(A::Error::custom(format!("{shown} appears twice")));
                    }
                }
                Ok(UniqueMap(out))
            }
        }
        d.deserialize_map(Seen(PhantomData))
    }
}

/// A percentage, 0 to 100.
pub(crate) fn check_pct(what: &str, pct: f64) -> Result<(), String> {
    if (0.0..=100.0).contains(&pct) {
        Ok(())
    } else {
        Err(format!("{what} {pct} is not a percentage"))
    }
}
