//! Schedule CFL (losses carried forward) and Schedule BFLA (income after brought-forward
//! losses). CFL has one block per year a loss arose in (1 is the year just ended, 8 is eight
//! years ago; older ones have expired), and the summaries: the losses brought in, the part
//! set off this year, this year's own loss, and what is left. BFLA shows per head the income
//! after this year's losses, the brought-forward loss set off, and what remains. The two tie
//! (CBDT validation rules 234 and 235). Ported from `itr/schedule_cfl.py` and
//! `itr/schedule_bfla.py`.

use dhan_domain::py_max;
use dhan_engine::{Bucket, PerBucket};
use dhan_pytext as pytext;
use serde_json::{Map, Value, json};

use crate::input::LossType;
use crate::rounding::rupees;

/// Losses are carried forward for eight assessment years (s.72, 73, 74).
pub const MAX_CARRY_YEARS: i32 = 8;

pub(crate) const BLOCK_KEYS: [&str; 8] = [
    "LossCFFromPrevYrToAY",
    "LossCFFromPrev2ndYearFromAY",
    "LossCFFromPrev3rdYearFromAY",
    "LossCFFromPrev4thYearFromAY",
    "LossCFFromPrev5thYearFromAY",
    "LossCFFromPrev6thYearFromAY",
    "LossCFFromPrev7thYearFromAY",
    "LossCFFromPrev8thYearFromAY",
];

/// One unabsorbed loss from an earlier assessment year.
#[derive(Clone, Debug, PartialEq)]
pub struct BroughtForwardLoss {
    pub loss_type: LossType,
    /// The assessment year the loss arose in, as `2025-26`.
    pub ay_label: String,
    /// As it arose.
    pub amount: f64,
    /// Still unabsorbed.
    pub remaining: f64,
    /// `YYYY-MM-DD` the return with the loss was filed.
    pub filing_date: String,
}

/// The first year of a label, as Python's `int(label.split("-")[0])`.
pub fn ay_year(label: &str) -> Option<i32> {
    let head = label.split('-').next().unwrap_or("");
    pytext::py_int(head).and_then(|y| i32::try_from(y).ok())
}

fn summary(stcl: f64, ltcl: f64) -> Value {
    json!({
        "TotalHPPTILossCF": 0,
        "TotalSTCGPTILossCF": rupees(py_max(0.0, stcl)),
        "TotalLTCGPTILossCF": rupees(py_max(0.0, ltcl)),
        "OthSrcLossRaceHorseCF": 0,
    })
}

/// The `ScheduleCFL` node. Losses whose year label is not a number are left out (Python
/// raises).
pub fn build_schedule_cfl(
    current_ay: &str,
    brought_forward: &[BroughtForwardLoss],
    setoff_stcl: f64,
    setoff_ltcl: f64,
    created_stcl: f64,
    created_ltcl: f64,
) -> Map<String, Value> {
    let current = ay_year(current_ay).unwrap_or(0);
    // key -> (stcl, ltcl, date), in the order they first appear
    let mut blocks: Vec<(&str, f64, f64, String)> = Vec::new();
    let (mut pool_stcl, mut pool_ltcl) = (0.0, 0.0);
    for bf in brought_forward {
        let amount = py_max(0.0, bf.remaining);
        if amount == 0.0 {
            continue;
        }
        let Some(year) = ay_year(&bf.ay_label) else {
            continue;
        };
        let index = current - year;
        if !(1..=MAX_CARRY_YEARS).contains(&index) {
            continue; // expired, or not an earlier year
        }
        let key = BLOCK_KEYS[usize::try_from(index - 1).unwrap_or(0)];
        let at = blocks.iter().position(|b| b.0 == key).unwrap_or_else(|| {
            // Without a date, the year's due date.
            let date = if bf.filing_date.is_empty() {
                format!("{}-07-31", year + 1)
            } else {
                bf.filing_date.clone()
            };
            blocks.push((key, 0.0, 0.0, date));
            blocks.len() - 1
        });
        match bf.loss_type {
            LossType::Stcl => {
                blocks[at].1 += amount;
                pool_stcl += amount;
            }
            LossType::Ltcl => {
                blocks[at].2 += amount;
                pool_ltcl += amount;
            }
        }
    }
    let mut out = Map::new();
    for (key, stcl, ltcl, date) in blocks {
        out.insert(
            key.into(),
            json!({"CarryFwdLossDetail": {
                "DateOfFiling": date,
                "TotalHPPTILossCF": 0,
                "TotalSTCGPTILossCF": rupees(stcl),
                "TotalLTCGPTILossCF": rupees(ltcl),
            }}),
        );
    }
    out.insert(
        "TotalOfBFLossesEarlierYrs".into(),
        json!({"LossSummaryDetail": summary(pool_stcl, pool_ltcl)}),
    );
    out.insert(
        "AdjTotBFLossInBFLA".into(),
        json!({"LossSummaryDetail": summary(setoff_stcl, setoff_ltcl)}),
    );
    out.insert(
        "CurrentAYloss".into(),
        json!({"LossSummaryDetail": summary(created_stcl, created_ltcl)}),
    );
    out.insert(
        "TotalLossCFSummary".into(),
        json!({"LossSummaryDetail": summary(
            pool_stcl - setoff_stcl + created_stcl,
            pool_ltcl - setoff_ltcl + created_ltcl,
        )}),
    );
    out
}

