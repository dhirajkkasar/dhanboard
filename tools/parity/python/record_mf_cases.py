"""What the Python app's mutual fund statement importers read: CAMS/KFintech CAS text, and the
pages (text and tables) of CDSL and MF Central PDFs. Starts from the Python suite's made-up
statements (tests/cas_text.py, tests/cdsl_pdfs.py, tests/mfcentral_pdfs.py) and records
variations of them.

Writes, under DIR (tools/parity/reference/mf):
  bases.json   the starting points: CAS texts, and each PDF's pages as pdfplumber reads them
  *.pdf        the made-up PDFs themselves (CAS, CDSL, MF Central), read whole in a few cases
  cases.jsonl  one case a line: the importer, its base, the edits made to it, and the SHA-256
               of what Python returned, as canonical JSON (see `canonical`); the first case of
               each base keeps the JSON too. A case where Python crashed says so.

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python:. uv run --frozen python -m record_mf_cases DIR
"""
import copy
import dataclasses
import hashlib
import io
import json
import random
import sys
from pathlib import Path

import pdfplumber

from app.importers import cdsl_importer, mfcentral_importer
from app.importers.cas_importer import CASImporter
from app.importers.cdsl_importer import CDSLImporter
from app.importers.mfcentral_importer import MFCentralImporter
from tests import cas_text, cdsl_pdfs, mfcentral_pdfs
from tests.inbox_fakes import pdf as lines_pdf

# --- the starting points --------------------------------------------------------------------

BUY = "12-Jun-2018 Purchase 25,000.00 1,000.000 25.0000 1,000.000"
SEGREGATED = ("XY911-Alpha Ultra Short Fund-Segregated Portfolio1 (8.25% Bond) (Demat) - ISIN: Registrar : CAMS\n"
              "INF000A01VK0(Advisor: INZ000031633)")
WRAPPED = [
    SEGREGATED,
    "RMF01AGG-GAMMA FUND - SEGREGATED PORTFOLIO 1 - DIRECT (Non Demat) - ISIN: INF204KB10H Registrar :\n2 KFINTECH",
    "B151GZ-Delta Money Market Fund - Growth-Direct Plan (Non Registrar : CAMS\n-Demat) - ISIN: INF209K01UU3(Advisor: DIRECT)",
    "B92-Delta Large Cap Fund -Growth-Regular Plan (Non-Demat) - Registrar : CAMS\nISIN: INF209K01BR9(Advisor: ARN-0155)",
]
CAS_ROWS = [
    BUY,
    "12-Feb-2021 Payment - Units Extinguished (15,000.00) (500.000) 30.0000 500.000",
    "15-Apr-2021 Lateral Shift Out (To LF F.No:49)(To BETA (15,000.00) (500.000) 30.0000 500.000",
    "31-Dec-2018 Purchase-Reversed 0/ (12,500.00) (500.000) 25.0000 500.000",
    "15-Apr-2021 Lateral Shift In (From ST F.No:49) 15,000.00 500.000 30.0000 1,500.000",
    "16-Apr-2021 Redemption - Rejection Reversal 15,000.00 500.000 30.0000 1,500.000",
    "30-Dec-2019 Redemption Directly credited to your Bank account (DCB) (210.40) 1,000.000",
    "24-Jan-2020 Creation of units - Segregated Portfolio 1,200.000 1,200.000",
    "25-Jul-2026 IDCW Reinvestment @ Rs.2.08 per unit 2,080.00 80.000 26.0000 1,080.000",
    "13-Jun-2018 Mystery event 77.000 1,077.000 9.99",
    "08-Jun-2026 Purchase 40,000.00 100.000 400.0000 100.000",
    "19-Jun-2026 Switch Out Face value changed from Rs.1000.00 to Rs.100.00(To A (5,000.00) (100.000) 50.0000 0.000",
    "20-Jun-2026 Switch In Face value changed from Rs.1000.00 to Rs.100.00(From A 5,000.00 1,000.000 5.0000 1,000.000",
    "10-Jun-2024 Purchase - via MFUTILITY 1,000.00 100.000 10.0000 100.000",
    "05-JAN-2024 SIP Purchase Systematic 500.00 50.000 10.0000 150.000",
    "05-January-2024 Dividend Payout 75.25 150.000",
    "06-Jan-2024 *** Stamp Duty *** 0.05",
    "07-Jan-2024 Sub-division of units 0.00 10.000 1.0000 160.000",
    "10-Jun-2024 Purchase 1,000.00 100.000 10.0000 200.000",
]


