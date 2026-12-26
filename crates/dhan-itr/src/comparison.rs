//! The return's figures beside the department's, and what was decided about each
//! difference.

use dhan_domain::py_sum;
use dhan_pytext as pytext;
use serde::Serialize;

use crate::error::ItrError;
use crate::input::{LossType, OwnLoss, ReturnInput, SettledIn};
use crate::prefill::{CELLS, usable_losses};
use crate::rounding::AMOUNT_LIMIT;
use crate::text::thousands;

/// Every figure compared, with its label, in the order shown.
pub const LABELS: [(&str, &str); 11] = [
    ("salary", "Salary"),
    ("savings_interest", "Savings interest"),
    ("deposit_interest", "Deposit interest"),
    ("other_interest", "Other interest"),
    ("refund_interest", "Interest on a tax refund"),
    ("dividends", "Dividends"),
    ("tds_salary", "Tax deducted by employers"),
    ("tds_others", "Tax deducted by others"),
    ("tax_paid", "Tax paid by you"),
    ("stcl", "Short-term losses brought forward"),
    ("ltcl", "Long-term losses brought forward"),
];

const LOSSES: [(&str, LossType, OwnLoss); 2] = [
    ("stcl", LossType::Stcl, OwnLoss::Stcl),
    ("ltcl", LossType::Ltcl, OwnLoss::Ltcl),
];

/// The tracker's own losses brought forward, before any choice.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnLosses {
    pub stcl: f64,
    pub ltcl: f64,
}

/// One figure, ours beside theirs.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct ComparisonRow {
    pub key: String,
    pub label: String,
    pub ours: f64,
    pub theirs: f64,
    /// What the return uses: ours, or theirs for losses taken from the department.
    pub used: f64,
    pub difference: f64,
    /// A difference nobody has decided on yet.
    pub open: bool,
    pub reason: String,
    /// The figure is one cell, which can be typed.
    pub can_type: bool,
    pub can_take: bool,
    pub note: String,
}

/// Which figure a decision keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Ours,
    Theirs,
    Typed,
}

fn loss(key: &str) -> Option<(LossType, OwnLoss)> {
    LOSSES
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, t, o)| (*t, *o))
}

fn is_cell(key: &str) -> bool {
    CELLS.iter().any(|(name, _)| *name == key)
}

/// Within a rupee: the department rounds to whole rupees.
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1.0
}

/// One row for each figure either side has. Empty without a pre-filled file.
pub fn compare(
    inp: &ReturnInput,
    deposits: f64,
    bonds: f64,
    losses: OwnLosses,
) -> Result<Vec<ComparisonRow>, ItrError> {
    let Some(p) = &inp.prefill else {
        return Ok(Vec::new());
    };
    let usable = usable_losses(p, &inp.ay_label)?;
    let theirs_lost = |kind: LossType| {
        py_sum(
            usable
                .iter()
                .filter(|x| x.loss_type == kind)
                .map(|x| x.amount),
        )
    };
    let oi = &inp.other_income;
    let figures: [(&str, f64, f64); 11] = [
        (
            "salary",
            py_sum(inp.salary.iter().map(|f| f.gross_salary)),
            py_sum(p.salary.iter().map(|f| f.gross_salary)),
        ),
        ("savings_interest", oi.savings_interest, p.savings_interest),
        ("deposit_interest", deposits, p.deposit_interest),
        (
            "other_interest",
            oi.other_interest + bonds,
            p.other_interest,
        ),
        (
            "refund_interest",
            oi.interest_on_it_refund,
            p.refund_interest,
        ),
        ("dividends", oi.dividends, p.dividends),
        (
            "tds_salary",
            py_sum(inp.salary.iter().map(|f| f.tds)),
            py_sum(p.salary.iter().map(|f| f.tds)),
        ),
        (
            "tds_others",
            py_sum(inp.tds_credits.iter().map(|t| t.tds)),
            py_sum(p.tds.iter().map(|t| t.tds)),
        ),
        (
            "tax_paid",
            py_sum(inp.challans.iter().map(|c| c.amount)),
            py_sum(p.challans.iter().map(|c| c.amount)),
        ),
        ("stcl", losses.stcl, theirs_lost(LossType::Stcl)),
        ("ltcl", losses.ltcl, theirs_lost(LossType::Ltcl)),
    ];
    let mut rows = Vec::new();
    for (i, (key, ours, theirs)) in figures.into_iter().enumerate() {
        if ours == 0.0 && theirs == 0.0 {
            continue;
        }
        let used = if loss(key).is_some() && uses_theirs(inp, key) {
            theirs
        } else {
            ours
        };
        let settled = inp.settled.get(key);
        let decided = settled.is_some_and(|s| same(s.ours, used) && same(s.theirs, theirs));
        rows.push(ComparisonRow {
            key: key.into(),
            label: LABELS[i].1.into(),
            ours,
            theirs,
            used,
            difference: used - theirs,
            open: !same(used, theirs) && !decided,
            reason: match settled {
                Some(s) if decided => s.reason.clone(),
                _ => String::new(),
            },
            can_type: is_cell(key),
            // Gold bond interest comes from the tracker, so the return cannot go below it.
            can_take: key != "other_interest" || theirs >= bonds,
            note: if key == "other_interest" && bonds != 0.0 {
                format!(
                    "Includes Rs {} of gold bond interest from the tracker",
                    thousands(bonds)
                )
            } else {
                String::new()
            },
        });
    }
    Ok(rows)
}

