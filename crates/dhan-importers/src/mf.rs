//! What the mutual fund statements share: how a row's kind, direction and identity are read
//! (`CASImporter` in `app/importers/cas_importer.py`, whose rules the CDSL and MF Central
//! importers inherit).

use std::collections::HashMap;
use std::sync::LazyLock;

use dhan_domain::{AssetType, TxnType};
use dhan_pytext::{self as pytext, float_or_error, py_float, py_regex, round_to_int};
use dhan_rules::{SchemeList, classify_mf};
use jiff::civil::Date;
use regex::Regex;

use crate::result::{ParsedTransaction, Source};

/// The start of every CAS row's ID. IDs from before it hashed the wording too.
pub const CAS_ID_PREFIX: &str = "cas_v2_";

/// Statements print units to 3 decimals.
pub(crate) const UNIT_TOLERANCE: f64 = 0.002;

/// The most characters of a scheme name, folio or row description kept: each row copies
/// them, so a crafted statement could otherwise fill memory. Python kept them whole; real
/// ones are well under 200.
pub(crate) const MAX_TEXT: usize = 300;

/// The first [`MAX_TEXT`] characters.
pub(crate) fn clip(text: &str) -> &str {
    text.char_indices()
        .nth(MAX_TEXT)
        .map_or(text, |(at, _)| &text[..at])
}

/// One folio and scheme of a statement, with its running unit balance (`_Scheme`).
#[derive(Clone, Debug, Default)]
pub(crate) struct Scheme {
    pub(crate) folio: String,
    pub(crate) pan: Option<String>,
    pub(crate) header: Vec<String>,
    pub(crate) isin: Option<String>,
    pub(crate) name: String,
    /// `None` until the opening balance is read.
    pub(crate) balance: Option<f64>,
    /// Breaks in the running balance.
    pub(crate) unread: usize,
    /// Whether the name says the units were split off a fund (`is_segregated`).
    segregated: bool,
}

impl Scheme {
    pub(crate) fn new(folio: &str, pan: Option<String>) -> Scheme {
        Scheme {
            folio: clip(folio).to_owned(),
            pan,
            ..Scheme::default()
        }
    }

    /// Names the scheme, cut to [`MAX_TEXT`] characters.
    pub(crate) fn set_name(&mut self, name: &str) {
        clip(name).clone_into(&mut self.name);
        self.segregated = pytext::upper(&self.name).contains("SEGREGATED");
    }
}

/// New units per old unit for a face-value change (`Rs.1000` to `Rs.100` gives 10). Only the
/// "in" half of the switch the statement prints carries it, so no change applies twice.
///
/// # Errors
/// Python's `float()` message for a figure like `1.2.3`.
pub fn face_value_ratio(description: &str) -> Result<Option<f64>, String> {
    static FACE: LazyLock<Regex> = LazyLock::new(|| {
        py_regex(r"(?i)FACE VALUE.*?FROM\s+RS\.?\s*([\d,.]+)\s+TO\s+RS\.?\s*([\d,.]+)")
    });
    if pytext::upper(description).contains("SWITCH OUT") {
        return Ok(None);
    }
    let Some(m) = FACE.captures(description) else {
        return Ok(None);
    };
    let figure = |i: usize| float_or_error(m[i].replace(',', "").trim_end_matches('.'));
    let (old, new) = (figure(1)?, figure(2)?);
    Ok((new != 0.0).then(|| old / new))
}

/// A printed figure: brackets mean it reduces (`_number`).
fn number(token: &str) -> f64 {
    let body = token.trim_matches(['(', ')']).replace(',', "");
    let value = py_float(&body).unwrap_or(0.0);
    if token.starts_with('(') {
        -value
    } else {
        value
    }
}

