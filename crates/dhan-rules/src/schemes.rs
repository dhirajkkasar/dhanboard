//! The AMFI mutual fund scheme list (`data/mf/mf_schemes.csv`), and how a fund is classed for
//! tax. Ported from `app/engine/mf_scheme_lookup.py` and `app/engine/mf_classifier.py`.

use std::collections::HashMap;
use std::sync::LazyLock;

use dhan_domain::AssetClass;
use regex::Regex;

use crate::RulesError;
use crate::tax::TaxClass;

/// One scheme of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheme {
    pub code: String,
    pub category: String,
    pub name: String,
}

/// Schemes by ISIN.
#[derive(Debug, Default)]
pub struct SchemeList {
    by_isin: HashMap<String, Scheme>,
}

static BUNDLED: LazyLock<SchemeList> = LazyLock::new(|| {
    SchemeList::from_csv(include_bytes!("../data/mf/mf_schemes.csv"))
        .expect("bundled scheme list reads (checked by tests)")
});

impl SchemeList {
    /// The list compiled into the app, read on first use.
    pub fn bundled() -> &'static SchemeList {
        &BUNDLED
    }

    /// Reads the AMFI CSV. Columns used: code (2nd), category (5th), name (3rd), and the 10th,
    /// which holds up to two 12-character ISINs written together. Rows with fewer than ten
    /// columns are skipped; a later row for the same ISIN wins, as in Python.
    pub fn from_csv(bytes: &[u8]) -> Result<SchemeList, RulesError> {
        let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(bytes);
        let mut by_isin = HashMap::new();
        for row in reader.records() {
            let row = row.map_err(|e| RulesError::invalid("mf_schemes.csv", &e))?;
            if row.len() < 10 {
                continue;
            }
            let scheme = Scheme {
                code: row[1].trim().to_owned(),
                category: row[4].trim().to_owned(),
                name: row[2].trim().to_owned(),
            };
            let isins: Vec<char> = row[9].trim().chars().collect();
            for isin in isins.chunks(12).filter(|c| c.len() == 12) {
                by_isin.insert(isin.iter().collect(), scheme.clone());
            }
        }
        Ok(SchemeList { by_isin })
    }

    pub fn get(&self, isin: &str) -> Option<&Scheme> {
        self.by_isin.get(isin)
    }

    pub fn len(&self) -> usize {
        self.by_isin.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_isin.is_empty()
    }

    /// Every (ISIN, scheme), in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Scheme)> {
        self.by_isin.iter().map(|(k, v)| (k.as_str(), v))
    }
}

/// The asset class of a fund from its AMFI category: debt schemes, conservative or
/// debt-oriented hybrids and debt-like names are debt; everything else, unknown or missing
/// categories included, is equity.
pub fn classify_mf(category: Option<&str>) -> AssetClass {
    let Some(category) = category.filter(|c| !c.is_empty()) else {
        return AssetClass::Equity;
    };
    let lowered = category.to_lowercase();
    let debt = lowered.starts_with("debt scheme")
        || (lowered.contains("hybrid")
            && (lowered.contains("conservative") || lowered.contains("debt oriented")))
        || [
            "liquid",
            "money market",
            "bond",
            "gilt",
            "credit",
            "corporate",
        ]
        .iter()
        .any(|k| lowered.contains(k));
    if debt {
        AssetClass::Debt
    } else {
        AssetClass::Equity
    }
}

fn re(pattern: &str) -> Regex {
    Regex::new(&format!("(?i){pattern}")).expect("fixed pattern")
}

static OVERSEAS: LazyLock<Regex> = LazyLock::new(|| {
    re(concat!(
        r"overseas|international|global|\bus\b|\bu\. ?s\.|nasdaq|nyse|s&p 500|hang seng|world|china|",
        r"europe|asian?\b|asean|emerging markets|japan|taiwan|brazil",
    ))
});
static PRECIOUS_METAL: LazyLock<Regex> = LazyLock::new(|| re(r"\bgold\b|\bsilver\b"));
static INDIAN_INDEX: LazyLock<Regex> = LazyLock::new(|| re(r"msci india|bse india"));
static BONDS: LazyLock<Regex> = LazyLock::new(|| re(r"treasury|\bdebt\b|\bbond\b"));
static FUND_OF_FUNDS: LazyLock<Regex> = LazyLock::new(|| re(r"\bfof\b|funds? of funds?"));
static ETF: LazyLock<Regex> = LazyLock::new(|| re(r"\betf\b|exchange traded"));

