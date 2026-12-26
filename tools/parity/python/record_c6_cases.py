"""What the Python app's NPS statement PDF, fixed deposit advice and contract note importers
read. Starts from the Python suite's made-up files (tests/nps_pdfs.py, tests/fd_advices.py,
tests/contract_notes.py) and records variations of their pages, as record_mf_cases.py does.

Writes, under DIR (tools/parity/reference/c6): bases.json, the made-up *.pdf files and
cases.jsonl (see record_mf_cases.py for the layout).

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_c6_cases DIR
"""
import copy
import dataclasses
import hashlib
import json
import random
import sys
from pathlib import Path

from app.importers import contract_note_importer, fd_advice_importer, nps_pdf_importer
from app.importers.contract_note_importer import ZerodhaContractNoteImporter
from app.importers.fd_advice_importer import HDFCFDImporter, ICICIFDImporter, SBIFDImporter
from app.importers.nps_pdf_importer import NPSPDFImporter
from record_mf_cases import CELLS, _Pdf, canonical, cas_mutate, floats, pages_mutate, pages_of
from tests import contract_notes as cn
from tests import fd_advices as fd
from tests import nps_pdfs as nps
from tests.inbox_fakes import pdf as lines_pdf

ROWS = [
    ("01-Jun-26", "Opening balance", [("", "0.0000", ""), ("", "0.0000", "")]),
    ("08-Jun-26", "By Arrear - Arrear Contribution", [("450.00", "10.0000", "45.0000"), ("90.00", "2.0000", "45.0000")]),
    ("08-Jun-26", "By Contribution for May,2026", [("900.00", "20.0000", "45.0000"), ("180.00", "4.0000", "45.0000")]),
    ("04-Jul-26", "Billing for Q1, 2026-2027", [("(4.50)", "(0.1000)", "45.0000"), ("(0.90)", "(0.0200)", "45.0000")]),
    ("31-Jul-26", "Closing Balance", [("", "29.9000", ""), ("", "5.9800", "")]),
]
BLOCKS = [(s, [(day, words, *(cells[i][j] for j in (0, 2, 1))) for day, words, cells in ROWS])
          for i, s in enumerate((nps.E1, nps.C1))]


def nps_files():
    return [
        nps.side_by_side([nps.E1, nps.C1], ROWS, summary=["29.9000", "5.9800"]),
        nps.side_by_side([nps.E1, nps.C1], ROWS, charges=True, split_at=2),
        nps.one_by_one(*BLOCKS, summary=[(nps.E1, "29.9000"), (nps.C1, "5.9800")]),
        nps.one_by_one(*BLOCKS, split=True),
        nps.one_by_one(BLOCKS[0], summary=[(nps.E1, "29.9000"), (nps.C1, "5.9800")]),
        nps.side_by_side([nps.E1, nps.C1], ROWS, summary=["29.9000", "6.9800"]),
        nps.one_by_one(*[(s.replace("TIER I", "TIER II"), rows) for s, rows in BLOCKS]),
        nps.one_by_one((nps.E2_DIRECT, BLOCKS[0][1])),
    ]


def fd_files():
    return [
        ("sbi", SBIFDImporter, fd.sbi()), ("sbi", SBIFDImporter, fd.sbi(principal="150000.00", maturity="171591.00")),
        ("sbi", SBIFDImporter, fd.sbi(maturity="124394.00")), ("sbi", SBIFDImporter, fd.sbi(special=False)),
        ("sbi", SBIFDImporter, fd.sbi(start="10/01/2023", end="08/01/2025")),
        ("icici", ICICIFDImporter, fd.icici()), ("icici", ICICIFDImporter, fd.icici(plan="Quarterly Payout")),
        ("icici", ICICIFDImporter, fd.icici(maturity="400,000.00")),
        ("hdfc", HDFCFDImporter, fd.hdfc()), ("hdfc", HDFCFDImporter, fd.hdfc(kind="MONTHLY INCOME")),
        ("hdfc", HDFCFDImporter, fd.hdfc_branch()), ("hdfc", HDFCFDImporter, fd.hdfc(rate="-450.0")),
    ]


