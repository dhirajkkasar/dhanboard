"""Records the Python app's return drafts (`assemble_draft`) on generated inputs.

Run by record.sh from the backend directory of the clone:
  uv run python -m record_itr_draft <output json>

Inputs come from a fixed seed, so two runs write the same file: a return, the tax summary
of the year's gains, interest and losses, foreign holdings and what the portfolio knows.
Pure functions only, and only made-up details.
"""
import json
import random
import sys
from datetime import date, timedelta
from pathlib import Path

from app.schemas.itr_models import ReturnInput
from app.services.itr_assembler import assemble_draft

rng = random.Random(20261229)
SECTIONS = ["Section80C", "Section80CCDEmployer", "Section80D", "Section80TTA", "Section80TTB", "Section80CCD1B"]
TEXT = ["", " ", "Test", " Test Co ", "a\x1cb", "x" * 60, "İ"]
PANS = ["ZZZPZ9999Z", "ZZZHZ9999Z", ""]
TANS = ["ZZZZ99999Z", "YYYY99999Y", ""]


def money(top=3e6):
    return rng.choice([0.0, 0.0, round(rng.uniform(0, top), 2), float(rng.randrange(0, int(top))),
                       rng.choice([250000.0, 1200000.0, 5000000.0, 10000000.0])])


def form16():
    f = {"employer_name": rng.choice(["", "Test Employer"]), "employer_tan": rng.choice(TANS),
         "employer_address": rng.choice(["", "5 Example Park"]), "employer_city": rng.choice(["", "Test City"]),
         "employer_state_code": rng.choice(["", "15"]), "employer_pin": rng.choice([None, 0, 999998]),
         "gross_salary": rng.choice([0.0, money(), money(5e6)]), "exemptions_10": rng.choice([0.0, money(4e5)]),
         "professional_tax": rng.choice([0.0, 2500.0]), "perquisites": rng.choice([0.0, money(2e5)]),
         "profits_in_lieu": rng.choice([0.0, money(1e5)]), "opted_out_115bac": rng.random() < 0.3,
         "tds": money(3e5), "chapter_via": {s: money(2e5) for s in rng.sample(SECTIONS, rng.randrange(0, 3))}}
    if rng.random() < 0.3:
        f["exemptions_10_new_regime"] = money(1e5)
    if rng.random() < 0.4:
        f["basic_salary"] = rng.choice([0.0, money(), money(3e6)])
    return f


def override():
    ov = {k: v for k, v in (
        ("asset", rng.choice(["ACME", "acme ", "Other", ""])), ("entity", rng.choice(["", "Acme Inc"])),
        ("name", rng.choice(["", "ACME"])), ("country", rng.choice(["", "UNITED STATES OF AMERICA", " SINGAPORE "])),
        ("address", rng.choice(["", "1 Example St"])), ("zip_code", rng.choice(["", "19801"])),
        ("peak", rng.choice([0, 2000.0, "1500", None])), ("closing", rng.choice([0, 1800.0, None])),
        ("initial", rng.choice([500.0, "700.5"])), ("gross_paid", rng.choice([0.0, 100.0])),
        ("gross_proceeds", rng.choice([0.0, 300.0])), ("acquire_date", rng.choice(["", "2023-05-10"])),
        ("currency", rng.choice(["INR", "inr", "USD"])), ("fx_rate", rng.choice([None, 83.5, "84"])),
    ) if rng.random() < 0.6}
    if ov.get("currency") == "USD" and ov.get("fx_rate") is None:
        ov["fx_rate"] = 83.0        # the bundled rates table is empty: a rate must be given
    return ov