/// The tax class of a fund sold as equity that holds under 65% in Indian shares: overseas
/// shares, gold or silver are [`TaxClass::NonEquity`], or [`TaxClass::NonEquityListed`] as an
/// ETF (long term a year sooner); overseas bonds are [`TaxClass::Debt`]. `None`: the fund's
/// asset class decides.
pub fn fund_tax_class(category: &str, name: &str) -> Option<TaxClass> {
    if !(category.starts_with("Other Scheme") || category.starts_with("Equity Scheme"))
        || INDIAN_INDEX.is_match(name)
    {
        return None;
    }
    let overseas = category.to_lowercase().contains("overseas") || OVERSEAS.is_match(name);
    if !overseas && !PRECIOUS_METAL.is_match(name) {
        return None;
    }
    if overseas && BONDS.is_match(name) {
        return Some(TaxClass::Debt);
    }
    let listed = ETF.is_match(name) && !FUND_OF_FUNDS.is_match(name);
    Some(if listed {
        TaxClass::NonEquityListed
    } else {
        TaxClass::NonEquity
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from tests/unit/test_mf_classifier.py.
    #[test]
    fn classify_mf_cases() {
        for (category, want) in [
            (Some("Debt Scheme - Liquid Fund"), AssetClass::Debt),
            (Some("Equity Scheme - Large Cap Fund"), AssetClass::Equity),
            (
                Some("Hybrid Scheme - Balanced Advantage Fund"),
                AssetClass::Equity,
            ),
            (
                Some("Hybrid Scheme - Conservative Hybrid Fund"),
                AssetClass::Debt,
            ),
            (Some("Other Scheme - Index Funds"), AssetClass::Equity),
            (
                Some("Solution Oriented Scheme - Childrens Fund"),
                AssetClass::Equity,
            ),
            (None, AssetClass::Equity),
            (Some(""), AssetClass::Equity),
            (Some("DEBT SCHEME - Gilt Fund"), AssetClass::Debt),
            (Some("Large Cap Fund - Growth"), AssetClass::Equity),
            (
                Some("Debt Scheme - Liquid Fund - Direct Growth"),
                AssetClass::Debt,
            ),
        ] {
            assert_eq!(classify_mf(category), want, "{category:?}");
        }
    }

    // Ported from tests/unit/test_fund_tax_rules.py.
    #[test]
    fn what_a_fund_holds_is_read_from_its_category_and_name() {
        use TaxClass::{Debt, NonEquity, NonEquityListed};
        for (category, name, want) in [
            (
                "Other Scheme - Index Funds",
                "Motilal Oswal S&P 500 Index Fund",
                Some(NonEquity),
            ),
            (
                "Other Scheme - FoF Domestic",
                "Mirae Asset NYSE FANG + ETF Fund of Fund",
                Some(NonEquity),
            ),
            (
                "Other Scheme - FoF Domestic",
                "Nippon India Gold Savings Fund",
                Some(NonEquity),
            ),
            (
                "Equity Scheme - Sectoral/ Thematic",
                "ICICI Prudential US Bluechip Equity Fund",
                Some(NonEquity),
            ),
            (
                "Equity Scheme - Sectoral/ Thematic",
                "Franklin Asian Equity Fund",
                Some(NonEquity),
            ),
            (
                "Other Scheme - FoF Overseas",
                "HSBC Brazil Fund",
                Some(NonEquity),
            ),
            (
                "Other Scheme - Other  ETFs",
                "Motilal Oswal Nasdaq 100 ETF",
                Some(NonEquityListed),
            ),
            (
                "Other Scheme - Other  ETFs",
                "Tata Silver Exchange Traded Fund",
                Some(NonEquityListed),
            ),
            (
                "Other Scheme - Other  ETFs",
                "ANGEL ONE SILVER ETF FOF",
                Some(NonEquity),
            ),
            (
                "Other Scheme - FoF Overseas",
                "DSP US Specific Debt Passive FoF",
                Some(Debt),
            ),
            (
                "Other Scheme - FoF Overseas",
                "Bandhan US Treasury Bond 0-1 year specific Debt Passive FOF",
                Some(Debt),
            ),
            ("Other Scheme - Other  ETFs", "Kotak MSCI India ETF", None),
            (
                "Other Scheme - FoF Overseas",
                "Mirae Asset BSE India Defence ETF FOF",
                None,
            ),
            (
                "Other Scheme - Index Funds",
                "Edelweiss MSCI India Domestic & World Healthcare 45 Index Fund",
                None,
            ),
            (
                "Other Scheme - Index Funds",
                "UTI Nifty 50 Index Fund",
                None,
            ),
            (
                "Equity Scheme - Flexi Cap Fund",
                "Parag Parikh Flexi Cap Fund",
                None,
            ),
            ("Debt Scheme - Liquid Fund", "UTI Liquid Fund", None),
            (
                "Income",
                "Aditya Birla Sun Life Fixed Maturity Plan - Series US (100 days)",
                None,
            ),
        ] {
            assert_eq!(fund_tax_class(category, name), want, "{name}");
        }
    }

    #[test]
    fn reads_two_isins_in_one_cell_and_skips_short_rows() {
        let csv = "AMC,Code,Name,Type,Category,Nav,Min,Launch,Close,ISINs\n\
                   A,1,Fund One,Open,Equity Scheme - Large Cap Fund,x,1,d,d,INF000000001INF000000002\n\
                   A,2,Short row,Open\n\
                   A,3,Fund Three,Open,Debt Scheme - Liquid Fund,x,1,d,d, INF000000003 \n\
                   A,4,Fund Four,Open,Debt Scheme - Gilt Fund,x,1,d,d,INF000000003\n";
        let list = SchemeList::from_csv(csv.as_bytes()).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list.get("INF000000002").unwrap().code, "1");
        assert_eq!(list.get("INF000000003").unwrap().name, "Fund Four");
        assert!(list.get("").is_none());
    }

    #[test]
    fn bundled_list_reads() {
        assert!(SchemeList::bundled().len() > 15_000);
    }
}