def note_files():
    acme, beta, gold = "INE000A01011", "INE000B01011", "INF000G01011"
    buy, sale = cn.trade("2001", "ACME", acme, "B", 10, 100.5), cn.trade("2002", "BETA", beta, "S", 4, 250)
    return [
        cn.note(buy, sale, cn.trade("2003", "GOLDBEES", gold, "B", 5, 101.2)),
        cn.note(*[cn.trade(str(3000 + i), "ACME", acme, "B", 1, 100 + i) for i in range(5)], per_page=2),
        cn.note(cn.trade("1", "BAJAJ-AUTO", acme, "B", 1, 9000)),
        cn.note(buy, cn.trade("9", "NIFTY26DECFUT", "", "B", 50, 24000)),
        cn.note(buy, cn.trade("9", "ACME", acme, "S", 10, 101)),
        cn.note(buy, cn.trade("8", "BETA", beta, "B", 3, 50, brokerage=1.5, remarks="Late order " * 10)),
        cn.note(buy, summary_of=[sale]),
        cn.note(),
    ]


def outcome(run) -> dict:
    try:
        r = run()
    except Exception as exc:  # Python crashed; Rust must report an error
        return {"crash": type(exc).__name__}
    return floats({
        "source": r.source,
        "transactions": [dataclasses.asdict(t) for t in r.transactions],
        "closing_units": [dataclasses.asdict(c) for c in r.closing_units],
        "deposit": dataclasses.asdict(r.deposit) if r.deposit else None,
        "errors": r.errors, "warnings": r.warnings, "notices": r.notices,
    })


def on_pages(make, module, pages):
    real = module.pdfplumber.open
    module.pdfplumber.open = lambda _: _Pdf(pages)
    try:
        return outcome(lambda: make().parse(b""))
    finally:
        module.pdfplumber.open = real


def main(folder: str) -> None:
    root = Path(folder)
    root.mkdir(parents=True, exist_ok=True)
    for old in root.glob("*.pdf"):
        old.unlink()
    rng = random.Random(20261227)
    bases, cases = {}, []

    def add(case, out, first=False):
        case["sha"] = hashlib.sha256(canonical(out).encode()).hexdigest()
        if first:
            case["out"] = out
        if "crash" in out:
            case["crash"] = out["crash"]
        cases.append(case)

    groups = [("nps", f"nps{k}", NPSPDFImporter, nps_pdf_importer, data) for k, data in enumerate(nps_files())]
    groups += [(f"{bank}_fd", f"{bank}_fd{k}", cls, fd_advice_importer, data) for k, (bank, cls, data) in enumerate(fd_files())]
    groups += [("zerodha", f"note{k}", ZerodhaContractNoteImporter, contract_note_importer, data)
               for k, data in enumerate(note_files())]
    for kind, name, cls, module, data in groups:
        (root / f"{name}.pdf").write_bytes(data)
        add({"importer": kind, "pdf": f"{name}.pdf"}, outcome(lambda: cls().parse(data)))
        pages = pages_of(data)
        bases[name] = pages
        for n in range(60):
            mutated = copy.deepcopy(pages)
            if n == 0:
                edits = []
            elif kind.endswith("_fd"):
                lines = "\n".join(p["text"] for p in mutated).split("\n")
                edits = cas_mutate(rng, lines)
                edits = [["lines", edits]]
                mutated = [{"text": "\n".join(lines), "tables": []}]
            else:
                edits = pages_mutate(rng, mutated)
            add({"importer": kind, "base": name, "edits": edits}, on_pages(cls, module, mutated), first=n == 0)

    for kind, cls in (("nps", NPSPDFImporter), ("sbi_fd", SBIFDImporter), ("zerodha", ZerodhaContractNoteImporter)):
        for k, data in enumerate([b"", b"not a pdf", lines_pdf("Trade Date: 22/12/2026", password="secret")]):
            name = f"bad_{kind}{k}.pdf"
            (root / name).write_bytes(data)
            add({"importer": kind, "pdf": name}, outcome(lambda: cls().parse(data)))

    (root / "bases.json").write_text(json.dumps(bases, ensure_ascii=False, indent=0))
    with open(root / "cases.jsonl", "w") as f:
        for case in cases:
            f.write(json.dumps(case, ensure_ascii=False) + "\n")
    print(f"{len(cases)} cases, {sum('crash' in c for c in cases)} crashed", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1])
