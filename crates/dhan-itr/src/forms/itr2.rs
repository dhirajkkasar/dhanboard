//! ITR-2. Ported from `app/engine/itr/builders/itr2_ay2026.py`.
//!
//! Every schedule is overlaid on the skeleton read from the bundled schema, so a schedule
//! with nothing to report is left out rather than filled with zeros where the schema allows.

use dhan_domain::py_max;
use dhan_engine::{Bucket, PerBucket};
use dhan_rules::Regime;
use jiff::civil::Date;
use serde_json::{Map, Value, json};

use super::skeleton::{build_skeleton, update, zero};
use super::{Ctx, at, or, or_na};
use crate::cfl::{BroughtForwardLoss, build_schedule_bfla, build_schedule_cfl};
use crate::error::ItrError;
use crate::foreign::{
    build_foreign_accounts, build_schedule_fa, build_schedule_fsi, build_schedule_tr1,
    calendar_year_window, relief_for,
};
use crate::input::Form16SummaryIn;
use crate::rounding::{round_half_even, rupees};
use crate::salary::salary_parts;
use crate::tax_compute::round_to_ten;
use crate::text::{head, py_zfill};
use crate::{al, deductions, filing, identity, taxes_paid};

const FORM_KEY: &str = "ITR2";

/// Optional schedules this builder fills: they start as a required-only skeleton.
const EXTRA_SCHEDULES: [&str; 7] = [
    "ScheduleS",
    "ScheduleOS",
    "ScheduleCGFor23",
    "Schedule112A",
    "ScheduleSI",
    "ScheduleVIA",
    "ScheduleCFL",
];

/// Whole rupees per bucket, in the order the form lists them.
#[derive(Clone, Copy, Debug, Default)]
struct Rupees {
    stcg_111a: i64,
    stcg_slab: i64,
    ltcg_112a: i64,
    ltcg_other: i64,
}

impl Rupees {
    fn of(p: &PerBucket) -> Rupees {
        Rupees {
            stcg_111a: rupees(p[Bucket::Stcg111a]),
            stcg_slab: rupees(p[Bucket::StcgSlab]),
            ltcg_112a: rupees(p[Bucket::Ltcg112a]),
            ltcg_other: rupees(p[Bucket::LtcgOther]),
        }
    }

    fn ltcg(self) -> i64 {
        self.ltcg_112a + self.ltcg_other
    }

    fn total(self) -> i64 {
        self.stcg_111a + self.stcg_slab + self.ltcg()
    }

    #[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
    fn per_bucket(self) -> PerBucket {
        PerBucket([
            self.stcg_111a as f64,
            self.stcg_slab as f64,
            self.ltcg_112a as f64,
            self.ltcg_other as f64,
        ])
    }
}

pub(super) fn build(ctx: &Ctx<'_>, generated_on: Date) -> Result<Value, ItrError> {
    let mut doc = build_skeleton(ctx.schema, FORM_KEY, &EXTRA_SCHEDULES);
    let body = doc["ITR"][FORM_KEY]
        .as_object_mut()
        .ok_or_else(|| ItrError::Refused("The bundled ITR-2 schema has no ITR2 form".into()))?;

    body.insert("CreationInfo".into(), ctx.year.creation_info(generated_on));
    body.insert("Form_ITR2".into(), ctx.year.form_node());
    part_a(ctx, body)?;
    schedule_s(ctx, body);
    schedule_os(ctx, body);
    schedule_cg(ctx, body);
    schedule_112a(ctx, body);
    schedule_cyla(ctx, body);
    schedule_si(ctx, body);
    schedule_via(ctx, body)?;
    part_b_ti(ctx, body);
    part_b_tti(ctx, body);
    schedule_cfl(ctx, body);
    schedule_bfla(ctx, body);
    schedule_fa(ctx, body)?;
    schedule_fsi(ctx, body)?;
    if ctx.draft.needs_assets_liabilities
        && let Some(al) = &ctx.inp.assets_liabilities
    {
        body.insert("ScheduleAL".into(), al::schedule(al).into());
    }
    verification(ctx, body);
    Ok(doc)
}

// ── Part A: identity and filing status ──────────────────────────────────────

