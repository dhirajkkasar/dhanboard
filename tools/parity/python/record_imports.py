"""Imports of made-up statements, one after another, as the Python app saves them: what each
preview showed (with the trial on a copy), what each commit did, two undos, and every
holding, transaction, valuation, deposit, fund balance and import batch at the end.

Corporate action notices and SBI's USD rates come from fixed made-up lists, not the network.
Writes DIR/run.json (tools/parity/reference/imports). The files are the importers' own
made-up samples under tools/parity/reference.

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_imports DIR
"""
import json
import os
import sys
import tempfile
from datetime import date, datetime, timedelta
from pathlib import Path

REF = Path(__file__).resolve().parents[1] / "reference"

MEMBERS = [("ABCDE1234F", "Asha"), ("ABCPB0002B", "Ravi")]

# (source, format, file under reference/, member, user_inputs, subject)
STEPS = [
    ("zerodha", "csv", "csv/zerodha_tradebook.csv", 1, None, None),
    ("zerodha", "pdf", "c6/note0.pdf", 1, None, None),
    ("cas", "pdf", "mf/cas0.pdf", 1, None, None),
    ("cdsl", "pdf", "mf/cdsl0.pdf", 1, None, None),
    ("mfcentral", "pdf", "mf/mfcentral0.pdf", 1, None, None),
    ("cas", "pdf", "mf/cas1.pdf", 1, None, None),
    ("nps", "csv", "csv/nps_tier1.csv", 1, None, None),
    ("nps", "pdf", "c6/nps0.pdf", 1, None, None),
    ("ppf", "csv", "csv/ppf_statement.csv", 1, None, None),
    ("epf", "pdf", "c6b/epf0.pdf", 1, None, None),
    ("epf", "pdf", "c6b/epf1.pdf", 1, None, None),
    ("sbi_fd", "pdf", "c6/sbi_fd0.pdf", 1, None, None),
    ("sbi_fd", "pdf", "c6/sbi_fd0.pdf", 1, None, None),
    ("hdfc_fd", "pdf", "c6/hdfc_fd8.pdf", 2, None, None),
    ("fidelity_open", "csv", "csv/fidelity_open.csv", 2, '{"ticker": "AMZN"}', None),
    ("fidelity_closed", "csv", "csv/fidelity_closed.csv", 2, None, "Fw: AMZN closed lots"),
    ("fidelity_open", "csv", "csv/fidelity_open.csv", 2, '{"ticker": "AMZN"}', None),
    ("ibkr", "csv", "csv/ibkr_trades.csv", 2, None, None),
    ("paasa", "pdf", "c6b/snapshot0.pdf", 2, None, None),
    ("zerodha", "csv", "csv/zerodha_tradebook.csv", 2, None, None),
    ("cas", "pdf", "mf/cas0.pdf", 2, None, None),
    ("nope", "csv", "csv/zerodha_tradebook.csv", 1, None, None),
]

# Made-up notices by symbol: (ex-date, subject).
NOTICES = {
    "TCS": [(date(2023, 6, 15), "Bonus 1:1"), (date(2023, 7, 20), "Interim Dividend - Rs 9 Per Share"),
            (date(2023, 7, 20), "Special Dividend - Rs 9 Per Share")],
    "PIDILITIND": [(date(2023, 9, 1), "Sub-Division / Split From Rs 2/- To Rs 1/-"),
                   (date(2024, 7, 10), "Final Dividend - Rs 11 Per Share"),
                   (date(2023, 8, 1), "Dividend Re. 0.5 Per Share")],
    "ACME": [(date(2025, 2, 3), "Bonus 1:2 And Dividend - Rs 2 Per Share")],
}


def usd_rates():
    """A made-up rate for every day of 2014 to 2026 but Sundays."""
    day, rates = date(2014, 1, 1), {}
    while day <= date(2026, 12, 31):
        if day.weekday() != 6:
            rates[day] = round(70 + (day - date(2014, 1, 1)).days / 365, 2)
        day += timedelta(days=1)
    return rates


