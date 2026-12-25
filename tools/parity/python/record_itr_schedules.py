"""Records the Python ITR schedules' answers on generated inputs, for dhan-itr to match.

Run by record.sh from the backend directory of the clone:
  uv run python -m record_itr_schedules <output json>

Inputs come from a fixed seed, so two runs write the same file. Covers taxes paid (checks,
rows, Form 26AS, AIS and challan merges), Schedules CFL, BFLA and 112A, and the advance-tax
periods. Pure functions only: no database, no network, and only made-up details.
"""
import copy
import dataclasses
import json
import random
import sys
from datetime import date, timedelta
from pathlib import Path

from app.engine.itr import schedule_taxes_paid as tp
from app.engine.itr.portfolio_facts import dividend_period, instalments_paid, split_dividends, split_gains
from app.engine.itr.schedule_112a import Schedule112ALot, build_schedule_112a
from app.engine.itr.schedule_bfla import build_schedule_bfla
from app.engine.itr.schedule_cfl import BroughtForwardLoss, build_schedule_cfl
from app.engine.tax_statement_parser import AnnualInformation, ChallanReceipt, Form26AS, TaxCredit
from app.schemas.itr_models import ReturnInput

rng = random.Random(20261227)
out = {"taxes": [], "cfl": [], "bfla": [], "s112a": [], "periods": []}


def money(top=3e5):
    return rng.choice([0.0, 0.0, round(rng.uniform(0, top), 2), float(rng.randrange(0, int(top))), 1.0, 0.5])


TANS = ["BLRA00000Z", " blra00000z ", "MUMA00000Z", "BAD", "", "BLRA0000Z", "BLRA٠٠٠٠٠Z"]
SECTIONS = ["194A", " 194 a", "194K", "193", "194", "192A", "194DA", "194J", "", "192"]
NAMES = ["", " ", "Test Bank", "Test Fund"]
DATES = ["2025-04-01", "2025-03-31", "2026-03-31", "2026-04-01", "2026-07-10", "", "bad", "2025W141"]


def challan():
    return {"bsr_code": rng.choice(["0000001", " 0000001 ", "000000A", "12345", "abc1234", "١٢٣4567"]),
            "date": rng.choice(DATES), "serial": rng.choice(["1", "00012", "123456", "", " 7 ", "x", "٣"]),
            "amount": money(2e5)}


def return_input():
    return {"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27", "regime": rng.choice(["new", "old"]),
            "salary": [{"employer_name": rng.choice(NAMES), "employer_tan": rng.choice(TANS),
                        "gross_salary": money(3e6), "tds": money(3e5), "total_taxable_income": money(2e6),
                        "professional_tax": rng.choice([0.0, 2500.0])} for _ in range(rng.randrange(0, 3))],
            "tds_credits": [{"deductor_name": rng.choice(NAMES), "tan": rng.choice(TANS), "section": rng.choice(SECTIONS),
                             "gross_amount": money(), "tds": money(3e4), "source": rng.choice(["", "", "26AS", "prefill"])}
                            for _ in range(rng.randrange(0, 4))],
            "tcs_credits": [{"collector_name": rng.choice(NAMES), "tan": rng.choice(TANS), "amount": money(2e4),
                             "source": rng.choice(["", "26AS"])} for _ in range(rng.randrange(0, 3))],
            "challans": [challan() for _ in range(rng.randrange(0, 3))],
            "other_income": {"savings_interest": money(), "other_interest": money(), "dividends": rng.choice([0.0, money()]),
                             "interest_on_it_refund": money(1e4),
                             **({"term_deposit_interest_override": money()} if rng.random() < 0.5 else {})},
            **({"ais": {k: money() for k in ("savings_interest", "deposit_interest", "other_interest",
                                              "refund_interest", "dividends")}} if rng.random() < 0.4 else {})}