fn part_a(ctx: &Ctx<'_>, body: &mut Map<String, Value>) -> Result<(), ItrError> {
    let inp = ctx.inp;
    let gen1 = at(body, "PartA_GEN1");
    let personal = at(gen1, "PersonalInfo");
    ctx.personal_info(personal)?;
    personal.insert("Status".into(), if inp.is_huf() { "H" } else { "I" }.into());

    let status = at(gen1, "FilingStatus");
    update(status, filing::cells(inp));
    status.insert("SeventhProvisio139".into(), "N".into());
    status.insert(
        "ResidentialStatus".into(),
        inp.residential_status.as_str().into(),
    );
    // Optional in the schema, but the utility does not confirm Part A without it.
    let condition = identity::residence_condition(inp);
    if !condition.is_empty() {
        status.insert("ConditionsResStatus".into(), condition.into());
    }
    let flag = |yes: bool| if yes { "Y" } else { "N" };
    status.insert(
        "CompDirectorPrvYrFlg".into(),
        flag(inp.company_director).into(),
    );
    status.insert(
        "HeldUnlistedEqShrPrYrFlg".into(),
        flag(inp.unlisted_shares).into(),
    );
    for key in [
        "FiiFpiFlag",
        "AsseseeRepFlg",
        "PortugeseCC5A",
        "BenefitUs115HFlg",
    ] {
        status.insert(key.into(), "N".into());
    }
    status.insert("ItrFilingDueDate".into(), ctx.year.filing_due_date.into());
    Ok(())
}

// ── Schedule S: salary ──────────────────────────────────────────────────────

fn schedule_s(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let inp = ctx.inp;
    if inp.salary.is_empty() {
        // Salaries needs at least one row, so the optional schedule is left out.
        body.shift_remove("ScheduleS");
        return;
    }
    let item_node = ctx.def("ScheduleS")["properties"]["Salaries"]["items"].clone();
    let rows: Vec<Value> = inp
        .salary
        .iter()
        .zip(deductions::employer_nps(inp))
        .map(|(f, nps)| salary_row(ctx, &item_node, f, nps))
        .collect();

    let pay = salary_parts(inp, ctx.regime(), ctx.rules);
    let schedule = at(body, "ScheduleS");
    schedule.insert("Salaries".into(), rows.into());
    for (key, value) in [
        ("TotalGrossSalary", pay.gross),
        ("AllwncExtentExemptUs10", pay.exempt),
        ("NetSalary", pay.gross - pay.exempt),
        ("DeductionUnderSection16ia", pay.standard),
        ("ProfessionalTaxUs16iii", pay.professional),
        ("DeductionUS16", pay.standard + pay.professional),
        (
            "TotIncUnderHeadSalaries",
            pay.gross - pay.exempt - pay.standard - pay.professional,
        ),
    ] {
        schedule.insert(key.into(), value.into());
    }
}

/// One row of Schedule S, from one Form 16.
fn salary_row(ctx: &Ctx<'_>, item_node: &Value, f: &Form16SummaryIn, nps: i64) -> Value {
    let mut row = object(zero(ctx.schema, item_node));
    row.insert("NameOfEmployer".into(), or_na(&f.employer_name).into());
    row.insert("NatureOfEmployment".into(), "OTH".into());
    if !f.employer_tan.is_empty() {
        row.insert("TANofEmployer".into(), f.employer_tan.clone().into());
    }
    let mut address = object(row.get("AddressDetail").cloned().unwrap_or_default());
    address.insert(
        "AddrDetail".into(),
        head(or_na(&f.employer_address), 200).into(),
    );
    address.insert(
        "CityOrTownOrDistrict".into(),
        head(or_na(&f.employer_city), 50).into(),
    );
    let state = if f.employer_state_code.is_empty() {
        "99".into()
    } else {
        py_zfill(&f.employer_state_code, 2)
    };
    address.insert("StateCode".into(), state.into());
    if let Some(pin) = f.employer_pin.filter(|p| *p != 0) {
        address.insert("PinCode".into(), pin.into());
    }
    row.insert("AddressDetail".into(), address.into());

    let gross = round_half_even(f.gross_salary);
    let perquisites = round_half_even(f.perquisites);
    let profits = round_half_even(f.profits_in_lieu);
    // GrossSalary is the total of s.17(1) salary, perquisites and profits in lieu.
    let salary = 0.max(gross - perquisites - profits);
    let mut pay = object(row.get("Salarys").cloned().unwrap_or_default());
    for (key, value) in [
        ("GrossSalary", gross),
        ("Salary", salary),
        ("ValueOfPerquisites", perquisites),
        ("ProfitsinLieuOfSalary", profits),
        ("IncomeNotified89A", 0),
        ("IncomeNotifiedOther89A", 0),
    ] {
        pay.insert(key.into(), value.into());
    }
    // Form 16 states only totals, so each is described by the section it comes from.
    let mut left = salary;
    let mut split = Vec::new();
    if let Some(basic) = f.basic_salary {
        // The utility limits the employer's NPS by these lines.
        for (code, part) in [("1", rupees(basic)), ("8", nps)] {
            let part = part.min(left);
            if part != 0 {
                split.push(json!({"NatureDesc": code, "OthAmount": part}));
                left -= part;
            }
        }
    }
    for (cell, nature, text) in [
        ("Salary", "NatureOfSalary", "Salary as per section 17(1)"),
        (
            "ValueOfPerquisites",
            "NatureOfPerquisites",
            "Perquisites as per Form 12BA",
        ),
        (
            "ProfitsinLieuOfSalary",
            "NatureOfProfitInLieuOfSalary",
            "Profits in lieu as per Form 12BA",
        ),
    ] {
        let (mut lines, amount) = if cell == "Salary" {
            (std::mem::take(&mut split), left)
        } else {
            (Vec::new(), pay[cell].as_i64().unwrap_or(0))
        };
        if amount != 0 {
            lines.push(json!({"NatureDesc": "OTH", "OthNatOfInc": text, "OthAmount": amount}));
        }
        if !lines.is_empty() {
            pay.insert(nature.into(), json!({"OthersIncDtls": lines}));
        }
    }
    row.insert("Salarys".into(), pay.into());
    Value::Object(row)
}

