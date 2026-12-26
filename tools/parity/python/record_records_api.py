"""The records routes of the Python app, called in order on a made-up household, for the
Rust API to match.

Each step names the calls Python's API takes and the one call the Rust API takes for the
same thing (the Rust API merges some routes: a deposit's terms go with its holding, the
family cards come with the holdings they miss, the rates and entry rules are in /meta).
Two scenarios: "manual" with ALLOW_MANUAL_ENTRY=1, as Python's tests run, and "rules" with
the entry rules on and no mailbox set up. Today is fixed at 2026-12-20 (12:00 in India).

Writes DIR/records.json. Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_records_api DIR
"""
import datetime as dt
import json
import os
import sys
from pathlib import Path

os.environ["EPF_AUTOFILL_ON_STARTUP"] = "0"
os.environ["INBOX_SYNC_ENABLED"] = "0"
os.environ["API_TOKEN"] = ""

from record_returns import freeze  # noqa: E402

NOW = dt.datetime(2026, 12, 20, 6, 30, tzinfo=dt.timezone.utc)


class FrozenDateTime(dt.datetime):
    @classmethod
    def now(cls, tz=None):
        return NOW.astimezone(tz) if tz else NOW.replace(tzinfo=None)

    @classmethod
    def utcnow(cls):
        return NOW.replace(tzinfo=None)


def client():
    from fastapi.testclient import TestClient
    from sqlalchemy import create_engine
    from sqlalchemy.orm import sessionmaker
    from sqlalchemy.pool import StaticPool

    from app.api import dependencies
    from app.database import Base, get_db
    from app.main import app
    from tests.inbox_fakes import FakeSecretStore, NoSender

    engine = create_engine("sqlite:///:memory:", connect_args={"check_same_thread": False},
                           poolclass=StaticPool)
    Base.metadata.create_all(engine)
    db = sessionmaker(bind=engine)()
    from scripts.seed_interest_rates import seed
    seed(db)
    app.dependency_overrides[get_db] = lambda: db
    app.dependency_overrides[dependencies.get_summary_sender] = NoSender
    app.dependency_overrides[dependencies.get_secret_store] = lambda: FakeSecretStore()
    return TestClient(app)


def stepper(s):
    def step(name, py, rust=None, compare=None):
        rust = rust if rust is not None else py[-1]
        compare = compare if compare is not None else [cmp(len(py) - 1)]
        s.append({"name": name, "py": py, "rust": rust, "compare": compare})
    return step


def cmp(py, at="", ignore=(), extra=False, absent=False):
    """`extra`: the Rust answer may have keys Python's has not, at any depth. `absent`: where
    Python answered 404, the Rust answer has null at `at`."""
    return {"py": py, "at": at, "ignore": list(ignore), "extra": extra, "absent": absent}


ASSET = dict(extra=True)            # a holding: the Rust answer adds its deposit and valuations
LOT = dict(ignore=["lot_id"])       # a lot's ID is random
DEPOSIT = dict(ignore=["id"])       # one deposit per holding: no ID of its own in Rust


def asset(name, asset_type, asset_class, member_id=1, **more):
    return {"name": name, "member_id": member_id, "asset_type": asset_type,
            "asset_class": asset_class, **more}


FD_TERMS = {"bank": "Made Up Co-op Bank", "fd_type": "FD", "principal_amount": 100000.0,
            "interest_rate_pct": 7.1, "compounding": "QUARTERLY", "start_date": "2025-04-01",
            "maturity_date": "2027-04-01"}


