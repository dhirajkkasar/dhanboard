"""What the Python app reads from Form 16, Form 26AS, AIS and challan receipt texts: the
made-up samples of its test suite, and thousands of variations of them (lines dropped,
doubled, swapped, joined or split, figures and words changed, odd line breaks).

Writes tools/parity/reference/statements/cases.jsonl. Each line is one case: the sample it
starts from, the edits made to its lines, and what parse_form16_text, the tax statement
parser and basic_pay returned (or the exception they raised). Floats are written as
Python's repr, so that infinities survive JSON; a Form 16 keeps only the fields that
differ from a blank one.

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python uv run --frozen python -m record_statement_cases DIR
where DIR is tools/parity/reference/statements, holding the samples.
"""
import dataclasses
import json
import random
import re
import sys
from pathlib import Path

from app.engine import form16_parser, tax_statement_parser
from app.engine.form16_parser import basic_pay, parse_form16_text
from app.schemas.itr_models import Form16SummaryIn

BASES = ["form16_sample", "form16_traces_sample", "form26as_sample", "challan_receipt_sample", "ais_sample"]

ANNEXURE = [
    "Part B", "BASIC 1.00", "ANNEXURE TO FORM NO. 16", "Details of Salary Paid",
    "1. Salary as per provisions contained in Sec 17(1)", "ANN_BASIC 12,00,000.00",
    "Dearness Allowance 60,000.00", "ANN_SPL 7,40,000.00", "Total", "20,00,000.00", "Place : X",
]

POOL = [
    "PART-IV - Details of Transactions under section 194IA",
    "PART-V - Details of Transactions under proviso to section 194S",
    "PART-VI-Details of Tax Collected at Source",
    "PART II",
    "No Transactions Present",
    "Annual Tax Statement",
    "Challan Receipt",
    "Annual Information Statement",
    "Total (Rs.) 2500000.00 400000.00 390000.00",
    "Total (Rs.) 1,00,000.00 5.00 5.00",
    "1 ANOTHER TEST COMPANY LIMITED MUMA00000A 1000.00 100.00 100.00",
    "1 206C 31-Mar-2026 F 03-Jun-2026 - 500000.00 5000.00 5000.00",
    "2 194A 31-Mar-2026 P 03-Jun-2026 - 700.00 70.00 70.00",
    "3 194A 31-Mar-2026 - - 300.00 30.00 0.00",
    "4 SFT-016(SB) Interest income (SFT-016) - Savings TEST BANK LIMITED (AAACT1111H.TB000) 1 4,321",
    "5 TDS-193 Interest on securities (Section 193) TEST BONDS LIMITED (MUMT33333C) 1 2,000",
    "6 SFT-17 Sale of securities and units of mutual fund (SFT-17) TEST AMC (AAACT2222G.MF000) 3 1,50,000",
    "7 TDS-194K Income in respect of units (Section 194K) TEST MUTUAL FUND (MUMT55555E) 1 900",
    "8 TDS-Ann.Part Salary annexure (Section 192) ACME (BLRA00000Z) 1 10",
    "9 SFT-005 Purchase of mutual fund units (SFT-005) TEST AMC (AAACT2222G.MF000) 1 50,000",
    "10 TDS-194 Interest on income tax refund (Section 244A) INCOME TAX DEPARTMENT (DELI00000Z) 1 812",
    "1 Q4(Jan-Mar) 31/03/2026 4,321 0 0 Active",
    "2 06/05/2026 900 Active",
    "1 Active",
    "Major Head : Income Tax (Other than Companies) (0021)",
    "Minor Head : Advance Tax (100)",
    "Minor Head : Tax on Regular Assessment (400)",
    "Date of Deposit : 31-Feb-2026",
    "Date of Deposit : 15-jul-2026",
    "Amount (in Rs.) : Rs. 1,000.50",
    "Amount (in Rs.) : ,,,",
    "Name and address of the Employer: Second Test Employer",
    "TAN of the Employer: abcd12345e",
    "PAN of Employee: zzzzz9999z",
    "Period: 2024-04-01 to 2025-03-31",
    "01-Apr-2025 31-Mar-2026",
    "31-Feb-2025 01-Mar-2026",
    "01-ſep-2025 01-Jan-0000",
    "From 01-Apr-2025 To 31-Mar-2026",
    "Gross Salary ₹ 12,34,567.89",
    "Standard deduction 50,000",
    "Total TDS 1,00,000.00",
    "Perquisites 10.5 and 20",
    "(e) 0.00 0.00",
    "pension scheme under section 80CCD (1B)",
    "(c) 50000.00 50000.00",
    "Deduction in respect of interest on deposits in savings account under section 80TTA",
    "(j) 10000.00 10000.00",
    "Income or admissible loss from house property reported by employee offered for TDS 1000.00",
    "(b) Income under the head Other Sources offered for TDS 2000.00",
    "Entertainment allowance under section 16(ii) 5000.00",
    "Reported total amount of salary received from other employer(s) 300000.00",
    "A Whether opting out of taxation u/s 115BAC(1A)? YES",
    "ANNEXURE TO FORM NO. 16",
    "1. Salary as per provisions contained in Sec 17(1)",
    "ANN_BASIC 20,00,000.00",
    "Total 20,00,000.00",
    "Sr. No. Name of Deductor TAN of Deductor Total Amount Paid/ Total Tax Deducted# Total TDS",
    "Assessee PAN: ABCPE1234F",
    "",
]