// ── Schedule OS: other income ───────────────────────────────────────────────

fn schedule_os(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let draft = ctx.draft;
    let b = &draft.buckets;
    let oi = &ctx.inp.other_income;
    let total_interest = b.other_interest;
    // Foreign dividends are taxed alike and reported here too; Schedule FSI splits them by
    // country.
    let dividends = b.dividends + b.foreign_dividends;
    // Interest the user did not itemise (deposits in the portfolio) is from term deposits.
    let fd_interest = py_max(
        0.0,
        total_interest
            - oi.savings_interest
            - oi.interest_on_it_refund
            - oi.other_interest
            - draft.provident_fund_interest
            - draft.bond_interest,
    );

    let os = at(body, "ScheduleOS");
    if !os.contains_key("IncOthThanOwnRaceHorse") {
        let node = &ctx.def("ScheduleOS")["properties"]["IncOthThanOwnRaceHorse"];
        os.insert("IncOthThanOwnRaceHorse".into(), zero(ctx.schema, node));
    }
    let other = at(os, "IncOthThanOwnRaceHorse");
    for (key, value) in [
        ("IntrstFrmSavingBank", oi.savings_interest),
        ("IntrstFrmTermDeposit", fd_interest),
        ("IntrstFrmIncmTaxRefund", oi.interest_on_it_refund),
        ("IntrstFrmOthers", oi.other_interest + draft.bond_interest),
        // EPF is a recognised fund: s.10(12), first proviso.
        ("IntrstSec10XIIFirstProviso", draft.provident_fund_interest),
        ("InterestGross", total_interest),
        ("DividendGross", dividends),
    ] {
        other.insert(key.into(), rupees(value).into());
    }
    if !draft.dividend_periods.is_empty() {
        os.insert(
            "DividendIncUs115BBDA".into(),
            json!({"DateRange": draft.dividend_periods}),
        );
    }
    let balance = rupees(total_interest + dividends);
    let other = at(os, "IncOthThanOwnRaceHorse");
    other.insert("DividendOthThan22e".into(), rupees(dividends).into());
    other.insert("GrossIncChrgblTaxAtAppRate".into(), balance.into());
    other.insert("BalanceNoRaceHorse".into(), balance.into());
    os.insert("TotOthSrcNoRaceHorse".into(), balance.into());
    os.insert("IncChargeable".into(), balance.into());
}

/// Interest and dividends, as the heads of income carry them.
fn other_sources(ctx: &Ctx<'_>) -> i64 {
    let b = &ctx.draft.buckets;
    rupees(b.other_interest) + rupees(b.dividends + b.foreign_dividends)
}

// ── Schedule CG ─────────────────────────────────────────────────────────────

/// Net gain per bucket, gains less losses of the same bucket. The s.112A figure ties to
/// Schedule 112A (rule 134).
fn cg_net(ctx: &Ctx<'_>) -> Rupees {
    let draft = ctx.draft;
    let mut out = Rupees::of(&draft.gross.net);
    if !draft.schedule_112a.rows.is_empty() {
        out.ltcg_112a = draft.schedule_112a.balance;
    }
    out
}

/// `(consideration, cost, consideration from foreign shares)` behind a net gain.
fn cg_sale(ctx: &Ctx<'_>, bucket: Bucket, net: i64) -> (i64, i64, i64) {
    let (sale, foreign) = ctx.draft.gross.sales[bucket as usize];
    let sale = rupees(sale).max(net).max(0);
    (sale, sale - net, rupees(foreign))
}

/// Gains after this year's own losses, before those brought forward.
fn after_current_losses(ctx: &Ctx<'_>) -> Rupees {
    Rupees::of(&ctx.draft.setoff.current_year)
}

/// What is left to tax at special rates after every set-off: (s.111A, s.112A, other LTCG).
fn special_rate_income(ctx: &Ctx<'_>) -> (i64, i64, i64) {
    let tax = &ctx.draft.tax;
    (
        rupees(tax.stcg_111a_taxable),
        rupees(tax.ltcg_112a_taxable),
        rupees(tax.ltcg_other_taxable),
    )
}

