//! A year's tax split over the kinds of income behind it, using the return's own computation.
//! Salary is the base: its tax is deducted by the employer, so the estimate is the tax on
//! everything less the tax on the salary alone. The other kinds are stacked on top of it one
//! by one, and each is charged what it adds. Ported from `app/engine/tax_estimate.py`.

use dhan_domain::{py_min, py_sum};
use dhan_engine::{Bucket, PerBucket, apply_setoff, slab_tax};
use dhan_rules::{ItrRates, Regime, RegimeRules};

use crate::input::Dict;
use crate::tax_compute::{IncomeBuckets, TaxOptions, compute_return_tax};

/// s.208: below this nothing is due before the year ends.
pub const ADVANCE_TAX_FROM_INR: f64 = 10_000.0;

/// Where each kind of income goes in the computation, in the order they are stacked: slab
/// income first, then gains with a rate of their own, in the order the unused free slab
/// covers them.
const FIELDS: [(&str, Field); 8] = [
    ("rent", Field::OtherInterest),
    ("other", Field::OtherInterest),
    ("interest", Field::OtherInterest),
    ("dividends", Field::Dividends),
    ("stcg_slab", Field::StcgSlab),
    ("stcg_111a", Field::Stcg111a),
    ("ltcg_other_12_5", Field::LtcgOther),
    ("ltcg_112a", Field::Ltcg112a),
];

#[derive(Clone, Copy, Debug)]
enum Field {
    OtherInterest,
    Dividends,
    StcgSlab,
    Stcg111a,
    LtcgOther,
    Ltcg112a,
}

impl Field {
    fn of(self, b: &mut IncomeBuckets) -> &mut f64 {
        match self {
            Field::OtherInterest => &mut b.other_interest,
            Field::Dividends => &mut b.dividends,
            Field::StcgSlab => &mut b.stcg_slab,
            Field::Stcg111a => &mut b.stcg_111a,
            Field::LtcgOther => &mut b.ltcg_other_12_5,
            Field::Ltcg112a => &mut b.ltcg_112a,
        }
    }
}

/// A year's income. `salary` and `slab` (rent, other, interest, dividends) are taxable
/// amounts; gains and losses are per rate bucket.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct YearIncome {
    pub salary: f64,
    pub slab: Dict<f64>,
    pub gains: PerBucket,
    pub losses: PerBucket,
    pub cf_stcl: f64,
    pub cf_ltcl: f64,
}

/// The estimate. `tax` and `taxable` keep Python's key order.
#[derive(Clone, Debug, PartialEq)]
pub struct TaxEstimate {
    /// Per kind, before the rebate; surcharge and cess included.
    pub tax: Dict<f64>,
    pub taxable: Dict<f64>,
    /// Negative when the other income costs the salary its rebate.
    pub rebate: f64,
    pub total: f64,
    pub total_income: f64,
    /// Of the year's 112A exemption.
    pub exemption_used: f64,
    /// The rate on the top of the slab income.
    pub slab_pct: f64,
}

const GAIN_ORDER: [Bucket; 4] = [
    Bucket::Stcg111a,
    Bucket::StcgSlab,
    Bucket::Ltcg112a,
    Bucket::LtcgOther,
];

/// The estimate under the new regime's `rules`. `individual` is false for an HUF, which gets
/// no 87A rebate.
pub fn estimate_tax(
    income: &YearIncome,
    rules: &RegimeRules,
    rates: &ItrRates,
    individual: bool,
) -> TaxEstimate {
    let set_off = apply_setoff(
        &income.gains,
        &income.losses,
        income.cf_stcl,
        income.cf_ltcl,
    );
    let mut amounts = income.slab.clone();
    for b in GAIN_ORDER {
        amounts.insert(b.as_str().to_owned(), set_off.after[b]);
    }
    let tax_on = |b: &IncomeBuckets, rebate: bool| {
        let options = TaxOptions {
            individual: rebate,
            round_income: false,
            ..TaxOptions::default()
        };
        compute_return_tax(b, Regime::New, rules, rates, options)
    };

    let salary_only = IncomeBuckets {
        salary: income.salary,
        ..IncomeBuckets::default()
    };
    let mut buckets = salary_only;
    let mut before = tax_on(&buckets, false).total_tax_inr;
    let mut tax = Dict::new();
    for (kind, field) in FIELDS {
        let slot = field.of(&mut buckets);
        *slot += amounts.get(kind).copied().unwrap_or(0.0);
        let after = tax_on(&buckets, false).total_tax_inr;
        tax.insert(kind.to_owned(), after - before);
        before = after;
    }
    let whole = tax_on(&buckets, individual);
    let total = whole.total_tax_inr - tax_on(&salary_only, individual).total_tax_inr;
    let mut taxable = amounts;
    taxable.insert("stcg_111a".into(), whole.stcg_111a_taxable);
    taxable.insert("ltcg_112a".into(), whole.ltcg_112a_taxable);
    taxable.insert("ltcg_other_12_5".into(), whole.ltcg_other_taxable);
    TaxEstimate {
        rebate: py_sum(tax.values().copied()) - total,
        tax,
        taxable,
        total,
        total_income: whole.total_income,
        exemption_used: py_min(
            set_off.after[Bucket::Ltcg112a],
            rates.ltcg_112a_exemption.to_rupees_f64(),
        ),
        slab_pct: slab_tax(whole.normal_income, rules).1,
    }
}
