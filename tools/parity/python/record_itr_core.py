"""Records the Python ITR core's answers on generated inputs, for dhan-itr to match.

Run by record.sh from the backend directory of the clone:
  uv run python -m record_itr_core <output json>

Inputs come from a fixed seed, so two runs write the same file. Covers the whole-return tax
for both regimes and every bundled year, the comparison of regimes, salary, Chapter VI-A
claims and limits, the tax estimate, the choice of form, the filing type and the identity
checks. Pure functions only: no database, no network, and only made-up details.
"""
import dataclasses
import json
import random
import sys
from datetime import date, timedelta
from pathlib import Path

from app.engine.capital_gains import BUCKETS
from app.engine.income_tax import load_income_tax_config
from app.engine.itr import deductions, filing, identity
from app.engine.itr.form_selector import FormSelectionInput, select_form
from app.engine.itr.salary import salary_parts
from app.engine.itr.tax_compute import IncomeBuckets, compare_regimes, compute_return_tax, load_itr_rates
from app.engine.tax_estimate import YearIncome, estimate_tax
from app.schemas.itr_models import ReturnInput

RULES = Path("app/config/tax_rates")
rng = random.Random(20261226)
years = sorted(p.stem for p in RULES.glob("*.yaml"))
out = {"tax": [], "compare": [], "returns": [], "estimate": [], "form": []}


def money(top=3e6):
    return rng.choice([0.0, 0.0, round(rng.uniform(0, top), 2), float(rng.randrange(0, int(top))),
                       rng.choice([250000.0, 400000.0, 1200000.0, 1250000.0, 5000000.0, 10000000.0])])


def buckets():
    return {f.name: (money(3e7) if rng.random() < 0.15 else money()) if rng.random() < 0.6 else 0.0
            for f in dataclasses.fields(IncomeBuckets)}


for _ in range(1200):
    fy, regime = rng.choice(years), rng.choice(["new", "old"])
    b = buckets()
    opts = {"ftc_inr": rng.choice([0.0, 0.0, money(2e5)]), "chapter_via_inr": rng.choice([0.0, money(3e5)]),
            "resident": rng.random() < 0.85, "individual": rng.random() < 0.85, "round_income": rng.random() < 0.8}
    t = compute_return_tax(IncomeBuckets(**b), fy, regime, **opts)
    out["tax"].append({"fy": fy, "regime": regime, "buckets": b, "options": opts, "out": dataclasses.asdict(t)})

for _ in range(300):
    fy, b = rng.choice(years), buckets()
    cv = {"new": rng.choice([0.0, money(1e5)]), "old": money(3e5)}
    sal = {"new": money(), "old": money()} if rng.random() < 0.5 else None
    ftc, res, ind = rng.choice([0.0, money(1e5)]), rng.random() < 0.9, rng.random() < 0.9
    c = compare_regimes(IncomeBuckets(**b), fy, chapter_via=cv, salary=sal, ftc_inr=ftc, resident=res, individual=ind)
    out["compare"].append({"fy": fy, "buckets": b, "chapter_via": cv, "salary": sal, "ftc": ftc,
                           "resident": res, "individual": ind, "out": c})

# ── returns: salary, deductions, identity, filing ─────────────────────────────
SECTIONS = ["Section80C", "Section80CCC", "Section80CCDEmployeeOrSE", "Section80CCD1B", "Section80CCDEmployer",
            "Section80D", "Section80E", "Section80G", "Section80TTA", "Section80TTB", "Section80EEA",
            "AnyOthSec80CCH", "Section80U", "TotalChapVIADeductions"]
TEXT = ["", " ", "Test", " Test Co ", "a\x1cb", "T\u0130", "x" * 60, "İ", "a b", "\u00a0Asha\u00a0"]
PANS = ["ABCPE1234F", "ABCHE1234F", " abche1234f ", "ABCPX1234F", "", "BAD", "AAAPA0000A"]


def text():
    return rng.choice(TEXT)


