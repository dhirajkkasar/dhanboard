//! Tax rules per financial year (`data/tax_rates/<FY>.yaml`): capital-gains rules per asset
//! type with ordered overrides, and the income-tax block for both regimes.
//!
//! Ported from `TaxRuleResolver` (`app/engine/tax_engine.py`), `load_income_tax_config`
//! (`app/engine/income_tax.py`), `income_tax_rules` (`app/engine/itr/rules.py`) and
//! `load_itr_rates` (`app/engine/itr/tax_compute.py`).

// A rate is absent (inherit), null (slab rate) or a number: three cases, so Option<Option<_>>.
#![allow(clippy::option_option)]

use std::collections::BTreeMap;
use std::sync::LazyLock;

use dhan_domain::{AssetClass, AssetType, Fy, Paise, string_enum};
use jiff::civil::Date;
use serde::Deserialize;

use crate::RulesError;
use crate::schemes::{SchemeList, fund_tax_class};
use crate::serde_util::{check_pct, not_null, opt_rupees, present, rupees, some_rupees};

string_enum! {
    /// The class a holding is taxed as, below its asset type. The first four are the asset
    /// classes; the last two are funds that are sold as equity but hold under 65% in Indian
    /// shares (overseas, gold or silver funds), unlisted and listed.
    pub enum TaxClass {
        Equity = "EQUITY",
        Debt = "DEBT",
        Gold = "GOLD",
        RealEstate = "REAL_ESTATE",
        NonEquity = "NON_EQUITY",
        NonEquityListed = "NON_EQUITY_LISTED",
    }
}

impl From<AssetClass> for TaxClass {
    fn from(class: AssetClass) -> TaxClass {
        match class {
            AssetClass::Equity => TaxClass::Equity,
            AssetClass::Debt => TaxClass::Debt,
            AssetClass::Gold => TaxClass::Gold,
            AssetClass::RealEstate => TaxClass::RealEstate,
        }
    }
}

/// The capital-gains rule for one holding in one financial year.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapitalGainsRule {
    /// Short-term rate; `None` means the slab rate.
    pub stcg_rate_pct: Option<f64>,
    /// Long-term rate; `None` means the slab rate.
    pub ltcg_rate_pct: Option<f64>,
    /// Held for fewer days than this is short term.
    pub stcg_days: u32,
    pub ltcg_exemption: Paise,
    pub ltcg_exempt_eligible: bool,
}

/// What the rule depends on.
#[derive(Clone, Copy, Debug)]
pub struct Holding<'a> {
    pub asset_type: AssetType,
    pub class: Option<TaxClass>,
    pub isin: Option<&'a str>,
    pub bought: Option<Date>,
}

// ── Reading a rules file ──────────────────────────────────────────────────────

/// Declares a rules-file block: the five rule fields plus `$extra`, unknown keys refused.
macro_rules! rule_block {
    ($name:ident { $($extra:tt)* }) => {
        #[derive(Debug, Deserialize)]
        #[serde(deny_unknown_fields)]
        struct $name {
            #[serde(default, deserialize_with = "present")]
            stcg_rate_pct: Option<Option<f64>>,
            #[serde(default, deserialize_with = "present")]
            ltcg_rate_pct: Option<Option<f64>>,
            #[serde(default, deserialize_with = "not_null")]
            stcg_days: Option<u32>,
            #[serde(default, deserialize_with = "some_rupees")]
            ltcg_exemption_inr: Option<Paise>,
            #[serde(default, deserialize_with = "not_null")]
            ltcg_exempt_eligible: Option<bool>,
            $($extra)*
        }

        impl $name {
            fn fields(&self) -> Fields {
                Fields {
                    stcg_rate_pct: self.stcg_rate_pct,
                    ltcg_rate_pct: self.ltcg_rate_pct,
                    stcg_days: self.stcg_days,
                    ltcg_exemption: self.ltcg_exemption_inr,
                    ltcg_exempt_eligible: self.ltcg_exempt_eligible,
                }
            }
        }
    };
}

rule_block!(RawOverride {
    #[serde(rename = "match")]
    when: Match,
});

rule_block!(RawClass {
    #[serde(default)]
    overrides: Vec<RawOverride>,
});

