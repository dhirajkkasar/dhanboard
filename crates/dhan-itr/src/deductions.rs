//! Chapter VI-A: what is claimed, and what each regime allows of it. Sections are keyed by
//! the official schema's names (`Section80C`); limits come from the year's rules. Ported
//! from `itr/deductions.py`.

use dhan_domain::{py_max, py_sum};
use dhan_pytext as pytext;
use dhan_rules::IncomeTax;
use serde_json::{Map, Value, json};

use crate::input::{Dict, HealthInsuranceIn, Regime, ReturnInput};
use crate::rounding::{rule_rupees, rupees};
use crate::text::{head, thousands};

/// Sections the official form wants itemised in a schedule this app does not fill.
pub const NEED_OWN_SCHEDULE: [&str; 9] = [
    "Section80G",
    "Section80GGA",
    "Section80GGC",
    "Section80DD",
    "Section80U",
    "Section80E",
    "Section80EE",
    "Section80EEA",
    "Section80EEB",
];

/// Every claim, by section. A typed claim replaces the Form 16's figure.
pub fn claims(inp: &ReturnInput) -> Dict<f64> {
    let mut out: Dict<f64> = Dict::new();
    for form in &inp.salary {
        for (section, amount) in &form.chapter_via {
            let before = out.get(section).copied().unwrap_or(0.0);
            out.insert(section.clone(), before + amount);
        }
    }
    let typed = &inp.deductions;
    let rows: Vec<f64> = typed
        .section_80c
        .iter()
        .map(|r| r.amount)
        .filter(|a| *a != 0.0)
        .collect();
    if !rows.is_empty() {
        out.insert("Section80C".into(), py_sum(rows));
    }
    let health = health_spend(&typed.health);
    if health != 0.0 {
        out.insert("Section80D".into(), health);
    }
    for (k, v) in &typed.other {
        if *v != 0.0 {
            out.insert(k.clone(), *v);
        }
    }
    // Needs no claim from the taxpayer: the interest is already on the return.
    let savings = inp.other_income.savings_interest;
    if savings != 0.0 && !out.contains_key("Section80TTA") {
        out.insert("Section80TTA".into(), savings);
    }
    out.retain(|_, v| *v != 0.0);
    out
}

fn health_spend(h: &HealthInsuranceIn) -> f64 {
    h.self_premium + h.self_checkup + h.parents_premium + h.parents_checkup
}

/// `(self, parents, check-up counted for self, for parents)` under s.80D.
pub fn health_allowed(h: &HealthInsuranceIn) -> (i64, i64, i64, i64) {
    let checkup_self = 5_000.min(rupees(h.self_checkup));
    let checkup_parents = (5_000 - checkup_self).min(rupees(h.parents_checkup));
    let parents_cap = if h.parents_senior { 50_000 } else { 25_000 };
    (
        25_000.min(rupees(h.self_premium) + checkup_self),
        parents_cap.min(rupees(h.parents_premium) + checkup_parents),
        checkup_self,
        checkup_parents,
    )
}

/// The claims this regime allows, each within its limit.
pub fn allowed_for(inp: &ReturnInput, regime: Regime, rules: &IncomeTax) -> Dict<i64> {
    let basic: Vec<f64> = inp.salary.iter().filter_map(|f| f.basic_salary).collect();
    let pay = if basic.is_empty() {
        py_sum(
            inp.salary
                .iter()
                .map(|f| f.gross_salary - f.perquisites - f.profits_in_lieu),
        )
    } else {
        py_sum(basic)
    };
    let mut out = limit_claims(
        &claims(inp),
        rules,
        regime,
        pay,
        Some(inp.other_income.savings_interest),
        inp.is_huf(),
    );
    let h = &inp.deductions.health;
    if out.contains_key("Section80D") && health_spend(h) != 0.0 {
        let (own, parents, _, _) = health_allowed(h);
        out.insert("Section80D".into(), own + parents);
    }
    out
}