def cas_texts():
    texts = [
        cas_text.statement(cas_text.fund([BUY, row], closing=row.split()[-1])) for row in CAS_ROWS[1:6]
    ]
    texts += [cas_text.statement(cas_text.fund(["11-Jun-2018 Purchase 50,000.00 20.000 2,500.0000 20.000"],
                                               scheme=s, closing="20.000")) for s in WRAPPED]
    texts.append(cas_text.statement(
        cas_text.fund([BUY, CAS_ROWS[6]], closing="1,000.000"),
        cas_text.fund(CAS_ROWS[7:8] + ["17-Jul-2020 Payment - Units Extinguished (1,800.00) (1,200.000) 1.5000 0.000"],
                      scheme=SEGREGATED),
        cas_text.fund([BUY, CAS_ROWS[8]], closing="1,080.000", pan="BBBPT5678K", folio="7654321 / 1"),
        cas_text.fund(CAS_ROWS[10:13], closing="1,000.000"),
        cas_text.fund([BUY, CAS_ROWS[9]], closing="1,077.000"),
        cas_text.fund(CAS_ROWS[13:], opening="100.000", closing="200.000", nav="10.0000", value="2,000.00",
                      cost="1,500.00")))
    return texts


def cdsl_files():
    a, b = cdsl_pdfs.ALPHA, cdsl_pdfs.BETA
    f = cdsl_pdfs.fund
    oct_ = f(a, "0", [("09-10-2026", "Purchase - via MFUTILITY 1765", "999.95", "99.995")], "99.995")
    sip = f(b, "0", [("14-10-2026", "Purchase Systematic Instalment No - 7/70", "500", "50.000")], "50.000", folio="77/0")
    c = cdsl_pdfs.cdsl
    return [
        c(oct_, sip), c(oct_, sip, split=True),
        c(f(a, "0", [("09-10-2026", "Purchase", "999.95", "99.995")] * 2, "199.990")),
        c(f(a, "99.995", [("09-10-2026", "Purchase", "999.95", "99.995")], "199.990")),
        c(f(b, "0", [("09-10-2026", "Purchase", "10", "1.000")], "1.000"), f(a, "0", [], "0")),
        c(f(a, "150.000", [("09-12-2026", "Purchase", "100", "10.000")], "160.000"), start="01-12-2026", end="31-12-2026"),
        c(f(a, "0", [("09-10-2026", "Purchase", "999.95", "99.995")], "120.000")),
        c(f(a, "0", [("09-10-2026", "Purchase", "999.95", "99.995")], "99.995", held="98.000")),
        c(oct_, drop_total=True),
        c(f(a, "0", [("09-10-2026", "Purchase", "999.95", "99.995"), ("12-10-2026", "Redemption", "-100", "-10.000")], "89.995")),
        c(f(a, "0", [("09-10-2026", "Switch In - From Beta", "999.95", "99.995")], "99.995")),
        c(f(a, "0", [("09-10-2026", "Purchase", "999.95", "99.995", "12.5", "0")], "99.995")),
        c(),
        c(f(a, "0", [("09-10-2026", "Purchase", "999.95", "99.995"), ("12-10-2026", "Redemption", "100", "10.000")], "89.995")),
        c(oct_, demat=[("INE000A01010", "SAME LTD", "10.000"), ("INE000B01026", "SPLITCO LTD NEW", "5.000"),
                       ("INF000G01015", "GOLD ETF", "710.000"), ("INE000E01012", "NEWCO LTD", "4.000")]),
        c(oct_, idle=[f(b, "0", [], "0", held="12.000")], pan="ZZZPT1234Q"),
    ]


