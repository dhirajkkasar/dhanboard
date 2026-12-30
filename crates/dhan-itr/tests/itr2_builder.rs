//! Ported from `tests/unit/test_itr2_builder_ay2026.py`: the ITR-2 AY 2026-27 builder
//! (metadata, personal info, salary, other income, capital gains, Schedules FA, FSI, TR1
//! and VIA). As there, most drafts are made by hand rather than assembled; a hand-made
//! draft starts with every figure at zero, as Python's `ReturnDraft` with empty dicts. All
//! details are made up.
#![allow(clippy::unwrap_used, clippy::float_cmp)] // exact figures, as the Python tests compare them

mod itr_support;

use dhan_engine::{Bucket, PerBucket};
use dhan_itr::draft::{BroughtForward, CarryForward, ReturnDraft};
use dhan_itr::error::ItrError;
use dhan_itr::filed::parse_filed_return;
use dhan_itr::foreign::{ForeignAccountRow, ForeignAssetRow, ForeignIncomeRow};
use dhan_itr::forms::get_builder;
use dhan_itr::input::{LossType, ReturnInput};
use dhan_itr::s112a::{Schedule112ALot, build_schedule_112a};
use dhan_itr::{IncomeBuckets, ItrTaxComputation, TaxOptions};
use dhan_rules::Regime;
use itr_support::{
    EMAIL, GENERATED_ON, MOBILE, PAN, TAN, assert_py_eq, assert_schema_valid, blank_draft, merged,
    new_tax, num, return_input, set_gross,
};
use jiff::civil::{Date, date};
use serde_json::{Value, json};

/// Python's `round()`: half to even.
fn py_round(x: f64) -> f64 {
    x.round_ties_even()
}

/// Python's `_draft()`: interest and dividends, nothing else.
fn draft() -> ReturnDraft {
    let mut d = blank_draft();
    d.buckets = IncomeBuckets {
        other_interest: 10_000.0,
        dividends: 5_000.0,
        ..IncomeBuckets::default()
    };
    d
}

fn input(extra: Value) -> ReturnInput {
    let base = json!({
        "member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27",
        "pan": PAN, "name": "Test Person", "dob": "1990-01-01",
        "address": {
            "line1": "1 Example Road", "line2": "Example Area", "city": "Test City",
            "state_code": "27", "email": EMAIL, "mobile": MOBILE,
        },
        "salary": [{
            "employer_name": "Acme Technologies", "employer_tan": TAN,
            "employer_address": "Acme Park, Test City", "gross_salary": 2_000_000.0,
            "exemptions_10": 50_000.0, "standard_deduction": 75_000.0,
            "professional_tax": 2_500.0,
        }],
        "other_income": {"savings_interest": 10_000.0, "dividends": 5_000.0},
        "verification": {"name": "Test Person", "father_name": "Test Father", "capacity": "S"},
    });
    return_input(merged(base, &[extra]))
}

fn try_build_on(
    inp: &ReturnInput,
    draft: &ReturnDraft,
    generated_on: Date,
) -> Result<Value, ItrError> {
    get_builder("ITR-2", "2026-27")
        .unwrap()
        .build(draft, inp, generated_on)
}

fn build_with(inp: &ReturnInput, draft: &ReturnDraft) -> Value {
    try_build_on(inp, draft, GENERATED_ON).unwrap()
}

/// `_build()`: the default input and draft.
fn build() -> Value {
    build_with(&input(json!({})), &draft())
}

/// `_build(draft=...)`.
fn build_draft(draft: &ReturnDraft) -> Value {
    build_with(&input(json!({})), draft)
}

fn body(doc: &Value) -> &Value {
    &doc["ITR"]["ITR2"]
}

fn keys(v: &Value) -> Vec<&str> {
    v.as_object().unwrap().keys().map(String::as_str).collect()
}

// ── registry ──────────────────────────────────────────────────────────────────

