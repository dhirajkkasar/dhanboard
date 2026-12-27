"""The import and inbox routes of the Python app, for the Rust API to match: made-up statements
previewed and saved (sources that need no network: PPF, NPS, EPF, SBI deposits, CAS), past
imports listed and undone, and the inbox page, its settings, the connection test, a check on an
empty mailbox, missing statements put off, and the checks on each. Today is fixed at
2026-12-20.

The Rust API names the routes differently and gives the inbox page in one answer; each step
names Python's call and the Rust one, as in record_records_api.py. A file is sent as
{"multipart": {"file": PATH under tools/parity/reference, "user_inputs": ...}}; `{preview_id}`
in a route is the last preview's ID.

Writes DIR/imports.json. Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_imports_api DIR
"""
import json
import os
import sys
import tempfile
from pathlib import Path

os.environ["DATABASE_URL"] = "sqlite://"
os.environ["EPF_AUTOFILL_ON_STARTUP"] = "0"
os.environ["INBOX_SYNC_ENABLED"] = "0"
os.environ["API_TOKEN"] = ""
os.environ["ALLOW_MANUAL_ENTRY"] = "1"

from record_records_api import FrozenDateTime, cmp, stepper  # noqa: E402
from record_returns import freeze  # noqa: E402

REF = Path(__file__).resolve().parents[1] / "reference"
# Fake, made-up values only: an example.com address and a 16-letter stand-in app password.
ADDRESS = "asha@example.com"
APP_KEY = "fake fake fake fake"

PREVIEW = dict(ignore=["preview_id"])
BATCH = dict(ignore=["undone_at"])


def preview(source, fmt, path, member=None, inputs=None):
    q = f"source={source}&format={fmt}" + (f"&member_id={member}" if member else "")
    body = {"multipart": {"file": path, "user_inputs": inputs}}
    return (["POST", f"/import/preview-file?{q}", body], ["POST", f"/imports/preview?{q}", body])


def steps():
    s = []
    step = stepper(s)
    # The made-up PANs of record_imports.py, whose statements name them.
    step("a member", [["POST", "/members", {"pan": "ABCDE1234F", "name": "Asha"}]], compare=[cmp(0, ignore=["created_at"])])
    step("another member", [["POST", "/members", {"pan": "ABCPB0002B", "name": "Ravi"}]])
    py, rust = preview("nps", "csv", "csv/nps_tier1.csv", 1)
    step("a preview with risks", [py], rust, [cmp(0, **PREVIEW)])
    step("saved without accepting them", [["POST", "/import/commit-file/{preview_id}", None]],
         ["POST", "/imports/{preview_id}/commit", None])
    step("saved accepting them", [["POST", "/import/commit-file/{preview_id}?accept_risks=true", None]],
         ["POST", "/imports/{preview_id}/commit?accept_risks=true", None])
    step("saved twice", [["POST", "/import/commit-file/{preview_id}?accept_risks=true", None]],
         ["POST", "/imports/{preview_id}/commit?accept_risks=true", None])
    files = [("ppf", "csv", "csv/ppf_statement.csv", 1), ("epf", "pdf", "c6b/epf0.pdf", 1),
             ("sbi_fd", "pdf", "c6/sbi_fd0.pdf", 1), ("cas", "pdf", "mf/cas0.pdf", 1),
             ("ppf", "csv", "csv/ppf_statement.csv", 1)]
    for source, fmt, path, member in files:
        py, rust = preview(source, fmt, path, member)
        step(f"preview {path}", [py], rust, [cmp(0, **PREVIEW)])
        step(f"save {path}", [["POST", "/import/commit-file/{preview_id}?accept_risks=true", None]],
             ["POST", "/imports/{preview_id}/commit?accept_risks=true", None])
    py, rust = preview("nope", "csv", "csv/ppf_statement.csv", 1)
    step("a source the app does not know", [py], rust)
    py, rust = preview("ppf", "xlsx", "csv/ppf_statement.csv", 1)
    step("a format the source does not take", [py], rust)
    py, rust = preview("cas", "pdf", "csv/ppf_statement.csv", 1)
    step("a file that is not a PDF", [py], rust)
    step("no file", [["POST", "/import/preview-file?source=ppf&format=csv", None]],
         ["POST", "/imports/preview?source=ppf&format=csv", None])
    step("an unknown preview saved", [["POST", "/import/commit-file/not-a-preview", None]],
         ["POST", "/imports/not-a-preview/commit", None])
    step("past imports", [["GET", "/import/batches", None]], ["GET", "/imports/batches", None], [cmp(0, **BATCH)])
    step("one member's imports", [["GET", "/import/batches?member_ids=1", None]],
         ["GET", "/imports/batches?member_ids=1", None], [cmp(0, **BATCH)])
    step("another member's imports", [["GET", "/import/batches?member_ids=2", None]],
         ["GET", "/imports/batches?member_ids=2", None], [cmp(0, **BATCH)])
    step("an import undone", [["POST", "/import/batches/1/undo", None]], ["POST", "/imports/batches/1/undo", None],
         [cmp(0, **BATCH)])
    step("undone twice", [["POST", "/import/batches/1/undo", None]], ["POST", "/imports/batches/1/undo", None])
    step("an unknown import undone", [["POST", "/import/batches/99/undo", None]],
         ["POST", "/imports/batches/99/undo", None])
    step("past imports after the undo", [["GET", "/import/batches", None]], ["GET", "/imports/batches", None],
         [cmp(0, **BATCH)])

    page = [["GET", "/inbox/settings", None], ["GET", "/inbox/status", None], ["GET", "/inbox/files", None],
            ["GET", "/inbox/missing", None]]
    status = dict(ignore=["last_ok", "next"])
    step("the inbox page", page, ["GET", "/inbox", None],
         [cmp(0, "settings"), cmp(1, "status", **status), cmp(2, "files"), cmp(3, "missing")])
    settings = {"address": ADDRESS, "app_password": APP_KEY, "cams_password": "dummy-cams",
                "birth_dates": {"1": "1990-01-01"}, "member_addresses": {"1": ["asha.statements@example.com"]}}
    step("settings saved", [["PUT", "/inbox/settings", settings]])
    step("settings kept", [["PUT", "/inbox/settings", {}]])
    step("an address that is not one", [["PUT", "/inbox/settings", {"address": "not an address"}]])
    step("an app password that is not one", [["PUT", "/inbox/settings", {"app_password": "dummy-not-16-letters"}]])
    step("an unknown member's address", [["PUT", "/inbox/settings", {"member_addresses": {"9": ["x@example.com"]}}]])
    step("one address for two members",
         [["PUT", "/inbox/settings", {"member_addresses": {"2": ["asha.statements@example.com"]}}]])
    step("an unknown member's birth date", [["PUT", "/inbox/settings", {"birth_dates": {"9": "1990-01-01"}}]])
    step("the connection", [["POST", "/inbox/test", None]])
    step("a dry run", [["POST", "/inbox/check?dry_run=true", None]])
    step("a check", [["POST", "/inbox/check", None]])
    step("the inbox page after it", page, ["GET", "/inbox", None],
         [cmp(0, "settings"), cmp(1, "status", **status), cmp(2, "files"), cmp(3, "missing")])
    step("a waiting file only", [["GET", "/inbox/files?status=waiting", None]], ["GET", "/inbox?status=waiting", None],
         [cmp(0, "files")])
    step("a status that is not one", [["GET", "/inbox/files?status=lost", None]], ["GET", "/inbox?status=lost", None])
    later = {"member_id": 1, "kind": "cdsl"}
    step("a missing statement put off", [["POST", "/inbox/missing/later", later]])
    step("an unknown kind put off", [["POST", "/inbox/missing/later", {"member_id": 1, "kind": "LETTER"}]])
    step("an unknown member's statement put off", [["POST", "/inbox/missing/later", {"member_id": 9, "kind": "cdsl"}]])
    step("an unknown file saved", [["POST", "/inbox/files/99/approve", None]],
         ["POST", "/inbox/files/99", {"action": "approve"}])
    step("an unknown file dismissed", [["POST", "/inbox/files/99/dismiss", None]],
         ["POST", "/inbox/files/99", {"action": "dismiss"}])
    return s