/// Losses start from the department's figure, when its file states any.
pub fn uses_theirs(inp: &ReturnInput, key: &str) -> bool {
    inp.prefill.as_ref().is_some_and(|p| p.has_losses)
        && !inp.own_losses.iter().any(|k| k.as_str() == key)
}

/// Records a decision. Taking a figure writes it into the return, so there is only ever one.
pub fn settle(
    inp: &mut ReturnInput,
    row: &ComparisonRow,
    using: Use,
    amount: Option<f64>,
    reason: &str,
    bonds: f64,
) -> Result<(), ItrError> {
    let key = row.key.as_str();
    let reason = pytext::strip(reason).to_owned();
    let refuse = |m: String| Err(ItrError::Refused(m));
    let typed = match (using, amount) {
        (Use::Typed, _) if !row.can_type => {
            return refuse(format!(
                "{}: change it in the return itself; it has more parts than one amount",
                row.label
            ));
        }
        // Python takes `nan` and keeps it; an amount that is not a number, or beyond any
        // return's figures, is refused here.
        (Use::Typed, Some(a)) if (0.0..=AMOUNT_LIMIT).contains(&a) => Some(a),
        (Use::Typed, _) => return refuse("Enter an amount".into()),
        _ => amount,
    };
    if using == Use::Typed && reason.is_empty() {
        return refuse("Say why the amount differs from the department's".into());
    }
    if key == "other_interest" && using != Use::Ours {
        let taken = if using == Use::Theirs {
            Some(row.theirs)
        } else {
            typed
        };
        if taken.is_some_and(|t| t < bonds) {
            return refuse(format!(
                "The tracker has Rs {} of gold bond interest, which has to be declared",
                thousands(bonds)
            ));
        }
    }
    let used = if let Some((_, own)) = loss(key) {
        inp.own_losses.retain(|k| *k != own);
        if using == Use::Ours {
            inp.own_losses.push(own);
            row.ours
        } else {
            row.theirs
        }
    } else if using == Use::Ours {
        row.ours
    } else if is_cell(key) {
        let used = if using == Use::Theirs {
            row.theirs
        } else {
            typed.unwrap_or(0.0)
        };
        // Gold bond interest is added from the tracker, so it is not part of the typed cell.
        let value = used - if key == "other_interest" { bonds } else { 0.0 };
        set_cell(inp, key, if value > 0.0 { value } else { 0.0 });
        used
    } else {
        take_theirs(inp, key)?;
        row.theirs
    };
    inp.settled.insert(
        key.to_owned(),
        SettledIn {
            ours: used,
            theirs: row.theirs,
            reason,
        },
    );
    Ok(())
}

fn set_cell(inp: &mut ReturnInput, key: &str, value: f64) {
    let oi = &mut inp.other_income;
    match key {
        "savings_interest" => oi.savings_interest = value,
        "deposit_interest" => oi.term_deposit_interest_override = Some(value),
        "other_interest" => oi.other_interest = value,
        "refund_interest" => oi.interest_on_it_refund = value,
        _ => oi.dividends = value,
    }
}

fn take_theirs(inp: &mut ReturnInput, key: &str) -> Result<(), ItrError> {
    let Some(p) = inp.prefill.clone() else {
        // Python fails here; a return without the file has nothing to take.
        return Err(ItrError::Refused(
            "There is no pre-filled file to take the figures from".into(),
        ));
    };
    match key {
        "tds_others" => inp.tds_credits = p.tds,
        "tax_paid" => inp.challans = p.challans,
        _ => {
            let theirs: indexmap::IndexMap<String, _> = p
                .salary
                .into_iter()
                .map(|f| (f.employer_tan.clone(), f))
                .collect();
            for f in &mut inp.salary {
                let t = theirs.get(&f.employer_tan);
                if key == "tds_salary" {
                    f.tds = t.map_or(0.0, |t| t.tds);
                } else {
                    f.gross_salary = t.map_or(0.0, |t| t.gross_salary);
                    f.perquisites = t.map_or(0.0, |t| t.perquisites);
                    f.profits_in_lieu = t.map_or(0.0, |t| t.profits_in_lieu);
                }
            }
            let ours: std::collections::HashSet<String> =
                inp.salary.iter().map(|f| f.employer_tan.clone()).collect();
            inp.salary.extend(
                theirs
                    .into_iter()
                    .filter(|(tan, _)| !ours.contains(tan))
                    .map(|(_, f)| f),
            );
        }
    }
    Ok(())
}
