//! Pure portfolio and tax maths: lots, XIRR, capital gains, slab tax, deposits, goals,
//! retirement.
//!
//! No I/O and no clock: every function takes the date it works as of. Amounts here are
//! rupees as `f64` where the Python engine computes in float rupees, so results match it to
//! the last bit; callers turn them into [`dhan_domain::Paise`] where Python rounds.

mod allocation;
mod benchmark;
mod capital_gains;
mod deposits;
pub mod epf;
pub mod family;
mod goals;
mod harvest;
mod history;
mod income_tax;
mod lots;
pub mod retirement;
mod returns;

pub use allocation::{
    ClassShare, TARGET_CLASSES, TargetRow, allocation, check_targets, compare_with_targets,
    top_movers,
};
pub use benchmark::{MirrorError, Mirrored, mirror};
pub use capital_gains::{
    Bucket, CrossSetOff, PerBucket, SetOff, SetOffApplied, apply_setoff, bucket_for, py_quantize,
    whole_rupees,
};
pub use deposits::{
    applicable_rate, calendar_months, deposit_maturity, fd_current_value, fd_maturity, is_pension,
    latest_by_date, rd_maturity, years_between,
};
pub use epf::{EpfYear, taxable_interest};
pub use goals::{GoalProjection, GoalStatus, project};
pub use harvest::{
    HarvestLot, LossSale, ProfitSale, Sale, loss_opportunities, losses_by_bucket,
    profit_opportunities,
};
pub use history::{TrackedHolding, net_put_in, tracked_since};
pub use income_tax::{
    LTCG_EXEMPTION_LIMIT, TaxComputation, apply_ltcg_exemption, basic_exemption, capital_gains_tax,
    classify_holding, income_tax, next_advance_tax_date, rebate_87a, slab_tax, surcharge,
};
pub use lots::{
    GRANDFATHERING_CUTOFF, GainsSummary, Lot, LotError, LotMatch, OpenLotGain, Sell, Unrealised,
    build_lots_sells, gains_summary, lot_unrealised, match_lots, match_lots_fifo, tax_cost_basis,
};
pub use returns::{absolute_return, cagr, compute_xirr, xirr};