def manual():
    """(name, python calls, rust call, what to compare): a call is [method, path, body]; a
    comparison is {"py": the Python call's index, "at": the key in the Rust answer ("" for all
    of it), "ignore": keys left out on both sides, "extra": whether the Rust answer may have
    keys Python's has not}. `created_at` is always left out: Python's clock is not fixed."""
    s = []
    step = stepper(s)

    step("no members", [["GET", "/members", None]])
    step("a member", [["POST", "/members", {"pan": " abcpe1234f ", "name": "Asha Test"}]])
    step("the same PAN again", [["POST", "/members", {"pan": "ABCPE1234F", "name": "Again"}]])
    step("a PAN of the wrong shape", [["POST", "/members", {"pan": "ABC", "name": "Bad"}]])
    step("a body with no name", [["POST", "/members", {"pan": "ABCHE1234F"}]])
    step("a second member", [["POST", "/members", {"pan": "ABCHE1234F", "name": "Ravi Test"}]])
    step("both members", [["GET", "/members", None]])

    # Holdings
    step("a stock", [["POST", "/assets", asset("Made Up Ltd", "STOCK_IN", "EQUITY",
                                               identifier="INE000A01010")]],
         compare=[cmp(0, **ASSET)])
    step("a holding of an unknown type", [["POST", "/assets", asset("X", "COINS", "GOLD")]])
    step("a deposit with its terms",
         [["POST", "/assets", asset("FD Made Up Bank", "FD", "DEBT")],
          ["POST", "/assets/2/fd-detail", FD_TERMS]],
         ["POST", "/assets", {**asset("FD Made Up Bank", "FD", "DEBT"), "deposit": FD_TERMS}],
         [cmp(0, **ASSET), cmp(1, "deposit", **DEPOSIT)])
    step("the stock", [["GET", "/assets/1", None]], compare=[cmp(0, **ASSET)])
    step("the deposit", [["GET", "/assets/2", None], ["GET", "/assets/2/fd-detail", None]],
         ["GET", "/assets/2", None], [cmp(0, **ASSET), cmp(1, "deposit", **DEPOSIT)])
    step("an unknown holding", [["GET", "/assets/99", None]])
    step("renaming the stock", [["PUT", "/assets/1", {"name": "Made Up Industries", "notes": "n"}]],
         compare=[cmp(0, **ASSET)])
    step("changing the deposit's rate",
         [["PUT", "/assets/2/fd-detail", {"interest_rate_pct": 7.5, "maturity_amount": None}]],
         ["PUT", "/assets/2", {"deposit": {"interest_rate_pct": 7.5}}], [cmp(0, "deposit", **DEPOSIT)])
    step("gold", [["POST", "/assets", asset("Gold coins", "GOLD", "GOLD", 2)]],
         compare=[cmp(0, **ASSET)])
    step("real estate", [["POST", "/assets", asset("Made Up Flat", "REAL_ESTATE", "REAL_ESTATE")]],
         compare=[cmp(0, **ASSET)])

    # Transactions
    buy = {"type": "BUY", "date": "2025-06-02", "units": 10, "price_per_unit": 1500.5,
           "amount_inr": 15005.0, "charges_inr": 20.0}
    step("a buy", [["POST", "/assets/1/transactions", buy]], compare=[cmp(0, **LOT)])
    step("the same buy again", [["POST", "/assets/1/transactions", buy]])
    step("a buy of an unknown holding", [["POST", "/assets/99/transactions", buy]])
    for i in range(12):
        step(f"buy {i}", [["POST", "/assets/1/transactions",
                           {**buy, "date": f"2025-07-{i + 1:02d}", "txn_id": f"made-up-{i}"}]],
             compare=[cmp(0, **LOT)])
    step("a sale", [["POST", "/assets/1/transactions",
                     {"type": "SELL", "date": "2026-01-05", "units": 5, "price_per_unit": 1600,
                      "amount_inr": 8000, "notes": "partial"}]])
    step("first page", [["GET", "/assets/1/transactions", None]], compare=[cmp(0, **LOT)])
    step("second page of 10", [["GET", "/assets/1/transactions?page=2&page_size=10", None]],
         compare=[cmp(0, **LOT)])
    step("a page size not offered", [["GET", "/assets/1/transactions?page_size=7", None]])
    step("changing the sale", [["PUT", "/assets/1/transactions/14", {"amount_inr": 8100, "notes": "fixed"}]])
    step("a transaction of another holding", [["PUT", "/assets/2/transactions/14", {"notes": "x"}]])
    step("deleting a buy", [["DELETE", "/assets/1/transactions/3", None]])
    step("deleting it again", [["DELETE", "/assets/1/transactions/3", None]])
    step("a bad date", [["POST", "/assets/1/transactions", {**buy, "date": "2025-02-30"}]])

    # Valuations
    step("a valuation", [["POST", "/assets/4/valuations",
                          {"date": "2026-11-30", "value_inr": 9500000.5, "notes": "estimate"}]])
    step("another valuation", [["POST", "/assets/4/valuations", {"date": "2026-12-15", "value_inr": 9600000}]])
    step("the flat", [["GET", "/assets/4", None], ["GET", "/assets/4/valuations", None]],
         ["GET", "/assets/4", None], [cmp(0, **ASSET), cmp(1, "valuations")])
    step("deleting a valuation", [["DELETE", "/assets/4/valuations/1", None]])
    step("a valuation of another holding", [["DELETE", "/assets/1/valuations/2", None]])

    # Goals
    goal = {"name": "  Made up house ", "target_amount_inr": 5000000, "target_date": "2032-03-31",
            "monthly_contribution_inr": 25000}
    step("a goal", [["POST", "/goals", goal]])
    step("a goal with no target", [["POST", "/goals", {"name": "x", "target_date": "2030-01-01"}]])
    step("a goal past 2100", [["POST", "/goals", {**goal, "target_date": "2101-01-01"}]])
    step("a second goal", [["POST", "/goals", {"name": "Made up trip", "target_amount_inr": 300000,
                                                "target_date": "2027-06-30", "assumed_return_pct": 8}]])
    step("sharing holdings out",
         [["PUT", "/goals/allocations", {"holdings": [{"asset_id": 1, "shares": {"1": 60, "2": 40}},
                                                      {"asset_id": 3, "shares": {"2": 100}}]}]])
    step("shares not adding up",
         [["PUT", "/goals/allocations", {"holdings": [{"asset_id": 1, "shares": {"1": 50}}]}]])
    step("every goal", [["GET", "/goals", None]])
    step("one goal", [["GET", "/goals/1", None]])
    step("what if", [["GET", "/goals/1/projection?monthly=40000&return_pct=10", None]],
         ["GET", "/goals/1?monthly=40000&return_pct=10", None], [cmp(0, "what_if")])
    step("what if too high", [["GET", "/goals/1/projection?monthly=40000&return_pct=31", None]],
         ["GET", "/goals/1?monthly=40000&return_pct=31", None])
    step("changing a goal", [["PUT", "/goals/2", {"target_amount_inr": 350000, "notes": "flights"}]])
    step("the stock with its goals", [["GET", "/assets/1", None]], compare=[cmp(0, **ASSET)])
    step("deleting a goal", [["DELETE", "/goals/2", None]])
    step("an unknown goal", [["GET", "/goals/2", None]])

    # Family information
    card = {"category": "BANK", "label": " Made Up Bank savings ", "member_id": 1,
            "fields": {"bank": "Made Up Bank", "branch": "Nowhere"}, "notes": "joint"}
    step("a card", [["POST", "/important-data", card]], ["POST", "/family-info", card])
    step("a card with no name", [["POST", "/important-data", {**card, "label": "  "}]],
         ["POST", "/family-info", {**card, "label": "  "}])
    step("a shared card", [["POST", "/important-data", {"category": "DOCUMENT", "label": "Made up will"}]],
         ["POST", "/family-info", {"category": "DOCUMENT", "label": "Made up will"}])
    step("the cards and the gaps",
         [["GET", "/important-data", None], ["GET", "/important-data/gaps", None]],
         ["GET", "/family-info", None], [cmp(0, "cards"), cmp(1, "gaps")])
    step("one member's bank cards", [["GET", "/important-data?category=BANK&member_ids=1", None]],
         ["GET", "/family-info?category=BANK&member_ids=1", None], [cmp(0, "cards")])
    step("emptying a card", [["PUT", "/important-data/1", {"fields": None, "member_id": None}]],
         ["PUT", "/family-info/1", {"fields": None, "member_id": None}])
    step("a card with no category", [["PUT", "/important-data/1", {"category": None}]],
         ["PUT", "/family-info/1", {"category": None}])
    step("deleting a card", [["DELETE", "/important-data/2", None]], ["DELETE", "/family-info/2", None])
    step("an unknown card", [["DELETE", "/important-data/2", None]], ["DELETE", "/family-info/2", None])

    # Closing a holding, then snapshots
    step("closing the gold", [["DELETE", "/assets/3", None]], compare=[cmp(0, **ASSET)])
    step("the goals after", [["GET", "/goals", None]])
    # Rust answers the totals as saved, to the paisa; Python the unrounded sum.
    step("today's snapshot", [["POST", "/snapshots/take", None]], ["POST", "/snapshots", None],
         [cmp(0, ignore=["total_value_inr"])])
    step("net worth", [["GET", "/snapshots", None]])
    step("net worth of a member", [["GET", "/snapshots?member_ids=2&from=2026-01-01", None]])
    step("the rates", [["GET", "/interest-rates/all", None]], ["GET", "/meta", None],
         [cmp(0, "interest_rates")])
    return s