fn deduct_sec48(cost: i64) -> Value {
    json!({"AquisitCost": cost, "ImproveCost": 0, "ExpOnTrans": 0, "TotalDedn": cost})
}

fn schedule_cg(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let net = cg_net(ctx);
    let schedule = at(body, "ScheduleCGFor23");

    let stcg = at(schedule, "ShortTermCapGainFor23");
    // s.111A: listed equity and equity funds ("1A" in the schema's notes).
    let (sale, cost, _) = cg_sale(ctx, Bucket::Stcg111a, net.stcg_111a);
    if sale != 0 || cost != 0 {
        stcg.insert(
            "EquityMFonSTT".into(),
            json!([{
                "MFSectionCode": "1A",
                "EquityMFonSTTDtls": {
                    "FullConsideration": sale,
                    "DeductSec48": deduct_sec48(cost),
                    "BalanceCG": net.stcg_111a,
                    "LossSec94of7Or94of8": 0,
                    "CapgainonAssets": net.stcg_111a,
                },
            }]),
        );
    }
    if let Some(mut row) = other_asset_row(ctx, Bucket::StcgSlab, net.stcg_slab) {
        row.insert("LossSec94of7Or94of8".into(), 0.into());
        stcg.insert("SaleOnOtherAssets".into(), row.into());
    }
    stcg.insert("TotalSTCG".into(), (net.stcg_111a + net.stcg_slab).into());

    let ltcg = at(schedule, "LongTermCapGain23");
    if net.ltcg_112a != 0 {
        ltcg.insert(
            "SaleOfEquityShareUs112A".into(),
            json!({"BalanceCG": net.ltcg_112a, "DeductionUs54F": 0, "CapgainonAssets": net.ltcg_112a}),
        );
    }
    if let Some(mut row) = other_asset_row(ctx, Bucket::LtcgOther, net.ltcg_other) {
        row.insert("DeductionUs54F".into(), 0.into());
        ltcg.insert("SaleofAssetNADtls".into(), json!({"SaleofAssetNA": row}));
    }
    ltcg.insert("TotalLTCG".into(), net.ltcg().into());

    let after = after_current_losses(ctx);
    schedule.insert("SumOfCGIncm".into(), after.total().into());
    schedule.insert("TotScheduleCGFor23".into(), after.total().into());
    current_year_losses(ctx, at(schedule, "CurrYrLosses"), after);
    // Table F: when what is left after losses arose.
    let table = at(schedule, "AccruOrRecOfCG");
    for (cell, key) in [
        ("ShortTermUnder20Per", "stcg_111a"),
        ("ShortTermUnderAppRate", "stcg_slab"),
        ("LongTermUnder12_5Per", "ltcg"),
    ] {
        let range = at(at(table, cell), "DateRange");
        if let Some(Some(periods)) = ctx.draft.gain_periods.get(key) {
            for (period, amount) in periods {
                range.insert((*period).into(), (*amount).into());
            }
        }
    }
}

/// A sale of assets with no section of their own. Foreign shares are not quoted on an Indian
/// exchange, so they go in the cells for unquoted shares, at the price received.
fn other_asset_row(ctx: &Ctx<'_>, bucket: Bucket, net: i64) -> Option<Map<String, Value>> {
    let (sale, cost, foreign) = cg_sale(ctx, bucket, net);
    if sale == 0 && cost == 0 {
        return None;
    }
    let foreign = foreign.min(sale);
    let mut row = Map::new();
    for (key, value) in [
        ("FullValueConsdRecvUnqshr", foreign.into()),
        ("FairMrktValueUnqshr", foreign.into()),
        ("FullValueConsdSec50CA", foreign.into()),
        ("FullValueConsdOthUnqshr", (sale - foreign).into()),
        ("FullConsideration", sale.into()),
        ("DeductSec48", deduct_sec48(cost)),
        ("BalanceCG", net.into()),
        ("CapgainonAssets", net.into()),
    ] {
        row.insert(key.into(), value);
    }
    Some(row)
}

fn loss_row(stcl_20: f64, stcl_app: f64, ltcl: f64) -> Value {
    json!({
        "StclSetoff20Per": rupees(stcl_20),
        "StclSetoff30Per": 0,
        "StclSetoffAppRate": rupees(stcl_app),
        "StclSetoffDTAARate": 0,
        "LtclSetOff12_5Per": rupees(ltcl),
        "LtclSetOffDTAARate": 0,
    })
}