def form16():
    f = {"employer_name": rng.choice(["", "Test Employer"]), "employer_tan": rng.choice(["BLRA00000Z", "MUMA00000Z", ""]),
         "gross_salary": rng.choice([0.0, money(), money(5e6)]), "exemptions_10": rng.choice([0.0, money(4e5)]),
         "professional_tax": rng.choice([0.0, 2500.0, 2400.4]), "perquisites": rng.choice([0.0, money(2e5)]),
         "profits_in_lieu": rng.choice([0.0, money(1e5)]), "total_taxable_income": money(),
         "opted_out_115bac": rng.random() < 0.3, "tds": money(3e5),
         "chapter_via": {s: rng.choice([0.0, money(3e5)]) for s in rng.sample(SECTIONS, rng.randrange(0, 5))}}
    if rng.random() < 0.3:
        f["exemptions_10_new_regime"] = money(1e5)
    if rng.random() < 0.4:
        f["basic_salary"] = rng.choice([0.0, money(), money(3e6)])
    return f


def health():
    return {"self_premium": rng.choice([0.0, money(4e4)]), "self_insurer": rng.choice(["", " Test Insurer "]),
            "self_policy": rng.choice(["", "H-1"]), "self_checkup": rng.choice([0.0, 4000.0, 7000.0]),
            "parents_premium": rng.choice([0.0, money(8e4)]), "parents_insurer": rng.choice(["", "Test Insurer"]),
            "parents_policy": rng.choice(["", "H-2"]), "parents_checkup": rng.choice([0.0, 3000.0, 6000.0]),
            "parents_senior": rng.random() < 0.5}


def address():
    return {"line1": text(), "line2": text(), "building": text(), "road": text(), "city": text(),
            "state_code": rng.choice(["29", " 7 ", "0", "38", "Karnataka", "", "29.0", "+7", "1_0", "٢٩", "\u0663"]),
            "pin": rng.choice([None, 0, 560038, 12, 1234567, -560038, 100000]),
            "mobile": rng.choice([None, "", "9999999999", "99999 99999", "12345", "+91 99999-99999"]),
            "email": rng.choice([None, "", "taxpayer@example.com", " a@example.org ", "a@b", "a b@example.com", "a\x1c@example.com"])}


def bank():
    return {"bank_name": text(), "account_number": rng.choice(["", "123456789", " 000123 "]),
            "ifsc": rng.choice(["TEST0000001", "test0000001", "BAD", "TEST1000001", " TEST0000001 "]),
            "account_type": rng.choice(["SBA", "CA", "NRE", "NRO", "OTH"]), "is_refund_account": rng.random() < 0.6}


def return_input():
    doc = {"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27",
           "regime": rng.choice(["new", "old"]), "residential_status": rng.choice(["RES", "RES", "NRI", "NOR"]),
           "residence_condition": rng.choice(["", "", "3"]), "company_director": rng.random() < 0.2,
           "unlisted_shares": rng.random() < 0.2, "pan": rng.choice(PANS), "name": text(),
           "first_name": text(), "middle_name": text(), "last_name": rng.choice(["", "", " Test ", text()]),
           "dob": rng.choice([None, "", "1985-04-12", "12/04/1985", "1985W011", "20250401xx", "2025-02-30"]),
           "aadhaar": rng.choice(["", "999999990019", "9999 9999 0019", "123", "٩٩٩٩٩٩٩٩٠٠١٩"]),
           "address": address(), "bank_accounts": [bank() for _ in range(rng.randrange(0, 3))],
           "salary": [form16() for _ in range(rng.randrange(0, 3))],
           "other_income": {"savings_interest": rng.choice([0.0, money(3e4)]), "other_interest": money(2e5),
                            "dividends": money(1e5)},
           "deductions": {"section_80c": [{"amount": money(1e5), "reference": rng.choice(["", " POL-1 ", "x" * 70])}
                                          for _ in range(rng.randrange(0, 3))],
                          "health": health() if rng.random() < 0.6 else {},
                          "other": {s: rng.choice([0.0, money(1e5)]) for s in rng.sample(SECTIONS, rng.randrange(0, 4))}},
           "verification": {k: v for k, v in (("father_name", text()), ("name", text()),
                                              ("pan", rng.choice(PANS))) if rng.random() < 0.7},
           "filing": {"kind": rng.choice(["original", "late", "revised"]),
                      "receipt_no": rng.choice(["", "123456789012345", " 123456789012345 ", "12345", "١٢٣٤٥٦٧٨٩٠١٢٣٤٥"]),
                      "filed_on": rng.choice(["", "2026-03-31", "2026-04-01", "2026-08-10", "2026-W33-1", "bad"])}}
    if rng.random() < 0.4:
        doc["prefill"] = {"deductions": {s: money(2e5) for s in rng.sample(SECTIONS, rng.randrange(0, 4))}}
    return doc


