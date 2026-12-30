"""A Python app database at its last migration, for `dhan migrate` to be checked against.

Builds it with the app's own migrations and demo seed, gives it invented holdings (invent.py), adds made-up rows
to the tables the seed leaves empty, and writes, under DIR (tools/parity/reference/store):
  demo.sqlite   the database
  rows.json     every row of every table, as Python's sqlite3 reads it

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_store DIR
"""
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
from datetime import date, datetime
from pathlib import Path

from invent import invent

FIXED = datetime(2026, 12, 20, 9, 30, 0, 123456)


def build(path: Path) -> None:
    env = dict(os.environ, DATABASE_URL=f"sqlite:///{path}")
    for cmd in (["alembic", "upgrade", "head"], [sys.executable, "scripts/seed_all.py"]):
        subprocess.run(cmd, env=env, check=True, stdout=subprocess.DEVNULL)
    os.environ["DATABASE_URL"] = env["DATABASE_URL"]
    from sqlalchemy import create_engine
    from sqlalchemy.orm import Session

    from app.models.allocation_plan import AllocationPlan
    from app.models.goal import Goal, GoalAllocation
    from app.models.import_batch import ImportBatch, ImportChange
    from app.models.inbox_file import InboxFile
    from app.models.inbox_message import InboxMessage
    from app.models.income_item import IncomeItem
    from app.models.itr_return import ItrReturn
    from app.models.job_run import JobRun
    from app.models.member import Member
    from app.models.member_address import MemberAddress
    from app.models.member_tax_profile import MemberTaxProfile
    from app.models.snapshot import PortfolioSnapshot
    from app.models.statement_reminder import StatementReminder
    from app.models.tax_loss_carryforward import LossType, TaxLossCarryForward
    from app.models.tax_payment import TaxPayment

    engine = create_engine(env["DATABASE_URL"])
    with Session(engine) as db:
        asha = Member(pan="ABCPE1234F", name="Asha Tester", is_default=True, created_at=FIXED)
        ravi = Member(pan="ABCPF1234G", name="Ravi Tester", created_at=FIXED)
        db.add_all([asha, ravi])
        db.flush()
        from app.models.asset import Asset
        for n, asset in enumerate(db.query(Asset).order_by(Asset.id)):
            asset.member_id = (asha, ravi, None)[n % 3].id if n % 3 != 2 else asha.id
        db.add_all([
            MemberAddress(member_id=asha.id, address="asha@example.com"),
            MemberAddress(member_id=asha.id, address="asha.work@example.com"),
            MemberAddress(member_id=ravi.id, address="ravi@example.com"),
            AllocationPlan(equity_pct=60, debt_pct=30, gold_pct=None, band_pts=5),
            MemberTaxProfile(member_id=asha.id, fy_label="2025-26", total_income_inr=1850000.5,
                             created_at=FIXED, updated_at=FIXED),
            MemberTaxProfile(member_id=ravi.id, fy_label="2024-25", total_income_inr=0.0,
                             created_at=FIXED, updated_at=FIXED),
            IncomeItem(member_id=asha.id, fy_label="2025-26", kind="SALARY", amount_inr=150000000),
            IncomeItem(member_id=asha.id, fy_label="2025-26", kind="RENT", amount_inr=24000000),
            IncomeItem(member_id=ravi.id, fy_label="2026-27", kind="OTHER", amount_inr=1234567),
            TaxPayment(member_id=asha.id, fy_label="2025-26", kind="ADVANCE", description="Q3 advance tax",
                       paid_on=date(2025, 12, 14), reference="00001", amount_inr=2500000, created_at=FIXED),
            TaxPayment(member_id=asha.id, fy_label="2025-26", kind="TDS", amount_inr=100, created_at=FIXED),
            TaxLossCarryForward(member_id=asha.id, fy_label="2023-24", loss_type=LossType.STCL, amount_inr=12345.67,
                                remaining_inr=2345.67, expires_fy_label="2031-32", date_of_filing="2024-07-30",
                                created_at=FIXED, updated_at=FIXED),
            TaxLossCarryForward(member_id=ravi.id, fy_label="2024-25", loss_type=LossType.LTCL, amount_inr=500.0,
                                remaining_inr=500.0, expires_fy_label="2032-33", created_at=FIXED, updated_at=FIXED),
            StatementReminder(member_id=asha.id, kind="cas", hidden_until=date(2027, 1, 15)),
            StatementReminder(member_id=ravi.id, kind="epf", hidden_until=date(2026, 12, 31)),
            JobRun(job="prices", started_at=FIXED, finished_at=FIXED, ok=True),
            JobRun(job="prices", started_at=datetime(2026, 12, 21, 9, 0), finished_at=datetime(2026, 12, 21, 9, 1),
                   ok=False, detail="Yahoo did not answer"),
            JobRun(job="backup", started_at=datetime(2026, 12, 22, 2, 0)),
            ItrReturn(member_id=asha.id, fy_label="2025-26", ay_label="2026-27", revision=0, form_type="ITR2",
                      status="filed", input_json='{"salary": 1}', draft_json=None, output_json='{"ITR": {}}',
                      schema_version="Ver1.0", generated_at=FIXED, created_at=FIXED, updated_at=FIXED),
            ItrReturn(member_id=asha.id, fy_label="2025-26", ay_label="2026-27", revision=1, form_type="ITR2",
                      status="draft", created_at=FIXED, updated_at=FIXED),
            InboxMessage(message_key="<m1@example.com>", status="done", created_at=FIXED),
            InboxMessage(message_key="<m2@example.com>", status="skipped", reason="No statement attached",
                         created_at=FIXED),
        ])
        db.flush()
        batch = ImportBatch(source="zerodha", filename="tradebook.csv", member_id=asha.id,
                            period_start=date(2025, 4, 1), period_end=date(2026, 3, 31), inserted=1, skipped=0,
                            pruned=0, changes=1, created_at=FIXED)
        db.add(batch)
        db.flush()
        db.add_all([
            ImportChange(batch_id=batch.id, table_name="transactions", row_id=1, asset_id=1, before=None,
                         after={"id": 1, "txn_id": "x", "amount_inr": -100, "date": "2025-04-01"}),
            InboxFile(message_key="<m1@example.com>", digest="ab" * 32, filename="cas.pdf",
                      sender="statements@example.com", subject="[Statement] Your statement", received_at=FIXED, kind="cas",
                      member_id=asha.id, status="saved", reasons=[], added=3, matched=1, batch_id=batch.id,
                      created_at=FIXED, updated_at=FIXED),
            InboxFile(message_key="<m3@example.com>", digest="cd" * 32, filename="odd.pdf",
                      sender="someone@example.com", subject="[No subject]", status="waiting",
                      reasons=["Not a statement we know"], created_at=FIXED, updated_at=FIXED),
            PortfolioSnapshot(member_id=asha.id, date=date(2026, 12, 1), total_value_paise=123456789,
                              breakdown_json='{"EQUITY": 1}', created_at=FIXED),
        ])
        goal = db.query(Goal).order_by(Goal.id).first()
        goal.notes = "Made-up goal"
        db.commit()
    engine.dispose()
    import app.database
    app.database.engine.dispose()