rule_block!(RawType {
    #[serde(default)]
    overrides: Vec<RawOverride>,
    #[serde(rename = "EQUITY")]
    equity: Option<RawClass>,
    #[serde(rename = "DEBT")]
    debt: Option<RawClass>,
    #[serde(rename = "GOLD")]
    gold: Option<RawClass>,
    #[serde(rename = "REAL_ESTATE")]
    real_estate: Option<RawClass>,
    #[serde(rename = "NON_EQUITY")]
    non_equity: Option<RawClass>,
    #[serde(rename = "NON_EQUITY_LISTED")]
    non_equity_listed: Option<RawClass>,
});

#[derive(Debug, Deserialize)]
struct RawFile {
    #[serde(default)]
    income_tax: Option<RawIncomeTax>,
    /// Every other top-level key is an asset type.
    #[serde(flatten)]
    types: BTreeMap<AssetType, RawType>,
}

/// The conditions of an override; all present ones must hold.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Match {
    #[serde(default, deserialize_with = "not_null")]
    isins: Option<Vec<String>>,
    /// Indian fund units, ETFs included, carry an INF ISIN; coins and bars have none.
    #[serde(default, deserialize_with = "not_null")]
    fund_units: Option<bool>,
    #[serde(default, deserialize_with = "not_null")]
    bought_before: Option<Date>,
    #[serde(default, deserialize_with = "not_null")]
    bought_on_or_after: Option<Date>,
}

impl Match {
    fn holds(&self, isin: Option<&str>, bought: Option<Date>) -> bool {
        let listed = self
            .isins
            .as_ref()
            .is_none_or(|isins| isin.is_some_and(|i| isins.iter().any(|x| x == i)));
        let units = self
            .fund_units
            .is_none_or(|want| isin.is_some_and(|i| i.starts_with("INF")) == want);
        let before = self
            .bought_before
            .is_none_or(|cutoff| bought.is_some_and(|b| b < cutoff));
        let after = self
            .bought_on_or_after
            .is_none_or(|cutoff| bought.is_some_and(|b| b >= cutoff));
        listed && units && before && after
    }
}

/// Rule fields as merged so far; `None` means not set at this level.
#[derive(Clone, Copy, Debug, Default)]
struct Fields {
    stcg_rate_pct: Option<Option<f64>>,
    ltcg_rate_pct: Option<Option<f64>>,
    stcg_days: Option<u32>,
    ltcg_exemption: Option<Paise>,
    ltcg_exempt_eligible: Option<bool>,
}

impl Fields {
    fn merge(&mut self, top: &Fields) {
        self.stcg_rate_pct = top.stcg_rate_pct.or(self.stcg_rate_pct);
        self.ltcg_rate_pct = top.ltcg_rate_pct.or(self.ltcg_rate_pct);
        self.stcg_days = top.stcg_days.or(self.stcg_days);
        self.ltcg_exemption = top.ltcg_exemption.or(self.ltcg_exemption);
        self.ltcg_exempt_eligible = top.ltcg_exempt_eligible.or(self.ltcg_exempt_eligible);
    }

    fn check(&self) -> Result<(), String> {
        for rate in [self.stcg_rate_pct, self.ltcg_rate_pct]
            .into_iter()
            .flatten()
            .flatten()
        {
            check_pct("rate", rate)?;
        }
        Ok(())
    }
}

#[derive(Debug)]
struct Override {
    when: Match,
    set: Fields,
}

#[derive(Debug)]
struct Block {
    fields: Fields,
    overrides: Vec<Override>,
}

impl Block {
    fn new(fields: Fields, overrides: Vec<RawOverride>) -> Result<Block, String> {
        fields.check()?;
        let overrides = overrides
            .into_iter()
            .map(|o| {
                let set = o.fields();
                set.check()?;
                Ok(Override { when: o.when, set })
            })
            .collect::<Result<_, String>>()?;
        Ok(Block { fields, overrides })
    }

    /// The block's own fields, then every matching override, top to bottom.
    fn apply(&self, into: &mut Fields, isin: Option<&str>, bought: Option<Date>) {
        into.merge(&self.fields);
        for o in self.overrides.iter().filter(|o| o.when.holds(isin, bought)) {
            into.merge(&o.set);
        }
    }
}

#[derive(Debug)]
struct TypeRules {
    base: Block,
    classes: BTreeMap<TaxClass, Block>,
}

