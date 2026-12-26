"""What the Python app's CSV importers read: Zerodha tradebooks, SBI PPF statements, NPS
statements, Fidelity open and closed lots and IBKR Flex trades. Starts from made-up samples
(the Python suite's own) and records thousands of variations: lines dropped, doubled,
swapped, joined and split, cells and figures changed, quotes, carriage returns, a byte order
mark and bytes that are not UTF-8; for the US shares, several kinds of user_inputs.

Writes tools/parity/reference/csv/cases.jsonl, one case a line: the sample, the edits made
to its lines, raw bytes put in, the importer, its user_inputs, and the SHA-256 of what
parse() and validate() returned, written as canonical JSON (see `canonical`). The first case
of each importer keeps the JSON itself too, to show what is hashed.

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python uv run --frozen python -m record_csv_cases DIR
where DIR is tools/parity/reference/csv, holding the samples.
"""
import dataclasses
import hashlib
import json
import random
import sys
from pathlib import Path

from app.importers.fidelity_lots_importer import FidelityClosedLotsImporter, FidelityOpenLotsImporter
from app.importers.ibkr_csv_importer import IBKRTradesImporter
from app.importers.nps_csv_importer import NPSImporter
from app.importers.ppf_csv_importer import PPFCSVImporter
from app.importers.zerodha_importer import ZerodhaImporter

IMPORTERS = {
    "zerodha": (ZerodhaImporter, "zerodha_tradebook"),
    "ppf": (PPFCSVImporter, "ppf_statement"),
    "nps": (NPSImporter, "nps_tier1"),
    "nps2": (NPSImporter, "nps_tier2"),
    "fidelity_open": (FidelityOpenLotsImporter, "fidelity_open"),
    "fidelity_closed": (FidelityClosedLotsImporter, "fidelity_closed"),
    "ibkr": (IBKRTradesImporter, "ibkr_trades"),
}

CELLS = ["", " ", "-", "0", "0.00", "(1,234.50)", "1,234.50CR", "DR 50", "12.5Dr", "nan", "inf", "1e3",
         "1_000", "abc", "BUY", "sell", "SALE", "RS", "SP", "ExchTrade", "STK", "EUR", "2026-05-15",
         "20260515;101500", "2026-13-01", "31-Feb-2026", "15-Jan-26", "15/01/2026", "MAR/10/2025",
         "Sep-31-2025", "Feb-29-2024", "INTEREST", "Billing for Q2 2023-2024", "By Contribution for March2025",
         "To Switch Out", "Withdrawal", "Opening balance", "Closing Balance", "Tier II", "₹500", "$1,000",
         '"quoted, cell"', 'a"b', "٣٤.٥", "１２", "2024-01-05T10:00:00+05:30", "20240105", "-0", "1e400"]

USER_INPUTS = {
    "fidelity": ['{"ticker": "AMZN", "exchange_rates": {MONTHS}, "sources": {"2025-03-10": "SP"}}',
                 '{"ticker": "amzn ", "exchange_rates": {MONTHS}}', '{"ticker": "AMZN"}',
                 '{"exchange_rates": {MONTHS}}', '{"ticker": "AMZN", "exchange_rates": {}}',
                 '{"ticker": 5, "exchange_rates": {"2025-03": "86", "2025-06": true, "2025-10": null}}',
                 '{"ticker": "AMZN", "exchange_rates": {"2025-03": [1], "2025-06": {"a": 1}, "2025-10": 0}}',
                 '{"ticker": "AMZN", "exchange_rates": [1]}', "not json", "[]", "", None],
    "ibkr": ['{MONTHS}', '{"2026-05": 86}', '{}', '[1]', '"86"', '{"2026-05": "x", "2026-04": [], "2026-08": {}}',
             "null", "nope", "", None],
}


def floats(value):
    if isinstance(value, bool) or value is None:
        return value
    if isinstance(value, float):
        return repr(value)
    if isinstance(value, dict):
        return {str(k): floats(v) for k, v in value.items()}
    if isinstance(value, (list, tuple, set)):
        return [floats(v) for v in value]
    if hasattr(value, "isoformat"):
        return value.isoformat()
    return value


def txn(t) -> dict:
    d = dataclasses.asdict(t)
    # Rust keeps a rate as a float: a JSON int or bool rate is one too, anything else none.
    fx = d["forex_rate"]
    d["forex_rate"] = float(fx) if isinstance(fx, (int, float)) else None
    return d