// Ports test_registry_resolves_itr2_ay2026.
#[test]
fn registry_resolves_itr2_ay2026() {
    let builder = get_builder("ITR-2", "2026-27").unwrap();
    assert_eq!(builder.form(), "ITR-2");
    assert_eq!(builder.ay_label(), "2026-27");
}

// Ports test_unknown_form_raises.
#[test]
fn unknown_form_raises() {
    assert!(get_builder("ITR-9", "2026-27").is_err());
}

// ── document shape ────────────────────────────────────────────────────────────

// Ports test_document_is_schema_valid.
#[test]
fn document_is_schema_valid() {
    let doc = build();
    assert_eq!(keys(&doc), ["ITR"]);
    assert_eq!(keys(&doc["ITR"]), ["ITR2"]);
    assert_schema_valid(&doc, "ITR-2");
}

// Ports test_form_constants_are_the_literal_schema_values.
#[test]
fn form_constants_are_the_literal_schema_values() {
    let doc = build();
    let f = &body(&doc)["Form_ITR2"];
    assert_eq!(f["FormName"], "ITR-2");
    assert_eq!(f["AssessmentYear"], "2026");
    assert_eq!(f["SchemaVer"], "Ver1.0");
    assert_eq!(f["FormVer"], "Ver1.0");
}

// Ports test_creation_info_is_pattern_valid_and_dated_after_ay_open.
#[test]
fn creation_info_is_pattern_valid_and_dated_after_ay_open() {
    let doc = try_build_on(&input(json!({})), &draft(), date(2026, 2, 1)).unwrap();
    let ci = &body(&doc)["CreationInfo"];
    assert_eq!(ci["SWCreatedBy"], "SW00000000");
    // A date before 2026-04-01 is clamped forward to the AY's opening date.
    assert!(ci["JSONCreationDate"].as_str().unwrap() >= "2026-04-01");
}

// Ports test_personal_info_carries_identity.
#[test]
fn personal_info_carries_identity() {
    let doc = build();
    let pi = &body(&doc)["PartA_GEN1"]["PersonalInfo"];
    assert_eq!(pi["PAN"], PAN);
    assert_eq!(pi["AssesseeName"]["SurNameOrOrgName"], "Test Person");
    assert_eq!(pi["Address"]["StateCode"], "27");
    assert_eq!(pi["Address"]["EmailAddress"], EMAIL);
}

// Ports test_filing_status_defaults_to_new_regime.
#[test]
fn filing_status_defaults_to_new_regime() {
    let doc = build();
    let fs = &body(&doc)["PartA_GEN1"]["FilingStatus"];
    assert_eq!(fs["OptOutNewTaxRegime"], "N");
    assert_eq!(fs["ResidentialStatus"], "RES");
}

// Ports test_verification_declaration_has_name_and_pan.
#[test]
fn verification_declaration_has_name_and_pan() {
    let doc = build();
    let decl = &body(&doc)["Verification"]["Declaration"];
    assert_eq!(decl["AssesseeVerName"], "Test Person");
    assert_eq!(decl["FatherName"], "Test Father");
    assert_eq!(decl["AssesseeVerPAN"], PAN);
}

// ── Schedule S ────────────────────────────────────────────────────────────────

// Ports test_schedule_s_is_itemised_not_totals_only.
#[test]
fn schedule_s_is_itemised_not_totals_only() {
    let doc = build();
    let s = &body(&doc)["ScheduleS"];
    assert_eq!(s["Salaries"].as_array().unwrap().len(), 1);
    let row = &s["Salaries"][0];
    assert_eq!(row["NameOfEmployer"], "Acme Technologies");
    assert_eq!(num(&row["Salarys"]["GrossSalary"]), 2_000_000.0);
    assert_eq!(num(&s["TotalGrossSalary"]), 2_000_000.0);
    assert_eq!(num(&s["AllwncExtentExemptUs10"]), 50_000.0);
    assert_eq!(num(&s["NetSalary"]), 1_950_000.0);
    assert_eq!(num(&s["DeductionUnderSection16ia"]), 75_000.0);
    assert_eq!(num(&s["ProfessionalTaxUs16iii"]), 0.0);
    assert_eq!(num(&s["TotIncUnderHeadSalaries"]), 1_875_000.0);
}

