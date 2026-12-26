"""The tax page, unrealised gains and harvesting of a made-up household, as the Python app gives
them, for the Rust port to match.

Builds a Python app database at its last migration with the made-up holdings of
record_returns, three members (one an HUF), typed income, totals, tax payments and losses
carried from earlier years, and writes, under DIR (tools/parity/reference/tax):
  household.sqlite   the database before any page is asked for
  pages.json         every page, in the order asked (the tax page records this year's losses,
                     so the order matters), and the losses table at the end

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_tax DIR
"""
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
from datetime import date, timedelta
from pathlib import Path

from record_returns import TODAY, build, freeze, plain

YEARS = ["2023-24", "2024-25", "2025-26", "2026-27", "2027-28"]
MEMBERS = [None, 1, 2, 3]


def migrate(path: Path) -> None:
    env = dict(os.environ, DATABASE_URL=f"sqlite:///{path}")
    subprocess.run(["alembic", "upgrade", "head"], env=env, check=True, stdout=subprocess.DEVNULL,
                   stderr=subprocess.DEVNULL)


def add_tax_records(db, rng: random.Random) -> None:
    from app.models.income_item import IncomeItem
    from app.models.member import Member
    from app.models.member_tax_profile import MemberTaxProfile
    from app.models.tax_loss_carryforward import LossType, TaxLossCarryForward
    from app.models.tax_payment import TaxPayment

    db.get(Member, 3).pan = "ABCHC0003C"        # a Hindu undivided family: no 87A rebate
    for member in (1, 2, 3):
        for start in range(2021, 2028):
            fy = f"{start}-{(start + 1) % 100:02d}"
            r = rng.random()
            if r < 0.45:
                for kind in rng.sample(["SALARY", "RENT", "OTHER"], rng.randrange(1, 4)):
                    db.add(IncomeItem(member_id=member, fy_label=fy, kind=kind,
                                      amount_inr=rng.randrange(1, 4_000_000) * 100))
            elif r < 0.7:
                db.add(MemberTaxProfile(member_id=member, fy_label=fy,
                                        total_income_inr=float(rng.randrange(100_000, 6_000_000))))
            for _ in range(rng.randrange(0, 3)):
                db.add(TaxPayment(member_id=member, fy_label=fy, kind=rng.choice(["TDS", "TCS", "ADVANCE", "SELF_ASSESSMENT"]),
                                  description=rng.choice([None, "Made-up payment"]),
                                  paid_on=rng.choice([None, date(start, 6, 15) + timedelta(days=rng.randrange(300))]),
                                  reference=rng.choice([None, f"{rng.randrange(10**5):05d}"]),
                                  amount_inr=rng.randrange(100, 500_000) * 100))
        for start in range(2016, 2025):
            if rng.random() < 0.4:
                fy = f"{start}-{(start + 1) % 100:02d}"
                amount = float(rng.randrange(1_000, 400_000))
                db.add(TaxLossCarryForward(member_id=member, fy_label=fy, loss_type=rng.choice(list(LossType)),
                                           amount_inr=amount, remaining_inr=rng.choice([amount, amount / 2, 0.0]),
                                           expires_fy_label=f"{start + 8}-{(start + 9) % 100:02d}",
                                           date_of_filing=rng.choice([None, f"{start + 1}-07-31"])))
    from app.models.itr_return import ItrReturn
    from app.schemas.itr_models import Form16SummaryIn, ReturnInput

    def filed(member, fy, ay, status, salary):
        text = salary if isinstance(salary, str) else ReturnInput(
            member_id=member, fy_label=fy, ay_label=ay, salary=salary).model_dump_json()
        db.add(ItrReturn(member_id=member, fy_label=fy, ay_label=ay, revision=0, form_type="ITR2", status=status,
                         input_json=text))

    filed(1, "2025-26", "2026-27", "draft", [Form16SummaryIn(gross_salary=1_850_000, exemptions_10=40_000),
                                             Form16SummaryIn(gross_salary=320_000)])
    filed(2, "2024-25", "2025-26", "filed", [Form16SummaryIn(total_taxable_income=1_200_000)])
    filed(3, "2026-27", "2027-28", "draft", "{not a return")
    db.commit()