/// Table E: which class of loss was set off against which class of gain.
fn current_year_losses(ctx: &Ctx<'_>, curr: &mut Map<String, Value>, after: Rupees) {
    let applied = &ctx.draft.setoff.applied;
    let c20 = &applied.cross_from_111a;
    let capp = &applied.cross_from_slab;
    let ltcl_left = ctx.draft.carryforward.created_ltcl;
    curr.insert(
        "InLossSetOff".into(),
        loss_row(c20.loss, capp.loss, ltcl_left),
    );
    curr.insert(
        "TotLossSetOff".into(),
        loss_row(c20.stcg + c20.ltcg, capp.stcg + capp.ltcg, 0.0),
    );
    curr.insert(
        "LossRemainSetOff".into(),
        loss_row(c20.left, capp.left, ltcl_left),
    );
    let rows: [(&str, Vec<(&str, i64)>); 3] = [
        (
            "InStcg20Per",
            vec![
                ("CurrYearIncome", rupees(applied.class_stcg_111a)),
                ("StclSetoffAppRate", rupees(capp.stcg)),
                ("CurrYrCapGain", after.stcg_111a),
            ],
        ),
        (
            "InStcgAppRate",
            vec![
                ("CurrYearIncome", rupees(applied.class_stcg_slab)),
                ("StclSetoff20Per", rupees(c20.stcg)),
                ("CurrYrCapGain", after.stcg_slab),
            ],
        ),
        (
            "InLtcg12_5Per",
            vec![
                ("CurrYearIncome", rupees(applied.class_ltcg)),
                ("StclSetoff20Per", rupees(c20.ltcg)),
                ("StclSetoffAppRate", rupees(capp.ltcg)),
                ("CurrYrCapGain", after.ltcg()),
            ],
        ),
    ];
    for (name, cells) in rows {
        let row = at(curr, name);
        for (key, value) in cells {
            row.insert(key.into(), value.into());
        }
    }
}

// ── Schedule 112A ───────────────────────────────────────────────────────────

fn schedule_112a(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let s = &ctx.draft.schedule_112a;
    if s.rows.is_empty() {
        body.shift_remove("Schedule112A");
        return;
    }
    let rows: Vec<Value> = s
        .rows
        .iter()
        .map(|r| {
            json!({
                "ShareOnOrBefore": r.share_on_or_before,
                "ISINCode": or(&r.isin, "INNOTREQUIRD"),
                "ShareUnitName": or(&r.name, "CONSOLIDATED"),
                "NumSharesUnits": r.units,
                "SalePricePerShareUnit": r.sale_price_per_unit,
                "TotSaleValue": r.tot_sale_value,
                "CostAcqWithoutIndx": r.cost_acq_without_indx,
                "AcquisitionCost": rupees(r.acquisition_cost),
                "LTCGBeforelowerB1B2": r.ltcg_before_lower,
                "FairMktValuePerShareunit": r.fmv_per_unit,
                "TotFairMktValueCapAst": r.tot_fmv,
                "ExpExclCnctTransfer": rupees(r.exp_transfer),
                "TotalDeductions": r.total_deductions,
                "Balance": r.balance,
            })
        })
        .collect();
    let node = at(body, "Schedule112A");
    node.insert("Schedule112ADtls".into(), rows.into());
    for (key, value) in [
        ("SaleValue112A", s.sale_value),
        ("CostAcqWithoutIndx112A", s.cost_acq_without_indx),
        ("AcquisitionCost112A", s.acquisition_cost),
        ("LTCGBeforelowerB1B2112A", s.ltcg_before_lower),
        ("FairMktValueCapAst112A", s.tot_fmv),
        ("ExpExclCnctTransfer112A", s.exp_transfer),
        ("Deductions112A", s.deductions),
        ("Balance112A", s.balance),
        ("TotalBalance112A", s.total_balance),
    ] {
        node.insert(key.into(), value.into());
    }
}

// ── Schedule SI: income at special rates ────────────────────────────────────

#[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
fn schedule_si(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let (stcg_111a, ltcg_112a, ltcg_other) = special_rate_income(ctx);
    let mut lines = Vec::new();
    for (code, percent, rate, income) in [
        ("1A", 20.0, 0.20, stcg_111a),
        ("2A", 12.5, 0.125, ltcg_112a),
        ("21", 12.5, 0.125, ltcg_other),
    ] {
        if income != 0 {
            lines.push((code, percent, income, rupees(income as f64 * rate)));
        }
    }
    if lines.is_empty() {
        // SplCodeRateTax needs at least one row, so the optional schedule is left out.
        body.shift_remove("ScheduleSI");
        return;
    }
    let si = at(body, "ScheduleSI");
    let total_income: i64 = lines.iter().map(|l| l.2).sum();
    let total_tax: i64 = lines.iter().map(|l| l.3).sum();
    si.insert(
        "SplCodeRateTax".into(),
        lines
            .iter()
            .map(|(code, percent, income, tax)| {
                json!({"SecCode": code, "SplRatePercent": percent, "SplRateInc": income, "SplRateIncTax": tax})
            })
            .collect::<Vec<_>>()
            .into(),
    );
    si.insert("TotSplRateInc".into(), total_income.into());
    si.insert("TotSplRateIncTax".into(), total_tax.into());
}