def clean_input():
    """A return whose taxes paid can be filed, so the schedules are built."""
    doc = return_input()
    for f in doc["salary"]:
        f["employer_tan"] = rng.choice(["BLRA00000Z", "MUMA00000Z"])
    for t in doc["tds_credits"]:
        t.update(deductor_name="Test Bank", tan=rng.choice(["BLRA00000Z", " blra00000z "]),
                 section=rng.choice(["194A", " 194 a", "194K", "193", "194", "192A", "194DA"]))
        t["gross_amount"] = max(t["gross_amount"], t["tds"])
    for t in doc["tcs_credits"]:
        t.update(collector_name="Test Bank", tan="MUMA00000Z")
    for c in doc["challans"]:
        c.update(bsr_code=rng.choice(["0000001", " 0000001 "]), serial=rng.choice(["1", "00012", " 7 "]),
                 date=rng.choice(["2025-04-01", "2026-03-31", "2026-04-01", "2026-07-10"]))
    return doc


def credit():
    return TaxCredit(name=rng.choice(["Test Bank", "Test Employer", "Test Fund"]), tan=rng.choice(TANS[:3] + ["BLRA00000Z"]),
                     section=rng.choice(SECTIONS), gross=rng.choice([money(), -5.0]), tax=rng.choice([money(3e4), -1.0, 0.0]),
                     unconfirmed=rng.choice([0.0, 0.0, 1.0, 1.5, money(1e4)]))


def plain(doc):
    """The parts of the return a merge changes."""
    d = json.loads(doc.model_dump_json())
    return {k: d[k] for k in ("other_income", "ais", "tds_credits", "tcs_credits", "challans")}


for n in range(450):
    doc = return_input() if n % 2 else clean_input()
    inp = ReturnInput(**doc)
    interest, dividends = money(), money()
    case = {"in": doc, "interest": interest, "dividends": dividends,
            "problems": tp.problems(inp), "undeclared": tp.undeclared_income(inp, interest, dividends),
            "challan_keys": [list(tp.challan_key(c)) if c.serial.strip().isdigit() is False or c.serial.strip().isdecimal()
                             else None for c in inp.challans]}
    if not tp.problems(inp):
        case["build"] = {form: list(tp.build(inp, form)) for form in ("ITR-1", "ITR-2")}
    statement = Form26AS(pan="ZZZPZ9999Z", fy_label="2025-26", tds=[credit() for _ in range(rng.randrange(0, 4))],
                         tcs=[credit() for _ in range(rng.randrange(0, 3))], warnings=rng.choice([[], ["Test warning"]]))
    merged = ReturnInput(**copy.deepcopy(doc))
    notes = tp.merge_26as(merged, statement)
    case["26as"] = {"statement": dataclasses.asdict(statement), "notes": notes, "after": plain(merged)}
    ais = AnnualInformation(pan="ZZZPZ9999Z", fy_label="2025-26",
                            **{k: rng.choice([0.0, money(), doc["other_income"].get("other_interest", 0.0)])
                               for k in ("savings_interest", "deposit_interest", "other_interest", "refund_interest", "dividends")},
                            payers=rng.choice([{}, {"savings_interest": {"Test Bank": 1234.5}, "dividends": {"Test Fund": 10.0, "Other": 2.5}}]),
                            warnings=rng.choice([[], ["Test AIS warning"]]))
    merged = ReturnInput(**copy.deepcopy(doc))
    notes = tp.merge_ais(merged, ais)
    case["ais"] = {"statement": dataclasses.asdict(ais), "notes": notes, "after": plain(merged)}
    receipt = ChallanReceipt(pan="ZZZPZ9999Z", fy_label="2025-26", **{k: v for k, v in challan().items()})
    merged = ReturnInput(**copy.deepcopy(doc))
    try:
        tp.merge_challan(merged, receipt)
        case["challan"] = {"receipt": dataclasses.asdict(receipt), "after": plain(merged)}
    except ValueError:
        pass
    out["taxes"].append(case)