def return_input():
    fy = rng.choice(["2025-26", "2025-26", "2024-25"])
    ay = f"{int(fy[:4]) + 1}-{int(fy[5:]) + 1:02d}"
    doc = {"member_id": 1, "fy_label": fy, "ay_label": ay, "regime": rng.choice(["new", "old"]),
           "residential_status": rng.choice(["RES", "RES", "NRI", "NOR"]), "company_director": rng.random() < 0.1,
           "unlisted_shares": rng.random() < 0.1, "pan": rng.choice(PANS), "name": rng.choice(TEXT),
           "salary": [form16() for _ in range(rng.randrange(0, 3))],
           "other_income": {"savings_interest": rng.choice([0.0, money(3e4)]), "other_interest": money(2e5),
                            "interest_on_it_refund": rng.choice([0.0, 1200.0]), "dividends": money(1e5),
                            "term_deposit_interest_override": rng.choice([None, None, 0.0, 60000.0]),
                            "dividend_quarters": rng.choice([{}, {"Upto15Of6": 100.0, "Upto15Of9": 50.5}])},
           "deductions": {"section_80c": [{"amount": money(1e5)} for _ in range(rng.randrange(0, 2))],
                          "other": {s: money(1e5) for s in rng.sample(SECTIONS, rng.randrange(0, 3))}},
           "foreign": {"dividends": rng.choice([0.0, 0.0, money(5e4)]), "tax_paid_abroad": rng.choice([0.0, money(1e4)]),
                       "country": rng.choice(["", "UNITED STATES OF AMERICA"]), "tin": rng.choice(["", "000-00-0000"]),
                       "relief_section": rng.choice(["90", "91"]),
                       "fa_asset_overrides": [override() for _ in range(rng.randrange(0, 3))]},
           "tds_credits": [{"tan": rng.choice(TANS), "section": rng.choice(["194A", "194"]), "gross_amount": money(1e5),
                            "tds": money(1e4)} for _ in range(rng.randrange(0, 2))],
           "challans": [{"bsr_code": "0000001", "date": rng.choice(["2025-09-15", "2026-06-20"]), "serial": "1",
                         "amount": money(5e4)} for _ in range(rng.randrange(0, 2))],
           "filing": {"kind": rng.choice(["original", "late"])}}
    if rng.random() < 0.3:
        doc["own_losses"] = rng.sample(["stcl", "ltcl"], rng.randrange(0, 3))
        doc["prefill"] = {"savings_interest": money(3e4), "dividends": money(1e5), "has_losses": rng.random() < 0.7,
                          "salary": [{"employer_tan": rng.choice(TANS), "gross_salary": money(), "tds": money(1e5)}],
                          "losses": [{"loss_type": rng.choice(["STCL", "LTCL"]), "ay_label": rng.choice(["2023-24", "2018-19"]),
                                      "amount": money(3e5), "filing_date": "2023-07-01"} for _ in range(rng.randrange(0, 3))]}
    if rng.random() < 0.3:
        doc["assets_liabilities"] = {"deposits": money(1e6), "savings": rng.choice([None, money(1e5)]),
                                     "confirmed_fy": fy, "typed": rng.sample(["deposits", "shares"], rng.randrange(0, 2))}
    return doc


FY_START = [2025]


def day(span=360):
    return date(FY_START[0], 4, 1) + timedelta(days=rng.randrange(0, span))


def asset(long):
    gain = rng.choice([0.0, money(5e5), -money(2e5), 0.4, -0.6, 1e-7])
    a = {"asset_id": rng.randrange(1, 9), "asset_name": rng.choice(["ACME", "Test Fund", "", None]),
         "asset_type": rng.choice(["STOCK_IN", "MF", "STOCK_US", "RSU", "GOLD", None]), "gain": gain,
         "is_slab": rng.random() < 0.2}
    roll = rng.random()
    if roll < 0.7:
        a["sale_value"] = max(0.0, gain) + money(1e6)
    elif roll < 0.85:
        a["sale_value"] = None
    if rng.random() < 0.7 and gain > 0:
        parts = rng.randrange(1, 3)
        a["dated"] = [(day().isoformat(), round(gain / parts, 2)) for _ in range(parts)]
    if long:
        a["ltcg_exempt_eligible"] = rng.random() < 0.6
        a["isin"] = rng.choice(["", "INE000A00000"])
        if a["ltcg_exempt_eligible"] and gain > 0 and rng.random() < 0.7:
            units = float(rng.randrange(1, 50))
            buy = rng.choice([date(2017, 6, 1), date(2019, 3, 4), date(2022, 1, 10)])
            sell_price = round(rng.uniform(100, 900), 2)
            a["ltcg_lots"] = [{"buy_date": buy.isoformat(), "units": units, "sell_price_per_unit": sell_price,
                               "buy_price_per_unit": round(sell_price - gain / units, 4),
                               "jan31_2018_price": rng.choice([None, 0.0, round(sell_price * 0.8, 2)])}]
    return a