/// Each declared section within its limit for the regime. `savings_interest` limits 80TTA;
/// `pay` limits the employer's NPS (80CCD(2)) to the year's share of it.
pub fn limit_claims(
    declared: &Dict<f64>,
    rules: &IncomeTax,
    regime: Regime,
    pay: f64,
    savings_interest: Option<f64>,
    is_huf: bool,
) -> Dict<i64> {
    let limits = &rules.chapter_via_limits;
    let mut allowed: Dict<i64> = declared
        .iter()
        .filter(|(k, v)| **v != 0.0 && k.as_str() != "TotalChapVIADeductions")
        .map(|(k, v)| (k.clone(), rupees(*v)))
        .collect();
    if regime == Regime::New {
        allowed.retain(|k, _| rules.new_regime_chapter_via.contains(k));
    }
    if is_huf {
        allowed.retain(|k, _| !limits.individuals_only.contains(k));
    }
    for (section, cap) in &limits.flat {
        if let Some(v) = allowed.get_mut(section) {
            *v = (*v).min(rule_rupees(*cap));
        }
    }
    if let (Some(v), Some(interest)) = (allowed.get_mut("Section80TTA"), savings_interest) {
        *v = (*v).min(rupees(interest));
    }
    // The limit is a share of basic pay plus DA, which Form 16 does not state. Until the
    // taxpayer does, total pay is the most it can be, and the return waits (basic_pay_problems).
    let pct = match regime {
        Regime::New => limits.employer_nps_pct_of_pay.new,
        Regime::Old => limits.employer_nps_pct_of_pay.old,
    };
    if pct != 0.0
        && pay > 0.0
        && let Some(v) = allowed.get_mut("Section80CCDEmployer")
    {
        *v = (*v).min(rupees(pay * pct / 100.0));
    }
    // s.80CCE: one cap shared by several sections.
    let shared: Dict<i64> = limits
        .shared
        .sections
        .iter()
        .filter_map(|s| allowed.get(s).map(|v| (s.clone(), *v)))
        .collect();
    for (k, v) in fit(&shared, limits.shared.cap.to_rupees_f64()) {
        allowed.insert(k, v);
    }
    allowed.retain(|_, v| *v != 0);
    allowed
}

/// The employer's NPS in each salary. It is part of the salary before it is deducted.
pub fn employer_nps(inp: &ReturnInput) -> Vec<i64> {
    let claimed = rupees(
        claims(inp)
            .get("Section80CCDEmployer")
            .copied()
            .unwrap_or(0.0),
    );
    // Each Form 16 takes its own share, up to what is left of the claim, so the shares never
    // add up to more than it. (Python capped each at the whole claim, so two employers could
    // carry it twice; fixed, as the owner decided.)
    let mut left = claimed;
    let mut out: Vec<i64> = inp
        .salary
        .iter()
        .map(|f| {
            let share = left.min(rupees(
                f.chapter_via
                    .get("Section80CCDEmployer")
                    .copied()
                    .unwrap_or(0.0),
            ));
            left -= share;
            share
        })
        .collect();
    if let Some(first) = out.first_mut()
        && left > 0
    {
        // Typed on the return, not read from a Form 16.
        *first += left;
    }
    out
}

/// The utility allows the employer's NPS only against the basic pay the return states.
pub fn basic_pay_problems(inp: &ReturnInput) -> Vec<String> {
    let mut found = Vec::new();
    for (form, nps) in inp.salary.iter().zip(employer_nps(inp)) {
        let who = if form.employer_name.is_empty() {
            "your employer"
        } else {
            &form.employer_name
        };
        if form.basic_salary.is_none() && nps != 0 {
            found.push(format!(
                "Enter the basic pay for the year from {who} (with dearness allowance, on your payslips; this Form 16 does not list it): \
                 the deduction for the employer's NPS is limited to a share of it"
            ));
        } else if form.basic_salary.unwrap_or(0.0)
            > py_max(
                0.0,
                form.gross_salary - form.perquisites - form.profits_in_lieu,
            )
        {
            found.push(format!(
                "The basic pay from {who} is more than the salary itself"
            ));
        }
    }
    found
}

/// Trim the last sections so the total stays within `available`.
pub fn fit(allowed: &Dict<i64>, available: f64) -> Dict<i64> {
    let mut left = rupees(py_max(0.0, available));
    let mut out = Dict::new();
    for (section, amount) in allowed {
        let take = (*amount).min(left);
        out.insert(section.clone(), take);
        left -= take;
    }
    out
}

fn short_section(k: &str) -> String {
    k.strip_prefix("Section")
        .unwrap_or(k)
        .replace("Employer", " (employer)")
}

/// Deductions in the pre-filled file that this return leaves out, though its regime allows them.
pub fn unused_reported(inp: &ReturnInput, rules: &IncomeTax) -> Option<String> {
    let prefill = inp.prefill.as_ref()?;
    let claimed = claims(inp);
    let missed: Vec<(&String, f64)> = prefill
        .deductions
        .iter()
        .filter(|(k, v)| **v != 0.0 && claimed.get(*k).is_none_or(|c| *c == 0.0))
        .filter(|(k, _)| inp.regime == Regime::Old || rules.new_regime_chapter_via.contains(k))
        .map(|(k, v)| (k, *v))
        .collect();
    if missed.is_empty() {
        return None;
    }
    let named: Vec<String> = missed
        .iter()
        .map(|(k, v)| format!("{} Rs {}", short_section(k), thousands(*v)))
        .collect();
    Some(format!(
        "Your employer reported deductions this return does not use: {}. Add them under Deductions if you can prove them",
        named.join(", ")
    ))
}