// Ports test_no_salary_omits_schedule_s_but_stays_valid.
#[test]
fn no_salary_omits_schedule_s_but_stays_valid() {
    let doc = build_with(&input(json!({"salary": []})), &draft());
    assert!(body(&doc).get("ScheduleS").is_none());
    assert_schema_valid(&doc, "ITR-2");
}

// ── Schedule OS ───────────────────────────────────────────────────────────────

// Ports test_schedule_os_carries_interest_and_dividends.
#[test]
fn schedule_os_carries_interest_and_dividends() {
    let doc = build();
    let os_sched = &body(&doc)["ScheduleOS"];
    let other = &os_sched["IncOthThanOwnRaceHorse"];
    assert_eq!(num(&other["IntrstFrmSavingBank"]), 10_000.0);
    assert_eq!(num(&other["DividendGross"]), 5_000.0);
    assert_eq!(num(&other["BalanceNoRaceHorse"]), 15_000.0);
    assert_eq!(num(&os_sched["IncChargeable"]), 15_000.0);
}

// ── capital gains, 112A, SI, Part B, CFL ──────────────────────────────────────

/// `_rich_draft()`: salary, interest, dividends, Rs 1L of s.111A gain and one s.112A sale.
fn rich_draft() -> (ReturnDraft, ItrTaxComputation) {
    let lots = [Schedule112ALot {
        isin: "INE002A01018".into(),
        name: "Test Equity Shares".into(),
        units: 100.0,
        buy_date: date(2023, 1, 10),
        cost_per_unit: 1500.0,
        sale_price_per_unit: 2000.0,
        fmv_31jan2018_per_unit: 0.0,
        transfer_expenses: 0.0,
    }];
    let schedule = build_schedule_112a(&lots); // balance = 100 x (2000 - 1500) = 50,000
    #[allow(clippy::cast_precision_loss)] // whole rupees
    let balance = schedule.balance as f64;
    let buckets = IncomeBuckets {
        salary: 1_872_500.0,
        other_interest: 10_000.0,
        dividends: 5_000.0,
        stcg_111a: 100_000.0,
        ltcg_112a: balance,
        ..IncomeBuckets::default()
    };
    let tax = new_tax(&buckets, TaxOptions::default());
    let mut d = draft();
    d.salary_taxable = 1_872_500.0;
    d.buckets = buckets;
    set_gross(
        &mut d,
        [
            (Bucket::Stcg111a, 100_000.0),
            (Bucket::StcgSlab, 0.0),
            (Bucket::Ltcg112a, balance),
            (Bucket::LtcgOther, 0.0),
        ],
    );
    d.tax = tax;
    d.schedule_112a = schedule;
    (d, tax)
}

// Ports test_schedule_cg_is_itemised_with_stcg_111a_and_ltcg_112a.
#[test]
fn schedule_cg_is_itemised_with_stcg_111a_and_ltcg_112a() {
    let (draft, _) = rich_draft();
    let doc = build_draft(&draft);
    let cg = &body(&doc)["ScheduleCGFor23"];

    let stcg_row = &cg["ShortTermCapGainFor23"]["EquityMFonSTT"][0];
    assert_eq!(stcg_row["MFSectionCode"], "1A");
    assert_eq!(num(&stcg_row["EquityMFonSTTDtls"]["BalanceCG"]), 100_000.0);
    assert_eq!(num(&cg["ShortTermCapGainFor23"]["TotalSTCG"]), 100_000.0);

    let lt = &cg["LongTermCapGain23"];
    assert_eq!(num(&lt["SaleOfEquityShareUs112A"]["BalanceCG"]), 50_000.0);
    assert_eq!(num(&lt["TotalLTCG"]), 50_000.0);
    assert_eq!(num(&cg["SumOfCGIncm"]), 150_000.0);
    assert_eq!(num(&cg["TotScheduleCGFor23"]), 150_000.0);
}

