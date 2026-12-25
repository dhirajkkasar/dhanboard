//! dhan-rules against what the Python app reads from the same bundled files, recorded by
//! `tools/parity/python/record_rules.py` into `tools/parity/reference/rules.json`.

// Helpers in a test file: clippy's allow-unwrap-in-tests covers only the test functions.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fmt::Write;

use dhan_domain::{AssetType, Fy, Paise};
use dhan_rules::{
    Holding, IncomeTax, Regime, RegimeRules, SchemeList, TaxClass, TaxRules, classify_mf,
    fund_tax_class,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/parity/reference/rules.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("reference recorded")).unwrap()
}

fn rupees(v: &Value) -> Paise {
    Paise::from_rupees_f64(v.as_f64().unwrap()).unwrap()
}

fn opt_f64(v: &Value) -> Option<f64> {
    v.as_f64()
}

#[test]
fn bundled_years_match() {
    let years: Vec<String> = TaxRules::bundled().years().map(Fy::label).collect();
    let want: Vec<String> = reference()["years"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(years, want);
}

#[test]
fn every_capital_gains_rule_matches_python() {
    let reference = reference();
    let cases = reference["capital_gains"].as_object().unwrap();
    assert!(cases.len() > 10_000);
    let mut checked = 0;
    for (key, want) in cases {
        let parts: Vec<&str> = key.split('|').collect();
        let [year, asset_type, class, isin, bought] = parts[..] else {
            panic!("{key}")
        };
        let holding = Holding {
            asset_type: asset_type.parse::<AssetType>().unwrap(),
            class: (!class.is_empty()).then(|| class.parse::<TaxClass>().unwrap()),
            isin: (!isin.is_empty()).then_some(isin),
            bought: (!bought.is_empty()).then(|| bought.parse().unwrap()),
        };
        let got = TaxRules::bundled()
            .year(year.parse().unwrap())
            .unwrap()
            .capital_gains(&holding, SchemeList::bundled());
        if want.is_null() {
            assert!(got.is_err(), "{key}: Python has no rule, Rust gave {got:?}");
            continue;
        }
        let got = got.unwrap_or_else(|e| panic!("{key}: {e}"));
        let w = want.as_array().unwrap();
        let want = (
            w[0].as_u64().unwrap(),
            opt_f64(&w[1]),
            opt_f64(&w[2]),
            rupees(&w[3]),
            w[4].as_bool().unwrap(),
        );
        let got = (
            u64::from(got.stcg_days),
            got.stcg_rate_pct,
            got.ltcg_rate_pct,
            got.ltcg_exemption,
            got.ltcg_exempt_eligible,
        );
        assert_eq!(got, want, "{key}");
        checked += 1;
    }
    assert!(checked > 5_000);
}

fn check_regime(label: &str, got: &RegimeRules, config: &Value, raw: &Value) {
    let slabs: Vec<(Option<Paise>, f64)> = config["slabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                (!s["up_to_inr"].is_null()).then(|| rupees(&s["up_to_inr"])),
                s["rate_pct"].as_f64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got.slabs
            .iter()
            .map(|s| (s.up_to, s.rate_pct))
            .collect::<Vec<_>>(),
        slabs,
        "{label} slabs"
    );
    let bands: Vec<(Paise, f64, Option<f64>)> = config["surcharge_bands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                rupees(&b["income_above_inr"]),
                b["rate_pct"].as_f64().unwrap(),
                b["cap_pct_for_capital_gains"].as_f64(),
            )
        })
        .collect();
    assert_eq!(
        got.surcharge
            .iter()
            .map(|b| (b.income_above, b.rate_pct, b.cap_pct_for_capital_gains))
            .collect::<Vec<_>>(),
        bands,
        "{label} surcharge"
    );
    assert_eq!(
        got.cess_pct,
        config["cess_pct"].as_f64().unwrap(),
        "{label} cess"
    );
    let rebate = &config["rebate_87a"];
    assert_eq!(
        got.rebate_87a.map(|r| (r.income_threshold, r.max_rebate)),
        (!rebate.is_null()).then(|| (
            rupees(&rebate["income_threshold_inr"]),
            rupees(&rebate["max_rebate_inr"])
        )),
        "{label} rebate"
    );
    assert_eq!(
        got.standard_deduction,
        rupees(&raw["standard_deduction_inr"]),
        "{label} standard deduction"
    );
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn income_tax_rules_match_python() {
    let reference = reference();
    for (year, want) in reference["income_tax"].as_object().unwrap() {
        let it: &IncomeTax = TaxRules::bundled()
            .year(year.parse().unwrap())
            .unwrap()
            .income_tax()
            .unwrap();
        for (regime, name) in [(Regime::New, "new"), (Regime::Old, "old")] {
            check_regime(
                &format!("{year} {name}"),
                it.regime(regime),
                &want[name]["config"],
                &want[name]["rules"],
            );
        }
        let raw = &want["new"]["rules"];
        assert_eq!(
            it.new_regime_chapter_via,
            strings(&raw["new_regime_chapter_via"]),
            "{year}"
        );
        assert_eq!(
            it.schedule_al_above,
            rupees(&raw["schedule_al_above_inr"]),
            "{year}"
        );
        let limits = &raw["chapter_via_limits"];
        assert_eq!(
            it.chapter_via_limits.shared.cap,
            rupees(&limits["shared"]["cap"])
        );
        assert_eq!(
            it.chapter_via_limits.shared.sections,
            strings(&limits["shared"]["sections"])
        );
        let flat: BTreeMap<String, Paise> = limits["flat"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), rupees(v)))
            .collect();
        assert_eq!(it.chapter_via_limits.flat, flat, "{year}");
        let nps = &limits["employer_nps_pct_of_pay"];
        assert_eq!(
            (
                it.chapter_via_limits.employer_nps_pct_of_pay.new,
                it.chapter_via_limits.employer_nps_pct_of_pay.old
            ),
            (nps["new"].as_f64().unwrap(), nps["old"].as_f64().unwrap())
        );
        assert_eq!(
            it.chapter_via_limits.individuals_only,
            strings(&limits["individuals_only"])
        );
        let r = &want["itr_rates"];
        let i = &it.itr_rates;
        assert_eq!(
            (
                i.stcg_111a_rate_pct,
                i.ltcg_112a_rate_pct,
                i.ltcg_other_rate_pct,
                i.ltcg_112a_exemption
            ),
            (
                r["stcg_111a_rate_pct"].as_f64().unwrap(),
                r["ltcg_112a_rate_pct"].as_f64().unwrap(),
                r["ltcg_other_rate_pct"].as_f64().unwrap(),
                rupees(&r["ltcg_112a_exemption_inr"])
            ),
            "{year}"
        );
    }
}