DUES = [None, date(2026, 7, 31), date(2026, 9, 15)]
for _ in range(700):
    doc = return_input()
    inp = ReturnInput(**doc)
    due, today = rng.choice(DUES), date(2026, 4, 1) + timedelta(days=rng.randrange(0, 400))
    first = rng.choice([None, "new", "old"])
    personal, addr = identity.optional_cells(inp)
    out["returns"].append({"in": doc, "due": due and due.isoformat(), "today": today.isoformat(), "first": first, "out": {
        "salary": {r: dataclasses.asdict(salary_parts(inp, r)) for r in ("new", "old")},
        "claims": deductions.claims(inp),
        "allowed": {r: deductions.allowed_for(inp, r) for r in ("new", "old")},
        "employer_nps": deductions.employer_nps(inp),
        "basic_pay_problems": deductions.basic_pay_problems(inp),
        "deduction_notes": deductions.notes(inp),
        "schedules": deductions.schedules(inp),
        "unused_reported": deductions.unused_reported(inp),
        "missing_facts": identity.missing_facts(inp),
        "assessee_name": identity.assessee_name(inp),
        "optional_cells": [personal, addr],
        "residence_condition": identity.residence_condition(inp),
        "identity_notes": identity.notes(inp),
        "bank_rows": identity.bank_rows(inp.bank_accounts),
        "full_name": inp.full_name, "is_huf": inp.is_huf,
        "filing_cells": filing.cells(inp), "filing_problems": filing.problems(inp, due),
        "filing_notes": filing.notes(inp, due, today, first), "first_was_late": filing.first_was_late(inp, due),
    }})

# ── the estimate ──────────────────────────────────────────────────────────────
for _ in range(400):
    fy = rng.choice(years)
    income = YearIncome(salary=rng.choice([0.0, money(), money(3e7)]),
                        slab={k: rng.choice([0.0, money(5e5)]) for k in ("rent", "other", "interest", "dividends")},
                        gains={b: rng.choice([0.0, money(5e5)]) for b in BUCKETS},
                        losses={b: rng.choice([0.0, 0.0, money(3e5)]) for b in BUCKETS},
                        cf_stcl=rng.choice([0.0, money(2e5)]), cf_ltcl=rng.choice([0.0, money(2e5)]))
    individual = rng.random() < 0.85
    e = estimate_tax(income, load_income_tax_config(fy, RULES), load_itr_rates(fy, RULES), individual)
    out["estimate"].append({"fy": fy, "in": dataclasses.asdict(income), "individual": individual,
                            "out": dataclasses.asdict(e)})

for _ in range(400):
    f = FormSelectionInput(
        residential_status=rng.choice(["RES", "RES", "NRI", "NOR"]), total_income=rng.choice([0.0, 5e6, 5000000.5, money(7e6)]),
        ltcg_112a=rng.choice([0.0, 125000.0, 125000.01, money(3e5)]), stcg_111a=rng.choice([0.0, 0.0, money(1e5)]),
        other_capital_gains=rng.choice([0.0, 0.0, money(1e5)]), house_property_count=rng.randrange(0, 3),
        **{k: rng.random() < 0.15 for k in ("has_foreign_assets", "has_foreign_income", "has_carry_forward_losses",
                                             "has_unlisted_shares", "has_crypto", "is_director", "is_huf")})
    out["form"].append({"in": dataclasses.asdict(f), "out": dataclasses.asdict(select_form(f))})

Path(sys.argv[1]).write_text(json.dumps(out, ensure_ascii=False))
