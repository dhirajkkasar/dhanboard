"""Records the Python tax engine's answers on generated inputs, for dhan-engine to match.

Run by record.sh from the backend directory of the clone:
  uv run python -m record_tax_engine <output json>

Inputs come from a fixed seed, so two runs write the same file. Covers slab tax, rebate,
surcharge and cess for every bundled year and both regimes; tax on capital gains; whole-rupee
rounding; the set-off of capital losses; and tax-harvesting suggestions. Pure functions only:
no database, no network, made-up figures.
"""
import dataclasses
import json
import random
import sys
from datetime import date, timedelta
from pathlib import Path

from app.engine.capital_gains import BUCKETS, apply_setoff, whole_rupees
from app.engine.income_tax import (
    basic_exemption, compute_capital_gains_tax, compute_income_tax, load_income_tax_config,
)
from app.engine.tax_harvest import loss_opportunities, profit_opportunities

RULES = Path("app/config/tax_rates")
rng = random.Random(20261225)
out = {"income_tax": [], "cg_tax": [], "whole_rupees": [], "setoff": [], "harvest": []}

years = sorted(p.stem for p in RULES.glob("*.yaml"))
incomes = [0.0, 1.0, 250000.0, 300000.0, 400000.0, 500000.0, 500001.0, 700000.0, 1200000.0,
           1200000.5, 1275000.0, 5000000.0, 5000001.0, 10000001.0, 20000001.0, 50000001.0]
incomes += [round(rng.uniform(0, 7e7), rng.choice([0, 2])) for _ in range(40)]
for fy in years:
    for regime in ("new", "old"):
        config = load_income_tax_config(fy, RULES, regime)
        out["income_tax"].append({"fy": fy, "regime": regime, "basic_exemption": basic_exemption(config),
                                  "cases": [[i, dataclasses.astuple(compute_income_tax(i, config))]
                                            for i in incomes]})
        out["cg_tax"].append({"fy": fy, "regime": regime, "cases": [
            [t, i, list(compute_capital_gains_tax(t, i, config))]
            for t, i in ((rng.uniform(0, 3e6), rng.choice(incomes)) for _ in range(30))]})

specials = [0.5, 1.5, 2.5, -0.5, -1.5, -0.3, -0.0, 0.0, 1e-5, -1e-5, 0.49999999999999994, 2.675,
            1234567.5, 1e15 + 0.5, 1e16, 9007199254740993.0, 125000.4999, 0.1 + 0.2]
values = specials + [rng.uniform(-1e7, 1e7) for _ in range(300)] + [rng.randrange(-10**7, 10**7) / 2 for _ in range(100)]
out["whole_rupees"] = [[v, whole_rupees(v)] for v in values]


def amounts():
    return {b: rng.choice([0.0, 0.0, round(rng.uniform(0, 4e5), 2), float(rng.randrange(0, 300000))]) for b in BUCKETS}


for _ in range(400):
    gains, losses = amounts(), amounts()
    cf_stcl = rng.choice([0.0, round(rng.uniform(0, 3e5), 2)])
    cf_ltcl = rng.choice([0.0, round(rng.uniform(0, 3e5), 2)])
    stcg, ltcg, applied, unused, cyl, net = apply_setoff(gains, losses, cf_stcl, cf_ltcl)
    out["setoff"].append({"in": [gains, losses, cf_stcl, cf_ltcl],
                          "out": [stcg, ltcg, applied, unused, cyl, net]})

TYPES = ["STOCK_IN", "MF", "STOCK_US", "RSU", "SGB", "NPS", "GOLD"]


def lots():
    rows = []
    for asset_id in range(1, rng.randint(2, 6)):
        asset_type = rng.choice(TYPES)
        for _ in range(rng.randint(1, 5)):
            units = rng.choice([float(rng.randint(1, 200)), round(rng.uniform(0.5, 500), 3)])
            gain = rng.choice([None, round(rng.uniform(-50000, 90000), 2)])
            short = rng.random() < 0.4
            rows.append({
                "asset_id": asset_id, "asset_name": f"Asset {asset_id}", "asset_type": asset_type,
                "asset_class": "EQUITY",
                "buy_date": (date(2022, 1, 1) + timedelta(days=rng.randint(0, 1400))).isoformat(),
                "units": units, "unrealised_gain": gain,
                "current_value": round(units * rng.uniform(10, 900), 2),
                "ltcg_exempt_eligible": asset_type in ("STOCK_IN", "MF") and rng.random() < 0.9,
                "is_short_term": short, "stcg_slab": rng.random() < 0.3, "ltcg_slab": rng.random() < 0.2,
            })
    return rows


RATES = {"stcg_111a": 0.2, "stcg_slab": 0.3, "ltcg_112a": 0.125, "ltcg_other_12_5": 0.125}
for _ in range(150):
    rows = lots()
    today = date(2025, 1, 1) + timedelta(days=rng.randint(0, 700))
    left = rng.choice([0.0, 125000.0, round(rng.uniform(0, 125000), 2)])
    out["harvest"].append({
        "lots": rows, "today": today.isoformat(), "exemption_left": left,
        "profit": profit_opportunities(rows, left, lambda g: g * 0.125, today),
        "loss": loss_opportunities(rows, lambda b: sum(v * RATES[k] for k, v in b.items())),
    })

Path(sys.argv[1]).write_text(json.dumps(out, sort_keys=True, indent=0, separators=(",", ":")) + "\n")