def mfc_files():
    a, b = mfcentral_pdfs.ALPHA, mfcentral_pdfs.BETA
    f = mfcentral_pdfs.fund
    m = mfcentral_pdfs.mfcentral
    oct_ = f(a, "0.000", [("09-Oct-2026", "Purchase", "999.95", "99.995")], "99.995")
    return [
        m(oct_, f(b, "0.000", [("14-Oct-2026", "Systematic Investment", "500.00", "50.000")], "50.000")),
        m(oct_), m(oct_, start="02-Oct-2026"),
        m(f(a, "0.000", [("25-Oct-2026", "Gross IDCW Reinvestment @ Rs.150 per unit (Income Distribution: Rs. 0.00; "
                          "Capital Withdrawal: Rs. 2078.55)", "2,078.55", "0.595")], "0.595")),
        m(oct_, half_yearly=True, start="01-Apr-2026", end="31-Oct-2026"),
        m(oct_, half_yearly=True, xirr=True, start="01-Apr-2026", end="31-Oct-2026"),
        m(f(a, "", [], "", held="120.000"), half_yearly=True, start="01-Apr-2026", end="30-Nov-2026"),
        m(f(a, "", [], "", held="120.000"), half_yearly=True, xirr=True, start="01-Apr-2026", end="30-Nov-2026"),
        m(f(a, "0.000", [("09-Oct-2026", "Purchase", "999.95", "99.995")], "120.000")),
        m(f(a, "0.000", [("09-Oct-2026", "Purchase", "999.95", "99.995")], "99.995", held="98.000")),
        m(oct_, extra_total=999),
        m(f(a, "0.000", [("09-Oct-2026", "Purchase", "999.95", "99.995"), ("12-Oct-2026", "Redemption", "(100.00)", "(10.000)")],
            "89.995")),
        m(oct_, idle=[f(b, "0.000", [], "0.000", held="7.500")], pan="ZZZPT1234Q"),
    ]


# --- running the importers -------------------------------------------------------------------

class _Page:
    def __init__(self, page):
        self._page = page

    def extract_text(self):
        return self._page["text"]

    def extract_tables(self):
        return copy.deepcopy(self._page["tables"])


class _Pdf:
    def __init__(self, pages):
        self.pages = [_Page(p) for p in pages]

    def __enter__(self):
        return self

    def __exit__(self, *_):
        return False


