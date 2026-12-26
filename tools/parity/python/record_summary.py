"""Records the monthly summary email Python composes from made-up figures, for
crates/dhan-services' summary parity test. Every name and number is made up; PANs are the
made-up ones in tools/allowed-pans.txt. Run from the Python backend:
    PYTHONPATH=.:/path/to/tools/parity/python uv run --frozen python record_summary.py OUT_DIR
"""
import json
import random
import sys
from datetime import date, datetime, timedelta
from types import SimpleNamespace

from app.schemas.inbox import CheckedFile, CheckResponse
from app.services.inbox import summary as s

NAMES = ["Asha", "Ravi", "Meera <b>&", "दीपक", "Ana Mari\u0301a"]
KINDS = [None, "cas", "cdsl", "mfcentral", "hdfc_fd", "epf", "paasa_order", "unknown_kind"]
STATUSES = ["saved", "matched", "waiting", "duplicate", "dismissed"]
TYPES = ["MF", "STOCK_IN", "STOCK_US", "RSU", "FD", "RD", "PPF", "EPF", "NPS", "GOLD", "SGB", "REAL_ESTATE", "CRYPTO"]
REASONS = [
    "Units do not reach the closing balance of ABCPF1234G",
    "GOLDBEES: 710 in the demat account, 500 in the tracker",
    "Folio 1234567/89 differs",
    "Account XXXXXX7777 is not known",
    "Number ५०३०००००७७७७ in Devanagari digits",
    "ABCPF1234GX is not a PAN, nor is xABCPF1234G",
    "Balance 12345 and 1234 and X1234 and 12X34",
    "",
    "a & b < c",
]
BANKS = ["HDFC", "ICICI", "SBI", "Kotak <Mahindra>"]


def amount(rng):
    return rng.choice([
        0.0, 0.4, -0.4, 0.5, 1.5, 2.5, 99.0, 999.5, 1234.5, 99_999.49, 99_999.5, -99_999.5, 1_00_000.0,
        9_999_499.0, 9_999_500.0, -9_999_500.0, 12_34_56_789.0, -12_34_567.0,
        round(rng.uniform(-5e5, 5e7), rng.choice([0, 2, 4])),
    ])


def case(rng, i):
    today = date(2026, rng.randint(1, 12), rng.randint(1, 28))
    members = {m: NAMES[m - 1] for m in range(1, rng.randint(1, 5) + 1)}
    snapshots = sorted({today - timedelta(days=rng.randint(0, 90)): rng.choice([0, rng.randint(1, 999_999_999)])
                        for _ in range(rng.randint(0, 4))}.items())
    fds = [{"member_id": rng.choice([None, *members, 99]), "bank": rng.choice(BANKS),
            "principal": rng.randint(1, 999_999_999), "maturity_date": today + timedelta(days=rng.randint(-5, 60)),
            "maturity_amount": rng.choice([None, 0, rng.randint(1, 999_999_999)])}
           for _ in range(rng.randint(0, 4))]
    breakdown = [{"asset_type": t, "total_invested": amount(rng), "total_current_value": amount(rng),
                  "xirr": rng.choice([None, rng.uniform(-1, 3), 0.1234, -0.00005])}
                 for t in rng.sample(TYPES, rng.randint(0, 5))]
    missing = [{"member_id": rng.choice([*members, 99]), "kind": rng.choice(KINDS[1:]),
                "last_received": datetime(2026, rng.randint(1, 12), rng.randint(1, 28), rng.randint(0, 23))}
               for _ in range(rng.randint(0, 2))]
    goals = [{"target_amount_inr": rng.choice([0.0, 1e5, 3e6, rng.uniform(1, 1e8)]),
              "current_value_inr": rng.choice([0.0, 9e5, 2e6, rng.uniform(0, 1e8)])}
             for _ in range(rng.randint(0, 3))]
    files = [{"filename": "x.pdf", "sender": "noreply@example.com", "subject": "s",
              "kind": rng.choice(KINDS), "member_id": rng.choice([None, *members, 99]),
              "status": rng.choice(STATUSES), "reasons": rng.sample(REASONS, rng.randint(0, 2)),
              "added": rng.choice([0, 0, 1, 5])}
             for _ in range(rng.randint(0, 6))]
    total = rng.choice([amount(rng), None])

    def assets_list(asset_type, active):
        return [SimpleNamespace(member_id=f["member_id"], fd_detail=SimpleNamespace(
            bank=f["bank"], principal_amount=f["principal"], maturity_date=f["maturity_date"],
            maturity_amount=f["maturity_amount"])) for f in fds]

    uow = SimpleNamespace(
        members=SimpleNamespace(list_all=lambda: [SimpleNamespace(id=k, name=v) for k, v in members.items()]),
        snapshots=SimpleNamespace(list_aggregated=lambda to_date: [
            {"date": d, "total_value_paise": v} for d, v in snapshots if d <= to_date]),
        assets=SimpleNamespace(list=assets_list),
        __enter__=None)

    class Uow:
        def __enter__(self):
            return uow

        def __exit__(self, *a):
            return False

    summary = s.MonthlySummary(
        uow_factory=Uow, overview=lambda: {"total_current_value": total},
        breakdown=lambda: {"breakdown": breakdown}, missing=lambda: missing,
        goals=lambda: [SimpleNamespace(**g) for g in goals], sender=None, today=lambda: today)
    check = CheckResponse(dry_run=False, ignored=0, files=[CheckedFile(**f) for f in files])
    subject, text, html = summary.compose(check)
    return {
        "today": today.isoformat(), "names": {str(k): v for k, v in members.items()},
        "snapshots": [[d.isoformat(), v] for d, v in snapshots],
        "fds": [{**f, "maturity_date": f["maturity_date"].isoformat()} for f in fds],
        "total": total, "breakdown": breakdown,
        "missing": [{"member_id": m["member_id"], "kind": m["kind"], "since": m["last_received"].date().isoformat()}
                    for m in missing],
        "goals": goals, "files": files,
        "subject": subject, "text": text, "html": html,
    }


def main(out):
    rng = random.Random(20261226)
    cases = [case(rng, i) for i in range(200)]
    values = [amount(rng) for _ in range(300)] + [rng.uniform(-1e9, 1e9) for _ in range(300)]
    money = [{"amount": v, "inr": s.inr(v), "inr_short": s.inr_short(v)} for v in values]
    safe = [{"text": t, "safe": s._safe(t)} for t in REASONS + [
        "ABCPF1234G", "abcpf1234g", "ABCPF1234G1", "_ABCPF1234G", "PAN:ABCPF1234G.", "12345", "1234", "XXXXX", "X1234",
        "1234X", "١٢٣٤٥", "a12345b", "12345_6", "folio 12345/67", "₹1,23,456"]]
    json.dump({"cases": cases, "money": money, "safe": safe}, open(f"{out}/cases.json", "w"), ensure_ascii=False)


if __name__ == "__main__":
    main(sys.argv[1])
