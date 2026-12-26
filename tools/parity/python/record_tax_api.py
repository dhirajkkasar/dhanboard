"""The tax routes of the Python app on the made-up household of record_tax.py, for the Rust
API to match: the tax page of each member and year, unrealised gains and harvesting, income
typed in both ways, tax payments added and deleted, and the checks on each. Today is fixed at
2026-12-20; no price is fetched.

The Rust API puts the year's page, unrealised gains and harvesting in one answer, and takes
the member and year from the route; each step names Python's call and the Rust one, as in
record_records_api.py.

Writes DIR/tax.json. Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_tax_api DIR HOUSEHOLD
where HOUSEHOLD is tools/parity/reference/tax/household.sqlite.
"""
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path

os.environ["DATABASE_URL"] = "sqlite://"
os.environ["EPF_AUTOFILL_ON_STARTUP"] = "0"
os.environ["INBOX_SYNC_ENABLED"] = "0"
os.environ["API_TOKEN"] = ""
os.environ["ALLOW_MANUAL_ENTRY"] = "1"

from record_portfolio_api import client, plain  # noqa: E402
from record_records_api import FrozenDateTime, cmp, stepper  # noqa: E402
from record_returns import freeze  # noqa: E402

NOW_FY = "2026-27"


def who(member):
    return "all" if member is None else str(member)


def summary_q(fy, member):
    q = f"fy={fy}"
    return q if member is None else f"{q}&member_id={member}"


def steps():
    s = []
    step = stepper(s)
    years = ["2023-24", "2024-25", "2025-26", "2026-27", "2027-28", "2019-20"]
    members = [1, 2, 3, None]
    for fy in years:
        for m in members:
            step(f"tax page {fy} {m}", [["GET", f"/tax/summary?{summary_q(fy, m)}", None]],
                 ["GET", f"/tax/{who(m)}/{fy}", None], [cmp(0, "summary")])
    for m in members:
        q = "" if m is None else f"?member_id={m}"
        step(f"unrealised {m}", [["GET", f"/tax/unrealised{q}", None]], ["GET", f"/tax/{who(m)}/{NOW_FY}", None],
             [cmp(0, "unrealised")])
        step(f"harvest {m}", [["GET", f"/tax/harvest-opportunities{q}", None]],
             ["GET", f"/tax/{who(m)}/{NOW_FY}", None], [cmp(0, "harvest")])
    step("a year written wrong", [["GET", "/tax/summary?fy=2024-025&member_id=1", None]], ["GET", "/tax/1/2024-025", None])
    step("not a year", [["GET", "/tax/summary?fy=soon&member_id=1", None]], ["GET", "/tax/1/soon", None])
    step("an unknown member", [["GET", "/tax/summary?fy=2025-26&member_id=99", None]], ["GET", "/tax/99/2025-26", None],
         [cmp(0, "summary")])

    def income(name, m, fy, body, compare=True):
        step(name, [["PUT", "/tax/income", {"member_id": m, "fy": fy, **body}]],
             ["PUT", f"/tax/{m}/{fy}/income", body], [cmp(0)] if compare else None)

    income("income by kind", 1, "2025-26", {"other_income": {"SALARY": 1500000, "RENT": 240000.5}})
    step("the page with that income", [["GET", "/tax/summary?fy=2025-26&member_id=1", None]],
         ["GET", "/tax/1/2025-26", None], [cmp(0, "summary")])
    income("one total", 1, "2025-26", {"total_income_inr": 2100000})
    step("the page with the total", [["GET", "/tax/summary?fy=2025-26&member_id=1", None]],
         ["GET", "/tax/1/2025-26", None], [cmp(0, "summary")])
    income("income cleared", 2, "2025-26", {"other_income": {}})
    income("both ways at once", 1, "2025-26", {"other_income": {"SALARY": 1}, "total_income_inr": 1})
    income("neither way", 1, "2025-26", {})
    income("a kind the app does not know", 1, "2025-26", {"other_income": {"BONUS": 10}})
    income("a negative amount", 1, "2025-26", {"other_income": {"SALARY": -1}})
    income("a negative total", 1, "2025-26", {"total_income_inr": -5})
    income("text for an amount", 1, "2025-26", {"total_income_inr": "lots"})
    income("an unknown member's income", 99, "2025-26", {"total_income_inr": 10})
    income("income for a year written wrong", 1, "2025-026", {"total_income_inr": 10})

    def payment(name, m, fy, body):
        step(name, [["POST", "/tax/payments", {"member_id": m, "fy": fy, **body}]],
             ["POST", f"/tax/{m}/{fy}/payments", body])

    payment("a tax payment", 1, "2025-26", {"kind": "ADVANCE", "paid_on": "2025-09-15", "reference": "00001",
                                            "amount_inr": 50000, "description": "Second instalment"})
    payment("tax deducted", 1, "2025-26", {"kind": "TDS", "amount_inr": 1234.5})
    payment("a payment of nothing", 1, "2025-26", {"kind": "TDS", "amount_inr": 0})
    payment("a kind of payment the app does not know", 1, "2025-26", {"kind": "GIFT", "amount_inr": 10})
    payment("a description too long", 1, "2025-26", {"kind": "TDS", "amount_inr": 10, "description": "x" * 256})
    payment("a reference too long", 1, "2025-26", {"kind": "TDS", "amount_inr": 10, "reference": "1" * 101})
    payment("a date that is not one", 1, "2025-26", {"kind": "TDS", "amount_inr": 10, "paid_on": "2025-02-30"})
    payment("an unknown member's payment", 99, "2025-26", {"kind": "TDS", "amount_inr": 10})
    payment("a payment for a year written wrong", 1, "2025-026", {"kind": "TDS", "amount_inr": 10})
    step("the page with the payments", [["GET", "/tax/summary?fy=2025-26&member_id=1", None]],
         ["GET", "/tax/1/2025-26", None], [cmp(0, "summary")])
    for st in s:
        # Python fails with a 500 looking for a rules file it has not.
        if st["name"].startswith(("tax page 2023-24", "tax page 2019-20")):
            st.update(rust_status=422, rust_code="UNWORKABLE", why="a year without tax rules is refused")
        elif st["name"] == "a year written wrong":
            st.update(rust_status=422, rust_code="VALIDATION_ERROR", why="the year is asked to be written as 2024-25")
    return s


