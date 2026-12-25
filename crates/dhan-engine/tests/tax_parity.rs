//! The tax engine against the Python engine's answers on generated inputs, recorded by
//! `tools/parity/python/record_tax_engine.py` into `tools/parity/reference/tax_engine.json`.
//! Every figure must match to the last bit.

// A test file: exact float comparison is the point, and short names keep the checks readable.
#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::many_single_char_names)]

use dhan_domain::{AssetClass, AssetType, py_sum};
use dhan_engine::{
    Bucket, HarvestLot, PerBucket, apply_setoff, basic_exemption, capital_gains_tax, income_tax,
    loss_opportunities, profit_opportunities, whole_rupees,
};
use dhan_rules::{Regime, RegimeRules, TaxRules};
use serde_json::Value;

fn reference() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/parity/reference/tax_engine.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

/// The very same float, sign of zero included.
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

fn regime(case: &Value) -> &'static RegimeRules {
    let fy = case["fy"].as_str().unwrap().parse().unwrap();
    let it = TaxRules::bundled().year(fy).unwrap().income_tax().unwrap();
    it.regime(if case["regime"] == "new" {
        Regime::New
    } else {
        Regime::Old
    })
}

#[test]
fn income_tax_matches_python() {
    let r = reference();
    let mut n = 0;
    for case in r["income_tax"].as_array().unwrap() {
        let rules = regime(case);
        assert!(same(basic_exemption(rules), f(&case["basic_exemption"])));
        for c in case["cases"].as_array().unwrap() {
            let t = income_tax(f(&c[0]), rules);
            let got = [
                t.taxable_income,
                t.tax_before_rebate,
                t.rebate_87a,
                t.tax_after_rebate,
                t.surcharge,
                t.cess,
                t.total_tax,
                t.marginal_rate_pct,
            ];
            let want: Vec<f64> = c[1].as_array().unwrap().iter().map(f).collect();
            assert!(
                got.iter().zip(&want).all(|(a, b)| same(*a, *b)),
                "{} {}: {got:?} != {want:?}",
                case["fy"],
                c[0]
            );
            n += 1;
        }
    }
    for case in r["cg_tax"].as_array().unwrap() {
        let rules = regime(case);
        for c in case["cases"].as_array().unwrap() {
            let (s, cess, total) = capital_gains_tax(f(&c[0]), f(&c[1]), rules);
            let want: Vec<f64> = c[2].as_array().unwrap().iter().map(f).collect();
            assert!(
                same(s, want[0]) && same(cess, want[1]) && same(total, want[2]),
                "{c}"
            );
            n += 1;
        }
    }
    assert!(n > 600, "{n}");
}

#[test]
fn whole_rupees_matches_python() {
    let r = reference();
    for c in r["whole_rupees"].as_array().unwrap() {
        let (x, want) = (f(&c[0]), f(&c[1]));
        let got = whole_rupees(x);
        assert!(
            got.to_bits() == want.to_bits()
                || (got == 0.0 && want == 0.0 && got.is_sign_negative() == want.is_sign_negative()),
            "{x}: {got} != {want}"
        );
    }
}

fn per_bucket(v: &Value) -> PerBucket {
    let mut p = PerBucket::default();
    for b in Bucket::ALL {
        p[*b] = f(&v[b.as_str()]);
    }
    p
}

#[test]
fn setoff_matches_python() {
    let r = reference();
    for case in r["setoff"].as_array().unwrap() {
        let i = &case["in"];
        let s = apply_setoff(&per_bucket(&i[0]), &per_bucket(&i[1]), f(&i[2]), f(&i[3]));
        let o = &case["out"];
        let mut want = Vec::new();
        let mut got = Vec::new();
        for (b, v) in o[0]
            .as_object()
            .unwrap()
            .iter()
            .chain(o[1].as_object().unwrap())
        {
            want.push(f(v));
            got.push(s.after[b.parse::<Bucket>().unwrap()]);
        }
        let a = &o[2];
        let ap = &s.applied;
        for (k, g) in [
            ("stcl_on_stcg", ap.stcl_on_stcg),
            ("stcl_on_ltcg", ap.stcl_on_ltcg),
            ("ltcl_on_ltcg", ap.ltcl_on_ltcg),
            ("cf_stcl_used", ap.cf_stcl_used),
            ("cf_stcl_left", ap.cf_stcl_left),
            ("cf_ltcl_used", ap.cf_ltcl_used),
            ("cf_ltcl_left", ap.cf_ltcl_left),
        ] {
            want.push(f(&a[k]));
            got.push(g);
        }
        let ci = &a["class_income"];
        want.extend([f(&ci["stcg_111a"]), f(&ci["stcg_slab"]), f(&ci["ltcg"])]);
        got.extend([ap.class_stcg_111a, ap.class_stcg_slab, ap.class_ltcg]);
        for (src, c) in [
            ("stcg_111a", ap.cross_from_111a),
            ("stcg_slab", ap.cross_from_slab),
        ] {
            let w = &a["cross"][src];
            want.extend([f(&w["loss"]), f(&w["stcg"]), f(&w["ltcg"]), f(&w["left"])]);
            got.extend([c.loss, c.stcg, c.ltcg, c.left]);
        }
        want.extend([f(&o[3]["stcl"]), f(&o[3]["ltcl"])]);
        got.extend([s.unused_stcl, s.unused_ltcl]);
        for b in Bucket::ALL {
            want.extend([f(&o[4][b.as_str()]), f(&o[5][b.as_str()])]);
            got.extend([s.current_year[*b], s.net[*b]]);
        }
        assert!(
            got.iter().zip(&want).all(|(a, b)| same(*a, *b)),
            "{i}: {got:?} != {want:?}"
        );
    }
}