impl TypeRules {
    fn new(raw: RawType) -> Result<TypeRules, String> {
        let fields = raw.fields();
        if fields.stcg_rate_pct.is_none()
            || fields.ltcg_rate_pct.is_none()
            || fields.stcg_days.is_none()
        {
            return Err("stcg_rate_pct, ltcg_rate_pct and stcg_days are required".into());
        }
        let mut classes = BTreeMap::new();
        for (class, block) in [
            (TaxClass::Equity, raw.equity),
            (TaxClass::Debt, raw.debt),
            (TaxClass::Gold, raw.gold),
            (TaxClass::RealEstate, raw.real_estate),
            (TaxClass::NonEquity, raw.non_equity),
            (TaxClass::NonEquityListed, raw.non_equity_listed),
        ] {
            if let Some(b) = block {
                let fields = b.fields();
                classes.insert(
                    class,
                    Block::new(fields, b.overrides).map_err(|e| format!("{class}: {e}"))?,
                );
            }
        }
        Ok(TypeRules {
            base: Block::new(fields, raw.overrides)?,
            classes,
        })
    }
}

// ── The rules of one year ─────────────────────────────────────────────────────

/// The rules of one financial year.
#[derive(Debug)]
pub struct TaxYearRules {
    fy: Fy,
    types: BTreeMap<AssetType, TypeRules>,
    income_tax: Option<IncomeTax>,
}

impl TaxYearRules {
    /// Reads a rules file. `file` names it in errors.
    pub fn from_yaml(fy: Fy, file: &str, text: &str) -> Result<TaxYearRules, RulesError> {
        let raw: RawFile =
            serde_norway::from_str(text).map_err(|e| RulesError::invalid(file, &e))?;
        let mut types = BTreeMap::new();
        for (t, block) in raw.types {
            types.insert(
                t,
                TypeRules::new(block)
                    .map_err(|e| RulesError::invalid(file, &format!("{t}: {e}")))?,
            );
        }
        let income_tax = raw
            .income_tax
            .map(IncomeTax::new)
            .transpose()
            .map_err(|e| RulesError::invalid(file, &format!("income_tax: {e}")))?;
        Ok(TaxYearRules {
            fy,
            types,
            income_tax,
        })
    }

    pub fn fy(&self) -> Fy {
        self.fy
    }

    /// The capital-gains rule for a holding: the asset type's fields and matching overrides,
    /// then its class's fields and matching overrides. For a mutual fund with a known ISIN,
    /// what the fund holds (per the scheme list) outranks the class it is reported under.
    pub fn capital_gains(
        &self,
        h: &Holding<'_>,
        schemes: &SchemeList,
    ) -> Result<CapitalGainsRule, RulesError> {
        let rules = self.types.get(&h.asset_type).ok_or(RulesError::NoRuleFor {
            fy: self.fy,
            asset_type: h.asset_type,
        })?;
        let mut class = h.class;
        if h.asset_type == AssetType::Mf
            && let Some(scheme) = h
                .isin
                .filter(|i| !i.is_empty())
                .and_then(|i| schemes.get(i))
        {
            class = fund_tax_class(&scheme.category, &scheme.name).or(class);
        }
        let mut f = Fields::default();
        rules.base.apply(&mut f, h.isin, h.bought);
        if let Some(block) = class.and_then(|c| rules.classes.get(&c)) {
            block.apply(&mut f, h.isin, h.bought);
        }
        Ok(CapitalGainsRule {
            stcg_rate_pct: f.stcg_rate_pct.flatten(),
            ltcg_rate_pct: f.ltcg_rate_pct.flatten(),
            stcg_days: f.stcg_days.unwrap_or_default(), // always set: checked at load
            ltcg_exemption: f.ltcg_exemption.unwrap_or(Paise::ZERO),
            ltcg_exempt_eligible: f.ltcg_exempt_eligible.unwrap_or(false),
        })
    }

    pub fn income_tax(&self) -> Result<&IncomeTax, RulesError> {
        self.income_tax
            .as_ref()
            .ok_or(RulesError::NoIncomeTaxRules(self.fy))
    }
}

// ── All years ─────────────────────────────────────────────────────────────────

/// The bundled rules files. Adding a year: drop `<FY>.yaml` into `data/tax_rates/` and add
/// a line here; the tests then check it reads.
const BUNDLED: &[(&str, &str)] = &[
    ("2024-25", include_str!("../data/tax_rates/2024-25.yaml")),
    ("2025-26", include_str!("../data/tax_rates/2025-26.yaml")),
    ("2026-27", include_str!("../data/tax_rates/2026-27.yaml")),
    ("2027-28", include_str!("../data/tax_rates/2027-28.yaml")),
];