/// Every figure in the text with where it starts, as `NUMBER_TOKEN.finditer` finds them:
/// `(1,234.50)`, or `1,234.50` not right after a letter, digit, `_` or `.`.
pub(crate) fn figures(text: &str) -> Vec<(usize, f64)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let in_run = |c: char| c == ',' || pytext::decimal(c).is_some();
    let digits_from = |mut at: usize| {
        while at < chars.len() && pytext::decimal(chars[at].1).is_some() {
            at += 1;
        }
        at
    };
    // `[\d,]+\.\d+` from `at`: where it ends, if it matches.
    let decimal = |at: usize| {
        let mut end = at;
        while end < chars.len() && in_run(chars[end].1) {
            end += 1;
        }
        let ok = end > at
            && chars.get(end).is_some_and(|c| c.1 == '.')
            && chars
                .get(end + 1)
                .is_some_and(|c| pytext::decimal(c.1).is_some());
        (end, ok.then(|| digits_from(end + 1)))
    };
    let byte = |i: usize| chars.get(i).map_or(text.len(), |c| c.0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        if c == '(' {
            if let (_, Some(end)) = decimal(i + 1)
                && chars.get(end).is_some_and(|c| c.1 == ')')
            {
                out.push((byte(i), number(&text[byte(i)..byte(end + 1)])));
                i = end + 1;
                continue;
            }
            i += 1;
        } else if in_run(c) {
            // Every start in a run of digits and commas ends the same way; Python takes the
            // first one whose previous character is no letter, digit, `_` or `.`.
            let (run_end, matched) = decimal(i);
            let start = (i..run_end).find(|&k| {
                k == 0 || {
                    let prev = chars[k - 1].1;
                    !pytext::is_word(prev) && prev != '.'
                }
            });
            match (matched, start) {
                (Some(end), Some(start)) => {
                    out.push((byte(start), number(&text[byte(start)..byte(end)])));
                    i = end;
                }
                _ => i = run_end,
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the row is a dividend the fund spent on units.
pub(crate) fn is_reinvestment(description: &str) -> bool {
    let d = pytext::upper(description);
    d.contains("REINVEST") && (d.contains("IDCW") || d.contains("DIVIDEND"))
}

/// The kind of a row: its direction comes from the printed signs, the wording only names it.
pub(crate) fn transaction_type(description: &str, units: f64, amount: f64) -> TxnType {
    static OUT: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(SWITCH|SHIFT)[\s-]*OUT"));
    static IN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"(SWITCH|SHIFT)[\s-]*IN\b"));
    let d = pytext::upper(description);
    // A face-value change is printed as a switch out and in, but moves no money.
    if d.contains("FACE VALUE") || d.contains("SUB-DIVISION") || d.contains("SUBDIVISION") {
        return TxnType::Split;
    }
    if units == 0.0 {
        return if d.contains("DIVIDEND") || d.contains("IDCW") {
            TxnType::Dividend
        } else {
            TxnType::Redemption
        };
    }
    if units < 0.0 || amount < 0.0 {
        return if OUT.is_match(&d) {
            TxnType::SwitchOut
        } else {
            TxnType::Redemption
        };
    }
    if IN.is_match(&pytext::py_word_view(&d)) {
        TxnType::SwitchIn
    } else if d.contains("SYSTEMATIC") || d.contains("SIP") {
        TxnType::Sip
    } else {
        TxnType::Buy
    }
}

/// One statement row as transactions (`_build`): a reinvested dividend is a purchase and the
/// dividend that paid for it.
///
/// # Errors
/// Python's `float()` message for a face-value change it cannot read.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build(
    scheme: &Scheme,
    source: Source,
    day: Date,
    kind: TxnType,
    description: &str,
    amount: f64,
    units: f64,
    price: Option<f64>,
) -> Result<Vec<ParsedTransaction>, String> {
    let description = clip(description);
    let (stated_amount, stated_units) = (amount.abs(), units.abs());
    let mut split_ratio = None;
    let (kind, amount_inr, out_units, price) = if kind == TxnType::Split {
        // No units or money of its own, but earlier units are rescaled.
        split_ratio = face_value_ratio(description)?;
        (kind, 0.0, None, None)
    } else if units > 0.0 && scheme.segregated {
        // Segregated units are split off the main fund, which keeps the whole cost; a
        // printed purchase amount is not money paid.
        (TxnType::Bonus, 0.0, Some(stated_units), None)
    } else {
        let outflow = matches!(kind, TxnType::Buy | TxnType::Sip | TxnType::SwitchIn);
        let amount_inr = if outflow {
            -stated_amount
        } else {
            stated_amount
        };
        (kind, amount_inr, Some(stated_units), price)
    };
    let isin = scheme.isin.clone().unwrap_or_default();
    let found = scheme
        .isin
        .as_deref()
        .filter(|i| !i.is_empty())
        .and_then(|i| SchemeList::bundled().get(i));
    let txn = |kind, units, price, amount| {
        let mut t = ParsedTransaction::new(source, AssetType::Mf, &scheme.name, &isin, kind, day);
        t.isin.clone_from(&scheme.isin);
        t.units = units;
        t.price_per_unit = price;
        t.amount_inr = amount;
        t.notes = Some(description.to_owned());
        t.mfapi_scheme_code = found.map(|s| s.code.clone());
        t.scheme_category = found.map(|s| s.category.clone());
        t.asset_class = found.map(|s| classify_mf(Some(&s.category)));
        t.split_ratio = split_ratio;
        t.stated_amount_inr = Some(stated_amount);
        t.stated_units = Some(stated_units);
        t.holder_pan.clone_from(&scheme.pan);
        t
    };
    let mut out = vec![txn(kind, out_units, price, amount_inr)];
    if kind == TxnType::Buy && is_reinvestment(description) {
        // The fund paid the dividend and spent it on units: no money left the investor.
        out.push(txn(TxnType::Dividend, None, None, stated_amount));
    }
    Ok(out)
}

