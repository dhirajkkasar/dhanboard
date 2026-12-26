//! Schedule AL: assets and liabilities on 31 March, required above an income limit. Ported
//! from `itr/assets_liabilities.py`.

use dhan_rules::IncomeTax;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::input::{AddressIn, AssetsLiabilitiesIn, ReturnInput};
use crate::rounding::rupees;
use crate::text::{head, py_zfill, thousands};

/// Our field and the schema's cell for each movable asset.
pub const MOVABLE: [(&str, &str); 8] = [
    ("deposits", "DepositsInBank"),
    ("shares", "SharesAndSecurities"),
    ("insurance", "InsurancePolicies"),
    ("loans_given", "LoansAndAdvancesGiven"),
    ("cash", "CashInHand"),
    ("jewellery", "JewelleryBullionEtc"),
    ("art", "ArchCollDrawPaintSulpArt"),
    ("vehicles", "VehiclYachtsBoatsAircrafts"),
];

const NAMES: [(&str, &str); 6] = [
    ("deposits", "bank deposits"),
    ("shares", "shares and funds"),
    ("insurance", "insurance"),
    ("jewellery", "jewellery"),
    ("vehicles", "vehicles"),
    ("liabilities", "loans owed"),
];

/// A field of Schedule AL by our name.
pub fn field(al: &AssetsLiabilitiesIn, name: &str) -> f64 {
    match name {
        "deposits" => al.deposits,
        "shares" => al.shares,
        "insurance" => al.insurance,
        "loans_given" => al.loans_given,
        "cash" => al.cash,
        "jewellery" => al.jewellery,
        "art" => al.art,
        "vehicles" => al.vehicles,
        "liabilities" => al.liabilities,
        _ => 0.0,
    }
}

/// A home as the tracker or the Family page knows it. Missing parts of the address stay
/// missing, as keys absent from Python's dict.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PropertyFound {
    pub description: String,
    pub amount: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_code: Option<String>,
}

/// What the tracker and the Family page know of the year-end assets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Figures by our field name (deposits, shares, insurance, jewellery, vehicles, liabilities).
    pub figures: crate::input::Dict<f64>,
    /// `None` when nothing was looked up; Python's absent key.
    pub immovable: Option<Vec<PropertyFound>>,
    /// Where each figure comes from, to show beside it; `None` when not given.
    pub sources: Option<crate::input::Dict<Vec<String>>>,
}