/// The rules of every year there is a file for.
#[derive(Debug)]
pub struct TaxRules {
    years: BTreeMap<Fy, TaxYearRules>,
}

static RULES: LazyLock<TaxRules> = LazyLock::new(|| {
    TaxRules::from_files(BUNDLED.iter().copied())
        .expect("bundled tax rules read (checked by tests)")
});

impl TaxRules {
    /// The rules compiled into the app.
    pub fn bundled() -> &'static TaxRules {
        &RULES
    }

    /// Reads `(FY label, YAML text)` pairs.
    pub fn from_files<'a>(
        files: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<TaxRules, RulesError> {
        let mut years = BTreeMap::new();
        for (label, text) in files {
            let file = format!("{label}.yaml");
            let fy: Fy = label.parse().map_err(|e| RulesError::invalid(&file, &e))?;
            years.insert(fy, TaxYearRules::from_yaml(fy, &file, text)?);
        }
        Ok(TaxRules { years })
    }

    pub fn year(&self, fy: Fy) -> Result<&TaxYearRules, RulesError> {
        self.years.get(&fy).ok_or(RulesError::NoRulesForYear(fy))
    }

    /// The years with rules, oldest first.
    pub fn years(&self) -> impl Iterator<Item = Fy> + '_ {
        self.years.keys().copied()
    }
}

// ── Income tax ────────────────────────────────────────────────────────────────

string_enum! {
    /// The new regime (s.115BAC, the default) or the old one.
    pub enum Regime {
        New = "new",
        Old = "old",
    }
}

/// One slab: income up to `up_to` (the last slab has none) is taxed at `rate_pct`.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slab {
    #[serde(rename = "up_to_inr", default, deserialize_with = "opt_rupees")]
    pub up_to: Option<Paise>,
    pub rate_pct: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurchargeBand {
    #[serde(rename = "income_above_inr", deserialize_with = "rupees")]
    pub income_above: Paise,
    pub rate_pct: f64,
    /// The cap on surcharge on special-rate gains; the engine takes 15% when absent.
    #[serde(default)]
    pub cap_pct_for_capital_gains: Option<f64>,
}

/// Section 87A rebate.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rebate87a {
    #[serde(rename = "income_threshold_inr", deserialize_with = "rupees")]
    pub income_threshold: Paise,
    #[serde(rename = "max_rebate_inr", deserialize_with = "rupees")]
    pub max_rebate: Paise,
}

/// The rates of one regime.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegimeRules {
    #[serde(rename = "standard_deduction_inr", deserialize_with = "rupees")]
    pub standard_deduction: Paise,
    pub slabs: Vec<Slab>,
    pub surcharge: Vec<SurchargeBand>,
    pub cess_pct: f64,
    pub rebate_87a: Option<Rebate87a>,
}

impl RegimeRules {
    fn check(&self) -> Result<(), String> {
        let (last, rest) = self.slabs.split_last().ok_or("no slabs")?;
        if last.up_to.is_some() || rest.iter().any(|s| s.up_to.is_none()) {
            return Err("only the last slab may be open-ended, and it must be".into());
        }
        if !rest.windows(2).all(|w| w[0].up_to < w[1].up_to) {
            return Err("slabs are not in increasing order".into());
        }
        if !self
            .surcharge
            .windows(2)
            .all(|w| w[0].income_above < w[1].income_above)
        {
            return Err("surcharge bands are not in increasing order".into());
        }
        for s in &self.slabs {
            check_pct("slab rate", s.rate_pct)?;
        }
        for b in &self.surcharge {
            check_pct("surcharge rate", b.rate_pct)?;
            if let Some(cap) = b.cap_pct_for_capital_gains {
                check_pct("surcharge cap", cap)?;
            }
        }
        check_pct("cess", self.cess_pct)
    }
}

/// Section 80CCE: one cap shared by several sections.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedCap {
    #[serde(deserialize_with = "rupees")]
    pub cap: Paise,
    pub sections: Vec<String>,
}

/// The employer's NPS contribution allowed under 80CCD(2), as a share of pay, per regime.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpsPctOfPay {
    pub new: f64,
    pub old: f64,
}

/// Chapter VI-A limits by schema section name. Sections not listed pass through as claimed.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChapterViaLimits {
    pub shared: SharedCap,
    #[serde(deserialize_with = "rupee_map")]
    pub flat: BTreeMap<String, Paise>,
    pub employer_nps_pct_of_pay: NpsPctOfPay,
    pub individuals_only: Vec<String>,
}