def floats(value):
    if isinstance(value, bool) or value is None:
        return value
    if isinstance(value, (int, float)):
        return repr(float(value))
    if isinstance(value, dict):
        return {str(k): floats(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [floats(v) for v in value]
    if hasattr(value, "isoformat"):
        return value.isoformat()
    return value


def outcome(run) -> dict:
    try:
        r = run()
    except Exception as exc:  # Python crashed; Rust must report an error
        return {"crash": type(exc).__name__}
    return floats({
        "source": r.source,
        "transactions": [dataclasses.asdict(t) for t in r.transactions],
        "snapshots": [dataclasses.asdict(s) for s in r.snapshots],
        "demat": [dataclasses.asdict(d) for d in r.demat],
        "errors": r.errors, "warnings": r.warnings, "notices": r.notices,
        "statement_start": r.statement_start,
    })


def on_pages(cls, module, pages):
    """The importer's parse, with pdfplumber giving these pages."""
    real = module.pdfplumber.open
    module.pdfplumber.open = lambda _: _Pdf(pages)
    try:
        return outcome(lambda: cls().parse(b""))
    finally:
        module.pdfplumber.open = real


def canonical(value) -> str:
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def pages_of(data: bytes) -> list:
    with pdfplumber.open(io.BytesIO(data)) as doc:
        return [{"text": p.extract_text() or "", "tables": p.extract_tables()} for p in doc.pages]


# --- variations -------------------------------------------------------------------------------

WORDS = ["Purchase", "SIP", "Systematic", "Redemption", "Switch Out", "Switch-In", "Shift In", "IDCW Reinvestment",
         "Dividend", "Face value changed from Rs.10 to Rs.1", "Sub-division", "Creation of units", "Reversal",
         "Segregated", "Bonus", "Withdrawal", "Transfer Out", "Gross IDCW Reinvest", "Investment", "SYSPURCHASE",
         "Switch-IN\u0902", "Switch-IN\u00b2", "SIP\u00b2", "Purchase\u0902", "SIP\u203f x", "CAMS\u0902", "\u00b2KFINTECH"]
FIGURES = ["0", "0.000", "1.000", "99.995", "(10.000)", "-10.000", "1,000.00", "(1,234.50)", "12.5", ".5", "nan",
           "inf", "1e3", "1_000.00", "abc", "", " ", "-0", "٣.٥", "1,00,000.0000", "9" * 30 + ".00",
           "\u00b225,000.00", "25,\u00b200.00", "1.5\u00b2", "(Demat)1,000.0,05", "()", "1-2\u00b2"]
DATES = ["09-10-2026", "31-02-2026", "09-Oct-2026", "9-Oct-2026", "09-OCT-2026", "09-October-2026", "29-Feb-2024",
         "31-Sep-2026", "00-10-2026", "09-13-2026", "12-Jun-2018", "x"]
ISINS = ["INF000A01011", "INF000B01019", "INE000A01010", "INF209K01UU3", "INF0000", "inf000a01011"]


def cas_mutate(rng, lines):
    edits = []
    for _ in range(rng.randrange(1, 4)):
        n = len(lines)
        i = rng.randrange(n)
        op = rng.randrange(8)
        if op == 0:
            row = rng.choice(CAS_ROWS) if rng.random() < 0.6 else " ".join(
                [rng.choice(DATES), rng.choice(WORDS)] + [rng.choice(FIGURES) for _ in range(rng.randrange(0, 6))])
            edits.append(["ins", i, row]); lines.insert(i, row)
        elif op == 1:
            edits.append(["del", i]); del lines[i]
        elif op == 2:
            edits.append(["ins", i + 1, lines[i]]); lines.insert(i + 1, lines[i])
        elif op == 3:
            words = lines[i].split(" ")
            words[rng.randrange(len(words))] = rng.choice(FIGURES + WORDS + DATES + ISINS + ["***", "PAN:", "ISIN:"])
            new = " ".join(words)
            edits.append(["set", i, new]); lines[i] = new
        elif op == 4 and i + 1 < n:
            new = lines[i] + " " + lines[i + 1]
            edits += [["set", i, new], ["del", i + 1]]; lines[i] = new; del lines[i + 1]
        elif op == 5:
            new = rng.choice([str.upper, str.lower, str.strip])(lines[i])
            edits.append(["set", i, new]); lines[i] = new
        elif op == 6:
            line = lines[i]
            k = rng.randrange(len(line) + 1)
            new = line[:k] + rng.choice([" ", "-", "(", ")", ",", ".", "\u00a0", "ı", "İ"]) + line[k:]
            edits.append(["set", i, new]); lines[i] = new
        else:
            j = rng.randrange(n)
            a, b = lines[i], lines[j]
            edits += [["set", i, b], ["set", j, a]]; lines[i], lines[j] = b, a
    return edits


CELLS = FIGURES + WORDS + DATES + ISINS + ["Opening Balance", "Closing Balance", "Grand Total", None,
                                           "Portfolio Value ` 1,234.50 as on 31-10-2026", "Portfolio Value 99.00",
                                           "ISIN : INF000A01011 UCC : X1", "1234567 INF000A01011 ABCDG-Alpha 99.995 10.0000 1,000.00 999.95 x",
                                           "ISIN : INF000A01011\u0902 UCC", "1234567 INF000A01011 Alpha Growth 1-2\u00b2 99.995 10.0000 1,000.00 999.95 x"]


def pages_mutate(rng, pages):
    edits = []
    spots = [(p, t, r) for p, page in enumerate(pages) for t, table in enumerate(page["tables"]) for r in range(len(table))]
    for _ in range(rng.randrange(1, 4)):
        if not spots or rng.random() < 0.15:
            p = rng.randrange(len(pages))
            lines = pages[p]["text"].split("\n")
            i = rng.randrange(len(lines))
            words = lines[i].split(" ")
            words[rng.randrange(len(words))] = rng.choice(DATES + ["ZZZPT1234Q", "PAN :ABCDE1234F", "TO", "ISIN :",
                                                                   "\u0938\u0947TO", "\u0938TO", "PAN :ABCDE1234F\u0902"])
            lines[i] = " ".join(words)
            new = "\n".join(lines)
            edits.append(["text", p, new]); pages[p]["text"] = new
            continue
        p, t, r = rng.choice(spots)
        row = pages[p]["tables"][t][r]
        op = rng.randrange(5)
        if op <= 1 and row:
            c = rng.randrange(len(row))
            value = rng.choice(CELLS)
            edits.append(["cell", p, t, r, c, value]); row[c] = value
        elif op == 2:
            edits.append(["droprow", p, t, r]); del pages[p]["tables"][t][r]
        elif op == 3:
            edits.append(["duprow", p, t, r]); pages[p]["tables"][t].insert(r, list(row))
        elif row:
            c = rng.randrange(len(row))
            edits.append(["dropcell", p, t, r, c]); del row[c]
        spots = [(p, t, r) for p, page in enumerate(pages) for t, table in enumerate(page["tables"]) for r in range(len(table))]
    return edits


def main(folder: str) -> None:
    root = Path(folder)
    root.mkdir(parents=True, exist_ok=True)
    for old in root.glob("*.pdf"):
        old.unlink()
    rng = random.Random(20261226)
    bases, cases = {}, []

    def add(case, out):
        case["sha"] = hashlib.sha256(canonical(out).encode()).hexdigest()
        if "crash" in out:
            case["crash"] = out["crash"]
        cases.append(case)

    for k, text in enumerate(cas_texts()):
        name = f"cas{k}"
        bases[name] = text
        for n in range(80):
            lines = text.split("\n")
            edits = [] if n == 0 else cas_mutate(rng, lines)
            out = outcome(lambda: CASImporter().parse_text("\n".join(lines)))
            case = {"importer": "cas", "base": name, "edits": edits}
            if n == 0:
                case["out"] = out
            add(case, out)
        if k < 3:  # whole PDFs too, one line of text per line of the PDF
            data = lines_pdf(*filter(None, text.split("\n")))
            (root / f"{name}.pdf").write_bytes(data)
            add({"importer": "cas", "pdf": f"{name}.pdf"}, outcome(lambda: CASImporter().parse(data)))

    for kind, files, cls, module in (("cdsl", cdsl_files(), CDSLImporter, cdsl_importer),
                                      ("mfcentral", mfc_files(), MFCentralImporter, mfcentral_importer)):
        for k, data in enumerate(files):
            name = f"{kind}{k}"
            (root / f"{name}.pdf").write_bytes(data)
            add({"importer": kind, "pdf": f"{name}.pdf"}, outcome(lambda: cls().parse(data)))
            pages = pages_of(data)
            bases[name] = pages
            for n in range(70):
                mutated = copy.deepcopy(pages)
                edits = [] if n == 0 else pages_mutate(rng, mutated)
                out = on_pages(cls, module, mutated)
                case = {"importer": kind, "base": name, "edits": edits}
                if n == 0:
                    case["out"] = out
                add(case, out)

    for kind, cls in (("cas", CASImporter), ("cdsl", CDSLImporter), ("mfcentral", MFCentralImporter)):
        for k, data in enumerate([b"", b"not a pdf", lines_pdf("Folio No: 1", password="secret")]):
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