def rules():
    s = []
    step = stepper(s)

    step("a member", [["POST", "/members", {"pan": "ABCPE1234F", "name": "Asha Test"}]])
    step("a stock is imported, not typed", [["POST", "/assets", asset("Made Up Ltd", "STOCK_IN", "EQUITY")]])
    step("gold needs the risk seen", [["POST", "/assets", asset("Gold coins", "GOLD", "GOLD")]])
    step("gold with the risk seen", [["POST", "/assets?confirm=true", asset("Gold coins", "GOLD", "GOLD")]],
         compare=[cmp(0, **ASSET)])
    step("a gold ETF is imported", [["POST", "/assets?confirm=true",
                                     asset("Gold ETF", "GOLD", "GOLD", identifier="INF000A01019")]])
    step("a deposit at a bank whose advice is read",
         [["POST", "/assets?confirm=true", asset("HDFC FD", "FD", "DEBT")],
          ["POST", "/assets/2/fd-detail?confirm=true", {**FD_TERMS, "bank": "HDFC Bank"}]],
         ["POST", "/assets?confirm=true", {**asset("HDFC FD", "FD", "DEBT"),
                                           "deposit": {**FD_TERMS, "bank": "HDFC Bank"}}],
         [cmp(1)])
    step("a buy needs the risk seen", [["POST", "/assets/1/transactions",
                                        {"type": "BUY", "date": "2025-06-02", "amount_inr": 100}]])
    step("a buy with the risk seen", [["POST", "/assets/1/transactions?confirm=1",
                                       {"type": "BUY", "date": "2025-06-02", "amount_inr": 100}]],
         compare=[cmp(0, **LOT)])
    step("the rules", [["GET", "/entry-rules?asset_type=GOLD", None]], ["GET", "/meta", None],
         [cmp(0, "entry_rules.GOLD")])
    return s


