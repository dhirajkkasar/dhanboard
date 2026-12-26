"""The portfolio routes of the Python app on the made-up demo database, for the Rust API to
match: returns, holdings, the breakdown, allocation and gainers for several member filters,
each holding's returns, price and lots, and the allocation targets saved. Today is fixed at
2026-12-20; no price is fetched.

The Rust API merges some routes (the overview's parts come in one answer, a holding's returns
and price come with the holding); each step names Python's call and the Rust one, as in
record_records_api.py.

Writes DIR/portfolio.json. Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_portfolio_api DIR DEMO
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

from record_records_api import FrozenDateTime, cmp, stepper  # noqa: E402
from record_returns import demo_is_the_made_up_one, freeze  # noqa: E402


def plain(r):
    """The demo's lot IDs are made up and fixed, so they are kept."""
    try:
        body = r.json()
    except ValueError:
        body = None
    return {"status": r.status_code, "body": body}


def client(path):
    from fastapi.testclient import TestClient
    from sqlalchemy import create_engine
    from sqlalchemy.orm import sessionmaker
    from sqlalchemy.pool import StaticPool

    from app.api import dependencies
    from app.database import get_db
    from app.main import app
    from tests.inbox_fakes import FakeSecretStore, NoSender

    engine = create_engine(f"sqlite:///{path}", connect_args={"check_same_thread": False},
                           poolclass=StaticPool)
    db = sessionmaker(bind=engine)()
    app.dependency_overrides[get_db] = lambda: db
    app.dependency_overrides[dependencies.get_summary_sender] = NoSender
    app.dependency_overrides[dependencies.get_secret_store] = lambda: FakeSecretStore()
    return TestClient(app), db


def steps(asset_ids, member_ids):
    s = []
    step = stepper(s)
    filters = [None, str(member_ids[0]), ",".join(map(str, member_ids))]
    for f in filters:
        q = f"member_ids={f}" if f else ""
        amp = f"&{q}" if q else ""
        rust = f"/portfolio?{q}"
        step(f"overview {f}", [["GET", f"/returns/overview?{q}", None]], ["GET", rust, None],
             [cmp(0, "overview", extra=True)])
        step(f"overview of funds and bonds {f}", [["GET", f"/returns/overview?types=MF,SGB{amp}", None]],
             ["GET", f"/portfolio?types=MF,SGB{amp}", None], [cmp(0, "overview", extra=True)])
        step(f"breakdown {f}", [["GET", f"/returns/breakdown?{q}", None]], ["GET", rust, None],
             [cmp(0, "breakdown", extra=True)])
        step(f"allocation {f}", [["GET", f"/overview/allocation?{q}", None]], ["GET", rust, None],
             [cmp(0, "allocation")])
        step(f"gainers {f}", [["GET", f"/overview/gainers?n=3{amp}", None]],
             ["GET", f"/portfolio?n=3{amp}", None], [cmp(0, "gainers")])
        step(f"holdings {f}", [["GET", f"/returns/holdings?{q}", None]], ["GET", f"/holdings?{q}", None],
             [cmp(0, extra=True)])
        step(f"holdings of funds and bonds {f}", [["GET", f"/returns/holdings?types=MF,SGB{amp}", None]],
             ["GET", f"/holdings?types=MF,SGB{amp}", None], [cmp(0, extra=True)])
    step("too many gainers", [["GET", "/overview/gainers?n=21", None]], ["GET", "/portfolio?n=21", None])
    for a in asset_ids:
        step(f"returns of {a}", [["GET", f"/assets/{a}/returns", None]], ["GET", f"/assets/{a}", None],
             [cmp(0, "returns", absent=True)])
        step(f"price of {a}", [["GET", f"/assets/{a}/price", None]], ["GET", f"/assets/{a}", None],
             [cmp(0, "price", absent=True)])
        step(f"lots of {a}", [["GET", f"/assets/{a}/returns/lots", None]], ["GET", f"/assets/{a}/lots", None])
    step("lots on later pages", [["GET", f"/assets/{asset_ids[0]}/returns/lots?open_page=2&matched_page=2&page_size=25", None]],
         ["GET", f"/assets/{asset_ids[0]}/lots?open_page=2&matched_page=2&page_size=25", None])
    step("lots, a page size not offered", [["GET", f"/assets/{asset_ids[0]}/returns/lots?page_size=7", None]],
         ["GET", f"/assets/{asset_ids[0]}/lots?page_size=7", None])
    step("lots of an unknown holding", [["GET", "/assets/9999/returns/lots", None]], ["GET", "/assets/9999/lots", None])
    targets = {"targets": {"EQUITY": 60, "DEBT": 30, "GOLD": 10}, "band": 5}
    step("targets", [["PUT", "/overview/allocation/targets", targets]], ["PUT", "/portfolio/targets", targets])
    step("targets over 100", [["PUT", "/overview/allocation/targets", {"targets": {"EQUITY": 90, "DEBT": 30}}]],
         ["PUT", "/portfolio/targets", {"targets": {"EQUITY": 90, "DEBT": 30}}])
    step("a target for real estate", [["PUT", "/overview/allocation/targets", {"targets": {"REAL_ESTATE": 10}}]],
         ["PUT", "/portfolio/targets", {"targets": {"REAL_ESTATE": 10}}])
    step("allocation with targets", [["GET", "/overview/allocation", None]], ["GET", "/portfolio", None],
         [cmp(0, "allocation")])
    return s


def main():
    out, demo = Path(sys.argv[1]), Path(sys.argv[2])
    demo_is_the_made_up_one(demo)
    with tempfile.TemporaryDirectory() as work:
        copy = Path(work) / "demo.sqlite"
        shutil.copy(demo, copy)
        record(out, copy)


def record(out, copy):
    freeze()
    # A price's age is measured from the same fixed now as the Rust test's.
    import app.services.price_service as price_service
    price_service.datetime = FrozenDateTime
    from app.repositories.unit_of_work import UnitOfWork
    c, db = client(copy)
    uow = UnitOfWork(db)
    asset_ids = sorted(a.id for a in uow.assets.list(active=None))
    member_ids = sorted(m.id for m in uow.members.list_all())
    s = steps(asset_ids, member_ids)
    for st in s:
        st["py_answers"] = [plain(c.request(m, "/api" + p, json=b)) for m, p, b in st["py"]]
    (out / "portfolio.json").write_text(json.dumps({"today": "2026-12-20", "demo": s}, indent=1, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
