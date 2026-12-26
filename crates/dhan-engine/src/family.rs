//! Which holdings the family's information cards do not mention yet. Ported from
//! `app/engine/family_info.py`.

use std::collections::HashSet;

use dhan_domain::AssetType;

use dhan_pytext as pytext;

/// A holding, as far as the cards are concerned.
#[derive(Clone, Debug, PartialEq)]
pub struct Holding {
    pub member_id: Option<i64>,
    pub asset_type: AssetType,
    pub name: String,
    pub identifier: Option<String>,
    /// Deposits only.
    pub bank: Option<String>,
}

/// An information card.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// `None`: shared by the household.
    pub member_id: Option<i64>,
    pub category: String,
    /// Everything written on it.
    pub text: String,
}

/// A card to add.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MissingCard {
    pub member_id: Option<i64>,
    /// The kind of card (`BANK`, `MF_FOLIO`, `ACCOUNT`, `PROPERTY`).
    pub category: &'static str,
    pub holding: String,
}

struct Need {
    category: &'static str,
    holding: String,
    /// A card with any of these words is enough.
    any_of: Vec<String>,
    /// When the word is common, the kind of card it must be on.
    only_in: Option<&'static str>,
}

fn plain(text: &str) -> String {
    pytext::strip(&pytext::replace_ci(text, "state bank of india", "SBI")).to_owned()
}

/// Python's `re.sub(r"\s+bank$", "", name, flags=re.I)`.
fn without_bank_suffix(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let n = chars.len();
    if n < 5
        || pytext::fold_word("bank")
            != chars[n - 4..]
                .iter()
                .map(|&c| pytext::fold(c))
                .collect::<Vec<_>>()
    {
        return name.to_owned();
    }
    let mut start = n - 4;
    while start > 0 && pytext::is_space(chars[start - 1]) {
        start -= 1;
    }
    if start == n - 4 {
        name.to_owned()
    } else {
        chars[..start].iter().collect()
    }
}

