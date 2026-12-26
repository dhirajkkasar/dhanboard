"""What the Python app's EPF passbook and Paasa importers read. Starts from the Python suite's
made-up files (tests/epf_passbooks.py, tests/paasa_mails.py), the EPF passbooks of the PDF
reference set (tools/parity/reference/pdf), and records variations of their text.

Writes, under DIR (tools/parity/reference/c6b): bases.json, the made-up *.pdf files and
cases.jsonl (see record_mf_cases.py for the layout).

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_c6b_cases DIR
"""
import dataclasses
import email
import hashlib
import json
import random
import sys
from pathlib import Path

from app.importers import epf_pdf_importer
from app.importers.epf_pdf_importer import EPFPDFImporter
from app.importers.paasa_importer import PaasaOrderImporter, PaasaSnapshotImporter
from app.services.inbox import identify
from record_mf_cases import _Pdf, canonical, cas_mutate, floats
from tests import epf_passbooks as epf
from tests import paasa_mails as paasa
from tests.inbox_fakes import pdf as lines_pdf

ROW, RAISED = (24_000, 22_750, 1_250), (30_000, 28_750, 1_250)
MEMBER = epf.MEMBER
OLD = "\n".join([
    f"Member ID/Name {MEMBER} / ASHA", "Establishment ID/Name BGBNG0000000000 / ACME TEST LIMITED",
    "--fooj.k dh lekfIr-- eqfnzr 27-11-2018 17:27:26",
    "OB Int. Updated upto 31/03/2017 10,000 9,000 500",
    "Apr-2017 15-05-2017 CR Cont. For Due-Month 052017 2,00,000 15,000 24,000 22,750 1,250",
    "May-2017 15-06-2017 CR Transfer In from old employer 1,000 1,000 5,000 4,000 0",
    "Int. Updated upto 31/03/2018 1,500 1,200 0",
    "Deduction of TDS on int on EE Cont Amt above 2.5 L -500 0 0",
    "Claim: Against PARA 57(1) 2,000 1,000",
    "Grand Total 2,00,000 2,00,000 24,000 22,750 1,250",
    "Total Contributions for the year [ 2017 ] 24,000 22,750 1,250",
    "Closing Balance as on 31/03/2018 33,000 33,950 1,750",
])
EPF_ROWS = [
    "Apr-2025 15-05-2025 CR Cont. For Due-Month 052025 2,00,000 15,000 24,000 22,750 1,250",
    "Cont. for the Due-Month", "Mar-2025 01-04-2025 CR 2,00,000 15,000 24,000 22,750 1,250", "202504",
    "Int. Updated upto 31/03/2026 9,000 8,000 0", "Int. Updated upto 31/03/2026 0 0 0",
    "Deduction of TDS on int on EE Cont Amt above 2.5 L -300 0 0", "Deduction of TDS on int -abc - 5",
    "Claim: Against PARA 57(1) 1,00,000 50,000", "Claim: Against PARA 57(1) , ,",
    "Jun-2025 15-06-2025 CR Transfer In 1 2 3,000 2,000 500", "Jun-2025 15-06-2025 CR only 1 2",
    "Grand Total 1,00,000 90,000 5,000 0", "Grand Total , , , ,",
    "Total Transfer-Ins/VDRs for the year [ 2025 ] 3,000 2,000 500",
    "Total Withdrawals for the year [ 2025 ] 1,00,000 50,000 0",
    "Closing Balance as on 31/03/2026 1 2 3", "OB Int. Updated upto 31/03/2025 0 0 0",
    "Printed On : 24-03-2026 15:07:02", "Printed On : 31-02-2026", "| Establishment ID/Name", "/ SOME NAME",
    "Member ID/Name ZZ99 / X", "Cont. For Due-Month 132025 1 1 1 1 1", "Cont. For Due-Month 012025 1 1 9" + "9" * 400 + " 1 1",
    "Int. Updated upto 31/02/2026 1 1 1", "Deduction of TDS\u0902 on int 1 1 1", "Apr-2025\u0902 15-05-2025 CR 1 2 3 4 5",
]