WORDS = [
    "Yes", "No", "Active", "Inactive", "PART-IV", "Total", "SFT-016(SB)", "TDS-193", "F", "U", "P",
    "O", "B", "-", "(285.00)", "-285.00", "1,23,456.78", "0.00", "12.3", "١٢٣.٤٥", "٣", "1e5", "inf",
    "Section", "SFT", "(PAN)", "TAN", "PAN", "Financial Year", "2025-26", "Total (Rs.)", "17(1)",
    "80C", "80CCD(2)", "Aggregate of deductible amount", "12. Total taxable income", "Ltd",
]

SEPARATORS = ["\x0c", "\u2028", "\x1c", "\xa0", "\t", "\r", "\r\n", "\x0b", "\x85", "  ", " \n"]
NUMBER = re.compile(r"(?<![A-Za-z0-9])\(?-?\d[\d,]*(?:\.\d+)?\)?")
# A PAN-shaped word, as tools/check_no_personal_data.py finds them: a variation may only
# hold the made-up ones listed in tools/allowed-pans.txt.
PAN_SHAPED = re.compile(r"(?<![A-Za-z0-9])[A-Za-z]{3}[ABCFGHLJPTKabcfghljptk][A-Za-z][0-9]{4}[A-Za-z](?![A-Za-z0-9])")


def figure(rng: random.Random) -> str:
    kind = rng.randrange(9)
    if kind == 0:
        return f"{rng.randrange(10**7)}.{rng.randrange(100):02d}"
    if kind == 1:
        return f"{rng.randrange(10**6):,}.{rng.randrange(100):02d}"
    if kind == 2:
        return f"({rng.randrange(10**5)}.00)"
    if kind == 3:
        return f"-{rng.randrange(10**5)}.00"
    if kind == 4:
        return rng.choice(["0", "0.00", "1", "99999999999999999999.99", "1" * 400 + ".00"])
    if kind == 5:
        return "".join(rng.choice("0123456789,.") for _ in range(rng.randrange(1, 9)))
    if kind == 6:
        return rng.choice(["٢٥٠٠٠٠٠.٠٠", "१००.००", "１２３.４５", "1,2,3.45", ",.50"])
    if kind == 7:
        return f"{rng.randrange(10**8):,}"
    return rng.choice(["12,00,000", "4,00,000", "340", "25,00,000"])