def looks_personal(path: Path) -> bool:
    """Whether the repository's personal-data check would flag the file's bytes: random
    floats can spell an email address or a phone number."""
    import importlib.util
    guard = Path(__file__).resolve().parents[2] / "check_no_personal_data.py"
    spec = importlib.util.spec_from_file_location("guard", guard)
    g = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(g)
    allowed = {line.strip().encode() for line in (guard.parent / "allowed-pans.txt").read_text().splitlines()}
    data = path.read_bytes()
    emails = [m.group().decode("latin-1") for m in g.EMAIL.finditer(data)]
    return (any(not g.EMAIL_OK.search(e) for e in emails) or bool(g.MOBILE.search(data))
            or bool(g.AADHAAR.search(data)) or any(m.group() not in allowed for m in g.PAN.finditer(data)))


def household(seed: int) -> Path:
    """The made-up household's database; the first seed from `seed` whose bytes pass the
    personal-data check."""
    from sqlalchemy import create_engine
    from sqlalchemy.orm import Session
    from scripts.seed_interest_rates import seed as seed_rates
    import sqlite3
    while True:
        work = Path(tempfile.mkdtemp())
        path = work / "household.sqlite"
        migrate(path)
        engine = create_engine(f"sqlite:///{path}")
        db = Session(engine)
        seed_rates(db)
        db.commit()
        rng = random.Random(seed)
        build(db, rng)
        add_tax_records(db, rng)
        db.close()
        engine.dispose()
        with sqlite3.connect(path) as raw:     # no freed pages left holding old bytes
            raw.execute("VACUUM")
        if not looks_personal(path):
            return path
        shutil.rmtree(work)
        seed += 1


def main(out_dir: Path) -> None:
    os.environ["DATABASE_URL"] = "sqlite://"     # the app, once imported, never opens a real database
    import logging
    logging.disable(logging.WARNING)
    from sqlalchemy import create_engine
    from sqlalchemy.orm import Session

    out_dir.mkdir(parents=True, exist_ok=True)
    path = household(20261221)
    work = path.parent
    shutil.copy(path, out_dir / "household.sqlite")

    import app.services.tax_service  # noqa: F401 - loaded before today is fixed in every module
    import app.engine.tax_harvest  # noqa: F401
    import app.engine.lot_engine  # noqa: F401
    from app.api import dependencies
    from app.repositories.portfolio_reader import PortfolioReader
    from app.repositories.unit_of_work import UnitOfWork
    from app.services.tax_service import TaxService
    freeze()
    db = Session(create_engine(f"sqlite:///{path}"))
    service = TaxService(uow_factory=lambda: UnitOfWork(db), resolver=dependencies._tax_resolver,
                         read_factory=lambda: PortfolioReader(db))

    def ask(name, call):
        try:
            return {"page": name, "result": plain(call())}
        except Exception as e:  # noqa: BLE001 - recorded: the Rust port must fail too
            db.rollback()
            return {"page": name, "error": type(e).__name__}

    pages = []
    for fy in YEARS:
        for member in MEMBERS:
            pages.append({"fy": fy, "member_id": member, **ask("summary", lambda: service.get_tax_summary(fy, member))})
    for member in MEMBERS:
        pages.append({"member_id": member, **ask("unrealised", lambda: service.get_unrealised_summary(member))})
        pages.append({"member_id": member, **ask("harvest", lambda: service.get_harvest_opportunities(member))})
    from app.models.tax_loss_carryforward import TaxLossCarryForward
    losses = [{"member_id": l.member_id, "fy_label": l.fy_label, "loss_type": l.loss_type.value,
               "amount_inr": l.amount_inr, "remaining_inr": l.remaining_inr,
               "expires_fy_label": l.expires_fy_label, "date_of_filing": l.date_of_filing}
              for l in db.query(TaxLossCarryForward).order_by(TaxLossCarryForward.member_id,
                                                              TaxLossCarryForward.fy_label,
                                                              TaxLossCarryForward.loss_type)]
    out = {"today": TODAY.isoformat(), "years": service.get_available_fys(), "pages": pages, "losses": losses}
    (out_dir / "pages.json").write_text(json.dumps(out, indent=0, sort_keys=True) + "\n")
    shutil.rmtree(work)
    errors = sum(1 for p in pages if "error" in p)
    print(f"{len(pages)} pages ({errors} errors), {len(losses)} losses")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
