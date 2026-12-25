//! Pure portfolio and tax maths: lots, XIRR, capital gains, slab tax, deposits, goals.
//!
//! No I/O and no clock: every function takes the date it works as of. Amounts here are
//! rupees as `f64` where the Python engine computes in float rupees, so results match it to
//! the last bit; callers turn them into [`dhan_domain::Paise`] where Python rounds.

mod lots;
mod returns;

pub use lots::{
    GRANDFATHERING_CUTOFF, GainsSummary, Lot, LotError, LotMatch, OpenLotGain, Sell, Unrealised,
    build_lots_sells, gains_summary, lot_unrealised, match_lots, match_lots_fifo, tax_cost_basis,
};
pub use returns::{absolute_return, cagr, compute_xirr, xirr};