#[test]
fn scheme_list_reads_exactly_as_python_reads_it() {
    let reference = reference();
    let want = &reference["schemes"];
    let list = SchemeList::bundled();
    let mut rows: Vec<(&str, &dhan_rules::Scheme)> = list.iter().collect();
    rows.sort_by_key(|(isin, _)| *isin);
    let mut text = String::new();
    for (isin, s) in &rows {
        writeln!(text, "{isin}\t{}\t{}\t{}", s.code, s.category, s.name).unwrap();
    }
    assert_eq!(list.len() as u64, want["count"].as_u64().unwrap());
    assert_eq!(
        hex::encode(Sha256::digest(text.as_bytes())),
        want["sha256"].as_str().unwrap()
    );

    let classes: BTreeMap<&str, &str> = rows
        .iter()
        .filter_map(|(i, s)| fund_tax_class(&s.category, &s.name).map(|c| (*i, c.as_str())))
        .collect();
    let python: BTreeMap<&str, &str> = want["fund_tax_class"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str().unwrap()))
        .collect();
    assert_eq!(classes, python);

    for (category, class) in want["classify_mf"].as_object().unwrap() {
        assert_eq!(
            classify_mf(Some(category)).as_str(),
            class.as_str().unwrap(),
            "{category}"
        );
    }
}