fn head(cyl: f64, last: f64) -> Value {
    json!({
        "IncOfCurYrUndHeadFromCYLA": rupees(py_max(0.0, cyl)),
        "BFlossPrevYrUndSameHeadSetoff": rupees(py_max(0.0, cyl - last)),
        "IncOfCurYrAfterSetOffBFLosses": rupees(py_max(0.0, last)),
    })
}

fn zero_head() -> Value {
    json!({"IncOfCurYrUndHeadFromCYLA": 0, "BFlossPrevYrUndSameHeadSetoff": 0, "IncOfCurYrAfterSetOffBFLosses": 0})
}

/// The `ScheduleBFLA` node. `cyl` is income per bucket after this year's losses; `last`
/// after brought-forward ones too; `cf_*_used` the brought-forward losses set off.
pub fn build_schedule_bfla(
    cyl: &PerBucket,
    last: &PerBucket,
    cf_stcl_used: f64,
    cf_ltcl_used: f64,
    gross_total_income: f64,
    salary: f64,
    other_sources: f64,
) -> Map<String, Value> {
    let cyl_ltcg = cyl[Bucket::Ltcg112a] + cyl[Bucket::LtcgOther];
    let last_ltcg = last[Bucket::Ltcg112a] + last[Bucket::LtcgOther];
    let total_bf = rupees(cf_stcl_used) + rupees(cf_ltcl_used);
    let passing = |v: f64| json!({"IncBFLA": {"IncOfCurYrUndHeadFromCYLA": rupees(v), "IncOfCurYrAfterSetOffBFLosses": rupees(v)}});
    let mut out = Map::new();
    out.insert("Salary".into(), passing(salary));
    out.insert("OthSrcExclRaceHorse".into(), passing(other_sources));
    out.insert(
        "STCG20Per".into(),
        json!({"IncBFLA": head(cyl[Bucket::Stcg111a], last[Bucket::Stcg111a])}),
    );
    out.insert("STCG30Per".into(), json!({"IncBFLA": zero_head()}));
    out.insert(
        "STCGAppRate".into(),
        json!({"IncBFLA": head(cyl[Bucket::StcgSlab], last[Bucket::StcgSlab])}),
    );
    out.insert("STCGDTAARate".into(), json!({"IncBFLA": zero_head()}));
    out.insert(
        "LTCG12_5Per".into(),
        json!({"IncBFLA": head(cyl_ltcg, last_ltcg)}),
    );
    out.insert("LTCGDTAARate".into(), json!({"IncBFLA": zero_head()}));
    out.insert(
        "TotalBFLossSetOff".into(),
        json!({"TotBFLossSetoff": total_bf}),
    );
    out.insert(
        "IncomeOfCurrYrAftCYLABFLA".into(),
        rupees(py_max(0.0, gross_total_income)).into(),
    );
    out
}
