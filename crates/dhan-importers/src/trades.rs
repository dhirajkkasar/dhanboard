//! What a trade on an Indian exchange is called here, whichever of the broker's files it
//! comes from (`app/importers/helpers/indian_trades.py`).

use dhan_domain::AssetType;
use jiff::civil::Date;

/// Gold ETFs traded on NSE: priced by their ticker and shown with gold.
pub const GOLD_ETF_SYMBOLS: [&str; 13] = [
    "GOLDBEES",
    "GOLDSHARE",
    "IPGETF",
    "PGULD",
    "GOLDCASE",
    "BSLGOLDETF",
    "LICMFGOLD",
    "KOTAKGOLD",
    "HDFCGOLD",
    "AXISGOLD",
    "NIPPONIGOLD",
    "SBIGOLD",
    "GOLD1D",
];

/// Sovereign gold bonds, gold ETFs, or other shares.
pub fn asset_type_of(symbol: &str) -> AssetType {
    let symbol = dhan_pytext::upper(dhan_pytext::strip(symbol));
    if symbol.starts_with("SGB") {
        AssetType::Sgb
    } else if GOLD_ETF_SYMBOLS.contains(&symbol.as_str()) {
        AssetType::Gold
    } else {
        AssetType::StockIn
    }
}

/// (ID, the ID it was stored under before). Exchanges use a trade number again on other
/// days, so the ID carries the date.
pub fn trade_ids(broker: &str, number: &str, day: Date, side: &str) -> (String, String) {
    (
        // `%Y` as Python's `strftime` on Linux writes it: a year before 1000 unpadded.
        format!(
            "{broker}_v2_{number}_{}{:02}{:02}_{side}",
            day.year(),
            day.month(),
            day.day()
        ),
        format!("{broker}_{number}"),
    )
}