def mutate(rng: random.Random, lines: list[str]) -> list[list]:
    """Edits, each applied to the lines as the earlier ones left them."""
    edits: list[list] = []
    for _ in range(rng.randrange(1, 5)):
        n = len(lines)
        op = rng.randrange(11)
        i = rng.randrange(n) if n else 0
        if n == 0 or op == 8:
            new = rng.choice(POOL)
            edits.append(["ins", i, new])
            lines.insert(i, new)
        elif op == 0:
            edits.append(["del", i])
            del lines[i]
        elif op == 1:
            edits.append(["ins", i + 1, lines[i]])
            lines.insert(i + 1, lines[i])
        elif op == 2:
            j = rng.randrange(n)
            a, b = lines[i], lines[j]
            edits += [["set", i, b], ["set", j, a]]
            lines[i], lines[j] = b, a
        elif op == 3:
            found = list(NUMBER.finditer(lines[i]))
            if not found:
                continue
            m = rng.choice(found)
            new = lines[i][:m.start()] + figure(rng) + lines[i][m.end():]
            edits.append(["set", i, new])
            lines[i] = new
        elif op == 4:
            new = rng.choice([str.upper, str.lower, str.title, str.swapcase])(lines[i])
            edits.append(["set", i, new])
            lines[i] = new
        elif op == 5 and i + 1 < n:
            new = lines[i] + rng.choice([" ", "", "  "]) + lines[i + 1]
            edits += [["set", i, new], ["del", i + 1]]
            lines[i] = new
            del lines[i + 1]
        elif op == 6:
            spaces = [k for k, c in enumerate(lines[i]) if c == " "]
            if not spaces:
                continue
            k = rng.choice(spaces)
            left, right = lines[i][:k], lines[i][k + 1:]
            edits += [["set", i, left], ["ins", i + 1, right]]
            lines[i] = left
            lines.insert(i + 1, right)
        elif op == 7:
            words = lines[i].split(" ")
            if not words:
                continue
            words[rng.randrange(len(words))] = rng.choice(WORDS)
            new = " ".join(words)
            edits.append(["set", i, new])
            lines[i] = new
        elif op == 9:
            spaces = [k for k, c in enumerate(lines[i]) if c == " "]
            if not spaces:
                continue
            k = rng.choice(spaces)
            new = lines[i][:k] + rng.choice(SEPARATORS) + lines[i][k + 1:]
            edits.append(["set", i, new])
            lines[i] = new
        else:
            line = lines[i]
            k = rng.randrange(len(line) + 1)
            new = line[:k] + rng.choice("()-.,:/ 0123456789AaZz") + line[k + 1:]
            edits.append(["set", i, new])
            lines[i] = new
    return edits


def floats(value):
    """Floats as Python's repr, recursively; containers as JSON ones."""
    if isinstance(value, bool) or value is None:
        return value
    if isinstance(value, float):
        return repr(value)
    if isinstance(value, dict):
        return {k: floats(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [floats(v) for v in value]
    return value


DEFAULT = Form16SummaryIn().model_dump()


def changed(dump: dict) -> dict:
    """The fields that differ from a blank Form 16, to keep the recording small."""
    return {k: v for k, v in dump.items() if v != DEFAULT[k] or type(v) is not type(DEFAULT[k])}


def run(fn):
    try:
        return {"ok": fn()}
    except Exception as exc:  # recorded, Rust must fail the same way
        return {"error": type(exc).__name__, "message": str(exc)}


def statement(text: str):
    result = tax_statement_parser.parse_tax_statement(text.encode())
    out = dataclasses.asdict(result)
    if isinstance(result, tax_statement_parser.AnnualInformation):
        out["payers"] = [[k, list(v.items())] for k, v in result.payers.items()]
    return floats({"type": type(result).__name__, **out})


def record(base: str, edits: list, text: str, salary: float | None) -> dict:
    case = {
        "base": base,
        "edits": edits,
        "form16": run(lambda: floats(changed(parse_form16_text(text).model_dump()))),
        "statement": run(lambda: statement(text)),
    }
    if salary is not None:
        case["salary"] = repr(salary)
        case["basic_pay"] = run(lambda: floats(basic_pay(text, salary)))
    return case


def main(folder: str) -> None:
    root = Path(folder)
    # The parser reads text here, not a PDF.
    tax_statement_parser.pdf_text = lambda data: data.decode()
    texts = {name: (root / f"{name}.txt").read_text() for name in BASES}
    texts["form16_traces_annexure"] = texts["form16_traces_sample"] + "\n" + "\n".join(ANNEXURE)
    allowed = {line.split()[0].upper() for line in (root / "../../../allowed-pans.txt").read_text().splitlines()
               if line.strip() and not line.startswith("#")}
    rng = random.Random(20261226)
    cases = []
    for name, text in texts.items():
        salary = 2_000_000.0 if "traces" in name else None
        cases.append(record(name, [], text, salary))
        made = 0
        while made < 200:
            lines = text.split("\n")
            edits = mutate(rng, lines)
            changed_text = "\n".join(lines)
            if any(m.group().upper() not in allowed for m in PAN_SHAPED.finditer(changed_text)):
                continue
            cases.append(record(name, edits, changed_text, salary))
            made += 1
    with open(root / "cases.jsonl", "w") as out:
        for case in cases:
            out.write(json.dumps(case, ensure_ascii=False) + "\n")
    errors = sum("error" in c["statement"] or "error" in c["form16"] for c in cases)
    print(f"{len(cases)} cases, {errors} with an error", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1])