def tidy(path: Path) -> None:
    """Makes the seed's random values plainly made up, so that the personal-data check passes:
    lot IDs become numbered UUIDs and placeholder phone numbers the repo's test numbers."""
    con = sqlite3.connect(path)
    lots = [r[0] for r in con.execute(
        "SELECT lot_id FROM transactions WHERE lot_id IS NOT NULL GROUP BY lot_id ORDER BY min(id)")]
    for n, lot in enumerate(lots, 1):
        con.execute("UPDATE transactions SET lot_id = ? WHERE lot_id = ?", (f"00000000-0000-4000-8000-{n:012x}", lot))
    for old, new in (("9000000000", "9876543210"), ("9000000001", "9999999999")):  # personal-data: allow
        con.execute("UPDATE important_data SET fields_json = replace(fields_json, ?, ?)", (old, new))
    con.commit()
    con.close()


def dump(path: Path) -> dict:
    con = sqlite3.connect(path)
    out = {}
    for (table,) in con.execute("select name from sqlite_master where type='table' order by name"):
        cur = con.execute(f'select * from "{table}" order by rowid')
        names = [d[0] for d in cur.description]
        out[table] = [dict(zip(names, row)) for row in cur]
    return out


def main(folder: str) -> None:
    root = Path(folder)
    root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        db = Path(tmp) / "demo.sqlite"
        build(db)
        tidy(db)
        invent(db)
        con = sqlite3.connect(db)
        con.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        con.execute("PRAGMA journal_mode=DELETE")
        con.execute("VACUUM")
        con.close()
        shutil.copy(db, root / "demo.sqlite")
    rows = dump(root / "demo.sqlite")
    (root / "rows.json").write_text(json.dumps(rows, indent=0, ensure_ascii=False))
    print({t: len(r) for t, r in rows.items()}, file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1])
