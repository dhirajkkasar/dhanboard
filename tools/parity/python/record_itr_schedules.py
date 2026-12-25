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
from app.engine.itr import assets_liabilities as al
from app.engine.itr.family_assets import FamilyCard, amount, family_assets, owed_on
from app.engine.itr.foreign_valuation import parse_sbi_rates
from app.engine.itr.schedule_fa import ForeignAssetRow, build_schedule_fa, calendar_year_window
from app.engine.itr.schedule_fsi import ForeignIncomeRow, build_schedule_fsi, build_schedule_tr1
from app.engine.itr.portfolio_facts import dividend_period, instalments_paid, split_dividends, split_gains
from app.engine.itr.schedule_112a import Schedule112ALot, build_schedule_112a
from app.engine.itr.schedule_bfla import build_schedule_bfla
from app.engine.itr.schedule_cfl import BroughtForwardLoss, build_schedule_cfl
from app.engine.tax_statement_parser import AnnualInformation, ChallanReceipt, Form26AS, TaxCredit
from app.schemas.itr_models import ReturnInput

rng = random.Random(20261227)
out = {"taxes": [], "cfl": [], "bfla": [], "s112a": [], "periods": [], "foreign": [], "al": [], "family": [], "sbi": []}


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

# ── part 2: foreign assets and income, Schedule AL, the Family page ───────────
COUNTRIES = ["UNITED STATES OF AMERICA", "usa", " United  States ", "SINGAPORE", "UNITED KINGDOM", "Vietnam", "ATLANTIS", "",
             "south korea", "CZECH REPUBLIC", "Canada", "it's", "IRELAND"]


def attempt(make):
    try:
        return {"ok": make()}
    except ValueError as exc:
        return {"error": str(exc)}


for _ in range(400):
    fa_rows = [ForeignAssetRow(country=rng.choice(COUNTRIES), entity=rng.choice(["", "Acme Inc"]),
                               address=rng.choice(["", "1 Example St"]), zip_code=rng.choice(["", "98109-5210", "981095210", " 19801 ", "SW1A 2AA", "٩٨١٠٩-٥٢١٠"]),
                               nature=rng.choice(["", "LISTED FOREIGN COMPANY"]), acquire_date=rng.choice(["", "2023-05-10"]),
                               initial=money(1e6), peak=money(1e6), closing=money(1e6), gross_paid=money(), gross_proceeds=money())
               for _ in range(rng.randrange(0, 3))]
    fsi_rows = [ForeignIncomeRow(country=rng.choice(COUNTRIES), tin=rng.choice(["", "000-00-0000"]), dividends=money(),
                                 tax_paid_abroad=rng.choice([0.0, money(5e4), -5.0]), tax_payable_inr=rng.choice([0.0, money(5e4)]),
                                 relief_section=rng.choice(["90", "90A", "91", "89", ""]),
                                 relief_inr=rng.choice([None, None, money(5e4), -1.0]))
                for _ in range(rng.randrange(0, 3))]
    fy = rng.choice(["2025-26", "2024-25", "2025-2026", " 2025-26"])
    out["foreign"].append({
        "fa": [dataclasses.asdict(r) for r in fa_rows], "fsi": [dataclasses.asdict(r) for r in fsi_rows], "fy": fy,
        "window": attempt(lambda: [d.isoformat() for d in calendar_year_window(fy)]),
        "fa_out": attempt(lambda: build_schedule_fa(fa_rows, calendar_year=2025)),
        "fsi_out": attempt(lambda: build_schedule_fsi(fsi_rows)), "tr1_out": attempt(lambda: build_schedule_tr1(fsi_rows)),
    })


def property_in():
    return {"description": rng.choice(["", "Lake View", "Plot"]), "line1": rng.choice(["", "A-1"]), "area": rng.choice(["", "Baner"]),
            "city": rng.choice(["", "Pune"]), "state_code": rng.choice(["", "27", "7", "-1"]), "pin": rng.choice([None, 0, 411045]),
            "amount": rng.choice([0.0, money(1e7)])}


for _ in range(400):
    doc = {"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27",
           "address": {"pin": rng.choice([None, 0, 411001, 560038]), "state_code": rng.choice(["27", "29", ""])}}
    if rng.random() < 0.85:
        doc["assets_liabilities"] = {
            **{k: money(1e6) for k in ("deposits", "shares", "insurance", "loans_given", "cash", "jewellery", "art", "vehicles", "liabilities")},
            "savings": rng.choice([None, money()]), "immovable": [property_in() for _ in range(rng.randrange(0, 3))],
            "typed": rng.sample(["deposits", "shares", "immovable", "vehicles", "liabilities"], rng.randrange(0, 3)),
            "confirmed_fy": rng.choice(["2025-26", "2025-26", "2024-25", ""])}
    inp = ReturnInput(**doc)
    found = {k: money(1e6) for k in rng.sample(["deposits", "shares", "insurance", "jewellery", "vehicles", "liabilities"], rng.randrange(0, 5))}
    if rng.random() < 0.6:
        found["immovable"] = [{"description": rng.choice(["Lake View", "Plot", "Farm"]), "amount": money(1e7),
                               **({"pin": rng.choice([411045, 560001, 0])} if rng.random() < 0.7 else {})}
                              for _ in range(rng.randrange(0, 3))]
    lacking = rng.choice([[], ["Lake View is on your Family page without a cost"]])
    filed = rng.choice([{}, {"MovableAsset": {"DepositsInBank": 5, "CashInHand": 7}, "LiabilityInRelatAssets": 9,
                             "ImmovableDetails": [{"Description": "Home", "Amount": 100, "AddressAL": {"ResidenceNo": "A-1", "PinCode": 411045}}]},
                        {"MovableAsset": None, "ImmovableDetails": None}])
    out["al"].append({"in": doc, "found": found, "lacking": lacking, "filed": filed,
                      "required": [[t, al.required("2025-26", t)] for t in (0.0, 5_000_000.0, 5_000_001.0)],
                      "problems": al.problems(inp), "notes": al.notes(inp, found, lacking),
                      "with_state": al.with_state(found, inp.address),
                      "schedule": al.schedule(inp.assets_liabilities) if inp.assets_liabilities else None,
                      "from_filed": al.from_filed(filed, "2025-26")})