def epf_texts():
    pb = epf.passbook
    made = [
        pb(2025, (100_000, 90_000, 5_000), [ROW] * 12, (9_000, 8_000, 0)), pb(2025, (0, 0, 0), [ROW]),
        pb(2026, (100_000, 90_000, 5_000), [ROW] * 5),
        pb(2025, (100_000, 90_000, 5_000), [ROW] * 12, (9_000, 8_000, 0), unlisted=300),
        pb(2025, (100_000, 90_000, 5_000), [ROW] * 12, (9_000, 8_000, 0), unlisted=5_000),
        pb(2025, (100_000, 90_000, 5_000), [ROW] * 12, (9_000, 8_000, 0), unlisted=-300),
        pb(2025, (100_000, 90_000, 5_000), [ROW] * 12, (9_000, 8_000, 0), closing=[397_000, 370_700, 20_000]),
        pb(2025, (100_000, 90_000, 5_000), [ROW] * 12, (9_000, 8_000, 0), total=(300_000, 273_000, 15_000)),
        pb(2026, (296_700, 281_000, 15_000), [ROW] + [RAISED] * 4, middle=["another printing"]),
    ]
    files = [(f"epf{k}.pdf", data) for k, data in enumerate(made)]
    files.append(("epf_old.pdf", lines_pdf(*OLD.split("\n"))))
    reference = Path(__file__).resolve().parents[1] / "reference" / "pdf"
    texts = {}
    for path in sorted(reference.glob("*.json")):
        pages = json.loads(path.read_text()).get("pages")
        if pages and "Member Passbook" in pages[0]["text"]:
            texts[f"ref_{path.stem[:12]}"] = pages[0]["text"]
    return files, texts


def epf_outcome(run) -> dict:
    try:
        r = run()
    except Exception as exc:  # Python crashed; Rust must report an error
        return {"crash": type(exc).__name__}
    return floats({
        "source": r.source, "transactions": [dataclasses.asdict(t) for t in r.transactions],
        "errors": r.errors, "warnings": r.warnings, "notes": r.notes,
        "epf_closing": dataclasses.asdict(r.epf_closing) if r.epf_closing else None,
        "member_id": r.member_id, "establishment_name": r.establishment_name, "print_date": r.print_date,
        "grand_total_emp_deposit": r.grand_total_emp_deposit, "grand_total_er_deposit": r.grand_total_er_deposit,
    })


def epf_on_text(text):
    real = epf_pdf_importer.pdfplumber.open
    epf_pdf_importer.pdfplumber.open = lambda _: _Pdf([{"text": text, "tables": []}])
    try:
        return epf_outcome(lambda: EPFPDFImporter().parse(b""))
    finally:
        epf_pdf_importer.pdfplumber.open = real


def order_text(**kw) -> str:
    msg = email.message_from_bytes(paasa.order(**kw), policy=email.policy.default)
    return msg.get_body(("plain",)).get_content()


def paasa_outcome(importer, data: bytes) -> dict:
    try:
        r = importer.parse(data)
    except Exception as exc:
        return {"crash": type(exc).__name__}
    if any(t.txn_type not in ("BUY", "SELL") for t in r.transactions):
        return {"crash": "BadKind"}  # a lower-case side is no trade kind Python could store
    try:
        v = importer.validate(r)
        check = {"is_valid": v.is_valid, "errors": v.errors, "required_inputs": v.required_inputs}
    except Exception as exc:
        check = {"crash": type(exc).__name__}
    try:
        months = type(importer).extract_required_month_years(data)
    except Exception as exc:
        months = {"crash": type(exc).__name__}
    def txn(t):
        d = dataclasses.asdict(t)
        fx = d["forex_rate"]
        d["forex_rate"] = float(fx) if isinstance(fx, (int, float)) else None
        return d
    return floats({
        "source": r.source, "transactions": [txn(t) for t in r.transactions], "errors": r.errors,
        "warnings": r.warnings, "account": [dataclasses.asdict(a) for a in r.account], "period_end": r.period_end,
        "validate": check, "months": months,
    })


ORDER_LINES = ["BUY VOO", "SELL VOO", "buy voo", "BUY BRK.B", "Shares 1,000.5", "Shares 0", "Shares 1.2.3",
               "Average price $ 1,234.5", "Average price $1.2.3", "Buy amount $669.00", "Sell amount $1e3",
               "Est. brokerage fee $0.35", "Est. brokerage fee $0", "Filled at 11 Jun 2026 12:23 am",
               "Filled at 11 jun 2026  12:23  PM", "Filled at 1 Jan 0001 12:00 am", "Filled at 8 Mar 2026 2:30 pm",
               "Filled at 9 Mar 2026 1:30 am", "Filled at 1 Nov 2026 11:30 am", "Filled at 31 Feb 2026 1:00 am",
               "Filled at 15 Jan 1940 3:00 am", "Filled at soon", "order for Some Fund:", "Here's a summary for X:"]
RATES = [None, '{"2026-06": 85.0}', '{"2026-06": 85}', '{"2026-05": 84.0}', "{}", "[1]", '{"2026-06": "x"}',
         '{"2026-06": true}', '{"2026-06": 0}', "nope", '{"2026-03": 84.0, "2026-11": 86.0, "1940-01": 1}']