// Ports test_cg_b3a_ties_to_schedule_112a_col14_total.
#[test]
fn cg_b3a_ties_to_schedule_112a_col14_total() {
    let (draft, _) = rich_draft();
    let doc = build_draft(&draft);
    let body = body(&doc);
    let b3a =
        num(&body["ScheduleCGFor23"]["LongTermCapGain23"]["SaleOfEquityShareUs112A"]["BalanceCG"]);
    assert_eq!(b3a, num(&body["Schedule112A"]["Balance112A"]));
    assert_eq!(b3a, num(&body["Schedule112A"]["TotalBalance112A"]));
}

// Ports test_schedule_112a_rows_and_totals_sum.
#[test]
fn schedule_112a_rows_and_totals_sum() {
    let (draft, _) = rich_draft();
    let doc = build_draft(&draft);
    let s = &body(&doc)["Schedule112A"];
    let rows = s["Schedule112ADtls"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["ShareOnOrBefore"], "AE");
    assert_eq!(row["ISINCode"], "INNOTREQUIRD");
    assert_eq!(num(&row["TotSaleValue"]), 200_000.0);
    assert_eq!(num(&row["Balance"]), 50_000.0);
    assert_eq!(
        num(&s["Balance112A"]),
        rows.iter().map(|r| num(&r["Balance"])).sum::<f64>()
    );
}

// Ports test_schedule_si_carries_special_rate_income.
#[test]
fn schedule_si_carries_special_rate_income() {
    let (draft, _) = rich_draft();
    let doc = build_draft(&draft);
    let si = &body(&doc)["ScheduleSI"];
    let one_a = si["SplCodeRateTax"]
        .as_array()
        .unwrap()
        .iter()
        .rfind(|l| l["SecCode"] == "1A")
        .unwrap();
    assert_eq!(num(&one_a["SplRateInc"]), 100_000.0);
    assert_eq!(num(&one_a["SplRateIncTax"]), 20_000.0);
    assert_eq!(num(&si["TotSplRateInc"]), 100_000.0);
    assert_eq!(num(&si["TotSplRateIncTax"]), 20_000.0);
}

// Ports test_part_b_ti_carries_gross_gains_and_ties_to_net.
#[test]
fn part_b_ti_carries_gross_gains_and_ties_to_net() {
    let (draft, _) = rich_draft();
    let doc = build_draft(&draft);
    let ti = &body(&doc)["PartB-TI"];
    assert_eq!(num(&ti["CapGain"]["TotalCapGains"]), 150_000.0); // gross, before set-off
    assert_eq!(num(&ti["CurrentYearLoss"]), 0.0);
    assert_eq!(
        num(&ti["GrossTotalIncome"]),
        1_872_500.0 + 15_000.0 + 150_000.0
    );
    assert_eq!(num(&ti["TotalIncome"]), num(&ti["GrossTotalIncome"]));
    // 112A below the 1.25L exemption.
    assert_eq!(num(&ti["IncChargeTaxSplRate111A112"]), 100_000.0);
}

// Ports test_part_b_tti_recomputes_to_the_same_total_as_tax_compute.
#[test]
fn part_b_tti_recomputes_to_the_same_total_as_tax_compute() {
    let (draft, tax) = rich_draft();
    let doc = build_draft(&draft);
    let tti = &body(&doc)["PartB_TTI"];
    let ctl = &tti["ComputationOfTaxLiability"];
    assert_eq!(num(&ctl["NetTaxLiability"]), py_round(tax.total_tax_inr));
    assert_eq!(
        num(&ctl["TaxPayableOnTI"]["TaxPayableOnTotInc"]),
        py_round(tax.normal_tax_inr)
            + py_round(tax.stcg_111a_tax_inr + tax.ltcg_112a_tax_inr + tax.ltcg_other_tax_inr)
    );
    assert_eq!(tti["AssetOutIndiaFlag"], "NO");
}