def client(path):
    from fastapi.testclient import TestClient
    from sqlalchemy import create_engine
    from sqlalchemy.orm import sessionmaker
    from sqlalchemy.pool import StaticPool

    from app.api import dependencies
    from app.database import get_db
    from app.main import app
    from tests.inbox_fakes import FakeMailbox, FakeSecretStore, NoSender

    engine = create_engine(f"sqlite:///{path}", connect_args={"check_same_thread": False}, poolclass=StaticPool)
    db = sessionmaker(bind=engine)()
    secrets = FakeSecretStore()
    mailbox = FakeMailbox()

    class NoBackup:
        def take(self):
            pass

    app.dependency_overrides[get_db] = lambda: db
    app.dependency_overrides[dependencies.get_summary_sender] = NoSender
    app.dependency_overrides[dependencies.get_secret_store] = lambda: secrets
    app.dependency_overrides[dependencies.get_mailbox] = lambda: mailbox
    app.dependency_overrides[dependencies.get_backup] = lambda: NoBackup()
    return TestClient(app, raise_server_exceptions=os.environ.get("RAISE") == "1")


def call(c, method, path, body, last):
    path = path.replace("{preview_id}", last.get("preview_id", "none"))
    if body and "multipart" in body:
        m = body["multipart"]
        data = {"user_inputs": m["user_inputs"]} if m.get("user_inputs") else None
        if "content" in m:
            sent = (m["filename"], m["content"].encode())
        else:
            sent = (Path(m["file"]).name, (REF / m["file"]).read_bytes())
        r = c.request(method, "/api" + path, files={"file": sent}, data=data)
    else:
        r = c.request(method, "/api" + path, json=body)
    try:
        answer = r.json()
    except ValueError:
        answer = None
    if isinstance(answer, dict) and "preview_id" in answer:
        last["preview_id"] = answer["preview_id"]
    return {"status": r.status_code, "body": answer}


def main():
    out = Path(sys.argv[1])
    from record_tax import migrate
    import app.main  # noqa: F401 - every module loaded before today is fixed
    freeze()
    from datetime import date
    import app.repositories.row_changes as row_changes
    row_changes.date = date         # compared with isinstance, not asked for today
    import app.api.inbox as inbox_api
    import app.services.price_service as price_service
    inbox_api.datetime = FrozenDateTime
    price_service.datetime = FrozenDateTime
    with tempfile.TemporaryDirectory() as work:
        path = Path(work) / "app.sqlite"
        migrate(path)
        c = client(path)
        s = steps()
        last = {}
        for st in s:
            st["py_answers"] = [call(c, m, p, b, last) for m, p, b in st["py"]]
    (out / "imports.json").write_text(json.dumps({"today": "2026-12-20", "steps": s}, indent=1, sort_keys=True) + "\n")
    print(len(s), "steps;", sum(1 for st in s if st["py_answers"][-1]["status"] >= 400), "refused")


if __name__ == "__main__":
    main()