def scrub(v):
    """Lot IDs are random UUIDs, never compared; written as such so no digits look like an ID."""
    if isinstance(v, dict):
        return {k: ("<random>" if k == "lot_id" and x else scrub(x)) for k, x in v.items()}
    if isinstance(v, list):
        return [scrub(x) for x in v]
    return v


def plain(r):
    try:
        body = r.json()
    except ValueError:
        body = None
    return {"status": r.status_code, "body": scrub(body)}


def call(c, method, path, body):
    # The snapshot's day is India's now: only that call sees the fixed clock (the whole run
    # with datetime replaced crashes the interpreter).
    real = dt.datetime
    if path.startswith("/snapshots/take"):
        dt.datetime = FrozenDateTime
    try:
        return plain(c.request(method, "/api" + path, json=body))
    finally:
        dt.datetime = real


def run(steps, manual_entry):
    os.environ["ALLOW_MANUAL_ENTRY"] = "1" if manual_entry else "0"
    c = client()
    for st in steps:
        st["py_answers"] = [call(c, m, p, b) for m, p, b in st["py"]]
    return steps


def main():
    out = Path(sys.argv[1])
    freeze()
    doc = {"now": NOW.isoformat(), "manual": run(manual(), True), "rules": run(rules(), False)}
    (out / "records.json").write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