def main(out: Path) -> None:
    os.environ["DATABASE_URL"] = "sqlite://"
    from record_tax import migrate
    from record_returns import freeze

    from sqlalchemy import create_engine, text
    from sqlalchemy.orm import sessionmaker

    import app.services.corp_actions_service as corp
    from app.importers.pipeline import ImportPipeline
    from app.importers.registry import ImporterRegistry
    from app.models.member import Member
    from app.repositories.unit_of_work import UnitOfWork
    from app.repositories.workspace import Workspace
    from app.services.event_bus import SyncEventBus
    from app.services.imports.batch_service import ImportBatchService
    from app.services.imports.deduplicator import DBDeduplicator
    from app.services.imports.file_import_service import FileImportService
    from app.services.imports.orchestrator import ImportOrchestrator
    from app.services.imports.post_processors.epf import EPFPostProcessor
    from app.services.imports.post_processors.fd import FDPostProcessor
    from app.services.imports.post_processors.mf import MFPostProcessor
    from app.services.imports.post_processors.ppf import PPFPostProcessor
    from app.services.imports.post_processors.stock import StockPostProcessor
    from app.services.imports.preview_store import PreviewStore
    from app.services.sbi_rates import SbiMonthlyRates
    import app.services.imports.trial  # noqa: F401
    import app.services.imports.us_trades  # noqa: F401
    freeze()
    import app.repositories.row_changes as row_changes
    row_changes.date = date         # compared with isinstance, not asked for today

    asked = []

    def fetch(self, symbol, from_date, to_date):
        asked.append([symbol, from_date.isoformat(), to_date.isoformat()])
        return [{"exDate": d.strftime("%d-%b-%Y").upper(), "subject": s}
                for d, s in NOTICES.get(symbol, []) if from_date <= d <= to_date]

    corp.NSECorpActionFetcher.__init__ = lambda self: None
    corp.NSECorpActionFetcher.fetch = fetch

    class Rates:
        def usd_rates(self):
            return usd_rates()

    rates = SbiMonthlyRates(Rates())
    previews = PreviewStore(ttl_minutes=15)

    class Backup:
        def take(self):
            pass

    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "app.sqlite"
        migrate(path)
        engine = create_engine(f"sqlite:///{path}")
        db = sessionmaker(bind=engine, autoflush=False)()
        for pan, name in MEMBERS:
            db.add(Member(pan=pan, name=name))
        db.commit()

        def orchestrator(session):
            return ImportOrchestrator(
                uow_factory=lambda: UnitOfWork(session),
                pipeline=ImportPipeline(registry=ImporterRegistry(), deduplicator=DBDeduplicator(UnitOfWork(session).transactions)),
                preview_store=previews,
                post_processors=[StockPostProcessor(), MFPostProcessor(), PPFPostProcessor(), EPFPostProcessor(), FDPostProcessor()],
                event_bus=SyncEventBus(), record_batches=True, usd_rates=rates)

        service = FileImportService(Workspace(db, orchestrator), Backup())
        steps = []
        for source, fmt, name, member, inputs, subject in STEPS:
            step = {"source": source, "format": fmt, "file": name, "member_id": member, "user_inputs": inputs,
                    "subject": subject}
            asked.clear()
            options = {"filename": Path(name).name}
            if inputs:
                options["user_inputs"] = inputs
            if subject:
                options["subject"] = subject
            try:
                p = service.preview(source, fmt, (REF / name).read_bytes(), member, **options)
            except Exception as exc:
                db.rollback()
                step["error"] = [type(exc).__name__, str(exc)]
                steps.append(step)
                continue
            step["preview"] = {"new_count": p.new_count, "duplicate_count": p.duplicate_count,
                               "txn_ids": [t.txn_id for t in p.transactions], "warnings": p.warnings,
                               "risks": p.risks, "notes": p.notes}
            done = service.commit(p.preview_id, accept_risks=True)
            db.commit()
            step["commit"] = {"inserted": done.inserted, "skipped": done.skipped, "errors": done.errors,
                              "pruned": done.pruned}
            step["notices_asked"] = sorted(set(map(tuple, asked)))
            steps.append(step)

        batches = ImportBatchService(lambda: UnitOfWork(db))
        undos = []
        for batch_id in (18, 18, 1, 3):
            try:
                batches.undo(batch_id)
                db.commit()
                undos.append([batch_id, "ok"])
            except Exception as exc:
                db.rollback()
                undos.append([batch_id, type(exc).__name__, str(exc)])

        lots = {}

        def lot(value):
            return None if value is None else lots.setdefault(value, f"lot{len(lots)}")

        def rows(sql):
            return [dict(r._mapping) for r in db.execute(text(sql))]

        tables = {
            "assets": rows("SELECT id, member_id, name, identifier, mfapi_scheme_code, scheme_category, asset_type, "
                           "asset_class, currency, is_active FROM assets ORDER BY id"),
            "transactions": rows("SELECT id, txn_id, asset_id, type, date, units, price_per_unit, forex_rate, amount_inr, "
                                 "charges_inr, lot_id, notes FROM transactions ORDER BY id"),
            "valuations": rows("SELECT id, asset_id, date, value_inr, source, notes FROM valuations ORDER BY id"),
            "deposits": rows("SELECT asset_id, bank, fd_type, principal_amount, interest_rate_pct, compounding, start_date, "
                             "maturity_date, maturity_amount, is_matured, tds_applicable FROM fd_details ORDER BY asset_id"),
            "cas_snapshots": rows("SELECT id, asset_id, date, closing_units, nav_price_inr, market_value_inr, total_cost_inr "
                                  "FROM cas_snapshots ORDER BY id"),
            "batches": rows("SELECT id, source, filename, member_id, period_start, period_end, inserted, skipped, pruned, "
                            "undone_at IS NOT NULL AS undone FROM import_batches ORDER BY id"),
        }
        for t in tables["transactions"]:
            t["lot_id"] = lot(t["lot_id"])
        out.mkdir(parents=True, exist_ok=True)
        (out / "run.json").write_text(json.dumps({"steps": steps, "undos": undos, "tables": tables}, indent=1,
                                                 default=str) + "\n")
        print(f"{len(steps)} steps, {len(tables['transactions'])} transactions")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