fn lots(v: &Value) -> Vec<HarvestLot> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|l| HarvestLot {
            asset_id: l["asset_id"].as_i64().unwrap(),
            asset_name: l["asset_name"].as_str().unwrap().into(),
            asset_type: l["asset_type"]
                .as_str()
                .unwrap()
                .parse::<AssetType>()
                .unwrap(),
            asset_class: l["asset_class"]
                .as_str()
                .unwrap()
                .parse::<AssetClass>()
                .unwrap(),
            buy_date: l["buy_date"].as_str().unwrap().parse().unwrap(),
            units: f(&l["units"]),
            unrealised_gain: l["unrealised_gain"].as_f64(),
            current_value: f(&l["current_value"]),
            ltcg_exempt_eligible: l["ltcg_exempt_eligible"].as_bool().unwrap(),
            is_short_term: l["is_short_term"].as_bool().unwrap(),
            stcg_slab: l["stcg_slab"].as_bool().unwrap(),
            ltcg_slab: l["ltcg_slab"].as_bool().unwrap(),
        })
        .collect()
}

fn rate(b: Bucket) -> f64 {
    match b {
        Bucket::Stcg111a => 0.2,
        Bucket::StcgSlab => 0.3,
        Bucket::Ltcg112a | Bucket::LtcgOther => 0.125,
    }
}

#[test]
fn harvesting_matches_python() {
    let r = reference();
    let (mut profit_rows, mut loss_rows) = (0, 0);
    for case in r["harvest"].as_array().unwrap() {
        let lots = lots(&case["lots"]);
        let today = case["today"].as_str().unwrap().parse().unwrap();
        let got = profit_opportunities(&lots, f(&case["exemption_left"]), |g| g * 0.125, today);
        let want = case["profit"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{case}");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(g.sale.asset_id, w["asset_id"].as_i64().unwrap());
            assert!(
                same(g.sale.units_to_sell, f(&w["units_to_sell"]))
                    && same(g.sale.sale_value, f(&w["sale_value"])),
                "{w}"
            );
            assert!(
                same(g.gain, f(&w["gain"])) && same(g.tax_saved, f(&w["tax_saved"])),
                "{w}"
            );
        }
        profit_rows += got.len();

        let got = loss_opportunities(&lots, |b| py_sum(b.iter().map(|(k, v)| v * rate(*k))));
        let want = case["loss"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{case}");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(g.sale.asset_id, w["asset_id"].as_i64().unwrap());
            for (a, k) in [
                (g.sale.units_to_sell, "units_to_sell"),
                (g.sale.sale_value, "sale_value"),
                (g.unrealised_loss, "unrealised_loss"),
                (g.st_loss, "st_loss"),
                (g.lt_loss, "lt_loss"),
                (g.tax_saved, "tax_saved"),
            ] {
                assert!(same(a, f(&w[k])), "{k}: {a} in {w}");
            }
            let buckets: Vec<(String, f64)> = w["buckets"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), f(v)))
                .collect();
            let mine: Vec<(String, f64)> = g
                .buckets
                .iter()
                .map(|(k, v)| (k.as_str().to_owned(), *v))
                .collect();
            let mut sorted_mine = mine.clone();
            sorted_mine.sort_by(|a, b| a.0.cmp(&b.0)); // the JSON object is sorted by key
            assert_eq!(sorted_mine.len(), buckets.len());
            assert!(
                sorted_mine
                    .iter()
                    .zip(&buckets)
                    .all(|(a, b)| a.0 == b.0 && same(a.1, b.1)),
                "{w}"
            );
        }
        loss_rows += got.len();
    }
    assert!(
        profit_rows > 20 && loss_rows > 100,
        "{profit_rows} {loss_rows}"
    );
}