// Ports test_part_b_ti_does_not_deduct_a_capital_loss_again.
#[test]
fn part_b_ti_does_not_deduct_a_capital_loss_again() {
    // Schedule CG already nets it; CurrentYearLoss is for house-property/OS losses.
    let (mut draft, _) = rich_draft();
    draft.setoff.applied.stcl_on_stcg = 30_000.0;
    let doc = build_draft(&draft);
    let ti = &body(&doc)["PartB-TI"];
    assert_eq!(num(&ti["CurrentYearLoss"]), 0.0);
    assert_eq!(num(&ti["BalanceAfterSetoffLosses"]), num(&ti["TotalTI"]));
    assert_eq!(
        num(&ti["GrossTotalIncome"]),
        num(&ti["BalanceAfterSetoffLosses"])
    );
}

// Ports test_schedule_cfl_reports_carried_forward_losses.
#[test]
fn schedule_cfl_reports_carried_forward_losses() {
    let (mut draft, _) = rich_draft();
    draft.carryforward = CarryForward {
        brought_forward: vec![BroughtForward {
            loss_type: LossType::Stcl,
            ay_label: "2025-26".into(),
            amount: 5_000.0,
            remaining: 5_000.0,
            filing_date: "2025-07-31".into(),
            from_file: false,
        }],
        created_stcl: 20_000.0,
        created_ltcl: 7_000.0,
    };
    let doc = build_draft(&draft);
    let cfl = &body(&doc)["ScheduleCFL"];
    // Carried forward = opening pool (5,000) - set off (0) + created (20,000).
    let total = &cfl["TotalLossCFSummary"]["LossSummaryDetail"];
    assert_eq!(num(&total["TotalSTCGPTILossCF"]), 25_000.0);
    assert_eq!(num(&total["TotalLTCGPTILossCF"]), 7_000.0);
    assert_eq!(
        num(&cfl["TotalOfBFLossesEarlierYrs"]["LossSummaryDetail"]["TotalSTCGPTILossCF"]),
        5_000.0
    );
    // The prior-year STCL is placed under its own block, with its filing date.
    let blk = &cfl["LossCFFromPrevYrToAY"]["CarryFwdLossDetail"];
    assert_eq!(num(&blk["TotalSTCGPTILossCF"]), 5_000.0);
    assert_eq!(blk["DateOfFiling"], "2025-07-31");
}

// Ports test_schedule_bfla_records_brought_forward_setoff.
#[test]
fn schedule_bfla_records_brought_forward_setoff() {
    let (mut draft, _) = rich_draft();
    draft.setoff.current_year = PerBucket::default();
    draft.setoff.current_year[Bucket::Stcg111a] = 120_000.0;
    draft.setoff.current_year[Bucket::Ltcg112a] = 50_000.0;
    draft.setoff.applied.cf_stcl_used = 20_000.0;
    let doc = build_draft(&draft);
    let bfla = &body(&doc)["ScheduleBFLA"];
    let stcg = &bfla["STCG20Per"]["IncBFLA"];
    assert_eq!(num(&stcg["IncOfCurYrUndHeadFromCYLA"]), 120_000.0);
    assert_eq!(num(&stcg["BFlossPrevYrUndSameHeadSetoff"]), 20_000.0);
    assert_eq!(num(&stcg["IncOfCurYrAfterSetOffBFLosses"]), 100_000.0);
    assert_eq!(num(&bfla["TotalBFLossSetOff"]["TotBFLossSetoff"]), 20_000.0);
}

// Ports test_full_cg_document_is_schema_valid.
#[test]
fn full_cg_document_is_schema_valid() {
    let (draft, _) = rich_draft();
    assert_schema_valid(&build_draft(&draft), "ITR-2");
}

// ── Schedule FA ───────────────────────────────────────────────────────────────

