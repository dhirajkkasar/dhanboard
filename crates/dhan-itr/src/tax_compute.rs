//! Whole-return tax for the new and old regimes (FY 2025-26 onwards): slab tax, the special
//! rates (111A, 112A, other long-term gains), the 87A rebate with its marginal relief in the
//! new regime, surcharge with marginal relief and the 15% cap on gains and dividends, cess,
//! and the foreign tax credit. Ported from `itr/tax_compute.py`, operations in Python's
//! order so every figure is the same to the last bit.

use dhan_domain::{py_max, py_min};
use dhan_engine::{basic_exemption, rebate_87a, slab_tax};
use dhan_rules::{IncomeTax, ItrRates, Regime, RegimeRules};
use serde::Serialize;

/// Taxable income grouped by how it is charged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct IncomeBuckets {
    /// Net of exemptions, the standard deduction and professional tax.
    pub salary: f64,
    /// Deposit and savings interest: slab.
    pub other_interest: f64,
    /// Indian dividends: slab.
    pub dividends: f64,
    /// Foreign dividends: slab, also Schedule FSI.
    pub foreign_dividends: f64,
    /// Short-term gains not taxed at a special rate.
    pub stcg_slab: f64,
    /// Listed-equity short-term gains at 20%.
    pub stcg_111a: f64,
    /// Listed-equity long-term gains, before the exemption.
    pub ltcg_112a: f64,
    /// Other long-term gains at 12.5%.
    pub ltcg_other_12_5: f64,
}

/// The steps of the computation. Field names are Python's, as the API and the draft show them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ItrTaxComputation {
    pub normal_income: f64,
    /// Special-rate income actually taxed, after any unused basic exemption.
    pub stcg_111a_taxable: f64,
    /// Also after the 112A exemption.
    pub ltcg_112a_taxable: f64,
    pub ltcg_other_taxable: f64,
    pub normal_tax_inr: f64,
    pub stcg_111a_tax_inr: f64,
    pub ltcg_112a_tax_inr: f64,
    pub ltcg_other_tax_inr: f64,
    pub rebate_87a_inr: f64,
    /// After marginal relief.
    pub surcharge_inr: f64,
    pub surcharge_before_relief_inr: f64,
    pub cess_inr: f64,
    /// Foreign tax credit allowed (s.90, 90A, 91).
    pub ftc_inr: f64,
    /// Net of the foreign tax credit.
    pub total_tax_inr: f64,
    /// The Chapter VI-A deduction allowed in this regime.
    pub chapter_via_inr: f64,
    pub regime: Regime,
    /// Rounded to ten rupees (s.288A) unless asked not to.
    pub total_income: f64,
}

/// The options of [`compute_return_tax`], with Python's defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TaxOptions {
    pub ftc_inr: f64,
    pub chapter_via_inr: f64,
    pub resident: bool,
    pub individual: bool,
    pub round_income: bool,
}

impl Default for TaxOptions {
    fn default() -> Self {
        TaxOptions {
            ftc_inr: 0.0,
            chapter_via_inr: 0.0,
            resident: true,
            individual: true,
            round_income: true,
        }
    }
}

/// The nearest multiple of ten rupees, paise ignored (s.288A and s.288B): Python's
/// `float((int(amount) + 5) // 10 * 10)`.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // whole numbers, checked range
pub fn round_to_ten(amount: f64) -> f64 {
    let whole = amount.trunc();
    if whole.abs() < 1.7e38 {
        // Exact, as Python's integers; i128 to f64 rounds half to even, as int to float does.
        ((whole as i128 + 5).div_euclid(10) * 10) as f64
    } else {
        // So large that the result rounds back to the figure itself; also passes non-finite
        // figures through, where Python raises.
        whole
    }
}

fn rupees(p: dhan_domain::Paise) -> f64 {
    p.to_rupees_f64()
}

/// `(rate, cap)` of the surcharge band this total income falls in.
fn surcharge_rate_and_cap(total_income: f64, rules: &RegimeRules) -> (f64, f64) {
    let (mut rate, mut cap) = (0.0, 15.0);
    for band in &rules.surcharge {
        if total_income > rupees(band.income_above) {
            rate = band.rate_pct;
            cap = band.cap_pct_for_capital_gains.unwrap_or(15.0);
        } else {
            break;
        }
    }
    (rate, cap)
}

