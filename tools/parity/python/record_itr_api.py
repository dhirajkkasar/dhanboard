"""The ITR routes of the Python app on the made-up household of record_tax.py, for the Rust API
to match: each member's returns prepared, filled with made-up details, checked, assembled,
validated, generated and downloaded, then imported as filed and revised, with the refusals
on the way. Today is fixed at 2026-12-20; nothing is fetched.

The Rust API gives a return's readiness and the check of its file with the return, and takes
papers at one route; each step names Python's call and the Rust one, as in
record_records_api.py. A filed return is sent as {"multipart": {"content": TEXT, "filename":
NAME}}.

Writes DIR/itr.json. Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_itr_api DIR HOUSEHOLD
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

from record_imports_api import call, client  # noqa: E402
from record_itr_service import patch  # noqa: E402
from record_records_api import FrozenDateTime, cmp, stepper  # noqa: E402
from record_returns import freeze  # noqa: E402

TIMES = ["updated_at", "generated_at", "created_at"]


def run(c, s, name, py, rust=None, compare=None, last=None):
    step = stepper(s)
    step(name, py, rust, compare)
    st = s[-1]
    st["py_answers"] = [call(c, m, p, b, last if last is not None else {}) for m, p, b in st["py"]]
    return st["py_answers"][-1]


def record(out, copy):
    import app.main  # noqa: F401 - every module loaded before today is fixed
    import app.services.tax_service  # noqa: F401
    import app.services.itr_service  # noqa: F401
    import app.services.itr_json_service  # noqa: F401
    import app.engine.itr.builders  # noqa: F401
    import app.engine.itr.filing  # noqa: F401
    freeze()
    import app.services.price_service as price_service
    price_service.datetime = FrozenDateTime
    c = client(copy)
    s = []
    plain = dict(ignore=TIMES)
    more = dict(ignore=TIMES, extra=True)
    run(c, s, "returns of a member with none", [["GET", "/itr/returns?member_id=1", None]], compare=[cmp(0, **plain)])
    run(c, s, "returns without a member", [["GET", "/itr/returns", None]])
    run(c, s, "a return of an unknown member", [["POST", "/itr/returns", {"member_id": 99, "fy": "2025-26"}]])
    run(c, s, "a return for a year written wrong", [["POST", "/itr/returns", {"member_id": 1, "fy": "2025"}]])
    run(c, s, "an unknown return", [["GET", "/itr/returns/999", None]])
    run(c, s, "a return prepared with a stray query", [["POST", "/itr/returns?member_id=x", {"member_id": 1, "fy": "2025-26"}]],
        compare=[cmp(0, ignore=TIMES)])
    generated = {}
    for member in (1, 2, 3):
        for fy in ("2024-25", "2025-26"):
            got = run(c, s, f"prepare {member} {fy}", [["POST", "/itr/returns", {"member_id": member, "fy": fy}]],
                      compare=[cmp(0, **plain)])
            if got["status"] != 201:
                continue
            rid = got["body"]["id"]
            base = f"/itr/returns/{rid}"
            run(c, s, f"details {member} {fy}", [["PUT", f"{base}/input", patch(member)]],
                compare=[cmp(0, **more)])
            checked = ["GET", f"{base}?checks=true", None]
            run(c, s, f"readiness {member} {fy}", [["GET", f"{base}/readiness", None]], checked,
                [cmp(0, "readiness", absent=True)])
            run(c, s, f"check before assembling {member} {fy}", [["GET", f"{base}/validation", None]],
                checked, [cmp(0, "validation", absent=True)])
            # The Rust draft adds the interest it splits out; Python's answer model drops it.
            draft = run(c, s, f"assemble {member} {fy}", [["POST", f"{base}/assemble", None]],
                        compare=[cmp(0, extra=True)])
            if draft["status"] == 200 and draft["body"]["foreign_holdings"]:
                rows = [{"asset": h["name"], "entity": "Made-up Corp", "address": "1 Sample Street",
                         "zip_code": "00000", "peak": 1000 + i, "closing": 900 + i, "gross_paid": 0}
                        for i, h in enumerate(draft["body"]["foreign_holdings"])]
                run(c, s, f"foreign holdings {member} {fy}",
                    [["PUT", f"{base}/input", {"foreign": {"fa_asset_overrides": rows}}]], compare=[cmp(0, **more)])
                run(c, s, f"assemble again {member} {fy}", [["POST", f"{base}/assemble", None]],
                    compare=[cmp(0, extra=True)])
            run(c, s, f"check {member} {fy}", [["GET", f"{base}/validation", None]], checked,
                [cmp(0, "validation", absent=True)])
            run(c, s, f"generate without confirming {member} {fy}", [["POST", f"{base}/generate", None]],
                compare=[cmp(0, **plain)])
            done = run(c, s, f"generate {member} {fy}", [["POST", f"{base}/generate?confirm=true", None]],
                       compare=[cmp(0, **plain)])
            got = run(c, s, f"download {member} {fy}", [["GET", f"{base}/json", None]])
            if done["status"] == 200 and got["status"] == 200:
                generated[(member, fy)] = got["body"]
        run(c, s, f"returns of {member}", [["GET", f"/itr/returns?member_id={member}", None]],
            compare=[cmp(0, **plain)])
    for (member, fy), doc in generated.items():
        form = {"multipart": {"content": json.dumps(doc), "filename": f"filed-{member}-{fy}.json"}}
        got = run(c, s, f"filed {member} {fy}", [["POST", f"/itr/filed?member_id={member}", form]],
                  ["POST", f"/itr/returns?member_id={member}", form], [cmp(0, **plain)])
        if got["status"] == 200:
            rid = got["body"]["id"]
            run(c, s, f"a filed return changed {member} {fy}", [["PUT", f"/itr/returns/{rid}/input", {"dob": "1985-01-02"}]])
            run(c, s, f"revise {member} {fy}", [["POST", f"/itr/returns/{rid}/revise", None]], compare=[cmp(0, **plain)])
    for st in s:
        if st["name"] == "filed 3 2025-26":
            # The household's damaged return: Python fails with a 500 reading it.
            st.update(rust_status=422, rust_code="UNWORKABLE", why="a stored return that cannot be read")
    other = {"multipart": {"content": "{\"not\": \"a return\"}", "filename": "x.json"}}
    run(c, s, "a file that is not a filed return", [["POST", "/itr/filed?member_id=1", other]],
        ["POST", "/itr/returns?member_id=1", other])
    pdf = {"multipart": {"file": "csv/ppf_statement.csv", "user_inputs": None}}
    run(c, s, "a Form 16 that is not a PDF", [["POST", "/itr/returns/1/form16", pdf]],
        ["POST", "/itr/returns/1/documents?kind=form16", pdf])
    run(c, s, "a tax statement that is not a PDF", [["POST", "/itr/returns/1/tax-statement", pdf]],
        ["POST", "/itr/returns/1/documents?kind=tax-statement", pdf])
    run(c, s, "a prefill that is not JSON", [["POST", "/itr/returns/1/prefill", pdf]],
        ["POST", "/itr/returns/1/documents?kind=prefill", pdf])
    run(c, s, "an unknown figure settled", [["POST", "/itr/returns/1/differences/nope", {"use": "ours"}]])
    run(c, s, "a settlement that is not one", [["POST", "/itr/returns/1/differences/nope", {"use": "mine"}]])
    run(c, s, "an unknown return generated", [["POST", "/itr/returns/999/generate", None]])
    run(c, s, "an unknown return's file", [["GET", "/itr/returns/999/json", None]])
    (out / "itr.json").write_text(json.dumps({"today": "2026-12-20", "steps": s}, indent=1, sort_keys=True,
                                             ensure_ascii=False) + "\n")
    print(len(s), "steps;", sum(1 for st in s if st["py_answers"][-1]["status"] >= 400), "refused")


def main():
    out, household = Path(sys.argv[1]), Path(sys.argv[2])
    with tempfile.TemporaryDirectory() as work:
        copy = Path(work) / "household.sqlite"
        shutil.copy(household, copy)
        record(out, copy)


if __name__ == "__main__":
    main()
