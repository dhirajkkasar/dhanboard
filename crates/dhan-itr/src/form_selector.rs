//! ITR-1 or ITR-2. ITR-1 (Sahaj) is only for a resident individual with total income up to
//! Rs 50 lakh, salary, at most one house property and other income, 112A gains within the
//! exemption, no other gains, no foreign assets or income, no losses carried forward, and no
//! unlisted shares or crypto. Ported from `itr/form_selector.py`.

use crate::input::ResidentialStatus;

pub const ITR1_LTCG_112A_LIMIT: f64 = 125_000.0;
pub const ITR1_INCOME_LIMIT: f64 = 5_000_000.0;

/// The draft facts the choice depends on.
#[allow(clippy::struct_excessive_bools)] // one yes or no per rule of the form
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FormSelectionInput {
    pub residential_status: ResidentialStatus,
    pub total_income: f64,
    /// Before the exemption.
    pub ltcg_112a: f64,
    pub stcg_111a: f64,
    /// s.112, slab-rate and other gains.
    pub other_capital_gains: f64,
    pub house_property_count: u32,
    pub has_foreign_assets: bool,
    pub has_foreign_income: bool,
    pub has_carry_forward_losses: bool,
    pub has_unlisted_shares: bool,
    pub has_crypto: bool,
    pub is_director: bool,
    pub is_huf: bool,
}

/// The form, and why ITR-1 is not enough.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormSelection {
    /// `ITR1` or `ITR2`.
    pub form: &'static str,
    pub reasons: Vec<String>,
}

pub fn select_form(inp: &FormSelectionInput) -> FormSelection {
    let mut reasons: Vec<String> = Vec::new();
    let mut because = |yes: bool, why: &str| {
        if yes {
            reasons.push(why.to_owned());
        }
    };
    because(
        inp.is_huf,
        "ITR-1 is for individuals only (HUF must file ITR-2)",
    );
    if inp.residential_status != ResidentialStatus::Res {
        because(
            true,
            &format!(
                "Residential status {} requires ITR-2",
                inp.residential_status.as_str()
            ),
        );
    }
    because(
        inp.total_income > ITR1_INCOME_LIMIT,
        "Total income exceeds Rs 50L",
    );
    because(
        inp.has_foreign_assets,
        "Foreign assets (Schedule FA) require ITR-2",
    );
    because(
        inp.has_foreign_income,
        "Foreign income (Schedule FSI/TR) requires ITR-2",
    );
    because(
        inp.ltcg_112a > ITR1_LTCG_112A_LIMIT,
        "LTCG u/s 112A exceeds the Rs 1.25L ITR-1 limit",
    );
    because(inp.stcg_111a > 0.0, "STCG u/s 111A requires ITR-2");
    because(
        inp.other_capital_gains > 0.0,
        "Capital gains other than 112A require ITR-2",
    );
    because(
        inp.has_carry_forward_losses,
        "Carry-forward of losses requires ITR-2",
    );
    because(
        inp.house_property_count > 1,
        "More than one house property requires ITR-2",
    );
    because(inp.has_unlisted_shares, "Unlisted shares require ITR-2");
    because(inp.is_director, "A company director must use ITR-2");
    because(inp.has_crypto, "Virtual digital assets (VDA) require ITR-2");
    FormSelection {
        form: if reasons.is_empty() { "ITR1" } else { "ITR2" },
        reasons,
    }
}
