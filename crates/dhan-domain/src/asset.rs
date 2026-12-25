use crate::macros::string_enum;

string_enum! {
    /// What kind of holding an asset is. Decides how its value, returns and tax are worked out.
    pub enum AssetType {
        StockIn = "STOCK_IN",
        StockUs = "STOCK_US",
        Mf = "MF",
        Fd = "FD",
        Rd = "RD",
        Ppf = "PPF",
        Epf = "EPF",
        Nps = "NPS",
        Gold = "GOLD",
        Sgb = "SGB",
        RealEstate = "REAL_ESTATE",
        Rsu = "RSU",
    }
}

string_enum! {
    /// The asset class an asset counts towards in the allocation.
    pub enum AssetClass {
        Equity = "EQUITY",
        Debt = "DEBT",
        Gold = "GOLD",
        RealEstate = "REAL_ESTATE",
    }
}

impl AssetType {
    /// The type the screens report this one as. Sovereign gold bonds are stored as `SGB`
    /// so tax applies the bond rules, but appear as gold everywhere else
    /// (`_REPORTED_AS` in the Python portfolio returns service).
    pub const fn reported_as(self) -> AssetType {
        match self {
            AssetType::Sgb => AssetType::Gold,
            other => other,
        }
    }
}

/// A holding: one fund, share, deposit, account or property of one household member.
/// The API sends assets through its own types.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub id: i64,
    /// Nullable in the Python schema; every asset the app creates has one.
    pub member_id: Option<i64>,
    pub name: String,
    /// ISIN, ticker, account or scheme code, depending on the type.
    pub identifier: Option<String>,
    pub mfapi_scheme_code: Option<String>,
    pub scheme_category: Option<String>,
    pub asset_type: AssetType,
    pub asset_class: AssetClass,
    /// ISO currency code of the holding's prices, `INR` or `USD`.
    pub currency: String,
    pub is_active: bool,
    pub notes: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for t in AssetType::ALL {
            assert_eq!(t.as_str().parse::<AssetType>().unwrap(), *t);
        }
        for c in AssetClass::ALL {
            assert_eq!(c.as_str().parse::<AssetClass>().unwrap(), *c);
        }
        assert_eq!(AssetType::ALL.len(), 12);
    }

    #[test]
    fn unknown_name_is_an_error() {
        assert!("CRYPTO".parse::<AssetType>().is_err());
        assert!("stock_in".parse::<AssetType>().is_err());
    }

    #[test]
    fn serialises_as_the_stored_name() {
        assert_eq!(
            serde_json::to_string(&AssetType::RealEstate).unwrap(),
            "\"REAL_ESTATE\""
        );
        assert_eq!(
            serde_json::from_str::<AssetType>("\"SGB\"").unwrap(),
            AssetType::Sgb
        );
    }

    #[test]
    fn sgb_is_reported_as_gold() {
        assert_eq!(AssetType::Sgb.reported_as(), AssetType::Gold);
        assert_eq!(AssetType::Mf.reported_as(), AssetType::Mf);
    }
}