fn rupee_map<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Paise>, D::Error> {
    #[derive(Deserialize)]
    struct Wrap(#[serde(deserialize_with = "rupees")] Paise);
    Ok(BTreeMap::<String, Wrap>::deserialize(d)?
        .into_iter()
        .map(|(k, w)| (k, w.0))
        .collect())
}

/// Special rates and the 112A exemption, as the ITR computation uses them.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItrRates {
    pub stcg_111a_rate_pct: f64,
    pub ltcg_112a_rate_pct: f64,
    pub ltcg_other_rate_pct: f64,
    #[serde(rename = "ltcg_112a_exemption_inr", deserialize_with = "rupees")]
    pub ltcg_112a_exemption: Paise,
}

/// The `income_tax` block of a year.
#[derive(Clone, Debug, PartialEq)]
pub struct IncomeTax {
    pub new: RegimeRules,
    pub old: RegimeRules,
    /// Chapter VI-A sections still allowed under the new regime (schema section names).
    pub new_regime_chapter_via: Vec<String>,
    /// Schedule AL is required above this total income.
    pub schedule_al_above: Paise,
    pub chapter_via_limits: ChapterViaLimits,
    pub itr_rates: ItrRates,
}

/// The file keeps the new regime's rates at the top of `income_tax` and the old regime's
/// in `old_regime`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIncomeTax {
    #[serde(deserialize_with = "rupees")]
    standard_deduction_inr: Paise,
    slabs: Vec<Slab>,
    surcharge: Vec<SurchargeBand>,
    cess_pct: f64,
    rebate_87a: Option<Rebate87a>,
    new_regime_chapter_via: Vec<String>,
    #[serde(deserialize_with = "rupees")]
    schedule_al_above_inr: Paise,
    chapter_via_limits: ChapterViaLimits,
    itr_rates: ItrRates,
    old_regime: RegimeRules,
}

impl ItrRates {
    /// What the Python app uses for a year with no `itr_rates` block (FY 2025-26 values).
    /// Callers that must not fail for a year without rules fall back to these, as Python does.
    pub const PYTHON_DEFAULTS: ItrRates = ItrRates {
        stcg_111a_rate_pct: 20.0,
        ltcg_112a_rate_pct: 12.5,
        ltcg_other_rate_pct: 12.5,
        ltcg_112a_exemption: Paise(12_500_000),
    };
}

impl IncomeTax {
    fn new(raw: RawIncomeTax) -> Result<IncomeTax, String> {
        let new = RegimeRules {
            standard_deduction: raw.standard_deduction_inr,
            slabs: raw.slabs,
            surcharge: raw.surcharge,
            cess_pct: raw.cess_pct,
            rebate_87a: raw.rebate_87a,
        };
        new.check().map_err(|e| format!("new regime: {e}"))?;
        raw.old_regime
            .check()
            .map_err(|e| format!("old_regime: {e}"))?;
        let r = &raw.itr_rates;
        for rate in [
            r.stcg_111a_rate_pct,
            r.ltcg_112a_rate_pct,
            r.ltcg_other_rate_pct,
        ] {
            check_pct("itr rate", rate)?;
        }
        let nps = &raw.chapter_via_limits.employer_nps_pct_of_pay;
        check_pct("employer NPS share", nps.new)?;
        check_pct("employer NPS share", nps.old)?;
        Ok(IncomeTax {
            new,
            old: raw.old_regime,
            new_regime_chapter_via: raw.new_regime_chapter_via,
            schedule_al_above: raw.schedule_al_above_inr,
            chapter_via_limits: raw.chapter_via_limits,
            itr_rates: raw.itr_rates,
        })
    }

