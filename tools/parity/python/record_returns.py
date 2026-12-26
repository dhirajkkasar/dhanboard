"""Returns of made-up holdings, as the Python app works them out, for the Rust port to match.

Builds a household of every kind of holding (made-up data only) in an in-memory database,
with today fixed at 2026-12-20, and writes, under DIR (tools/parity/reference/returns):
  synthetic.json   each holding's rows and its returns, lots, matched sales and portfolio
                   payments, and the portfolio pages for several member filters
  demo.json        the portfolio pages of the demo database (DEMO, made by record_store)

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_returns DIR DEMO
"""
import json
import os
import random
import sys
from datetime import date, datetime, timedelta
from pathlib import Path

TODAY = date(2026, 12, 20)


class FrozenDate(date):
    @classmethod
    def today(cls):
        return cls(TODAY.year, TODAY.month, TODAY.day)


def freeze():
    """Every module of the app that took `date` from datetime gets one whose today is fixed."""
    from app.services.returns.strategies.registry import DefaultReturnsStrategyRegistry
    import app.services.returns.portfolio_returns_service  # noqa: F401
    DefaultReturnsStrategyRegistry()._ensure_loaded()
    for name, module in list(sys.modules.items()):
        if not name.startswith("app."):
            continue
        for attr in ("date", "date_cls"):
            if getattr(module, attr, None) is date:
                setattr(module, attr, FrozenDate)


