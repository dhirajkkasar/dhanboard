//! ITR-1 (Sahaj). Ported from `app/engine/itr/builders/itr1_ay2026.py`.
//!
//! ITR-1 is for a resident individual with salary, other income and gains under s.112A
//! within the Rs 1.25 lakh exemption: no capital-gains schedules, nothing foreign, no losses
//! carried forward. The form selector routes anything else to ITR-2; this builder checks
//! again and refuses, because the form has no cell for surcharge or foreign relief and a
//! silent fit would lose tax.

use dhan_engine::Bucket;
use dhan_rules::Regime;
use jiff::civil::Date;
use serde_json::{Map, Value, json};

use super::skeleton::{build_skeleton, update, zero};
use super::{Ctx, at, or};
use crate::draft::ReturnDraft;
use crate::error::ItrError;
use crate::rounding::rupees;
use crate::salary::salary_parts;
use crate::tax_compute::round_to_ten;
use crate::{deductions, filing, identity, taxes_paid};

const FORM_KEY: &str = "ITR1";

/// The most LTCG u/s 112A that ITR-1 can carry.
const LTCG_112A_LIMIT: f64 = 125_000.0;

/// Refuses facts ITR-1 has no cell for.
pub(super) fn guard_eligibility(draft: &ReturnDraft) -> Result<(), ItrError> {
    let gains = &draft.gross.gains;
    let tax = &draft.tax;
    let mut problems = Vec::new();
    if gains[Bucket::Stcg111a] != 0.0 || gains[Bucket::StcgSlab] != 0.0 {
        problems.push("short-term capital gains");
    }
    if gains[Bucket::LtcgOther] != 0.0 {
        problems.push("capital gains other than LTCG u/s 112A");
    }
    if gains[Bucket::Ltcg112a] > LTCG_112A_LIMIT {
        problems.push("LTCG u/s 112A above the Rs 1.25L ITR-1 limit");
    }
    if !draft.foreign_assets.is_empty()
        || !draft.foreign_accounts.is_empty()
        || !draft.foreign_income.is_empty()
    {
        problems.push("foreign assets/income (Schedule FA/FSI)");
    }
    if tax.surcharge_inr != 0.0 {
        problems.push("surcharge (total income above Rs 50L)");
    }
    if tax.ftc_inr != 0.0 {
        problems.push("foreign tax credit (Schedule TR1)");
    }
    let carry = &draft.carryforward;
    if carry.created_stcl != 0.0 || carry.created_ltcl != 0.0 {
        problems.push("losses to carry forward");
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(ItrError::Refused(format!(
        "ITR-1 cannot report {} — this return needs ITR-2 (re-assemble after correcting the form)",
        problems.join(", ")
    )))
}

pub(super) fn build(ctx: &Ctx<'_>, generated_on: Date) -> Result<Value, ItrError> {
    let mut doc = build_skeleton(ctx.schema, FORM_KEY, &[]);
    let body = doc["ITR"][FORM_KEY]
        .as_object_mut()
        .ok_or_else(|| ItrError::Refused("The bundled ITR-1 schema has no ITR1 form".into()))?;

    body.insert("CreationInfo".into(), ctx.year.creation_info(generated_on));
    body.insert("Form_ITR1".into(), ctx.year.form_node());
    personal_info(ctx, body)?;
    filing_status(ctx, body);
    income_deductions(ctx, body)?;
    tax_computation(ctx, body);
    tax_paid(ctx, body);
    ltcg_112a(ctx, body);
    if ctx.regime() == Regime::Old {
        update(body, deductions::schedules(ctx.inp));
    }
    verification(ctx, body);
    Ok(doc)
}

// ── Part A: identity and filing status ──────────────────────────────────────

fn personal_info(ctx: &Ctx<'_>, body: &mut Map<String, Value>) -> Result<(), ItrError> {
    let personal = at(body, "PersonalInfo");
    ctx.personal_info(personal)?;
    let category = if ctx.inp.salary.is_empty() {
        "NA"
    } else {
        "OTH"
    };
    personal.insert("EmployerCategory".into(), category.into());
    Ok(())
}

fn filing_status(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let status = at(body, "FilingStatus");
    update(status, filing::cells(ctx.inp));
    status.insert("AsseseeRepFlg".into(), "N".into());
    status.insert("ItrFilingDueDate".into(), ctx.year.filing_due_date.into());
}

// ── Part B-TI: income ───────────────────────────────────────────────────────

fn income_deductions(ctx: &Ctx<'_>, body: &mut Map<String, Value>) -> Result<(), ItrError> {
    let draft = ctx.draft;
    let buckets = &draft.buckets;
    let ti = at(body, "ITR1_IncomeDeductions");

    let pay = salary_parts(ctx.inp, ctx.regime(), ctx.rules);
    let income_from_sal = rupees(buckets.salary);
    let other_src = rupees(buckets.other_interest + buckets.dividends);
    let gross_tot = income_from_sal + other_src;
    let ltcg_112a = draft.schedule_112a.balance;

    let total_chap_via = chapter_via(ctx, ti)?;

    ti.insert("Salary".into(), pay.gross.into());
    ti.insert("GrossSalary".into(), pay.gross.into());
    // A detail block with its own total, and optional: only when Form 16 reports exemptions.
    if pay.exempt == 0 {
        ti.shift_remove("AllwncExemptUs10");
    } else {
        let schema_node =
            &ctx.schema["definitions"]["ITR1_IncomeDeductions"]["properties"]["AllwncExemptUs10"];
        let mut node = match zero(ctx.schema, schema_node) {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        node.insert("TotalAllwncExemptUs10".into(), pay.exempt.into());
        ti.insert("AllwncExemptUs10".into(), node.into());
    }
    ti.insert("NetSalary".into(), (pay.gross - pay.exempt).into());
    ti.insert("DeductionUs16ia".into(), pay.standard.into());
    ti.insert("EntertainmentAlw16ii".into(), 0.into());
    ti.insert("ProfessionalTaxUs16iii".into(), pay.professional.into());
    ti.insert(
        "DeductionUs16".into(),
        (pay.standard + pay.professional).into(),
    );
    ti.insert("IncomeFromSal".into(), income_from_sal.into());
    ti.insert("IncomeOthSrc".into(), other_src.into());
    other_sources(ctx, ti, other_src);
    ti.insert("GrossTotIncome".into(), gross_tot.into());
    ti.insert(
        "GrossTotIncomeIncLTCG112A".into(),
        (gross_tot + ltcg_112a).into(),
    );
    ti.insert(
        "TotalIncome".into(),
        0.max(gross_tot + ltcg_112a - total_chap_via).into(),
    );
    Ok(())
}

/// Itemises other income; interest not itemised is from deposits.
fn other_sources(ctx: &Ctx<'_>, ti: &mut Map<String, Value>, total: i64) {
    let draft = ctx.draft;
    let oi = &ctx.inp.other_income;
    let mut amounts = vec![
        ("SAV", rupees(oi.savings_interest)),
        ("TAX", rupees(oi.interest_on_it_refund)),
        ("OTH", rupees(oi.other_interest + draft.bond_interest)),
        ("DIV", rupees(draft.buckets.dividends)),
        ("10(12)(iP)", rupees(draft.provident_fund_interest)),
    ];
    let itemised: i64 = amounts.iter().map(|a| a.1).sum();
    amounts.push(("IFD", 0.max(total - itemised)));
    let mut rows = Vec::new();
    for (nature, amount) in amounts {
        if amount == 0 {
            continue;
        }
        let mut row = Map::new();
        row.insert("OthSrcNatureDesc".into(), nature.into());
        row.insert("OthSrcOthAmount".into(), amount.into());
        if nature == "OTH" {
            row.insert("OthSrcOthNatOfInc".into(), "Other interest".into());
        }
        if nature == "DIV" && !draft.dividend_periods.is_empty() {
            row.insert(
                "DividendInc".into(),
                json!({"DateRange": draft.dividend_periods}),
            );
        }
        rows.push(Value::Object(row));
    }
    if !rows.is_empty() {
        ti.insert("OthersInc".into(), json!({"OthersIncDtlsOthSrc": rows}));
    }
}

/// Fills both Chapter VI-A blocks; the deduction the form reports.
fn chapter_via(ctx: &Ctx<'_>, ti: &mut Map<String, Value>) -> Result<i64, ItrError> {
    let applied = rupees(ctx.draft.tax.chapter_via_inr);
    if applied == 0 && deductions::allowed_for(ctx.inp, ctx.regime(), ctx.rules).is_empty() {
        return Ok(0);
    }
    let defs = &ctx.schema["definitions"];
    let (usr, allowed) = ctx.chapter_via_blocks(
        &defs["UsrDeductUndChapVIAType"],
        &defs["DeductUndChapVIAType"],
        applied,
    )?;
    ti.insert("UsrDeductUndChapVIA".into(), usr.into());
    ti.insert("DeductUndChapVIA".into(), allowed.into());
    Ok(applied)
}

// ── Part B-TTI: tax ─────────────────────────────────────────────────────────

fn tax_computation(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let tax = &ctx.draft.tax;
    let on_total = rupees(
        tax.normal_tax_inr + tax.stcg_111a_tax_inr + tax.ltcg_112a_tax_inr + tax.ltcg_other_tax_inr,
    );
    let rebate = rupees(tax.rebate_87a_inr);
    let surcharge = rupees(tax.surcharge_inr);
    let cess = rupees(tax.cess_inr);
    let net = rupees(tax.total_tax_inr);

    let tc = at(body, "ITR1_TaxComputation");
    for (key, value) in [
        ("TotalTaxPayable", on_total),
        ("Rebate87A", rebate),
        ("TaxPayableOnRebate", on_total - rebate),
        ("EducationCess", cess),
        ("GrossTaxLiability", on_total - rebate + surcharge + cess),
        ("Section89", 0),
        ("NetTaxLiability", net),
        ("TotalIntrstPay", 0),
        ("TotTaxPlusIntrstPay", net),
    ] {
        tc.insert(key.into(), value.into());
    }
}

#[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
fn tax_paid(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let (schedules, paid) = taxes_paid::build(ctx.inp, "ITR-1", ctx.rules);
    let total_paid = paid
        .get("TotalTaxesPaid")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    update(body, schedules);
    update(at(at(body, "TaxPaid"), "TaxesPaid"), paid);

    let balance = rupees(ctx.draft.tax.total_tax_inr) - total_paid;
    at(body, "TaxPaid").insert(
        "BalTaxPayable".into(),
        rupees(round_to_ten(0.max(balance) as f64)).into(), // s.288B
    );
    let refund = at(body, "Refund");
    refund.insert(
        "RefundDue".into(),
        rupees(round_to_ten(0.max(-balance) as f64)).into(),
    );
    if !ctx.inp.bank_accounts.is_empty() {
        refund.insert(
            "BankAccountDtls".into(),
            json!({"AddtnlBankDetails": identity::bank_rows(&ctx.inp.bank_accounts)}),
        );
    }
}

/// The one-line summary of s.112A gains that ITR-1 carries; the rows are ITR-2's.
fn ltcg_112a(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let schedule = &ctx.draft.schedule_112a;
    if schedule.balance <= 0 {
        body.shift_remove("LTCG112A");
        return;
    }
    body.insert(
        "LTCG112A".into(),
        json!({
            "TotSaleCnsdrn": schedule.sale_value,
            "TotCstAcqisn": schedule.cost_acq_without_indx,
            "LongCap112A": schedule.balance,
        }),
    );
}

fn verification(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let inp = ctx.inp;
    let full_name = inp.full_name();
    let verification = at(body, "Verification");
    let decl = at(verification, "Declaration");
    decl.insert(
        "AssesseeVerName".into(),
        ctx.verification("name")
            .unwrap_or_else(|| or(&full_name, "NA"))
            .into(),
    );
    decl.insert(
        "FatherName".into(),
        ctx.verification("father_name").unwrap_or("NA").into(),
    );
    decl.insert(
        "AssesseeVerPAN".into(),
        super::skeleton::safe_pan(&inp.pan).into(),
    );
    verification.insert(
        "Capacity".into(),
        ctx.verification("capacity").unwrap_or("S").into(),
    );
    // ITR-1's Verification, unlike ITR-2's, requires the place.
    verification.insert(
        "Place".into(),
        ctx.verification("place")
            .unwrap_or_else(|| or(&inp.address.city, "NA"))
            .into(),
    );
}