/// As Python's dict: the figures, then `immovable` and `sources` where present.
impl Serialize for Found {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(None)?;
        for (k, v) in &self.figures {
            map.serialize_entry(k, v)?;
        }
        if let Some(homes) = &self.immovable {
            map.serialize_entry("immovable", homes)?;
        }
        if let Some(sources) = &self.sources {
            map.serialize_entry("sources", sources)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Found {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Found, D::Error> {
        use serde::de::Error;
        let map = Map::<String, Value>::deserialize(d)?;
        let mut out = Found::default();
        for (k, v) in map {
            match k.as_str() {
                "immovable" => {
                    out.immovable = Some(serde_json::from_value(v).map_err(D::Error::custom)?);
                }
                "sources" => {
                    out.sources = Some(serde_json::from_value(v).map_err(D::Error::custom)?);
                }
                _ => {
                    let x = v.as_f64().ok_or_else(|| {
                        D::Error::custom(format!("{} is not a figure", dhan_domain::echo(&k)))
                    })?;
                    out.figures.insert(k, x);
                }
            }
        }
        Ok(out)
    }
}

/// Whether the schedule is required: total income above the year's limit.
#[allow(clippy::cast_precision_loss)]
pub fn required(rules: &IncomeTax, total_income: f64) -> bool {
    let limit = rules.schedule_al_above.to_rupees_f64();
    limit != 0.0 && total_income > limit
}

fn next_year(inp: &ReturnInput) -> i64 {
    i64::from(inp.fy_start().unwrap_or(0)) + 1
}

fn confirmed(inp: &ReturnInput) -> Option<&AssetsLiabilitiesIn> {
    inp.assets_liabilities
        .as_ref()
        .filter(|al| al.confirmed_fy == inp.fy_label)
}

/// What stops the schedule being filed.
pub fn problems(inp: &ReturnInput) -> Vec<String> {
    let Some(al) = confirmed(inp) else {
        return vec![format!(
            "Schedule AL: income is above the limit, so check your assets and liabilities on 31 March {} and confirm them",
            next_year(inp)
        )];
    };
    al.immovable
        .iter()
        .filter(|p| {
            p.amount != 0.0
                && !(!p.description.is_empty()
                    && !p.line1.is_empty()
                    && !p.area.is_empty()
                    && !p.city.is_empty()
                    && !p.state_code.is_empty()
                    && p.pin.is_some_and(|pin| pin != 0))
        })
        .map(|p| {
            let what = if p.description.is_empty() {
                "a property"
            } else {
                &p.description
            };
            format!("Schedule AL: enter the address of {what} (house, area, city, state and PIN)")
        })
        .collect()
}

/// What the taxpayer should look at. `lacking` is what a Family card needs.
pub fn notes(inp: &ReturnInput, found: &Found, lacking: &[String]) -> Vec<String> {
    let mut out: Vec<String> = lacking
        .iter()
        .map(|n| format!("Schedule AL: {n}"))
        .collect();
    let Some(al) = confirmed(inp) else { return out };
    for (name, text) in NAMES {
        let stated = field(al, name);
        if let Some(found) = found.figures.get(name)
            && !al.typed.iter().any(|t| t == name)
            && (found - stated).abs() > 1.0
        {
            out.push(format!(
                "Schedule AL, {text}: Rs {} in this return but Rs {} from your tracker and Family page",
                thousands(stated),
                thousands(*found)
            ));
        }
    }
    let listed: Vec<&str> = al
        .immovable
        .iter()
        .filter(|p| p.amount != 0.0)
        .map(|p| p.description.as_str())
        .collect();
    let unlisted: Vec<&str> = found
        .immovable
        .iter()
        .flatten()
        .map(|p| p.description.as_str())
        .filter(|d| !listed.contains(d))
        .collect();
    if !unlisted.is_empty() && !al.typed.iter().any(|t| t == "immovable") {
        out.push(format!(
            "Schedule AL: {} is not listed under land and buildings",
            unlisted.join(", ")
        ));
    }
    if al.savings.is_none() {
        out.push(format!(
            "Schedule AL: enter your savings balance on 31 March {}, all accounts together",
            next_year(inp)
        ));
    }
    if listed.is_empty() && unlisted.is_empty() && lacking.is_empty() {
        out.push(
            "Schedule AL: the official utility will ask whether you own immovable property. The file has no place for a No, so answer it there"
                .into(),
        );
    }
    out
}

/// A home near the taxpayer's own (the same PIN region) is in the taxpayer's state.
pub fn with_state(found: &Found, address: &AddressIn) -> Found {
    if found.figures.is_empty() && found.immovable.is_none() && found.sources.is_none() {
        return Found::default();
    }
    let region = |pin: i64| pin.to_string().chars().take(3).collect::<String>();
    let homes = found.immovable.as_ref().map(|homes| {
        homes
            .iter()
            .map(|p| {
                let same = matches!((p.pin, address.pin), (Some(a), Some(b)) if a != 0 && b != 0 && region(a) == region(b));
                if same { PropertyFound { state_code: Some(address.state_code.clone()), ..p.clone() } } else { p.clone() }
            })
            .collect()
    });
    // Python adds the key even when the tracker found no homes.
    Found {
        figures: found.figures.clone(),
        immovable: Some(homes.unwrap_or_default()),
        sources: found.sources.clone(),
    }
}

/// The `ScheduleAL` node.
pub fn schedule(al: &AssetsLiabilitiesIn) -> Map<String, Value> {
    let mut movable = Map::new();
    for (name, cell) in MOVABLE {
        movable.insert(cell.into(), rupees(field(al, name)).into());
    }
    movable.insert(
        "DepositsInBank".into(),
        rupees(al.deposits + al.savings.unwrap_or(0.0)).into(),
    );
    let mut out = Map::new();
    out.insert("MovableAsset".into(), movable.into());
    out.insert(
        "LiabilityInRelatAssets".into(),
        rupees(al.liabilities).into(),
    );
    let rows: Vec<Value> = al
        .immovable
        .iter()
        .filter(|p| p.amount != 0.0)
        .map(|p| {
            json!({
                "Description": head(&p.description, 25),
                "AddressAL": {
                    "ResidenceNo": head(&p.line1, 50), "LocalityOrArea": head(&p.area, 50),
                    "CityOrTownOrDistrict": head(&p.city, 50), "StateCode": py_zfill(&p.state_code, 2),
                    "CountryCode": "91", "PinCode": p.pin,
                },
                "Amount": rupees(p.amount),
            })
        })
        .collect();
    if !rows.is_empty() {
        out.insert("ImmovableDetails".into(), rows.into());
    }
    out
}

/// The input fields a filed Schedule AL fills, in Python's shape (values as filed).
pub fn from_filed(node: &Value, fy_label: &str) -> Map<String, Value> {
    let zero = json!(0);
    let movable = node.get("MovableAsset").filter(|v| truthy(v));
    let mut out = Map::new();
    for (name, cell) in MOVABLE {
        out.insert(
            name.into(),
            movable.and_then(|m| m.get(cell)).unwrap_or(&zero).clone(),
        );
    }
    out.insert(
        "liabilities".into(),
        node.get("LiabilityInRelatAssets").unwrap_or(&zero).clone(),
    );
    out.insert("confirmed_fy".into(), fy_label.into());
    let homes: Vec<Value> = node
        .get("ImmovableDetails")
        .filter(|v| truthy(v))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|p| {
            let a = p.get("AddressAL").filter(|v| truthy(v));
            let get = |cell: &str| a.and_then(|a| a.get(cell)).cloned();
            json!({
                "description": p.get("Description").cloned().unwrap_or_else(|| json!("")),
                "amount": p.get("Amount").cloned().unwrap_or(json!(0)),
                "line1": get("ResidenceNo").unwrap_or_else(|| json!("")),
                "area": get("LocalityOrArea").unwrap_or_else(|| json!("")),
                "city": get("CityOrTownOrDistrict").unwrap_or_else(|| json!("")),
                "state_code": get("StateCode").unwrap_or_else(|| json!("")),
                "pin": get("PinCode").unwrap_or(Value::Null),
            })
        })
        .collect();
    out.insert("immovable".into(), homes.into());
    out
}

/// Python's truth of a JSON value.
/// Python's truth of a JSON value: not null, false, zero or empty.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

shown_in_debug! {
    PropertyFound { description, city, state_code, amount }
}