def plain(value):
    if isinstance(value, datetime):
        return value.isoformat()
    if isinstance(value, date):
        return value.isoformat()
    if hasattr(value, "value"):
        return value.value
    if isinstance(value, dict):
        return {k: plain(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [plain(v) for v in value]
    return value


def mf_isins():
    """A few real fund ISINs of each kind, so the tax rules of debt and overseas funds apply."""
    from app.engine.mf_scheme_lookup import _load
    rows = sorted(_load().items())
    picks = []
    for word in ("Debt", "Equity", "Fund of Funds", "Hybrid", "Gold"):
        picks += [isin for isin, row in rows if word in (row[1] or "")][:3]
    return picks + ["INF000000001", ""]


def build(db, rng: random.Random):
    from app.models.asset import Asset, AssetClass, AssetType as AT
    from app.models.fd_detail import CompoundingType, FDDetail, FDType
    from app.models.member import Member
    from app.models.price_cache import PriceCache
    from app.models.transaction import Transaction, TransactionType as T
    from app.models.valuation import Valuation
    from app.models.allocation_plan import AllocationPlan

    for i, (pan, name) in enumerate([("ABCPA0001A", "Asha"), ("ABCPB0002B", "Ravi"), ("ABCPC0003C", "Meera")], 1):
        db.add(Member(id=i, pan=pan, name=name))
    db.add(AllocationPlan(id=1, equity_pct=60, debt_pct=30, gold_pct=10, band_pts=5))
    db.flush()
    isins = mf_isins()
    counter = [0]

    def day(lo=date(2016, 1, 1), hi=TODAY + timedelta(days=30)):
        return lo + timedelta(days=rng.randrange((hi - lo).days))

    def paise(lo, hi):
        return rng.randrange(lo, hi) * 100 + rng.randrange(100)

    def asset(kind, cls, name=None, identifier=None):
        counter[0] += 1
        n = counter[0]
        created = datetime(2024, 1, 1) + timedelta(days=rng.randrange(900), hours=rng.randrange(24),
                                                    microseconds=rng.choice([0, rng.randrange(1, 999999)]))
        a = Asset(name=name or f"{kind.value} holding {n}", identifier=identifier, asset_type=kind, asset_class=cls,
                  member_id=rng.choice([1, 1, 2, 3, None]), is_active=rng.random() < 0.75, created_at=created,
                  scheme_category=rng.choice([None, "Equity Scheme - Large Cap Fund"]))
        db.add(a)
        db.flush()
        return a

    def txn(a, kind, when, units, amount, notes=None, lot_id=None):
        counter[0] += 1
        db.add(Transaction(txn_id=f"t{counter[0]}", asset_id=a.id, type=kind, date=when, units=units,
                           price_per_unit=(abs(amount) / 100 / units) if units else None, amount_inr=amount,
                           notes=notes, lot_id=lot_id))

    def price(a):
        r = rng.random()
        if r < 0.15:
            return
        value = 0 if r < 0.2 else paise(1, 5000)
        db.add(PriceCache(asset_id=a.id, price_inr=value, source=rng.choice([None, "mfapi"]), is_stale=rng.random() < 0.3,
                          fetched_at=datetime(2026, 12, 19, rng.randrange(24), 5, 7, rng.choice([0, 250000]))))

    market = [(AT.STOCK_IN, AssetClass.EQUITY), (AT.STOCK_US, AssetClass.EQUITY), (AT.RSU, AssetClass.EQUITY),
              (AT.MF, AssetClass.EQUITY), (AT.MF, AssetClass.DEBT), (AT.NPS, AssetClass.DEBT),
              (AT.GOLD, AssetClass.GOLD), (AT.SGB, AssetClass.GOLD)]
    nps_names = ["SBI PENSION FUND SCHEME E - TIER I", "NPS TRUST- A/C HDFC PENSION FUND SCHEME C - TIER II",
                 "LIC PENSION FUND SCHEME G TIER 1", "UTI Retirement Solutions SCHEME E - TIER 2"]
    for _ in range(40):
        for kind, cls in market:
            name = rng.choice(nps_names) if kind == AT.NPS and rng.random() < 0.8 else None
            ident = rng.choice(isins) if kind == AT.MF else (f"INE{rng.randrange(10**6):06d}01" if rng.random() < 0.5 else None)
            a = asset(kind, cls, name=name, identifier=ident)
            held = 0.0
            lots = []
            for _ in range(rng.randrange(0, 9)):
                when = day()
                r = rng.random()
                if r < 0.5 or held <= 0:
                    kind_t = rng.choice([T.BUY, T.SIP, T.CONTRIBUTION, T.VEST, T.SWITCH_IN, T.BONUS])
                    units = round(rng.uniform(0.5, 300), rng.choice([0, 3, 4]))
                    amount = 0 if kind_t == T.BONUS else -paise(100, 200000)
                    lot = None
                    if rng.random() < 0.15:
                        lot = f"lot-{rng.randrange(4)}"
                        lots.append(lot)
                    txn(a, kind_t, when, units, amount, lot_id=lot)
                    held += units
                elif r < 0.8:
                    kind_t = rng.choice([T.SELL, T.REDEMPTION, T.SWITCH_OUT, T.WITHDRAWAL, T.BILLING])
                    units = round(min(held, rng.uniform(0.1, held * 1.1)), 3) if rng.random() < 0.9 else held + 5
                    lot = rng.choice(lots) if lots and rng.random() < 0.3 else None
                    txn(a, kind_t, when, units, paise(50, 300000), lot_id=lot)
                    held -= units
                elif r < 0.9:
                    txn(a, T.DIVIDEND, when, None, paise(1, 5000))
                else:
                    txn(a, rng.choice([T.SPLIT, T.INTEREST]), when, rng.choice([None, 0.0, 10.0]), 0)
            price(a)
    for _ in range(30):
        for kind in (AT.PPF, AT.REAL_ESTATE, AT.EPF):
            cls = AssetClass.REAL_ESTATE if kind == AT.REAL_ESTATE else AssetClass.DEBT
            a = asset(kind, cls)
            for _ in range(rng.randrange(0, 8)):
                r = rng.random()
                when = day()
                if r < 0.5:
                    note = rng.choice([None, "Employee Share", "Employer Share", "Pension Contribution (EPS)"]) if kind == AT.EPF else None
                    txn(a, rng.choice([T.CONTRIBUTION, T.BUY]), when, None, -paise(1000, 150000), notes=note)
                elif r < 0.75:
                    txn(a, T.INTEREST, when, None, paise(10, 20000), notes=rng.choice([None, "Employee Interest", "EPS"]))
                elif r < 0.9:
                    txn(a, rng.choice([T.WITHDRAWAL, T.TRANSFER, T.SELL]), when, None, paise(100, 90000))
                else:
                    txn(a, T.SPLIT, when, None, 0)
            for _ in range(rng.randrange(0, 4)):
                db.add(Valuation(asset_id=a.id, date=rng.choice([day(), date(2025, 3, 31)]), value_inr=paise(1000, 900000),
                                 source=rng.choice(["manual", "passbook"])))
    for _ in range(35):
        for kind in (AT.FD, AT.RD):
            a = asset(kind, AssetClass.DEBT)
            start = day(date(2018, 1, 1), date(2026, 12, 1))
            if rng.random() < 0.85:
                principal = paise(1000, 500000)
                matured = rng.random() < 0.3
                db.add(FDDetail(asset_id=a.id, bank="Made-up Bank", fd_type=FDType.RD if kind == AT.RD else FDType.FD,
                                principal_amount=principal, interest_rate_pct=round(rng.uniform(3, 9), 2),
                                compounding=rng.choice(list(CompoundingType)), start_date=start,
                                maturity_date=start + timedelta(days=rng.choice([1, 180, 365, 400, 1095, 3650])),
                                maturity_amount=(principal + paise(10, 9000)) if rng.random() < 0.4 else None,
                                is_matured=matured))
            if rng.random() < 0.7:
                txn(a, T.CONTRIBUTION, start, None, -paise(1000, 500000))
            if rng.random() < 0.3:
                txn(a, T.INTEREST, day(), None, paise(10, 9000))
            if rng.random() < 0.2:
                txn(a, T.WITHDRAWAL, day(), None, paise(1000, 600000))
            if rng.random() < 0.2:
                db.add(Valuation(asset_id=a.id, date=day(), value_inr=paise(1000, 600000)))
    db.commit()


def rows_of(uow, a):
    return {
        "asset": {"id": a.id, "member_id": a.member_id, "name": a.name, "identifier": a.identifier,
                  "scheme_category": a.scheme_category, "asset_type": a.asset_type.value,
                  "asset_class": a.asset_class.value, "is_active": a.is_active, "created_at": a.created_at.isoformat()},
        "txns": [{"id": t.id, "txn_id": t.txn_id, "type": t.type.value, "date": t.date.isoformat(), "units": t.units,
                  "amount": t.amount_inr, "lot_id": t.lot_id, "notes": t.notes}
                 for t in uow.transactions.list_by_asset(a.id)],
        "valuations": [{"id": v.id, "date": v.date.isoformat(), "value": v.value_inr, "source": v.source}
                       for v in uow.valuations.list_by_asset(a.id)],
        "deposit": (lambda fd: fd and {"fd_type": fd.fd_type.value, "principal": fd.principal_amount,
                                       "rate": fd.interest_rate_pct, "compounding": fd.compounding.value,
                                       "start": fd.start_date.isoformat(), "maturity": fd.maturity_date.isoformat(),
                                       "maturity_amount": fd.maturity_amount, "is_matured": fd.is_matured})(uow.fd.get_by_asset_id(a.id)),
        "price": (lambda p: p and {"price": p.price_inr, "fetched_at": p.fetched_at.isoformat(), "source": p.source,
                                   "is_stale": p.is_stale})(uow.price_cache.get_by_asset_id(a.id)),
    }


def per_holding(uow, registry, a):
    from app.engine.lot_helper import LotHelper
    s = registry.get(a.asset_type.value)
    out = {}
    try:
        out["returns"] = plain(s.compute(a, uow).model_dump())
    except Exception as e:  # noqa: BLE001 - recorded: the Rust port must fail too
        out["returns_error"] = type(e).__name__
    try:
        out["lots"] = plain([l.model_dump() for l in s.compute_lots(a, uow)])
        if hasattr(s, "stcg_days"):
            h = LotHelper(stcg_days=s.stcg_days)
            out["matched"] = plain(h.match(*h.build_lots_sells(uow.transactions.list_by_asset(a.id))))
    except Exception as e:  # noqa: BLE001
        out["lots_error"] = type(e).__name__
    if "returns" in out:
        try:
            out["portfolio_cashflows"] = plain(s.get_portfolio_cashflows(a, uow))
        except Exception as e:  # noqa: BLE001
            out["cashflows_error"] = type(e).__name__
    return out


def pages(service, filters):
    out = []
    for members in filters:
        out.append({
            "member_ids": members,
            "holdings": plain(service.get_holdings(member_ids=members)),
            "holdings_mf_gold": plain(service.get_holdings(asset_types=["MF", "SGB"], member_ids=members)),
            "breakdown": plain(service.get_breakdown(member_ids=members)),
            "allocation": plain(service.get_allocation(member_ids=members)),
            "gainers": plain(service.get_gainers(n=5, member_ids=members)),
            "overview": plain(service.get_overview(member_ids=members)),
            "overview_fd": plain(service.get_overview(asset_types=["FD", "RD"], member_ids=members)),
            "tracked": [{"entered_on": t.entered_on.isoformat(), "cashflows": plain(t.cashflows),
                         "closed_on": plain(t.closed_on)} for t in service.tracked_holdings(member_ids=members)],
        })
    return out


def session(url):
    from sqlalchemy import create_engine
    from sqlalchemy.orm import Session
    from sqlalchemy.pool import StaticPool
    engine = create_engine(url, connect_args={"check_same_thread": False}, poolclass=StaticPool)
    return engine, Session(engine)


def demo_is_the_made_up_one(demo: Path) -> None:
    """The demo database's pages go into the public repository: refuse any other file, so a
    real database can never be recorded by mistake."""
    import hashlib
    listed = Path(__file__).resolve().parents[2] / "allowed-fixtures.txt"
    wanted = next(line.split()[0] for line in listed.read_text().splitlines()
                  if line.endswith("tools/parity/reference/store/demo.sqlite"))
    if hashlib.sha256(demo.read_bytes()).hexdigest() != wanted:
        sys.exit(f"{demo} is not the made-up demo database that record_store wrote; refusing to record it")


def main(out_dir: Path, demo: Path) -> None:
    os.environ["DATABASE_URL"] = "sqlite://"     # the app, once imported, never opens a real database
    demo_is_the_made_up_one(demo)
    import logging
    logging.disable(logging.WARNING)
    from app.database import Base
    from app.repositories.unit_of_work import UnitOfWork
    from app.services.returns.portfolio_returns_service import PortfolioReturnsService
    from app.services.returns.strategies.registry import DefaultReturnsStrategyRegistry
    freeze()
    registry = DefaultReturnsStrategyRegistry()
    out_dir.mkdir(parents=True, exist_ok=True)

    engine, db = session("sqlite:///:memory:")
    Base.metadata.create_all(engine)
    build(db, random.Random(20261220))
    uow = UnitOfWork(db)
    holdings = []
    for a in uow.assets.list(active=None):
        holdings.append({**rows_of(uow, a), **per_holding(uow, registry, a)})
    service = PortfolioReturnsService(db, registry)
    synthetic = {"today": TODAY.isoformat(), "holdings": holdings,
                 "pages": pages(service, [None, [1], [1, 2], [2, 3], []])}
    (out_dir / "synthetic.json").write_text(json.dumps(synthetic, indent=0, sort_keys=True) + "\n")

    engine, db = session(f"sqlite:///{demo.resolve().as_uri()}?mode=ro&uri=true")
    uow = UnitOfWork(db)
    service = PortfolioReturnsService(db, registry)
    ids = [m.id for m in uow.members.list_all()]
    demo_out = {"today": TODAY.isoformat(),
                "holdings": [{"asset_id": a.id, **per_holding(uow, registry, a)} for a in uow.assets.list(active=None)],
                "pages": pages(service, [None, ids[:1], ids])}
    (out_dir / "demo.json").write_text(json.dumps(demo_out, indent=0, sort_keys=True) + "\n")
    print(f"{len(holdings)} made-up holdings, {len(demo_out['holdings'])} demo holdings")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