/// `(before, after)` marginal relief. The cap covers tax on special-rate gains and on
/// dividends; `dividend_share` is the part of slab income that is dividends. Crossing a
/// surcharge threshold may not cost more than the income above it.
fn surcharge_with_relief(
    normal_income: f64,
    normal_tax: f64,
    special_income: f64,
    special_tax: f64,
    rules: &RegimeRules,
    dividend_share: f64,
) -> (f64, f64) {
    let on_slab = |slab: f64, rate: f64, cap: f64| {
        slab * ((1.0 - dividend_share) * rate + dividend_share * py_min(rate, cap)) / 100.0
    };
    let total = normal_income + special_income;
    let (rate, cap) = surcharge_rate_and_cap(total, rules);
    let before = on_slab(normal_tax, rate, cap) + special_tax * py_min(rate, cap) / 100.0;
    if before == 0.0 {
        return (0.0, 0.0);
    }
    // Python's max() over the bands crossed; with no band crossed (only for figures that are
    // not finite numbers) Python raises, and here no relief is given.
    let Some(threshold) = rules
        .surcharge
        .iter()
        .map(|b| rupees(b.income_above))
        .filter(|above| total > *above)
        .reduce(py_max)
    else {
        return (before, before);
    };
    let excess = total - threshold;
    // The slice above the threshold comes out of slab income first.
    let normal_at = py_max(0.0, normal_income - excess);
    let mut special_at = special_tax;
    if excess > normal_income {
        special_at *= (special_income - (excess - normal_income)) / special_income;
    }
    let (normal_tax_at, _) = slab_tax(normal_at, rules);
    let (rate_at, cap_at) = surcharge_rate_and_cap(threshold, rules);
    let due_at_threshold = normal_tax_at
        + on_slab(normal_tax_at, rate_at, cap_at)
        + special_at * (1.0 + py_min(rate_at, cap_at) / 100.0);
    let limit = due_at_threshold + excess - normal_tax - special_tax;
    (before, py_max(0.0, py_min(before, limit)))
}

/// The new regime's 87A rebate with marginal relief (Finance Act 2025). Eligibility looks at
/// total income, special-rate gains included; only slab tax can be rebated.
fn new_regime_rebate(total_income: f64, eligible_tax: f64, rules: &RegimeRules) -> f64 {
    let Some(r) = &rules.rebate_87a else {
        return 0.0;
    };
    let threshold = rupees(r.income_threshold);
    if total_income <= threshold {
        return py_min(eligible_tax, rupees(r.max_rebate));
    }
    // Tax cannot exceed the income above the threshold.
    let excess = total_income - threshold;
    if eligible_tax > excess {
        py_min(eligible_tax - excess, eligible_tax)
    } else {
        0.0
    }
}

