"""Records how the Python app reads its bundled rules, for dhan-rules to match.

Run by record.sh from the backend directory of the clone:
  uv run python -m record_rules <output json>

Writes the capital-gains rule resolved for every bundled financial year, asset type, tax
class, a set of ISINs and purchase dates; the income-tax blocks as the app loads them; and
how each mutual fund in the bundled scheme list is classified. Uses only the bundled files
of the clone (no database, no network, no personal data).
"""
import dataclasses
import hashlib
import json
import sys
from datetime import date
from pathlib import Path

from app.engine import mf_scheme_lookup
from app.engine.income_tax import load_income_tax_config
from app.engine.itr.rules import income_tax_rules
from app.engine.itr.tax_compute import load_itr_rates
from app.engine.mf_classifier import classify_mf, fund_tax_class
from app.engine.tax_engine import TaxRuleResolver

RULES_DIR = Path("app/config/tax_rates")
TYPES = ["STOCK_IN", "STOCK_US", "MF", "FD", "RD", "PPF", "EPF", "NPS", "GOLD", "SGB",
         "REAL_ESTATE", "RSU"]
CLASSES = [None, "EQUITY", "DEBT", "GOLD", "REAL_ESTATE", "NON_EQUITY", "NON_EQUITY_LISTED"]
# S&P 500 index fund, US fund of funds, Nifty 50 index fund, liquid fund, gold ETF, overseas
# bond fund of funds, an ISIN that is in no list, and a name that is no ISIN.
ISINS = [None, "INF247L01AG2", "INF959L01FV0", "INF789F01XA0", "INF789F1AD46", "INF204KB17I5",
         "INF740KA1UG2", "INF000000000", "MyCoins"]
BOUGHT = [None, date(2019, 6, 1), date(2023, 3, 31), date(2023, 4, 1)]


def label(d):
    return d.isoformat() if d else ""


out = {"capital_gains": {}, "income_tax": {}, "schemes": {}}
resolver = TaxRuleResolver(RULES_DIR)
years = sorted(p.stem for p in RULES_DIR.glob("*.yaml"))
out["years"] = years
for fy in years:
    for t in TYPES:
        for c in CLASSES:
            for isin in ISINS:
                for bought in BOUGHT:
                    key = "|".join([fy, t, c or "", isin or "", label(bought)])
                    try:
                        r = resolver.resolve(fy, t, asset_class=c, isin=isin, buy_date=bought)
                        out["capital_gains"][key] = [r.stcg_days, r.stcg_rate_pct, r.ltcg_rate_pct,
                                                     r.ltcg_exemption_inr, r.ltcg_exempt_eligible]
                    except KeyError:
                        out["capital_gains"][key] = None
    out["income_tax"][fy] = {
        regime: {
            "config": dataclasses.asdict(load_income_tax_config(fy, RULES_DIR, regime)),
            "rules": income_tax_rules(fy, regime, RULES_DIR),
        }
        for regime in ("new", "old")
    }
    out["income_tax"][fy]["itr_rates"] = dataclasses.asdict(load_itr_rates(fy, RULES_DIR))

table = mf_scheme_lookup._load()
lines = "".join(f"{isin}\t{code}\t{cat}\t{name}\n" for isin, (code, cat, name) in sorted(table.items()))
out["schemes"]["count"] = len(table)
out["schemes"]["sha256"] = hashlib.sha256(lines.encode()).hexdigest()
out["schemes"]["fund_tax_class"] = {
    isin: fund_tax_class(cat, name)
    for isin, (code, cat, name) in sorted(table.items()) if fund_tax_class(cat, name)
}
out["schemes"]["classify_mf"] = {
    cat: classify_mf(cat).value for cat in sorted({cat for _, cat, _ in table.values()})
}
Path(sys.argv[1]).write_text(json.dumps(out, sort_keys=True, indent=0, separators=(",", ":")) + "\n")