/// An ISIN-like identifier: `IN` and ten capital letters or digits.
fn looks_like_isin(id: &str) -> bool {
    id.len() == 12
        && id.starts_with("IN")
        && id
            .bytes()
            .skip(2)
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

fn need(h: &Holding) -> Need {
    let first_word = pytext::split(&h.name).next().unwrap_or(&h.name).to_owned();
    // Python tests `if h.bank` and `h.identifier or h.name`: an empty string counts as none.
    let bank = h.bank.as_deref().filter(|b| !b.is_empty());
    let identifier = h.identifier.as_deref().filter(|i| !i.is_empty());
    let make = |category, holding: String, any_of: &[&str], only_in| Need {
        category,
        holding,
        any_of: any_of.iter().map(|s| (*s).to_owned()).collect(),
        only_in,
    };
    match (h.asset_type, bank) {
        (AssetType::Fd | AssetType::Rd, Some(bank)) => {
            let name = without_bank_suffix(&plain(bank));
            make("BANK", name.clone(), &[&name], Some("BANK"))
        }
        (AssetType::Mf, _) => make(
            "MF_FOLIO",
            first_word.clone(),
            &[&first_word],
            Some("MF_FOLIO"),
        ),
        (AssetType::StockUs | AssetType::Rsu, _) => {
            let ticker = identifier.unwrap_or(&h.name).to_owned();
            make("ACCOUNT", ticker.clone(), &[&ticker], None)
        }
        (AssetType::StockIn | AssetType::Sgb, _) => {
            make("ACCOUNT", "Demat account".into(), &["demat"], None)
        }
        (AssetType::Gold, _) if identifier.is_some_and(looks_like_isin) => {
            make("ACCOUNT", "Demat account".into(), &["demat"], None)
        }
        (AssetType::Gold, _) => make("ACCOUNT", "Physical gold".into(), &["gold"], None),
        (AssetType::Nps, _) => make("ACCOUNT", "NPS".into(), &["nps", "pran"], None),
        (AssetType::Epf, _) => make("ACCOUNT", "EPF".into(), &["epf", "uan"], None),
        (AssetType::Ppf, _) => make("ACCOUNT", "PPF".into(), &["ppf"], None),
        (AssetType::RealEstate, _) => {
            make("PROPERTY", h.name.clone(), &[&first_word], Some("PROPERTY"))
        }
        _ => make("ACCOUNT", h.name.clone(), &[&h.name], None),
    }
}

/// The cards to add, in the order of the holdings, each once.
///
/// A card mentions a word when its text (with "State Bank of India" read as SBI) has the word
/// in any case with no letter, digit or underscore just before or after it, as Python's
/// `(?<!\w)word(?!\w)` with `re.I`. Each card's text is prepared once.
pub fn missing_cards(holdings: &[Holding], cards: &[Card]) -> Vec<MissingCard> {
    let texts: Vec<pytext::Folded> = cards
        .iter()
        .map(|c| pytext::Folded::new(&plain(&c.text)))
        .collect();
    let mut seen: HashSet<MissingCard> = HashSet::new();
    let mut missing: Vec<MissingCard> = Vec::new();
    for h in holdings {
        let need = need(h);
        let words: Vec<Vec<char>> = need.any_of.iter().map(|w| pytext::fold_word(w)).collect();
        let covered = cards.iter().zip(&texts).any(|(card, text)| {
            (card.member_id.is_none() || card.member_id == h.member_id)
                && need.only_in.is_none_or(|c| c == card.category)
                && words.iter().any(|w| text.has_word(w))
        });
        let gap = MissingCard {
            member_id: h.member_id,
            category: need.category,
            holding: need.holding,
        };
        if !covered && seen.insert(gap.clone()) {
            missing.push(gap);
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(member: i64, t: AssetType, name: &str) -> Holding {
        Holding {
            member_id: Some(member),
            asset_type: t,
            name: name.into(),
            identifier: None,
            bank: None,
        }
    }

    fn card(member: Option<i64>, category: &str, text: &str) -> Card {
        Card {
            member_id: member,
            category: category.into(),
            text: text.into(),
        }
    }

    fn gaps(holdings: &[Holding], cards: &[Card]) -> Vec<(Option<i64>, &'static str, String)> {
        missing_cards(holdings, cards)
            .into_iter()
            .map(|g| (g.member_id, g.category, g.holding))
            .collect()
    }

    // Ported from tests/unit/test_family_info.py.
    #[test]
    fn each_fund_house_needs_a_card_once() {
        let funds = [
            holding(1, AssetType::Mf, "Edelweiss Liquid Fund"),
            holding(1, AssetType::Mf, "Edelweiss Mid Cap Fund"),
            holding(1, AssetType::Mf, "UTI Nifty 50 Index Fund"),
        ];
        assert_eq!(
            gaps(&funds, &[card(Some(1), "MF_FOLIO", "UTI")]),
            [(Some(1), "MF_FOLIO", "Edelweiss".into())]
        );
    }

    #[test]
    fn deposits_need_a_card_for_their_bank() {
        let fd = Holding {
            bank: Some("HDFC Bank".into()),
            ..holding(1, AssetType::Fd, "FD 1")
        };
        let rd = Holding {
            bank: Some("SBI".into()),
            ..holding(1, AssetType::Rd, "RD 1")
        };
        assert_eq!(
            gaps(&[fd, rd], &[card(Some(1), "BANK", "HDFC")]),
            [(Some(1), "BANK", "SBI".into())]
        );
        let other = Holding {
            bank: Some("State Bank of India".into()),
            ..holding(2, AssetType::Fd, "FD 1")
        };
        assert_eq!(
            gaps(
                std::slice::from_ref(&other),
                &[card(Some(1), "BANK", "SBI")]
            ),
            [(Some(2), "BANK", "SBI".into())]
        );
        assert_eq!(gaps(&[other], &[card(None, "BANK", "SBI")]), []);
    }

    #[test]
    fn a_name_inside_another_word_does_not_count() {
        let agilent = Holding {
            identifier: Some("A".into()),
            ..holding(1, AssetType::StockUs, "Agilent")
        };
        assert_eq!(
            gaps(
                &[agilent],
                &[card(Some(1), "ACCOUNT", "A broker holding AMZN")]
            ),
            []
        );
        let ford = Holding {
            identifier: Some("F".into()),
            ..holding(1, AssetType::StockUs, "Ford")
        };
        assert_eq!(
            gaps(&[ford], &[card(Some(1), "ACCOUNT", "Fidelity")]),
            [(Some(1), "ACCOUNT", "F".into())]
        );
        // A later, overlapping match still counts, as with Python's re.search.
        let aa = Holding {
            identifier: Some("aa".into()),
            ..holding(1, AssetType::StockUs, "X")
        };
        assert_eq!(gaps(&[aa], &[card(Some(1), "ACCOUNT", "aaa aa")]), []);
    }

    #[test]
    fn empty_bank_or_identifier_counts_as_none_and_unicode_as_python() {
        let fd = Holding {
            bank: Some(String::new()),
            ..holding(1, AssetType::Fd, "a b")
        };
        assert_eq!(gaps(&[fd], &[]), [(Some(1), "ACCOUNT", "a b".into())]);
        let us = Holding {
            identifier: Some(String::new()),
            ..holding(1, AssetType::StockUs, "Acme")
        };
        assert_eq!(gaps(&[us], &[]), [(Some(1), "ACCOUNT", "Acme".into())]);
        let fd = Holding {
            bank: Some("State Bank of İndia".into()),
            ..holding(1, AssetType::Fd, "FD")
        };
        assert_eq!(
            gaps(
                std::slice::from_ref(&fd),
                &[card(Some(1), "BANK", "SBI\u{93f} branch")]
            ),
            []
        );
        let mf = holding(1, AssetType::Mf, "Lake\x1cView flat");
        assert_eq!(gaps(&[mf], &[]), [(Some(1), "MF_FOLIO", "Lake".into())]);
        let fd = Holding {
            bank: Some("Axis  BANK".into()),
            ..holding(1, AssetType::Fd, "FD")
        };
        assert_eq!(gaps(&[fd], &[]), [(Some(1), "BANK", "Axis".into())]);
    }

    #[test]
    fn shares_bonds_and_gold_etfs_need_the_demat_account() {
        let held = [
            holding(1, AssetType::StockIn, "Some Co"),
            holding(1, AssetType::Sgb, "SGB 2029"),
            Holding {
                identifier: Some("INF000A00000".into()),
                ..holding(1, AssetType::Gold, "Gold ETF")
            },
        ];
        assert_eq!(
            gaps(&held, &[]),
            [(Some(1), "ACCOUNT", "Demat account".into())]
        );
        assert_eq!(
            gaps(
                &held,
                &[card(Some(1), "ACCOUNT", "Zerodha Demat / Trading")]
            ),
            []
        );
    }

    #[test]
    fn retirement_accounts_gold_and_property() {
        let held = [
            holding(1, AssetType::Nps, "Scheme E"),
            holding(1, AssetType::Epf, "EPF"),
            holding(1, AssetType::Ppf, "PPF"),
        ];
        assert_eq!(
            gaps(&held, &[]),
            [
                (Some(1), "ACCOUNT", "NPS".into()),
                (Some(1), "ACCOUNT", "EPF".into()),
                (Some(1), "ACCOUNT", "PPF".into())
            ]
        );
        assert_eq!(
            gaps(
                &held,
                &[
                    card(Some(1), "EMPLOYER", "Employment UAN PRAN (NPS)"),
                    card(Some(1), "BANK", "SBI (PPF)")
                ]
            ),
            []
        );
        let held = [
            holding(1, AssetType::Gold, "Physical Gold"),
            holding(1, AssetType::RealEstate, "Lakeview Flat 4"),
        ];
        assert_eq!(
            gaps(&held, &[]),
            [
                (Some(1), "ACCOUNT", "Physical gold".into()),
                (Some(1), "PROPERTY", "Lakeview Flat 4".into())
            ]
        );
        assert_eq!(
            gaps(
                &held,
                &[
                    card(None, "DOCUMENT", "Locker: gold"),
                    card(None, "PROPERTY", "Lakeview Society")
                ]
            ),
            []
        );
    }
}