// Ports test_foreign_assets_populate_schedule_fa_and_the_flag.
#[test]
fn foreign_assets_populate_schedule_fa_and_the_flag() {
    let (mut draft, _) = rich_draft();
    let mut row = ForeignAssetRow::new("UNITED STATES OF AMERICA", "Acme Inc");
    row.address = "1 Example St".into();
    row.zip_code = "19801".into();
    row.acquire_date = "2023-05-10".into();
    row.initial = 100_000.0;
    row.peak = 150_000.0;
    row.closing = 140_000.0;
    draft.foreign_assets = vec![row];
    let doc = build_draft(&draft);
    let body = body(&doc);
    let row = &body["ScheduleFA"]["DtlsForeignEquityDebtInterest"][0];
    assert_eq!(row["CountryCodeExcludingIndia"], "2");
    assert_eq!(num(&row["ClosingBalance"]), 140_000.0);
    assert_eq!(body["PartB_TTI"]["AssetOutIndiaFlag"], "YES");
    assert_schema_valid(&doc, "ITR-2");
}

#[test]
fn a_foreign_account_is_table_a2_beside_a3() {
    let (mut draft, _) = rich_draft();
    draft.foreign_accounts = vec![ForeignAccountRow {
        country: "UNITED STATES OF AMERICA".into(),
        institution: "Sample Brokerage".into(),
        address: "1 Example St".into(),
        zip_code: "19801-1234".into(),
        account_number: "TEST-1".into(),
        status: "OWNER".into(),
        opened: "2021-02-01".into(),
        peak: 229_680.4,
        closing: 200_970.0,
        gross_paid: 0.0,
        nature: "N".into(),
    }];
    let alone = build_draft(&draft);
    assert!(
        body(&alone)["ScheduleFA"]
            .get("DtlsForeignEquityDebtInterest")
            .is_none()
    );
    assert_eq!(body(&alone)["PartB_TTI"]["AssetOutIndiaFlag"], "YES");
    assert_schema_valid(&alone, "ITR-2");
    let mut row = ForeignAssetRow::new("UNITED STATES OF AMERICA", "Example Corp");
    row.acquire_date = "2025-03-15".into();
    draft.foreign_assets = vec![row];
    let doc = build_draft(&draft);
    let fa = body(&doc)["ScheduleFA"].as_object().unwrap();
    let tables: Vec<&str> = fa.keys().map(String::as_str).collect();
    assert_eq!(
        tables,
        ["DtlsForeignCustodialAcc", "DtlsForeignEquityDebtInterest"]
    );
    let a2 = &fa["DtlsForeignCustodialAcc"][0];
    assert_eq!(a2["ZipCode"], "19801");
    assert_eq!(a2["PeakBalanceDuringPeriod"], 229_680);
    assert_eq!(a2["NatureOfAmount"], "N");
    assert_schema_valid(&doc, "ITR-2");

    // Read back from the return once filed.
    let filed = parse_filed_return(doc.to_string().as_bytes()).unwrap();
    let account = &filed.identity["foreign_accounts"][0];
    assert_eq!(account["account_number"], "TEST-1");
    assert_eq!(account["opened"], "2021-02-01");
    assert_eq!(account["status"], "OWNER");
}

// Ports test_no_foreign_assets_omits_schedule_fa_and_clears_the_flag.
#[test]
fn no_foreign_assets_omits_schedule_fa_and_clears_the_flag() {
    let doc = build();
    let body = body(&doc);
    assert!(body.get("ScheduleFA").is_none());
    assert_eq!(body["PartB_TTI"]["AssetOutIndiaFlag"], "NO");
    assert_schema_valid(&doc, "ITR-2");
}

// ── Schedule FSI / TR1 ────────────────────────────────────────────────────────