def outcome(importer, data: bytes) -> dict:
    try:
        r = importer.parse(data)
    except Exception as exc:  # Python crashed; Rust must report an error
        return {"crash": type(exc).__name__}
    try:
        v = importer.validate(r)
        check = {"is_valid": v.is_valid, "errors": v.errors, "required_inputs": v.required_inputs}
    except Exception as exc:
        check = {"crash": type(exc).__name__}
    return floats({
        "source": r.source,
        "transactions": [txn(t) for t in r.transactions],
        "errors": r.errors,
        "warnings": r.warnings,
        "notices": r.notices,
        "closing_units": [dataclasses.asdict(c) for c in r.closing_units],
        "closing_valuation_inr": r.closing_valuation_inr,
        "closing_valuation_date": r.closing_valuation_date,
        "closing_valuation_source": r.closing_valuation_source,
        "closing_valuation_notes": r.closing_valuation_notes,
        "validate": check,
    })


def canonical(value) -> str:
    return json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def mutate(rng: random.Random, lines: list[str]) -> list[list]:
    edits: list[list] = []
    for _ in range(rng.randrange(1, 4)):
        n = len(lines)
        op = rng.randrange(9)
        i = rng.randrange(n) if n else 0
        if n == 0 or op == 0:
            new = ",".join(rng.choice(CELLS) for _ in range(rng.randrange(1, 9)))
            edits.append(["ins", i, new]); lines.insert(i, new)
        elif op == 1:
            edits.append(["del", i]); del lines[i]
        elif op == 2:
            edits.append(["ins", i + 1, lines[i]]); lines.insert(i + 1, lines[i])
        elif op == 3:
            j = rng.randrange(n); a, b = lines[i], lines[j]
            edits += [["set", i, b], ["set", j, a]]; lines[i], lines[j] = b, a
        elif op in (4, 5):
            cells = lines[i].split(",")
            cells[rng.randrange(len(cells))] = rng.choice(CELLS)
            new = ",".join(cells)
            edits.append(["set", i, new]); lines[i] = new
        elif op == 6 and i + 1 < n:
            new = lines[i] + lines[i + 1]
            edits += [["set", i, new], ["del", i + 1]]; lines[i] = new; del lines[i + 1]
        elif op == 7:
            line = lines[i]; k = rng.randrange(len(line) + 1)
            new = line[:k] + rng.choice(['"', "\r", ",", "\r\n", "\x0c", " ", "<b>", "\u2028"]) + line[k:]
            edits.append(["set", i, new]); lines[i] = new
        else:
            new = rng.choice([str.upper, str.lower, str.strip])(lines[i])
            edits.append(["set", i, new]); lines[i] = new
    return edits


def main(folder: str) -> None:
    root = Path(folder)
    rng = random.Random(20261226)
    cases = []
    for key, (cls, sample) in IMPORTERS.items():
        text = (root / f"{sample}.csv").read_text()
        kind = "fidelity" if key.startswith("fidelity") else key
        inputs = USER_INPUTS.get(kind, [None])
        if kind in USER_INPUTS:
            months = cls.extract_required_month_years(text.encode())
            rates = json.dumps({m: 80.0 + k for k, m in enumerate(months)})
            inputs = [u.replace("{MONTHS}", rates) if u else u for u in inputs]
        for n in range(260):
            lines = text.split("\n")
            edits = [] if n == 0 else mutate(rng, lines)
            data = "\n".join(lines).encode()
            raw = []
            if n and rng.random() < 0.15:
                at = rng.randrange(len(data) + 1)
                junk = rng.choice([b"\xef\xbb\xbf", b"\xff", b"\xe4\xb8", b"\xc3"])
                if at == 0 and junk != b"\xef\xbb\xbf" and rng.random() < 0.5:
                    junk = b"\xef\xbb\xbf"
                raw = [at, junk.hex()]
                data = data[:at] + junk + data[at:]
            user_inputs = inputs[n % len(inputs)]
            importer = cls(user_inputs=user_inputs) if kind in USER_INPUTS else cls()
            out = outcome(importer, data)
            case = {"importer": key, "base": sample, "edits": edits, "raw": raw,
                    "user_inputs": user_inputs, "sha": hashlib.sha256(canonical(out).encode()).hexdigest()}
            if n == 0:
                case["out"] = out
            if "crash" in out:
                case["crash"] = out["crash"]
            cases.append(case)
    with open(root / "cases.jsonl", "w") as f:
        for case in cases:
            f.write(json.dumps(case, ensure_ascii=False) + "\n")
    print(f"{len(cases)} cases, {sum('crash' in c for c in cases)} crashed", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1])