def main():
    out, household = Path(sys.argv[1]), Path(sys.argv[2])
    with tempfile.TemporaryDirectory() as work:
        copy = Path(work) / "household.sqlite"
        shutil.copy(household, copy)
        record(out, copy)


def record(out, copy):
    # Every module is loaded before today is fixed in each of them.
    import app.main  # noqa: F401
    import app.services.tax_service  # noqa: F401
    import app.engine.tax_harvest  # noqa: F401
    import app.engine.lot_engine  # noqa: F401
    freeze()
    import app.services.price_service as price_service
    price_service.datetime = FrozenDateTime
    c, db = client(copy)
    # A year without tax rules fails inside the Python app: recorded as the 500 it answers.
    from fastapi.testclient import TestClient
    c = TestClient(c.app, raise_server_exceptions=False)
    s = steps()
    for st in s:
        st["py_answers"] = [plain(c.request(m, "/api" + p, json=b)) for m, p, b in st["py"]]
    # Payments are deleted after the page shows them; the IDs are those Python gave.
    paid = [a["body"]["id"] for st in s for a in st["py_answers"] if st["py"][0][1] == "/tax/payments"
            and a["status"] == 201]
    later = []
    step = stepper(later)
    step("a payment deleted", [["DELETE", f"/tax/payments/{paid[0]}", None]])
    step("a payment deleted twice", [["DELETE", f"/tax/payments/{paid[0]}", None]])
    step("the page after it", [["GET", "/tax/summary?fy=2025-26&member_id=1", None]],
         ["GET", "/tax/1/2025-26", None], [cmp(0, "summary")])
    for st in later:
        st["py_answers"] = [plain(c.request(m, "/api" + p, json=b)) for m, p, b in st["py"]]
    s += later
    (out / "tax.json").write_text(json.dumps({"today": "2026-12-20", "household": s}, indent=1, sort_keys=True) + "\n")
    print(len(s), "steps;", sum(1 for st in s if st["py_answers"][-1]["status"] >= 400), "refused")


if __name__ == "__main__":
    main()