// Ports test_foreign_income_populates_fsi_tr1_and_the_credit.
#[test]
fn foreign_income_populates_fsi_tr1_and_the_credit() {
    let buckets = IncomeBuckets {
        salary: 1_872_500.0,
        other_interest: 10_000.0,
        dividends: 5_000.0,
        stcg_111a: 100_000.0,
        ltcg_112a: 50_000.0,
        ..IncomeBuckets::default()
    };
    let tax = new_tax(
        &buckets,
        TaxOptions {
            ftc_inr: 15_000.0,
            ..TaxOptions::default()
        },
    );
    let (mut draft, _) = rich_draft();
    draft.tax = tax;
    let row: ForeignIncomeRow = serde_json::from_value(json!({
        "country": "UNITED STATES OF AMERICA", "tin": "TEST-TIN-0001",
        "dividends": 100_000.0, "tax_paid_abroad": 15_000.0,
        "tax_payable_inr": 30_000.0, "relief_section": "90",
    }))
    .unwrap();
    draft.foreign_income = vec![row];
    let doc = build_draft(&draft);
    let body = body(&doc);

    let row = &body["ScheduleFSI"]["ScheduleFSIDtls"][0];
    assert_eq!(row["CountryName"], "UNITED STATES OF AMERICA");
    assert_eq!(row["CountryCodeExcludingIndia"], "2");
    assert_py_eq(
        &row["IncOthSrc"],
        &json!({
            "IncFrmOutsideInd": 100_000, "TaxPaidOutsideInd": 15_000,
            "TaxPayableinInd": 30_000, "TaxReliefinInd": 15_000,
        }),
    );

    let tr1 = &body["ScheduleTR1"];
    assert_eq!(num(&tr1["TotalTaxPaidOutsideIndia"]), 15_000.0);
    assert_eq!(num(&tr1["TotalTaxReliefOutsideIndia"]), 15_000.0);
    assert_eq!(num(&tr1["TaxReliefOutsideIndiaDTAA"]), 15_000.0);
    assert_eq!(num(&tr1["TaxReliefOutsideIndiaNotDTAA"]), 0.0);

    let ctl = &body["PartB_TTI"]["ComputationOfTaxLiability"];
    assert_py_eq(
        &ctl["TaxRelief"],
        &json!({"Section89": 0, "Section90": 15_000, "Section91": 0, "TotTaxRelief": 15_000}),
    );
    assert_schema_valid(&doc, "ITR-2");
}

// Ports test_no_foreign_income_omits_fsi_tr1_and_the_relief_cell.
#[test]
fn no_foreign_income_omits_fsi_tr1_and_the_relief_cell() {
    let doc = build();
    let body = body(&doc);
    assert!(body.get("ScheduleFSI").is_none());
    assert!(body.get("ScheduleTR1").is_none());
    assert!(
        body["PartB_TTI"]["ComputationOfTaxLiability"]
            .get("TaxRelief")
            .is_none()
    );
    assert_schema_valid(&doc, "ITR-2");
}

// ── Schedule VIA — Chapter VI-A (old regime only) ─────────────────────────────

/// `_via_draft()`: an old-regime tax that applied `deduction`.
fn via_draft(deduction: f64) -> ReturnDraft {
    let mut d = blank_draft();
    d.buckets = IncomeBuckets {
        salary: 1_000_000.0,
        other_interest: 10_000.0,
        dividends: 5_000.0,
        ..IncomeBuckets::default()
    };
    d.tax = ItrTaxComputation {
        chapter_via_inr: deduction,
        regime: Regime::Old,
        ..d.tax
    };
    d
}

/// `_via_input()`: one Form 16 claiming `sections`, or 80C and 80D when none are given.
fn via_input(sections: Value) -> ReturnInput {
    let sections = if sections.as_object().unwrap().is_empty() {
        json!({"Section80C": 100_000.0, "Section80D": 50_000.0})
    } else {
        sections
    };
    input(json!({"salary": [{
        "gross_salary": 2_000_000.0, "standard_deduction": 75_000.0, "chapter_via": sections,
    }]}))
}

