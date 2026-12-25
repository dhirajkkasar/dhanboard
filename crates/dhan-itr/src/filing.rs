//! How a return is filed: on time, late, or in place of one already filed. Ported from
//! `itr/filing.py`.

use std::sync::LazyLock;

use dhan_engine::pytext;
use jiff::civil::Date;
use regex::Regex;
use serde_json::{Map, Value};

use crate::input::{FilingKind, Regime, ReturnInput, parse_day};

static RECEIPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A\d{15}\z").expect("fixed pattern"));

/// Section 139(1), 139(4) and 139(5) as the forms code them.
fn section(kind: FilingKind) -> i64 {
    match kind {
        FilingKind::Original => 11,
        FilingKind::Late => 12,
        FilingKind::Revised => 17,
    }
}

/// The forms' `FilingStatus` cells, alike in ITR-1 and ITR-2.
pub fn cells(inp: &ReturnInput) -> Map<String, Value> {
    let f = &inp.filing;
    let mut out = Map::new();
    out.insert("ReturnFileSec".into(), section(f.kind).into());
    out.insert(
        "OptOutNewTaxRegime".into(),
        (if inp.regime == Regime::Old { "Y" } else { "N" }).into(),
    );
    if f.kind == FilingKind::Revised {
        out.insert("ReceiptNo".into(), pytext::strip(&f.receipt_no).into());
        out.insert("OrigRetFiledDate".into(), f.filed_on.clone().into());
    }
    out
}

/// A late return, or a revision of one that was filed after the due date.
pub fn first_was_late(inp: &ReturnInput, due: Option<Date>) -> bool {
    match inp.filing.kind {
        FilingKind::Late => true,
        FilingKind::Revised => {
            matches!((due, parse_day(&inp.filing.filed_on)), (Some(due), Some(filed)) if filed > due)
        }
        FilingKind::Original => false,
    }
}

/// The assessment year's first calendar year. `ReturnInput::problems` refuses a label that
/// has none; 0 stands in for it here, where Python raises.
fn ay_year(inp: &ReturnInput) -> i16 {
    inp.ay_start()
        .and_then(|y| i16::try_from(y).ok())
        .filter(|y| (1..=9999).contains(y))
        .unwrap_or(0)
}

fn day(year: i16, month: i8, day: i8) -> Date {
    Date::new(year, month, day).unwrap_or(Date::MIN)
}

/// What stops the file being generated.
pub fn problems(inp: &ReturnInput, due: Option<Date>) -> Vec<String> {
    let mut out = Vec::new();
    let f = &inp.filing;
    if f.kind == FilingKind::Revised {
        if !RECEIPT.is_match(pytext::strip(&f.receipt_no)) {
            out.push("Enter the 15-digit acknowledgement number of the first return".into());
        }
        let ay_opens = day(ay_year(inp), 4, 1);
        if parse_day(&f.filed_on).is_none_or(|filed| filed < ay_opens) {
            out.push("Enter the date the first return was filed".into());
        }
    }
    if inp.regime == Regime::Old && first_was_late(inp, due) {
        // s.115BAC(6)
        out.push("A late return cannot use the old regime: choose the new one".into());
    }
    out
}

fn long_day(d: Date) -> String {
    d.strftime("%d %B %Y").to_string()
}

/// What the taxpayer should know about the dates. `first_regime` is the regime of the
/// return this one revises.
pub fn notes(
    inp: &ReturnInput,
    due: Option<Date>,
    today: Date,
    first_regime: Option<Regime>,
) -> Vec<String> {
    let mut out = Vec::new();
    let kind = inp.filing.kind;
    let year = ay_year(inp);
    let year_end = day(year, 12, 31);
    if let Some(due) = due {
        if kind == FilingKind::Original && today > due {
            out.push(format!(
                "The due date, {}, has passed. Under Documents choose a late return, or a revised one if you filed before",
                long_day(due)
            ));
        }
        if kind == FilingKind::Late && today <= due {
            out.push(format!(
                "The due date, {}, has not passed yet, so this return is not late",
                long_day(due)
            ));
        }
    }
    if kind == FilingKind::Late && today > year_end {
        out.push(format!(
            "A late return could be filed until 31 December {year}"
        ));
    }
    if kind == FilingKind::Revised && today > year_end {
        out.push(format!(
            "A fee can apply to a return revised after 31 December {year}; the department's utility works it out"
        ));
    }
    if kind == FilingKind::Revised
        && let Some(first) = first_regime
        && first != inp.regime
    {
        out.push(format!(
            "The first return used the {} regime. Changing it in a revised return is generally accepted without business income, but check it with a tax adviser first",
            first.as_str()
        ));
    }
    out
}
