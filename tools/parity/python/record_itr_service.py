"""The ITR returns of the made-up household of record_tax, as Python's ItrService and
ItrJsonService prepare, fill, assemble, generate, import and revise them, for the Rust port
to match. Every name, number and address below is made up.

Writes DIR/steps.json. Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_itr_service DIR
"""
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path

from record_returns import TODAY, freeze, plain

HERE = Path(__file__).resolve().parents[1] / "reference" / "tax" / "household.sqlite"
YEARS = ["2024-25", "2025-26"]


def patch(member_id: int) -> dict:
    """Made-up details that let a return be generated."""
    return {
        "first_name": "Made", "last_name": f"Up{member_id}", "dob": "1985-01-01",
        "aadhaar": "000011112222",
        "address": {"line1": "12 Made-up Lane", "line2": "Sample Nagar", "city": "Pune", "state_code": "19",
                    "pin": 411001, "mobile": "1111111111", "email": f"member{member_id}@example.com"},
        "bank_accounts": [{"bank_name": "Made-up Bank", "account_number": "11112222", "ifsc": "ABCD0001234",
                           "is_refund_account": True}],
        "verification": {"father_name": "Made-up Parent", "name": "Made Up", "pan": "ABCPA0001A", "place": "Pune"},
    }


def main(out_dir: Path) -> None:
    os.environ["DATABASE_URL"] = "sqlite://"
    import logging
    logging.disable(logging.WARNING)
    from sqlalchemy import create_engine
    from sqlalchemy.orm import Session

    out_dir.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp())
    path = work / "household.sqlite"
    shutil.copy(HERE, path)

    import app.services.tax_service  # noqa: F401 - loaded before today is fixed in every module
    import app.services.itr_service  # noqa: F401
    import app.services.itr_json_service  # noqa: F401
    import app.engine.itr.builders  # noqa: F401
    import app.engine.itr.filing  # noqa: F401
    from app.api import dependencies
    from app.models.tax_loss_carryforward import TaxLossCarryForward
    from app.repositories.portfolio_reader import PortfolioReader
    from app.repositories.unit_of_work import UnitOfWork
    from app.services.itr_archive import ItrArchive
    from app.services.itr_json_service import ItrJsonService
    from app.services.itr_service import ItrService
    from app.services.tax_service import TaxService
    freeze()
    db = Session(create_engine(f"sqlite:///{path}"))
    uow = lambda: UnitOfWork(db)  # noqa: E731
    tax = TaxService(uow_factory=uow, resolver=dependencies._tax_resolver, read_factory=lambda: PortfolioReader(db))
    itr = ItrService(uow, tax_service=tax, archive=ItrArchive(None))
    files = ItrJsonService(uow, itr, archive=ItrArchive(None))

    def record(r):
        return {"id": r.id, "fy_label": r.fy_label, "ay_label": r.ay_label, "revision": r.revision,
                "status": r.status, "form_type": r.form_type,
                "input": json.loads(r.input_json) if r.input_json else None}

    def losses(member_id):
        return [{"fy_label": l.fy_label, "loss_type": l.loss_type.value, "amount_inr": l.amount_inr,
                 "remaining_inr": l.remaining_inr, "expires_fy_label": l.expires_fy_label,
                 "date_of_filing": l.date_of_filing}
                for l in db.query(TaxLossCarryForward).filter_by(member_id=member_id)
                .order_by(TaxLossCarryForward.fy_label, TaxLossCarryForward.loss_type)]

    steps = []

    def ask(step, member_id, fy, call, **extra):
        entry = {"step": step, "member_id": member_id, "fy": fy, **extra}
        try:
            entry["result"] = plain(call())
        except Exception as e:  # noqa: BLE001 - recorded: the Rust port must fail too
            db.rollback()
            entry["error"] = [type(e).__name__, str(e)]
        steps.append(entry)
        return entry.get("result")

    for member_id in (1, 2, 3):
        generated = {}
        for fy in YEARS:
            r = ask("prepare", member_id, fy, lambda: record(itr.prepare(member_id, fy)))
            if r is None:
                continue
            rid = r["id"]
            ask("update", member_id, fy, lambda: itr.update_input(rid, patch(member_id)).model_dump(mode="json"),
                return_id=rid, patch=patch(member_id))
            ask("readiness", member_id, fy, lambda: itr.readiness(rid), return_id=rid)
            draft = ask("assemble", member_id, fy, lambda: itr.assemble(rid).to_json_dict(), return_id=rid)
            if draft and draft["foreign_holdings"]:
                rows = [{"asset": h["name"], "entity": "Made-up Corp", "address": "1 Sample Street",
                         "zip_code": "00000", "peak": 1000 + i, "closing": 900 + i, "gross_paid": 0}
                        for i, h in enumerate(draft["foreign_holdings"])]
                fa = {"foreign": {"fa_asset_overrides": rows}}
                ask("update", member_id, fy, lambda: itr.update_input(rid, fa).model_dump(mode="json"),
                    return_id=rid, patch=fa)
                ask("assemble", member_id, fy, lambda: itr.assemble(rid).to_json_dict(), return_id=rid)
            doc = ask("generate", member_id, fy, lambda: files.generate(rid, confirmed=True).document, return_id=rid)
            ask("losses", member_id, fy, lambda: losses(member_id))
            if doc is not None:
                generated[fy] = doc
        for fy, doc in generated.items():
            text = json.dumps(doc).encode()
            got = ask("import_filed", member_id, fy, lambda: (lambda rw: {**record(rw[0]), "warnings": rw[1]})(
                itr.import_filed(member_id, text)), document=doc)
            ask("losses", member_id, fy, lambda: losses(member_id))
            if got is not None:
                ask("revise", member_id, fy, lambda: record(itr.revise(got["id"])), return_id=got["id"])
        # The next year, seeded from the filed one.
        ask("prepare", member_id, "2026-27", lambda: record(itr.prepare(member_id, "2026-27")))

    out = {"today": TODAY.isoformat(), "years": itr.get_available_fys(), "steps": steps}
    (out_dir / "steps.json").write_text(json.dumps(out, indent=0, sort_keys=True, ensure_ascii=False) + "\n")
    shutil.rmtree(work)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
