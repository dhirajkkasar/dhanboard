//! Salary income as each regime taxes it: the regimes differ in the standard deduction,
//! professional tax and the exemptions under section 10. Ported from `itr/salary.py`.

use dhan_rules::IncomeTax;

use crate::input::{Form16SummaryIn, Regime, ReturnInput};
use crate::rounding::{rule_rupees, rupees};

/// Salary in whole rupees, summed over the Form 16s.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SalaryParts {
    pub gross: i64,
    pub exempt: i64,
    pub standard: i64,
    pub professional: i64,
    pub net: i64,
    /// Net salary, one per Form 16.
    pub by_employer: Vec<i64>,
}

/// What stays exempt under s.115BAC. A Form 16 prepared under the old regime mostly lists
/// exemptions the new one withdraws (HRA, LTA), so nothing is assumed unless stated.
pub fn new_regime_exemption(form: &Form16SummaryIn) -> f64 {
    match form.exemptions_10_new_regime {
        Some(stated) => stated,
        None if form.opted_out_115bac => 0.0,
        None => form.exemptions_10,
    }
}

/// One standard deduction per taxpayer, however many employers.
pub fn salary_parts(inp: &ReturnInput, regime: Regime, rules: &IncomeTax) -> SalaryParts {
    let mut left = rule_rupees(rules.regime(regime).standard_deduction);
    let mut out = SalaryParts::default();
    for f in &inp.salary {
        let net = if f.gross_salary == 0.0 {
            // Only the final figure is known; it is already net of everything.
            rupees(f.total_taxable_income)
        } else {
            let gross = rupees(f.gross_salary);
            let claimed = if regime == Regime::Old {
                f.exemptions_10
            } else {
                new_regime_exemption(f)
            };
            let exempt = gross.min(rupees(claimed));
            let standard = left.min(gross - exempt);
            let professional = if regime == Regime::Old {
                rupees(f.professional_tax).min(gross - exempt - standard)
            } else {
                0
            };
            left -= standard;
            out.gross = out.gross.saturating_add(gross);
            out.exempt = out.exempt.saturating_add(exempt);
            out.standard = out.standard.saturating_add(standard);
            out.professional = out.professional.saturating_add(professional);
            gross - exempt - standard - professional
        };
        out.net = out.net.saturating_add(net);
        out.by_employer.push(net);
    }
    out
}