    pub fn regime(&self, regime: Regime) -> &RegimeRules {
        match regime {
            Regime::New => &self.new,
            Regime::Old => &self.old,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    // The fixture of tests/unit/test_tax_rule_resolver.py.
    const FIXTURE: &str = r#"
STOCK_IN:
  stcg_rate_pct: 20.0
  ltcg_rate_pct: 12.5
  stcg_days: 365
  ltcg_exemption_inr: 125000
  ltcg_exempt_eligible: true

STOCK_US:
  stcg_rate_pct: null
  ltcg_rate_pct: 12.5
  stcg_days: 730

GOLD:
  stcg_rate_pct: null
  ltcg_rate_pct: 12.5
  stcg_days: 1095

REAL_ESTATE:
  stcg_rate_pct: null
  ltcg_rate_pct: 12.5
  stcg_days: 730

MF:
  stcg_rate_pct: 20.0
  ltcg_rate_pct: 12.5
  stcg_days: 365
  ltcg_exemption_inr: 125000
  ltcg_exempt_eligible: true
  overrides:
    - match:
        bought_before: "2020-01-01"
      stcg_rate_pct: 15.0

  DEBT:
    stcg_rate_pct: null
    ltcg_rate_pct: 12.5
    stcg_days: 730
    ltcg_exemption_inr: 0
    ltcg_exempt_eligible: false
    overrides:
      - match:
          bought_on_or_after: "2023-04-01"
        ltcg_rate_pct: null

  EQUITY:
    overrides:
      - match:
          isins: ["INF209KB1YA0"]
        stcg_days: 730
        stcg_rate_pct: null
        ltcg_exemption_inr: 0
        ltcg_exempt_eligible: false
      - match:
          isins: ["INF209KB1YA0"]
          bought_on_or_after: "2023-04-01"
        ltcg_rate_pct: null
"#;

    fn fixture() -> TaxRules {
        TaxRules::from_files([("2025-26", FIXTURE)]).unwrap()
    }

    fn fy(s: &str) -> Fy {
        s.parse().unwrap()
    }

    fn resolve(
        rules: &TaxRules,
        year: &str,
        asset_type: AssetType,
        class: Option<TaxClass>,
        isin: Option<&str>,
        bought: Option<Date>,
    ) -> Result<CapitalGainsRule, RulesError> {
        rules.year(fy(year))?.capital_gains(
            &Holding {
                asset_type,
                class,
                isin,
                bought,
            },
            SchemeList::bundled(),
        )
    }

    fn rupees(r: i64) -> Paise {
        Paise(r * 100)
    }

    #[test]
    fn simple_asset_type_defaults() {
        let r = resolve(&fixture(), "2025-26", AssetType::StockIn, None, None, None).unwrap();
        assert_eq!(
            r,
            CapitalGainsRule {
                stcg_rate_pct: Some(20.0),
                ltcg_rate_pct: Some(12.5),
                stcg_days: 365,
                ltcg_exemption: rupees(125_000),
                ltcg_exempt_eligible: true
            }
        );
    }

    #[test]
    fn defaults_for_optional_keys() {
        let r = resolve(&fixture(), "2025-26", AssetType::StockUs, None, None, None).unwrap();
        assert_eq!(
            (r.stcg_rate_pct, r.ltcg_rate_pct, r.stcg_days),
            (None, Some(12.5), 730)
        );
        assert_eq!(
            (r.ltcg_exemption, r.ltcg_exempt_eligible),
            (Paise::ZERO, false)
        );
    }

    #[test]
    fn asset_class_overrides_parent() {
        let r = resolve(
            &fixture(),
            "2025-26",
            AssetType::Mf,
            Some(TaxClass::Debt),
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            (r.stcg_rate_pct, r.ltcg_rate_pct, r.stcg_days),
            (None, Some(12.5), 730)
        );
        assert_eq!(
            (r.ltcg_exemption, r.ltcg_exempt_eligible),
            (Paise::ZERO, false)
        );
    }

    #[test]
    fn asset_class_inherits_unspecified_keys() {
        let r = resolve(
            &fixture(),
            "2025-26",
            AssetType::Mf,
            Some(TaxClass::Equity),
            None,
            None,
        )
        .unwrap();
        assert_eq!(
            (r.stcg_rate_pct, r.ltcg_rate_pct, r.stcg_days),
            (Some(20.0), Some(12.5), 365)
        );
        assert_eq!(
            (r.ltcg_exemption, r.ltcg_exempt_eligible),
            (rupees(125_000), true)
        );
    }

    #[test]
    fn asset_type_level_override_by_date() {
        let rules = fixture();
        let r = resolve(
            &rules,
            "2025-26",
            AssetType::Mf,
            None,
            None,
            Some(date(2019, 6, 1)),
        )
        .unwrap();
        assert_eq!(r.stcg_rate_pct, Some(15.0));
        let r = resolve(
            &rules,
            "2025-26",
            AssetType::Mf,
            None,
            None,
            Some(date(2021, 1, 1)),
        )
        .unwrap();
        assert_eq!(r.stcg_rate_pct, Some(20.0));
    }

    #[test]
    fn asset_class_epoch_override() {
        let r = resolve(
            &fixture(),
            "2025-26",
            AssetType::Mf,
            Some(TaxClass::Debt),
            None,
            Some(date(2023, 6, 1)),
        )
        .unwrap();
        assert_eq!((r.ltcg_rate_pct, r.stcg_rate_pct), (None, None));
    }

    #[test]
    fn debt_mf_pre2023_keeps_ltcg() {
        let r = resolve(
            &fixture(),
            "2025-26",
            AssetType::Mf,
            Some(TaxClass::Debt),
            None,
            Some(date(2022, 1, 1)),
        )
        .unwrap();
        assert_eq!(r.ltcg_rate_pct, Some(12.5));
    }

    #[test]
    fn isin_override() {
        let r = resolve(
            &fixture(),
            "2025-26",
            AssetType::Mf,
            Some(TaxClass::Equity),
            Some("INF209KB1YA0"),
            None,
        )
        .unwrap();
        assert_eq!(
            (r.stcg_days, r.stcg_rate_pct, r.ltcg_rate_pct),
            (730, None, Some(12.5))
        );
        assert_eq!(
            (r.ltcg_exemption, r.ltcg_exempt_eligible),
            (Paise::ZERO, false)
        );
    }

    #[test]
    fn isin_plus_epoch_override() {
        let r = resolve(
            &fixture(),
            "2025-26",
            AssetType::Mf,
            Some(TaxClass::Equity),
            Some("INF209KB1YA0"),
            Some(date(2024, 1, 1)),
        )
        .unwrap();
        assert_eq!((r.ltcg_rate_pct, r.stcg_days), (None, 730));
    }

    #[test]
    fn isin_no_match_gets_default() {
        let r = resolve(
            &fixture(),
            "2025-26",
            AssetType::Mf,
            Some(TaxClass::Equity),
            Some("INF999ZZ9ZZ9"),
            None,
        )
        .unwrap();
        assert_eq!((r.stcg_rate_pct, r.stcg_days), (Some(20.0), 365));
    }

    #[test]
    fn missing_fy_and_asset_type_are_refused() {
        let rules = fixture();
        assert_eq!(
            resolve(&rules, "2030-31", AssetType::StockIn, None, None, None),
            Err(RulesError::NoRulesForYear(fy("2030-31")))
        );
        assert!(matches!(
            resolve(&rules, "2025-26", AssetType::Fd, None, None, None),
            Err(RulesError::NoRuleFor { .. })
        ));
        assert_eq!(
            rules.year(fy("2025-26")).unwrap().income_tax(),
            Err(RulesError::NoIncomeTaxRules(fy("2025-26")))
        );
    }

    #[test]
    fn mistakes_in_a_rules_file_are_refused() {
        for bad in [
            "STOCK_IN:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n", // no stcg_days
            "STOCK_IN:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n  stcg_rate: 1\n", // typo
            "STOCKS:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n", // unknown type
            "MF:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n  LIQUID: {}\n", // unknown class
            "MF:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n  overrides:\n    - match: {isin: [X]}\n      stcg_days: 1\n",
            "MF:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: null\n",
            "MF:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n  ltcg_exemption_inr: null\n",
            "MF:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n  overrides:\n    - match: {fund_units: null}\n      stcg_days: 1\n",
            "MF:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n  STOCK_IN: {}\n",
            "MF:\n  stcg_rate_pct: 120\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n", // not a percentage
            "MF:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n  ltcg_exemption_inr: -5\n",
            "MF:\n  stcg_rate_pct: 20\n  ltcg_rate_pct: 12.5\n  stcg_days: 365\n  overrides:\n    - match: {bought_before: 2023-13-01}\n      stcg_days: 1\n",
        ] {
            assert!(TaxRules::from_files([("2025-26", bad)]).is_err(), "{bad}");
        }
        assert!(TaxRules::from_files([("2025-2", "{}")]).is_err());
    }

    // Ported from tests/unit/test_fund_tax_rules.py: the bundled rules and scheme list.
    const SP500: &str = "INF247L01AG2";
    const US_FOF: &str = "INF959L01FV0";
    const NIFTY50: &str = "INF789F01XA0";
    const LIQUID: &str = "INF789F1AD46";
    const GOLD_ETF: &str = "INF204KB17I5";

    fn bundled(
        year: &str,
        isin: &str,
        class: TaxClass,
        bought: Date,
        asset_type: AssetType,
    ) -> (u32, Option<f64>, Option<f64>, bool) {
        let r = resolve(
            TaxRules::bundled(),
            year,
            asset_type,
            Some(class),
            Some(isin),
            Some(bought),
        )
        .unwrap();
        (
            r.stcg_days,
            r.stcg_rate_pct,
            r.ltcg_rate_pct,
            r.ltcg_exempt_eligible,
        )
    }

    #[test]
    fn overseas_funds_are_long_term_after_two_years_without_the_exemption() {
        for year in ["2025-26", "2026-27", "2027-28"] {
            for isin in [SP500, US_FOF] {
                for bought in [date(2023, 3, 1), date(2023, 6, 1)] {
                    assert_eq!(
                        bundled(year, isin, TaxClass::Equity, bought, AssetType::Mf),
                        (730, None, Some(12.5), false)
                    );
                }
            }
        }
    }

    #[test]
    fn overseas_units_bought_after_april_2023_and_sold_before_april_2025_were_slab_taxed() {
        for isin in [SP500, US_FOF] {
            assert_eq!(
                bundled(
                    "2024-25",
                    isin,
                    TaxClass::Equity,
                    date(2023, 6, 1),
                    AssetType::Mf
                ),
                (730, None, None, false)
            );
            assert_eq!(
                bundled(
                    "2024-25",
                    isin,
                    TaxClass::Equity,
                    date(2023, 3, 1),
                    AssetType::Mf
                ),
                (730, None, Some(12.5), false)
            );
        }
    }

    #[test]
    fn funds_holding_indian_shares_keep_the_equity_rates() {
        assert_eq!(
            bundled(
                "2026-27",
                NIFTY50,
                TaxClass::Equity,
                date(2023, 6, 1),
                AssetType::Mf
            ),
            (365, Some(20.0), Some(12.5), true)
        );
    }

    #[test]
    fn debt_funds_bought_after_april_2023_stay_slab_taxed() {
        assert_eq!(
            bundled(
                "2026-27",
                LIQUID,
                TaxClass::Debt,
                date(2023, 6, 1),
                AssetType::Mf
            ),
            (730, None, None, false)
        );
    }

    #[test]
    fn gold_etf_is_long_term_after_one_year_but_physical_gold_after_two() {
        let after = date(2023, 6, 1);
        assert_eq!(
            bundled("2026-27", GOLD_ETF, TaxClass::Gold, after, AssetType::Gold),
            (365, None, Some(12.5), false)
        );
        assert_eq!(
            bundled("2026-27", "MyCoins", TaxClass::Gold, after, AssetType::Gold),
            (730, None, Some(12.5), false)
        );
        assert_eq!(
            bundled("2024-25", GOLD_ETF, TaxClass::Gold, after, AssetType::Gold),
            (365, None, None, false)
        );
    }

    #[test]
    fn overseas_bond_funds_are_taxed_as_debt_whatever_class_they_are_reported_under() {
        const US_BONDS: &str = "INF740KA1UG2";
        assert_eq!(
            bundled(
                "2026-27",
                US_BONDS,
                TaxClass::Equity,
                date(2023, 6, 1),
                AssetType::Mf
            ),
            (730, None, None, false)
        );
        assert_eq!(
            bundled(
                "2026-27",
                US_BONDS,
                TaxClass::Equity,
                date(2023, 3, 1),
                AssetType::Mf
            ),
            (730, None, Some(12.5), false)
        );
    }

    #[test]
    fn every_bundled_year_reads_with_income_tax_rules() {
        let rules = TaxRules::bundled();
        let years: Vec<String> = rules.years().map(Fy::label).collect();
        assert_eq!(years, ["2024-25", "2025-26", "2026-27", "2027-28"]);
        for fy in rules.years() {
            let it = rules.year(fy).unwrap().income_tax().unwrap();
            assert_eq!(it.regime(Regime::New).cess_pct, 4.0);
            assert_eq!(it.itr_rates.ltcg_112a_exemption, rupees(125_000));
        }
        let it = rules.year(fy("2026-27")).unwrap().income_tax().unwrap();
        assert_eq!(
            it.new.slabs[0],
            Slab {
                up_to: Some(rupees(400_000)),
                rate_pct: 0.0
            }
        );
        assert_eq!(
            it.new.rebate_87a,
            Some(Rebate87a {
                income_threshold: rupees(1_200_000),
                max_rebate: rupees(60_000)
            })
        );
        assert_eq!(it.old.standard_deduction, rupees(50_000));
        assert_eq!(it.chapter_via_limits.flat["Section80TTA"], rupees(10_000));
    }
}