FIELD_VALUES = {
    "Cost": ["1 cr", "₹25,00,000", "", "abc", "6 lakh", "0", "1.5 crore", 500000, "٢٥ lakh"],
    "Share": ["40%", "", "150%", "33.333333%", "0.00001"],
    "Owners": ["A / B", "A and B", "Anand", "", "A, B", "AND"],
    "Date Acquired": ["09/11/2020", "01/04/2026", "2020-1-5", "5 Nov 2020", "5 november 2020", "31/02/2020", "bad", " 5/ 4/2026"],
    "Address": ["A-1, Lake Road, Baner, Pune 411045", "A-1, Baner, Pune 411 045.", "Pune 411045", "A, B, C 1234567", "x, y, z 411045x", ""],
    "Bought On": ["2026-05-01", "", "2020-01-01"],
    "Status": ["Open", "Closed", "", "PAID"],
    "Started On": ["04/11/2023", "2026-05-01", "", "1 Apr 2025"],
    "Balance Owed": ["1,00,000", "", "5 lakh"],
    "Balance As Of": ["30/04/2026", "31/03/2026", "15-01-2026", ""],
    "Interest Rate": ["12%", "8.5", "", "12.345678%"],
    "EMI": ["11,000", "", "0"],
    "Amount": ["1,05,000", "", "₹25,00,000"],
    "Type": ["Life Insurance", "Health Insurance", ""],
    "Annual Premium": ["14,000", "", "1.5 lakh"],
}
for _ in range(500):
    cards = []
    for _ in range(rng.randrange(0, 5)):
        category = rng.choice(["PROPERTY", "VEHICLE", "LOAN", "INSURANCE", "OTHER"])
        label = rng.choice(["Lake View", "Car", "Top-up", "Term plan", "Health", "lake view flat", "Farm"])
        fields = {(k.lower() if rng.random() < 0.2 else k): rng.choice(v) for k, v in rng.sample(list(FIELD_VALUES.items()), rng.randrange(0, 8))}
        cards.append(FamilyCard(category, label, fields))
    tracked = [{"description": rng.choice(["Lake View Flat 1", "Plot", "Farm House"]), "amount": money(1e7)} for _ in range(rng.randrange(0, 3))]
    end = date(2026, 3, 31)
    result = family_assets(cards, end, [dict(t) for t in tracked])
    out["family"].append({"cards": [[c.category, c.label, c.fields] for c in cards], "tracked": tracked,
                          "out": dataclasses.asdict(result)})
for text in list(FIELD_VALUES["Cost"]) + ["Rs 7 lakh", "11L", "1,2,3.45 Crores", "x 12 lakhs y", "١٢ lac"]:
    out["family"].append({"amount": [text, amount(text)]})
out["family"].append({"owed_on": [[b, d.isoformat(), r, e, owed_on(b, d, r, e, date(2026, 3, 31))]
                                   for b, d, r, e in ((100000.0, date(2026, 4, 30), 12.0, 11000.0), (109900.99, date(2026, 2, 28), 12.0, 11000.0),
                                                      (5e5, date(2024, 1, 31), 9.5, 12000.0), (10000.0, date(2026, 1, 31), 12.0, 11000.0))]})

for _ in range(100):
    lines = ["DATE,TT BUY"] if rng.random() < 0.9 else ["\ufeffDATE,TT BUY"]
    day, rate = date(2025, 1, 1), 83.0
    for _ in range(rng.randrange(0, 40)):
        day += timedelta(days=rng.randrange(1, 4))
        rate += rng.uniform(-0.3, 0.3)
        value = rng.choice([f"{rate:.2f}", f"{rate:.2f}", f"{rate * 10:.2f}", "", "x", "0", f" {rate:.2f} "])
        lines.append(f"{rng.choice([day.isoformat(), day.isoformat() + ' 10:00:00', 'bad'])},{value}")
    text = "\n".join(lines)
    out["sbi"].append({"text": text, "out": attempt(lambda: [[d.isoformat(), v] for d, v in parse_sbi_rates(text).items()])})

Path(sys.argv[1]).write_text(json.dumps(out, ensure_ascii=False))