def carried():
    row = {"fy_label": rng.choice(["2022-23", "2023-24", "2019-20"]), "remaining_inr": money(3e5),
           "date_of_filing": rng.choice([None, "", "2023-07-28"])}
    if rng.random() < 0.7:
        row["amount_inr"] = money(3e5)
    return row


def summary():
    s = {"stcg": {"assets": [asset(False) for _ in range(rng.randrange(0, 3))]},
         "ltcg": {"assets": [asset(True) for _ in range(rng.randrange(0, 3))]},
         "interest": {"assets": [{"asset_type": rng.choice(["FD", "EPF", "SGB", "RD"]), "interest": money(1e5)}
                                 for _ in range(rng.randrange(0, 3))]}}
    for _ in range(rng.choice([0, 0, 1])):
        for k in rng.sample(["stcl", "ltcl"], rng.randrange(1, 3)):
            s.setdefault("carryforward_opening", {})[k] = [carried() for _ in range(rng.randrange(1, 3))]
    return s


def holdings():
    return [{"asset_id": 1, "name": rng.choice(["ACME", "Other"]), "identifier": rng.choice(["ACME", ""]),
             "units_opening": 10.0, "units_closing": rng.choice([0.0, 10.0, 2.5]), "first_acquired": "2023-03-01",
             "initial_inr": money(1e5), "gross_proceeds_inr": rng.choice([0.0, money(1e5)])}
            for _ in range(rng.choice([0, 0, 1, 2]))]


def portfolio():
    if rng.random() < 0.3:
        return {}
    return {"dividends": rng.choice([{}, {"Upto15Of6": 200.0, "Up16Of12To15Of3": money(5e3)}]),
            "vests": rng.choice([0.0, 0.0, money(3e5)]),
            "assets": rng.choice([{}, {"deposits": money(1e6), "shares": money(1e6), "immovable": [
                {"description": "Lake View", "amount": money(1e7), "pin": rng.choice([999999, 999001])}],
                "sources": {"deposits": ["Fixed and recurring deposits in the tracker"]}}]),
            "asset_notes": rng.choice([[], ["Lake View is on your Family page without a cost"]])}


def simple(case):
    """A plain salaried return, as most are: ITR-1 unless something else needs ITR-2."""
    doc = case["in"]
    doc.update(residential_status="RES", company_director=False, unlisted_shares=False)
    doc["foreign"] = {}
    doc.pop("prefill", None)
    case["summary"] = {"interest": case["summary"]["interest"]}
    case["holdings"] = []


def case():
    """One generated return, with its year's summary, holdings and portfolio."""
    doc = return_input()
    FY_START[0] = int(doc["fy_label"][:4])
    c = {"in": doc, "summary": summary(), "holdings": holdings(), "portfolio": portfolio()}
    if rng.random() < 0.4:
        simple(c)
    return c


def draft_of(c):
    """The Python app's draft for a case, with its summary's dates as dates."""
    inp = ReturnInput(**c["in"])
    s = json.loads(json.dumps(c["summary"]))
    for term in ("stcg", "ltcg"):
        for a in s.get(term, {}).get("assets", []):
            if "dated" in a:
                a["dated"] = [(date.fromisoformat(d), g) for d, g in a["dated"]]
    return inp, assemble_draft(inp, s, foreign_holdings=c["holdings"], portfolio=c["portfolio"])


def main():
    out = {"drafts": []}
    for _ in range(500):
        c = case()
        try:
            _, draft = draft_of(c)
            c["out"] = {"ok": json.loads(json.dumps(draft.to_json_dict(), default=str))}
        except ValueError as exc:
            c["out"] = {"error": str(exc)}
        out["drafts"].append(c)
    Path(sys.argv[1]).write_text(json.dumps(out, ensure_ascii=False, separators=(",", ":")))


if __name__ == "__main__":
    main()