SNAPSHOT_LINES = ["12 December 2026 - 19 December 2026", "1 Jan 2026 - 31 Feb 2026", "Direct Investing", "x $1.00 avg.",
                  "Alpha $670.700 +$22.27", "1,000.5 $669.000 $670.700", "VOO $669.000 avg. (+3.43%)", "voo $1 avg.",
                  "2 $1 $2", "QQQ $1.00 avg.", "avg."]


def main(folder: str) -> None:
    root = Path(folder)
    root.mkdir(parents=True, exist_ok=True)
    for old in root.glob("*.pdf"):
        old.unlink()
    rng = random.Random(20261228)
    bases, cases = {}, []

    def add(case, out, first=False):
        case["sha"] = hashlib.sha256(canonical(out).encode()).hexdigest()
        if first:
            case["out"] = out
        if "crash" in out:
            case["crash"] = out["crash"]
        cases.append(case)

    def mutate(lines, pool):
        edits = cas_mutate(rng, lines)
        if rng.random() < 0.5:
            at = rng.randrange(len(lines) + 1)
            row = rng.choice(pool)
            lines.insert(at, row)
            edits.append(["ins", at, row])
        return edits

    files, texts = epf_texts()
    for name, data in files:
        (root / name).write_bytes(data)
        add({"importer": "epf", "pdf": name}, epf_outcome(lambda: EPFPDFImporter().parse(data)))
        with epf_pdf_importer.pdfplumber.open(__import__("io").BytesIO(data)) as doc:
            texts[name.removesuffix(".pdf")] = doc.pages[0].extract_text() or ""
    for name, text in texts.items():
        bases[name] = text
        for n in range(70):
            lines = text.split("\n")
            edits = [] if n == 0 else mutate(lines, EPF_ROWS)
            add({"importer": "epf", "base": name, "edits": edits}, epf_on_text("\n".join(lines)), first=n == 0)

    orders = [order_text(), order_text(side="SELL", ticker="AAPL", name="Apple Inc", shares="2.5", avg="200.10",
                                       amount="500.25", fee="0.50", filled="1 Nov 2026 11:30 am"),
              order_text(fee="0", filled="9 Mar 2026 1:30 am")]
    for k, text in enumerate(orders):
        name = f"order{k}"
        bases[name] = text
        for n in range(120):
            lines = text.split("\n")
            edits = [] if n == 0 else mutate(lines, ORDER_LINES)
            rates = RATES[n % len(RATES)]
            data = "\n".join(lines).encode()
            add({"importer": "paasa_order", "base": name, "edits": edits, "user_inputs": rates},
                paasa_outcome(PaasaOrderImporter(user_inputs=rates), data), first=n == 0)

    snaps = [paasa.snapshot(("Vanguard S&P 500 ETF", "VOO", "1.2")),
             paasa.snapshot(("Vanguard S&P 500 ETF", "VOO", "1.2"), ("Invesco QQQ", "QQQ", "3")), paasa.snapshot()]
    for k, data in enumerate(snaps):
        name = f"snapshot{k}"
        (root / f"{name}.pdf").write_bytes(data)
        add({"importer": "paasa", "pdf": f"{name}.pdf"}, paasa_outcome(PaasaSnapshotImporter(), data))
        text = identify._pdf_text(data)
        bases[name] = text
        for n in range(80):
            lines = text.split("\n")
            edits = [] if n == 0 else mutate(lines, SNAPSHOT_LINES)
            mutated = "\n".join(lines)
            real = identify._pdf_text
            identify._pdf_text = lambda _: mutated
            try:
                out = paasa_outcome(PaasaSnapshotImporter(), b"")
            finally:
                identify._pdf_text = real
            add({"importer": "paasa", "base": name, "edits": edits}, out, first=n == 0)

    for kind, cls in (("epf", EPFPDFImporter), ("paasa", PaasaSnapshotImporter)):
        for k, data in enumerate([b"not a pdf", lines_pdf("Member ID/Name X1 / A", password="secret")]):
            name = f"bad_{kind}{k}.pdf"
            (root / name).write_bytes(data)
            run = epf_outcome(lambda: cls().parse(data)) if kind == "epf" else paasa_outcome(cls(), data)
            add({"importer": kind, "pdf": name}, run)

    (root / "bases.json").write_text(json.dumps(bases, ensure_ascii=False, indent=0))
    with open(root / "cases.jsonl", "w") as f:
        for case in cases:
            f.write(json.dumps(case, ensure_ascii=False) + "\n")
    print(f"{len(cases)} cases, {sum('crash' in c for c in cases)} crashed", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1])