// ── Schedule CYLA ───────────────────────────────────────────────────────────

/// No house-property or other-source loss is supported, so nothing is set off.
fn schedule_cyla(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let cg = after_current_losses(ctx);
    let cyla = at(body, "ScheduleCYLA");
    for (head, income) in [
        ("Salary", rupees(ctx.draft.buckets.salary)),
        ("STCG20Per", cg.stcg_111a),
        ("STCGAppRate", cg.stcg_slab),
        ("LTCG12_5Per", cg.ltcg()),
        ("OthSrcExclRaceHorse", other_sources(ctx)),
    ] {
        cyla.insert(
            head.into(),
            json!({"IncCYLA": {"IncOfCurYrUnderThatHead": income, "IncOfCurYrAfterSetOff": income}}),
        );
    }
}

// ── Part B-TI ───────────────────────────────────────────────────────────────

#[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
fn part_b_ti(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let draft = ctx.draft;
    let applied = &draft.setoff.applied;
    let salary = rupees(draft.buckets.salary);
    let os_total = other_sources(ctx);
    // Capital gains arrive here after the year's own capital losses (Schedule CG).
    let cg = after_current_losses(ctx);
    let stcg = cg.stcg_111a + cg.stcg_slab;
    let ltcg = cg.ltcg();
    let cg_total = stcg + ltcg;
    let (s111a, s112a, s_other) = special_rate_income(ctx);

    let applied_brought = rupees(applied.cf_stcl_used) + rupees(applied.cf_ltcl_used);
    let carried_fwd =
        rupees(draft.carryforward.created_stcl) + rupees(draft.carryforward.created_ltcl);
    let total_ti = salary + cg_total + os_total;
    let gross_total_income = total_ti - applied_brought;
    let deductions = rupees(draft.tax.chapter_via_inr);
    let total_income = rupees(round_to_ten((gross_total_income - deductions) as f64)); // s.288A

    let ti = at(body, "PartB-TI");
    ti.insert("Salaries".into(), salary.into());
    ti.insert("IncomeFromHP".into(), 0.into());
    let gain = at(ti, "CapGain");
    let short = at(gain, "ShortTerm");
    short.insert("ShortTerm20Per".into(), cg.stcg_111a.into());
    short.insert("ShortTermAppRate".into(), cg.stcg_slab.into());
    short.insert("TotalShortTerm".into(), stcg.into());
    let long = at(gain, "LongTerm");
    long.insert("LongTerm12_5Per".into(), ltcg.into());
    long.insert("TotalLongTerm".into(), ltcg.into());
    gain.insert("ShortTermLongTermTotal".into(), cg_total.into());
    gain.insert("TotalCapGains".into(), cg_total.into());

    let os = at(ti, "IncFromOS");
    os.insert("OtherSrcThanOwnRaceHorse".into(), os_total.into());
    os.insert("TotIncFromOS".into(), os_total.into());

    for (key, value) in [
        ("TotalTI", total_ti),
        // House-property and other-source losses only; neither is supported.
        ("CurrentYearLoss", 0),
        ("BalanceAfterSetoffLosses", total_ti),
        ("BroughtFwdLossesSetoff", applied_brought),
        ("GrossTotalIncome", gross_total_income),
        ("IncChargeTaxSplRate111A112", s111a + s112a),
        ("DeductionsUnderScheduleVIA", deductions),
        ("TotalIncome", total_income),
        ("IncChargeableTaxSplRates", s111a + s112a + s_other),
        ("NetAgricultureIncomeOrOtherIncomeForRate", 0),
        ("AggregateIncome", total_income),
        ("LossesOfCurrentYearCarriedFwd", carried_fwd),
        ("DeemedIncomeUs115JC", 0),
    ] {
        ti.insert(key.into(), value.into());
    }
}

// ── Part B-TTI: the tax ─────────────────────────────────────────────────────

/// `(total, under s.90 and 90A, under s.91)` of the foreign tax credit. The total is what the
/// tax computation allowed, so it ties to `NetTaxLiability`; the rows give the split. The form
/// has one cell for s.90, so a s.90A credit goes there too.
fn foreign_tax_relief(ctx: &Ctx<'_>) -> (i64, i64, i64) {
    let (mut sec90, mut sec91) = (0.0, 0.0);
    for row in &ctx.draft.foreign_income {
        let amount = relief_for(row);
        if row.relief_section == "91" {
            sec91 += amount;
        } else {
            sec90 += amount;
        }
    }
    let allowed = rupees(ctx.draft.tax.ftc_inr);
    let row_total = sec90 + sec91;
    if allowed == 0 {
        return (0, 0, 0);
    }
    if row_total <= 0.0 {
        return (allowed, allowed, 0);
    }
    #[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
    let relief_90 = rupees(sec90 * allowed as f64 / row_total);
    // The remainder, so the total is exact.
    (allowed, relief_90, allowed - relief_90)
}

