use jiff::civil::Date;

use crate::Paise;
use crate::macros::string_enum;

string_enum! {
    /// What a transaction did. The sign of its amount follows from this (see [`TxnType::signed`]).
    pub enum TxnType {
        Buy = "BUY",
        Sell = "SELL",
        Sip = "SIP",
        Redemption = "REDEMPTION",
        Dividend = "DIVIDEND",
        Interest = "INTEREST",
        Contribution = "CONTRIBUTION",
        Withdrawal = "WITHDRAWAL",
        SwitchIn = "SWITCH_IN",
        SwitchOut = "SWITCH_OUT",
        Bonus = "BONUS",
        /// A face-value change; units are rescaled, no money moves.
        Split = "SPLIT",
        /// An RSU vesting.
        Vest = "VEST",
        /// EPF money moved out under a claim; an inflow.
        Transfer = "TRANSFER",
        /// NPS account and fund-management fees, paid in units.
        Billing = "BILLING",
    }
}

impl TxnType {
    /// Money put into the holding: stored negative (Python `OUTFLOW_TYPES` / `_MONEY_IN`).
    pub const fn is_money_in(self) -> bool {
        matches!(
            self,
            Self::Buy | Self::Sip | Self::Contribution | Self::Vest | Self::SwitchIn
        )
    }

    /// Money taken out of the holding: stored positive (Python `_MONEY_OUT` in manual entry).
    pub const fn is_money_out(self) -> bool {
        matches!(
            self,
            Self::Sell
                | Self::Redemption
                | Self::Dividend
                | Self::Withdrawal
                | Self::SwitchOut
                | Self::Transfer
        )
    }

    /// Left out of XIRR cash flows: no investor money moves (Python `EXCLUDED_TYPES`).
    pub const fn is_excluded_from_xirr(self) -> bool {
        matches!(self, Self::Split | Self::Billing)
    }

    /// Adds units to a holding (Python `UNIT_ADD_TYPES`, and `LOT_TYPES` of the lot engine).
    pub const fn adds_units(self) -> bool {
        matches!(
            self,
            Self::Buy | Self::Sip | Self::Contribution | Self::Vest | Self::Bonus | Self::SwitchIn
        )
    }

    /// Removes units from a holding (Python `UNIT_SUB_TYPES`).
    pub const fn removes_units(self) -> bool {
        matches!(
            self,
            Self::Sell | Self::Redemption | Self::SwitchOut | Self::Billing | Self::Withdrawal
        )
    }

    /// Closes part of a tax lot (Python `SELL_TYPES` of the lot engine). Billing removes units
    /// but is a fee, not a sale.
    pub const fn sells_units(self) -> bool {
        matches!(
            self,
            Self::Sell | Self::Redemption | Self::Withdrawal | Self::SwitchOut
        )
    }

    /// New transactions of these types get a lot ID when they are created by hand or
    /// imported (Python `LOT_TYPES` of the transaction, import and PPF/EPF services). Not the
    /// same as [`TxnType::adds_units`]: bonus and switch-in units add to a holding without
    /// getting a lot ID of their own.
    pub const fn gets_lot_id(self) -> bool {
        matches!(
            self,
            Self::Buy | Self::Sip | Self::Contribution | Self::Vest
        )
    }

    /// Adds units to a share holding when deciding whether a stock import closed it (Python
    /// `_UNIT_ADD_TYPES` of the stock post-processor and import service).
    pub const fn adds_stock_units(self) -> bool {
        matches!(self, Self::Buy | Self::Sip | Self::Vest | Self::Bonus)
    }

    /// Removes units from a share holding for the same check (Python `_UNIT_SUB_TYPES` there).
    pub const fn removes_stock_units(self) -> bool {
        matches!(self, Self::Sell | Self::Redemption)
    }

    /// An amount with the sign this type implies: money in negative, money out positive.
    /// Interest, billing, bonus and split keep the sign given, because corrections and TDS
    /// go either way (Python `_signed_paise`).
    pub const fn signed(self, amount: Paise) -> Paise {
        // saturating_abs: i64::MIN has no positive counterpart; amounts from outside are
        // already limited to Paise::MAX_ABS, so this never changes a real amount.
        if self.is_money_in() {
            Paise(-amount.0.saturating_abs())
        } else if self.is_money_out() {
            Paise(amount.0.saturating_abs())
        } else {
            amount
        }
    }
}

/// One transaction of a holding. The API sends transactions through its own types.
#[derive(Clone, Debug, PartialEq)]
pub struct Txn {
    pub id: i64,
    /// Stable ID from the source, so a statement imported twice is stored once.
    pub txn_id: String,
    pub asset_id: i64,
    pub kind: TxnType,
    pub date: Date,
    pub units: Option<f64>,
    pub price_per_unit: Option<f64>,
    /// USD/INR rate used, for US holdings.
    pub forex_rate: Option<f64>,
    /// Signed paise: negative out of pocket, positive received.
    pub amount: Paise,
    pub charges: Paise,
    /// Tax lot the transaction belongs to, when the source names one.
    pub lot_id: Option<String>,
    pub notes: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifteen_types_round_trip() {
        assert_eq!(TxnType::ALL.len(), 15);
        for t in TxnType::ALL {
            assert_eq!(t.as_str().parse::<TxnType>().unwrap(), *t);
        }
    }

    #[test]
    fn signs_follow_the_type() {
        assert_eq!(TxnType::Buy.signed(Paise(500)), Paise(-500));
        assert_eq!(TxnType::Buy.signed(Paise(-500)), Paise(-500));
        assert_eq!(TxnType::Sell.signed(Paise(-500)), Paise(500));
        assert_eq!(TxnType::Transfer.signed(Paise(-1)), Paise(1));
        assert_eq!(TxnType::Interest.signed(Paise(-70)), Paise(-70));
        assert_eq!(TxnType::Billing.signed(Paise(-70)), Paise(-70));
        assert_eq!(TxnType::Bonus.signed(Paise(0)), Paise(0));
        assert_eq!(TxnType::Sell.signed(Paise(i64::MIN)), Paise(i64::MAX));
    }

    #[test]
    fn groups_match_the_python_sets() {
        let names = |f: fn(TxnType) -> bool| -> Vec<&str> {
            TxnType::ALL
                .iter()
                .copied()
                .filter(|t| f(*t))
                .map(TxnType::as_str)
                .collect()
        };
        assert_eq!(
            names(TxnType::is_money_in),
            ["BUY", "SIP", "CONTRIBUTION", "SWITCH_IN", "VEST"]
        );
        assert_eq!(
            names(TxnType::is_money_out),
            [
                "SELL",
                "REDEMPTION",
                "DIVIDEND",
                "WITHDRAWAL",
                "SWITCH_OUT",
                "TRANSFER"
            ]
        );
        assert_eq!(names(TxnType::is_excluded_from_xirr), ["SPLIT", "BILLING"]);
        assert_eq!(
            names(TxnType::adds_units),
            ["BUY", "SIP", "CONTRIBUTION", "SWITCH_IN", "BONUS", "VEST"]
        );
        assert_eq!(
            names(TxnType::removes_units),
            ["SELL", "REDEMPTION", "WITHDRAWAL", "SWITCH_OUT", "BILLING"]
        );
        assert_eq!(
            names(TxnType::sells_units),
            ["SELL", "REDEMPTION", "WITHDRAWAL", "SWITCH_OUT"]
        );
    }
}