/// What the taxpayer must still supply for the old regime's schedules.
pub fn notes(inp: &ReturnInput) -> Vec<String> {
    let mut found = Vec::new();
    let claimed = claims(inp);
    let typed = &inp.deductions;
    let has = |k: &str| claimed.get(k).is_some_and(|v| *v != 0.0);
    let every_payment_named = !typed.section_80c.is_empty()
        && typed
            .section_80c
            .iter()
            .filter(|r| r.amount != 0.0)
            .all(|r| !pytext::strip(&r.reference).is_empty());
    if has("Section80C") && !every_payment_named {
        found.push("80C: enter each payment with its policy, account or receipt number; the form asks for them".into());
    }
    let h = &typed.health;
    if has("Section80D")
        && !(health_spend(h) != 0.0
            && (h.self_premium == 0.0 || (!h.self_insurer.is_empty() && !h.self_policy.is_empty()))
            && (h.parents_premium == 0.0
                || (!h.parents_insurer.is_empty() && !h.parents_policy.is_empty())))
    {
        found
            .push("80D: enter the health insurer and policy number; the form asks for them".into());
    }
    let mut listed: Vec<&str> = claimed
        .keys()
        .filter(|s| NEED_OWN_SCHEDULE.contains(&s.as_str()))
        .map(|s| s.strip_prefix("Section").unwrap_or(s))
        .collect();
    listed.sort_unstable();
    if !listed.is_empty() {
        found.push(format!(
            "{}: the form wants details this app does not collect; add them in the official utility after importing the file",
            listed.join(", ")
        ));
    }
    found
}

/// Schedule 80C and Schedule 80D, when the taxpayer gave the details.
pub fn schedules(inp: &ReturnInput) -> Map<String, Value> {
    let mut out = Map::new();
    let rows: Vec<_> = inp
        .deductions
        .section_80c
        .iter()
        .filter(|r| r.amount != 0.0 && !pytext::strip(&r.reference).is_empty())
        .collect();
    if !rows.is_empty() {
        let details: Vec<Value> = rows
            .iter()
            .map(|r| json!({"Amount": rupees(r.amount), "IdentificationNo": head(pytext::strip(&r.reference), 50)}))
            .collect();
        let total = crate::taxes_paid::total(rows.iter().map(|r| rupees(r.amount)));
        out.insert(
            "Schedule80C".into(),
            json!({"Schedule80CDtls": details, "TotalAmt": total}),
        );
    }
    let h = &inp.deductions.health;
    if health_spend(h) != 0.0 {
        let (own, parents, checkup_self, checkup_parents) = health_allowed(h);
        let senior = if h.parents_senior { "SrCtzn" } else { "" };
        let parents_flag = if h.parents_premium != 0.0 || h.parents_checkup != 0.0 {
            if h.parents_senior { "Y" } else { "N" }
        } else {
            "P"
        };
        let mut block = Map::new();
        let self_flag = if h.self_premium != 0.0 || h.self_checkup != 0.0 {
            "N"
        } else {
            "S"
        };
        block.insert("SeniorCitizenFlag".into(), self_flag.into());
        block.insert("SelfAndFamily".into(), own.into());
        block.insert("HealthInsPremSlfFam".into(), rupees(h.self_premium).into());
        block.insert("PrevHlthChckUpSlfFam".into(), checkup_self.into());
        block.insert("SelfAndFamilySeniorCitizen".into(), 0.into());
        block.insert("ParentsSeniorCitizenFlag".into(), parents_flag.into());
        block.insert(
            "Parents".into(),
            (if h.parents_senior { 0 } else { parents }).into(),
        );
        block.insert(
            "ParentsSeniorCitizen".into(),
            (if h.parents_senior { parents } else { 0 }).into(),
        );
        block.insert(
            format!("HlthInsPremParents{senior}"),
            rupees(h.parents_premium).into(),
        );
        block.insert(
            format!("PrevHlthChckUpParents{senior}"),
            checkup_parents.into(),
        );
        block.insert("EligibleAmountOfDedn".into(), (own + parents).into());
        for (cell, premium, insurer, policy) in [
            (
                "Sec80DSelfFamHIDtls".to_owned(),
                h.self_premium,
                &h.self_insurer,
                &h.self_policy,
            ),
            (
                format!("Sec80DParents{senior}HIDtls"),
                h.parents_premium,
                &h.parents_insurer,
                &h.parents_policy,
            ),
        ] {
            let (insurer, policy) = (pytext::strip(insurer), pytext::strip(policy));
            if premium != 0.0 && !insurer.is_empty() && !policy.is_empty() {
                block.insert(
                    cell,
                    json!({
                        "Sch80DInsDtls": [{"InsurerName": head(insurer, 125), "PolicyNo": head(policy, 75),
                                           "HealthInsAmt": rupees(premium)}],
                        "TotalPayments": rupees(premium),
                    }),
                );
            }
        }
        out.insert(
            "Schedule80D".into(),
            json!({"Sec80DSelfFamSrCtznHealth": block}),
        );
    }
    out
}