#[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
fn part_b_tti(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let draft = ctx.draft;
    let tax = &draft.tax;
    let normal = rupees(tax.normal_tax_inr);
    let special = rupees(tax.stcg_111a_tax_inr + tax.ltcg_112a_tax_inr + tax.ltcg_other_tax_inr);
    let rebate = rupees(tax.rebate_87a_inr);
    let surcharge = rupees(tax.surcharge_inr);
    let cess = rupees(tax.cess_inr);
    let before_relief = rupees(tax.surcharge_before_relief_inr);
    let (relief, relief_90, relief_91) = foreign_tax_relief(ctx);
    // Added up from the rounded cells, so the form's own arithmetic holds.
    let gross = normal + special - rebate + surcharge + cess;
    let total = 0.max(gross - relief);

    let (schedules, paid) = taxes_paid::build(ctx.inp, "ITR-2", ctx.rules);
    let taxes_paid = paid
        .get("TotalTaxesPaid")
        .and_then(Value::as_i64)
        .unwrap_or(0);

    let tti = at(body, "PartB_TTI");
    // The surcharge, cess and total directly under PartB_TTI are for alternate minimum tax
    // (s.115JC), which does not apply: they stay 0.
    let abroad = !draft.foreign_assets.is_empty()
        || !draft.foreign_accounts.is_empty()
        || !draft.foreign_income.is_empty();
    tti.insert(
        "AssetOutIndiaFlag".into(),
        if abroad { "YES" } else { "NO" }.into(),
    );
    let liability = at(tti, "ComputationOfTaxLiability");
    let on_income = at(liability, "TaxPayableOnTI");
    for (key, value) in [
        ("TaxAtNormalRatesOnAggrInc", normal),
        ("TaxAtSpecialRates", special),
        ("RebateOnAgriInc", 0),
        ("TaxPayableOnTotInc", normal + special),
    ] {
        on_income.insert(key.into(), value.into());
    }
    for (key, value) in [
        ("Rebate87A", rebate),
        ("TaxPayableOnRebate", normal + special - rebate),
        ("SurchargeOnAboveCroreBeforeMarginal", before_relief),
        ("SurchargeOnAboveCrore", surcharge),
        ("TotalSurcharge", surcharge),
        ("EducationCess", cess),
        ("GrossTaxLiability", gross),
        ("GrossTaxPayable", gross),
    ] {
        liability.insert(key.into(), value.into());
    }
    liability.insert(
        "GrossTaxPay".into(),
        json!({"TaxInc17": gross, "TaxDeferred17": 0, "TaxDeferredPayableCY": 0}),
    );
    for (key, value) in [
        ("CreditUS115JD", 0),
        ("TaxPayAfterCreditUs115JD", gross),
        ("NetTaxLiability", total),
        ("AggregateTaxInterestLiability", total),
    ] {
        liability.insert(key.into(), value.into());
    }
    if relief != 0 {
        liability.insert(
            "TaxRelief".into(),
            json!({"Section89": 0, "Section90": relief_90, "Section91": relief_91, "TotTaxRelief": relief}),
        );
    }

    update(body, schedules);
    let tti = at(body, "PartB_TTI");
    update(at(at(tti, "TaxPaid"), "TaxesPaid"), paid);
    at(tti, "TaxPaid").insert(
        "BalTaxPayable".into(),
        rupees(round_to_ten(0.max(total - taxes_paid) as f64)).into(), // s.288B
    );
    let refund = at(tti, "Refund");
    refund.insert(
        "RefundDue".into(),
        rupees(round_to_ten(0.max(taxes_paid - total) as f64)).into(),
    );
    if !ctx.inp.bank_accounts.is_empty() {
        refund.insert(
            "BankAccountDtls".into(),
            json!({"BankDtlsFlag": "Y", "AddtnlBankDetails": identity::bank_rows(&ctx.inp.bank_accounts)}),
        );
    }
}

// ── Schedule VIA: Chapter VI-A deductions the regime allows ─────────────────

fn schedule_via(ctx: &Ctx<'_>, body: &mut Map<String, Value>) -> Result<(), ItrError> {
    let applied = rupees(ctx.draft.tax.chapter_via_inr);
    let regime = ctx.regime();
    if applied == 0 && deductions::allowed_for(ctx.inp, regime, ctx.rules).is_empty() {
        // Nothing this regime allows: the schedule is left out rather than filled with zeros.
        body.shift_remove("ScheduleVIA");
        return Ok(());
    }
    let defs = &ctx.schema["definitions"];
    let (usr, allowed) = ctx.chapter_via_blocks(
        &defs["UsrDeductUndChapVIA"],
        &defs["DeductUndChapVIA"],
        applied,
    )?;
    body.insert(
        "ScheduleVIA".into(),
        json!({"UsrDeductUndChapVIA": usr, "DeductUndChapVIA": allowed}),
    );
    if regime == Regime::Old {
        update(body, deductions::schedules(ctx.inp));
    }
    Ok(())
}