AYS = ["2017-18", "2018-19", "2020-21", "2023-24", "2024-25", "2025-26", "2026-27", "2027-28", "2025-2026"]
for _ in range(400):
    bf = [BroughtForwardLoss(rng.choice(["STCL", "LTCL"]), rng.choice(AYS), money(), rng.choice([money(), -1.0, 0.0]),
                             rng.choice(["", "2025-07-31", "2024-09-15"])) for _ in range(rng.randrange(0, 6))]
    args = {"current_ay": rng.choice(["2026-27", "2025-26"]), "setoff_stcl": money(), "setoff_ltcl": money(),
            "created_stcl": money(), "created_ltcl": money()}
    out["cfl"].append({"in": {"bf": [dataclasses.asdict(b) for b in bf], **args},
                       "out": build_schedule_cfl(brought_forward=bf, **args)})

BUCKETS = ("stcg_111a", "stcg_slab", "ltcg_112a", "ltcg_other_12_5")
for _ in range(300):
    cyl = {b: rng.choice([0.0, money(), -money()]) for b in BUCKETS}
    final = {b: rng.choice([0.0, money(), cyl[b]]) for b in BUCKETS}
    setoff = {"cf_stcl_used": money(), "cf_ltcl_used": money()}
    gti, salary, other = money(3e6), money(2e6), money()
    out["bfla"].append({"in": [cyl, final, setoff, gti, salary, other],
                        "out": build_schedule_bfla(cyl=cyl, final=final, setoff=setoff, gross_total_income=gti,
                                                   salary=salary, other_sources=other)})

ISINS = ["INE000A01011", "INE000B01012", "INE000C01013"]
for _ in range(500):
    lots = [Schedule112ALot(isin=rng.choice(ISINS), name="Test Share", units=rng.choice([1.0, 100.0, round(rng.uniform(0.001, 500), 3)]),
                            buy_date=date(2014, 1, 1) + timedelta(days=rng.randrange(0, 4000)),
                            cost_per_unit=round(rng.uniform(1, 3000), rng.choice([0, 2, 4])),
                            sale_price_per_unit=round(rng.uniform(1, 4000), rng.choice([0, 2, 4])),
                            fmv_31jan2018_per_unit=rng.choice([0.0, round(rng.uniform(1, 3000), 2)]),
                            transfer_expenses=rng.choice([0.0, round(rng.uniform(0, 200), 2), 0.00005, 12.34565]))
            for _ in range(rng.randrange(0, 6))]
    s = build_schedule_112a(lots)
    out["s112a"].append({"in": [{**dataclasses.asdict(l), "buy_date": l.buy_date.isoformat()} for l in lots],
                         "out": dataclasses.asdict(s)})

PERIOD_CELLS = ["Upto15Of6", "Upto15Of9", "Up16Of9To15Of12", "Up16Of12To15Of3", "Up16Of3To31Of3"]
for _ in range(500):
    start = date(2025, 4, 1)
    dated = [(start + timedelta(days=rng.randrange(0, 365)), rng.choice([money(), -money(), 0.5, 2.5, 10.4]))
             for _ in range(rng.randrange(0, 6))]
    left = rng.randrange(-10, 400000)
    typed = {c: rng.choice([0, 0.0, money(), 2.5]) for c in rng.sample(PERIOD_CELLS, rng.randrange(0, 4))}
    portfolio = {c: rng.choice([0.0, money(), 1.5]) for c in rng.sample(PERIOD_CELLS, rng.randrange(0, 5))}
    total = rng.choice([0, 100, rng.randrange(0, 400000), round(sum(portfolio.values()))])
    days = [start + timedelta(days=rng.randrange(-20, 400)) for _ in range(3)]
    periods = []
    for d in days:
        try:
            periods.append(dividend_period(d, 2025))
        except ValueError:
            periods.append(None)
    out["periods"].append({
        "dated": [[d.isoformat(), g] for d, g in dated], "left": left, "gains": split_gains(dated, left, 2025),
        "typed": typed, "portfolio": portfolio, "total": total, "dividends": split_dividends(total, typed, portfolio),
        "days": [d.isoformat() for d in days], "dividend_period": periods,
        "instalments": [[a.isoformat(), b.isoformat(), instalments_paid(a, b)] for a, b in
                        ((start + timedelta(days=rng.randrange(0, 900)), start + timedelta(days=rng.randrange(0, 900))) for _ in range(3))],
    })

Path(sys.argv[1]).write_text(json.dumps(out, ensure_ascii=False))