// Ports test_a_new_regime_return_omits_schedule_via.
#[test]
fn a_new_regime_return_omits_schedule_via() {
    let doc = build();
    let body = body(&doc);
    assert!(body.get("ScheduleVIA").is_none());
    assert_eq!(num(&body["PartB-TI"]["DeductionsUnderScheduleVIA"]), 0.0);
    assert_eq!(
        num(&body["PartB-TI"]["TotalIncome"]),
        num(&body["PartB-TI"]["GrossTotalIncome"])
    );
}

// Ports test_old_regime_deductions_reach_schedule_via_and_reduce_total_income.
#[test]
fn old_regime_deductions_reach_schedule_via_and_reduce_total_income() {
    let doc = build_with(&via_input(json!({})), &via_draft(160_000.0));
    assert_schema_valid(&doc, "ITR-2");
    let body = body(&doc);
    let via = &body["ScheduleVIA"];
    assert_eq!(num(&via["UsrDeductUndChapVIA"]["Section80C"]), 100_000.0);
    assert_eq!(num(&via["UsrDeductUndChapVIA"]["Section80D"]), 50_000.0);
    assert_eq!(
        num(&via["UsrDeductUndChapVIA"]["TotalChapVIADeductions"]),
        160_000.0
    );
    assert_eq!(num(&via["DeductUndChapVIA"]["Section80G"]), 0.0);
    assert_eq!(
        num(&via["DeductUndChapVIA"]["TotalChapVIADeductions"]),
        160_000.0
    );

    let ti = &body["PartB-TI"];
    assert_eq!(num(&ti["DeductionsUnderScheduleVIA"]), 160_000.0);
    assert_eq!(
        num(&ti["TotalIncome"]),
        num(&ti["GrossTotalIncome"]) - 160_000.0
    );
    assert_eq!(num(&ti["AggregateIncome"]), num(&ti["TotalIncome"]));
}

// Ports test_an_unknown_chapter_via_section_is_refused.
#[test]
fn an_unknown_chapter_via_section_is_refused() {
    let inp = via_input(json!({"Section80ZZZ": 1_000.0}));
    let err = try_build_on(&inp, &via_draft(1_000.0), GENERATED_ON)
        .unwrap_err()
        .to_string();
    assert!(err.contains("Section80ZZZ"), "{err}");
}

// Ports test_a_claim_beyond_the_income_shows_the_claim_and_the_smaller_allowance.
#[test]
fn a_claim_beyond_the_income_shows_the_claim_and_the_smaller_allowance() {
    let doc = build_with(
        &via_input(json!({"Section80C": 150_000.0})),
        &via_draft(100_000.0),
    );
    let via = &body(&doc)["ScheduleVIA"];
    assert_eq!(num(&via["UsrDeductUndChapVIA"]["Section80C"]), 150_000.0);
    assert_eq!(
        num(&via["DeductUndChapVIA"]["TotalChapVIADeductions"]),
        100_000.0
    );
}

// Ports test_a_tax_figure_using_more_than_the_limits_allow_is_refused.
#[test]
fn a_tax_figure_using_more_than_the_limits_allow_is_refused() {
    let err = try_build_on(
        &via_input(json!({"Section80C": 150_000.0})),
        &via_draft(300_000.0),
        GENERATED_ON,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("allowable"), "{err}");
}

// Ports test_taxable_epf_interest_has_its_own_line.
#[test]
fn taxable_epf_interest_has_its_own_line() {
    let mut d = blank_draft();
    d.buckets = IncomeBuckets {
        other_interest: 30_000.0,
        dividends: 0.0,
        ..IncomeBuckets::default()
    };
    d.provident_fund_interest = 12_345.0;
    let doc = build_draft(&d);
    let other = &body(&doc)["ScheduleOS"]["IncOthThanOwnRaceHorse"];
    assert_eq!(
        (
            num(&other["IntrstSec10XIIFirstProviso"]),
            num(&other["IntrstFrmTermDeposit"]),
            num(&other["InterestGross"])
        ),
        (12_345.0, 7_655.0, 30_000.0)
    );
    assert_schema_valid(&doc, "ITR-2");
}