// ── Schedules CFL and BFLA ──────────────────────────────────────────────────

fn schedule_cfl(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let draft = ctx.draft;
    let brought: Vec<BroughtForwardLoss> = draft
        .carryforward
        .brought_forward
        .iter()
        .map(|r| BroughtForwardLoss {
            loss_type: r.loss_type,
            ay_label: r.ay_label.clone(),
            amount: r.amount,
            remaining: r.remaining,
            filing_date: r.filing_date.clone(),
        })
        .collect();
    let applied = &draft.setoff.applied;
    body.insert(
        "ScheduleCFL".into(),
        build_schedule_cfl(
            ctx.year.ay_label,
            &brought,
            applied.cf_stcl_used,
            applied.cf_ltcl_used,
            draft.carryforward.created_stcl,
            draft.carryforward.created_ltcl,
        )
        .into(),
    );
}

#[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
fn schedule_bfla(ctx: &Ctx<'_>, body: &mut Map<String, Value>) {
    let draft = ctx.draft;
    let b = &draft.buckets;
    let last = PerBucket([b.stcg_111a, b.stcg_slab, b.ltcg_112a, b.ltcg_other_12_5]);
    let gross_total_income = body
        .get("PartB-TI")
        .and_then(|ti| ti.get("GrossTotalIncome"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let applied = &draft.setoff.applied;
    body.insert(
        "ScheduleBFLA".into(),
        build_schedule_bfla(
            &after_current_losses(ctx).per_bucket(),
            &last,
            applied.cf_stcl_used,
            applied.cf_ltcl_used,
            gross_total_income as f64,
            b.salary,
            other_sources(ctx) as f64,
        )
        .into(),
    );
}

// ── Schedules FA, FSI and TR1 ───────────────────────────────────────────────

fn schedule_fa(ctx: &Ctx<'_>, body: &mut Map<String, Value>) -> Result<(), ItrError> {
    let (start, _) = calendar_year_window(&ctx.draft.fy_label).ok_or_else(|| {
        ItrError::Refused(format!(
            "Invalid year label {}",
            crate::text::quoted(&ctx.draft.fy_label)
        ))
    })?;
    let assets = build_schedule_fa(
        &ctx.draft.foreign_assets,
        i32::from(start.year()),
        ctx.year.ay_label,
    )?;
    let accounts = build_foreign_accounts(&ctx.draft.foreign_accounts, ctx.year.ay_label)?;
    // Table A2 before A3, as on the form; each only with rows.
    let node = if accounts.is_empty() {
        assets
    } else {
        let mut both = Map::new();
        both.insert("DtlsForeignCustodialAcc".into(), accounts.into());
        if let Some(Value::Object(a3)) = assets {
            both.extend(a3);
        }
        Some(Value::Object(both))
    };
    match node {
        // Optional: left out rather than filled with empty rows.
        None => {
            body.shift_remove("ScheduleFA");
        }
        Some(node) => {
            body.insert("ScheduleFA".into(), node);
        }
    }
    Ok(())
}

fn schedule_fsi(ctx: &Ctx<'_>, body: &mut Map<String, Value>) -> Result<(), ItrError> {
    let rows = &ctx.draft.foreign_income;
    let fsi = build_schedule_fsi(rows, ctx.year.ay_label)?;
    let tr1 = build_schedule_tr1(rows, ctx.year.ay_label)?;
    match fsi {
        None => {
            body.shift_remove("ScheduleFSI");
            body.shift_remove("ScheduleTR1");
        }
        Some(fsi) => {
            body.insert("ScheduleFSI".into(), fsi);
            match tr1 {
                None => {
                    body.shift_remove("ScheduleTR1");
                }
                Some(tr1) => {
                    body.insert("ScheduleTR1".into(), tr1);
                }
            }
        }
    }
    Ok(())
}

// ── Verification ────────────────────────────────────────────────────────────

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
        super::skeleton::safe_pan(ctx.verification("pan").unwrap_or(&inp.pan)).into(),
    );
    let capacity = if inp.is_huf() {
        "K"
    } else {
        ctx.verification("capacity").unwrap_or("S")
    };
    verification.insert("Capacity".into(), capacity.into());
    let place = ctx.verification("place").unwrap_or(&inp.address.city);
    if !place.is_empty() {
        verification.insert("Place".into(), place.into());
    }
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}
