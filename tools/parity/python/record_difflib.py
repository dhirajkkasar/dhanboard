"""difflib.SequenceMatcher(None, a, b).ratio() for made-up pairs of strings, short and long
(the automatic junk heuristic starts at 200 characters), for the Rust port to match.

Writes DIR/cases.jsonl (tools/parity/reference/difflib), one [a, b, ratio] a line.
Run: python3 record_difflib.py DIR
"""
import json
import random
import sys
from difflib import SequenceMatcher
from pathlib import Path

NAMES = ["HDFC PENSION FUND SCHEME E - TIER I", "SBI PENSION FUND SCHEME C - TIER II", "UTI RETIREMENT SOLUTIONS SCHEME G",
         "NPS TRUST- A/C HDFC PENSION FUND MANAGEMENT LIMITED SCHEME E - TIER I POP"]


def main(out: Path) -> None:
    rng = random.Random(7)
    lines = []
    for n in range(600):
        if n < 100:
            a, b = rng.choice(NAMES), rng.choice(NAMES)
            a = "".join(c for c in a if rng.random() > 0.1)
        else:
            alphabet = rng.choice(["ab", "abc ", "ABCDEFGH -", "aé😀 b"])
            a = "".join(rng.choice(alphabet) for _ in range(rng.randrange(0, 260)))
            b = "".join(rng.choice(alphabet) for _ in range(rng.randrange(0, 260)))
        lines.append(json.dumps([a, b, SequenceMatcher(None, a, b).ratio()], ensure_ascii=False))
    out.mkdir(parents=True, exist_ok=True)
    (out / "cases.jsonl").write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