/// A row's identity (`_txn_id`): folio, date, units and amount, not the wording, name or
/// ISIN, which fund houses change between statements. Identical rows count up.
///
/// # Errors
/// Python's message for an amount too large to round.
pub(crate) fn txn_id(
    prefix: &str,
    folio: &str,
    txn: &ParsedTransaction,
    seen: &mut HashMap<String, u64>,
) -> Result<String, String> {
    let stated_units = txn.stated_units.unwrap_or(0.0);
    let kind = match txn.txn_type {
        TxnType::Dividend if txn.units.is_none() && stated_units != 0.0 => "dividend",
        TxnType::Split => "split",
        _ => "",
    };
    let cents = round_to_int(txn.stated_amount_inr.unwrap_or(0.0) * 100.0)?;
    // Python's `:.3f` writes NaN in lower case.
    let units = if stated_units.is_nan() {
        "nan".to_owned()
    } else {
        format!("{stated_units:.3}")
    };
    let key = format!("{folio}|{}|{cents}|{units}|{kind}", txn.date);
    let count = seen.entry(key.clone()).or_insert(0);
    *count += 1;
    let digest = dhan_domain::sha256_hex(&format!("{key}|{count}"));
    Ok(format!("{prefix}{digest}"))
}

/// The fund house's scheme code taken off a name: `ABCDG-Alpha Fund` gives `Alpha Fund`
/// (`SCHEME_PREFIX_PATTERN`).
pub(crate) fn without_code(name: &str) -> &str {
    static CODE: LazyLock<Regex> = LazyLock::new(|| py_regex(r"^[A-Z0-9]{2,10}-"));
    match CODE.find(name) {
        Some(m)
            if name[m.end()..]
                .chars()
                .next()
                .is_some_and(|c| !pytext::is_space(c)) =>
        {
            &name[m.end()..]
        }
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(text: &str) -> Vec<f64> {
        figures(text).into_iter().map(|(_, v)| v).collect()
    }

    #[test]
    fn figures_as_python_finds_them() {
        // `[CASImporter._number(m.group()) for m in NUMBER_TOKEN.finditer(text)]`.
        assert_eq!(
            values("Purchase 25,000.00 1,000.000 25.0000"),
            [25000.0, 1000.0, 25.0]
        );
        assert_eq!(values("(15,000.00) (500.000)"), [-15000.0, -500.0]);
        assert_eq!(values("a12.5 x.5 ,1.5 a,12.5"), [1.5, 12.5]);
        assert_eq!(values("12.5,3.4 (1.2"), [12.5, 3.4, 1.2]);
        assert_eq!(values("No. 7/70 Rs.150.25"), Vec::<f64>::new());
    }

    #[test]
    fn face_value_ratio_as_python() {
        assert_eq!(
            face_value_ratio("Switch In Face value changed from Rs.1000.00 to Rs.100.00(From A"),
            Ok(Some(10.0))
        );
        assert_eq!(
            face_value_ratio("Switch Out Face value from Rs.1 to Rs.2"),
            Ok(None)
        );
        assert_eq!(
            face_value_ratio("face value from Rs. 1.2.3 to Rs 1"),
            Err("could not convert string to float: '1.2.3'".into())
        );
    }

    #[test]
    fn scheme_code_comes_off_only_before_a_word() {
        assert_eq!(without_code("ABCDG-Alpha"), "Alpha");
        assert_eq!(without_code("ABCDG- Alpha"), "ABCDG- Alpha");
        assert_eq!(without_code("Abc-Alpha"), "Abc-Alpha");
    }
}