/// Whole-return tax under one regime. `rules` are that regime's; `options.chapter_via_inr`
/// is the Chapter VI-A deduction it allows, never more than the income it comes out of.
pub fn compute_return_tax(
    buckets: &IncomeBuckets,
    regime: Regime,
    rules: &RegimeRules,
    rates: &ItrRates,
    options: TaxOptions,
) -> ItrTaxComputation {
    let b = buckets;
    let gross_normal =
        b.salary + b.other_interest + b.dividends + b.foreign_dividends + b.stcg_slab;
    let deductions = py_min(py_max(0.0, options.chapter_via_inr), gross_normal);
    let special_income = b.stcg_111a + b.ltcg_112a + b.ltcg_other_12_5;
    // s.288A rounds total income; the adjustment falls on the slab-rate slice.
    let unrounded = gross_normal - deductions;
    let mut total_income = unrounded + special_income;
    if options.round_income {
        total_income = round_to_ten(total_income);
    }
    let normal_income = if unrounded > 0.0 {
        py_max(0.0, total_income - special_income)
    } else {
        0.0
    };

    // A resident's unused basic exemption reduces special-rate gains (provisos to s.111A(1),
    // 112(1) and 112A(2)), highest rate first, which costs least.
    let mut spare = if options.resident {
        py_max(0.0, basic_exemption(rules) - normal_income)
    } else {
        0.0
    };
    let mut after_spare = |gain: f64| {
        let used = py_min(spare, gain);
        spare -= used;
        gain - used
    };
    let stcg_111a_taxable = after_spare(b.stcg_111a);
    let ltcg_other_taxable = after_spare(b.ltcg_other_12_5);
    let ltcg_112a_taxable =
        after_spare(py_max(0.0, b.ltcg_112a - rupees(rates.ltcg_112a_exemption)));

    let (normal_tax, _) = slab_tax(normal_income, rules);
    let stcg_111a_tax = stcg_111a_taxable * rates.stcg_111a_rate_pct / 100.0;
    let ltcg_112a_tax = ltcg_112a_taxable * rates.ltcg_112a_rate_pct / 100.0;
    let ltcg_other_tax = ltcg_other_taxable * rates.ltcg_other_rate_pct / 100.0;
    let special_tax = stcg_111a_tax + ltcg_112a_tax + ltcg_other_tax;

    let rebate = if !(options.resident && options.individual) {
        0.0 // s.87A is for resident individuals; an HUF gets none
    } else if regime == Regime::New {
        new_regime_rebate(total_income, normal_tax, rules)
    } else {
        // Old regime: only within the lower threshold, but then against the whole
        // liability, special-rate gains included, and with no marginal relief.
        rebate_87a(total_income, normal_tax + special_tax, rules)
    };
    // The old regime's rebate can spill out of the slab slice into the special one.
    let normal_after = py_max(0.0, normal_tax - rebate);
    let special_after = (normal_tax + special_tax - rebate) - normal_after;
    let dividend_share = if gross_normal > 0.0 {
        (b.dividends + b.foreign_dividends) / gross_normal
    } else {
        0.0
    };
    let (surcharge_before, surcharge) = surcharge_with_relief(
        normal_income,
        normal_after,
        special_income,
        special_after,
        rules,
        dividend_share,
    );

    let tax_before_cess = normal_after + special_after + surcharge;
    let cess = tax_before_cess * rules.cess_pct / 100.0;
    let gross_tax = tax_before_cess + cess;
    // Relief for tax paid abroad, against the whole liability and never more than it.
    let ftc = py_min(py_max(0.0, options.ftc_inr), gross_tax);

    ItrTaxComputation {
        normal_income,
        stcg_111a_taxable,
        ltcg_112a_taxable,
        ltcg_other_taxable,
        normal_tax_inr: normal_tax,
        stcg_111a_tax_inr: stcg_111a_tax,
        ltcg_112a_tax_inr: ltcg_112a_tax,
        ltcg_other_tax_inr: ltcg_other_tax,
        rebate_87a_inr: rebate,
        surcharge_inr: surcharge,
        surcharge_before_relief_inr: surcharge_before,
        cess_inr: cess,
        ftc_inr: ftc,
        total_tax_inr: gross_tax - ftc,
        chapter_via_inr: deductions,
        regime,
        total_income,
    }
}

/// Both regimes' liability for the same facts, and which costs less.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct RegimeComparison {
    pub new: ItrTaxComputation,
    pub old: ItrTaxComputation,
    pub better: Regime,
    pub saving_inr: f64,
}

/// A figure that differs between the regimes: salary and the Chapter VI-A deduction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PerRegime {
    pub new: f64,
    pub old: f64,
}

impl PerRegime {
    fn get(self, regime: Regime) -> f64 {
        match regime {
            Regime::New => self.new,
            Regime::Old => self.old,
        }
    }
}

/// `salary`, when given, replaces the buckets' salary with each regime's own figure.
/// `ftc_inr` is offered to both; each caps it at its own liability.
pub fn compare_regimes(
    buckets: &IncomeBuckets,
    rules: &IncomeTax,
    chapter_via: PerRegime,
    salary: Option<PerRegime>,
    ftc_inr: f64,
    resident: bool,
    individual: bool,
) -> RegimeComparison {
    let tax = |regime: Regime| {
        let own = IncomeBuckets {
            salary: salary.map_or(buckets.salary, |s| s.get(regime)),
            ..*buckets
        };
        let options = TaxOptions {
            ftc_inr,
            chapter_via_inr: chapter_via.get(regime),
            resident,
            individual,
            round_income: true,
        };
        compute_return_tax(
            &own,
            regime,
            rules.regime(regime),
            &rules.itr_rates,
            options,
        )
    };
    let (new, old) = (tax(Regime::New), tax(Regime::Old));
    RegimeComparison {
        new,
        old,
        better: if old.total_tax_inr < new.total_tax_inr {
            Regime::Old
        } else {
            Regime::New
        },
        saving_inr: (new.total_tax_inr - old.total_tax_inr).abs(),
    }
}
