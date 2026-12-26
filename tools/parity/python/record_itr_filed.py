"""Records how the Python app reads filed ITR files (`parse_filed_return`).

Run by record.sh from the backend directory of the clone, after record_itr_files:
  uv run python -m record_itr_filed <itr_files json> <output json>

Each case starts from a file record_itr_files built, adds what a filed return carries
(losses carried forward, a filing date, a revision) and changes a few values to odd ones;
some are sent in another encoding or broken. Fixed seed, so two runs write the same file.
Only made-up details.
"""
import json
import random
import sys
from dataclasses import asdict
from pathlib import Path

from app.engine.itr.filed_return import parse_filed_return
from app.engine.itr.schedule_cfl import _BLOCK_KEYS

rng = random.Random(20261231)
ODD = ["", "x", "²", 0, 7, 1.5, -3, True, None, [], [1], {}, {"a": 1}, "2026", "17"]
YEARS = ["2026", 2026, 2025, 2026.7, " 2026 ", "２０２６", "2_026", True, None, "abc", [], "-5", 10 ** 40, 1e300]
CELLS = ("TotalSTCGPTILossCF", "TotalLTCGPTILossCF")


def amount():
    return rng.choice([0, 0, rng.randrange(1, 900000), round(rng.uniform(0, 5e5), 2), -100])


def summary():
    return {"LossSummaryDetail": {c: amount() for c in CELLS}}


def changes_for(body_path, body):
    """Changes that make a built file look filed, and some that break it."""
    out = []

    def put(path, value):
        out.append([body_path + path, "set", value])

    if rng.random() < 0.7:
        put(["Verification", "Date"], rng.choice(["2026-07-20", "2026-07-20", None, 20260720, ""]))
    if rng.random() < 0.4:
        status = ["FilingStatus"] if body_path[-1] == "ITR1" else ["PartA_GEN1", "FilingStatus"]
        put(status + ["ReturnFileSec"], rng.choice([17, 11, 17.0, "17", True]))
    if rng.random() < 0.6:
        cfl = {}
        for index in rng.sample(sorted(_BLOCK_KEYS), rng.randrange(0, 4)):
            detail = {c: amount() for c in CELLS}
            detail["DateOfFiling"] = rng.choice(["2023-07-28", None, "", 5])
            cfl[_BLOCK_KEYS[index]] = {"CarryFwdLossDetail": detail}
        for key in rng.sample(["AdjTotBFLossInBFLA", "TotalLossCFSummary", "CurrentAYloss"], rng.randrange(0, 4)):
            cfl[key] = summary()
        if rng.random() < 0.2:
            cfl.setdefault("TotalLossCFSummary", summary())["LossSummaryDetail"]["TotalHPPTILossCF"] = 500
        put(["ScheduleCFL"], cfl)
    if rng.random() < 0.15:
        put(["Form_" + body_path[-1], "AssessmentYear"], rng.choice(YEARS))
    if rng.random() < 0.2:
        personal = ["PersonalInfo"] if body_path[-1] == "ITR1" else ["PartA_GEN1", "PersonalInfo"]
        put(personal + ["Status"], "H")
    if rng.random() < 0.2:
        put(["ScheduleAL"], rng.choice([{"ImmovableDetails": [], "MovableAsset": {"DepositsInBank": 5000}}, "x", 3]))
    places = list(nodes(body, tuple(body_path)))
    for _ in range(rng.choice([0, 0, 1, 2])):
        path = list(rng.choice(places))
        if rng.random() < 0.2:
            out.append([path, "del", None])
        else:
            out.append([path, "set", rng.choice(ODD)])
    return out


def nodes(value, path):
    yield path
    if isinstance(value, dict):
        for k, v in value.items():
            yield from nodes(v, path + (k,))
    elif isinstance(value, list):
        for i, v in enumerate(value):
            yield from nodes(v, path + (i,))


def apply(doc, changes):
    for path, op, value in changes:
        node = doc
        try:
            for step in path[:-1]:
                node = node[step]
            if op == "del":
                node.pop(path[-1], None) if isinstance(node, dict) else None
            else:
                node[path[-1]] = value
        except (KeyError, IndexError, TypeError):
            pass


def encode(doc, how):
    text = json.dumps(doc, ensure_ascii=False)
    if how == "bom":
        return b"\xef\xbb\xbf" + text.encode()
    if how == "utf16":
        return text.encode("utf-16")
    if how == "broken":
        return text.encode()[:-3]
    return text.encode()


def main():
    files = json.loads(Path(sys.argv[1]).read_text())["files"]
    bases = [(i, j) for i, f in enumerate(files) for j, b in enumerate(f["built"]) if "ok" in b["out"]]
    out = {"filed": []}
    for _ in range(400):
        i, j = rng.choice(bases)
        doc = json.loads(json.dumps(files[i]["built"][j]["out"]["ok"]))
        form = next(iter(doc["ITR"]))
        changes = changes_for(["ITR", form], doc["ITR"][form])
        if rng.random() < 0.05:
            changes.append([["ITR"], "set", rng.choice([{}, {"ITR3": {}}, [], {"ITR2": 5}])])
        apply(doc, changes)
        how = rng.choice(["utf8"] * 8 + ["bom", "utf16", "broken"])
        case = {"base": [i, j], "changes": changes, "encoding": how}
        try:
            filed = parse_filed_return(encode(doc, how))
            case["out"] = {"ok": {
                "form": filed.form, "ay_label": filed.ay_label, "fy_label": filed.fy_label, "pan": filed.pan,
                "identity": filed.identity, "losses": [asdict(x) for x in filed.losses],
                "filed_on": filed.filed_on, "revised": filed.revised, "warnings": filed.warnings,
            }}
        except ValueError as exc:
            case["out"] = {"error": str(exc)}
        except Exception as exc:  # noqa: BLE001 - Python fails on some odd values; Rust must not
            case["out"] = {"crash": f"{type(exc).__name__}: {exc}"}
        out["filed"].append(case)
    Path(sys.argv[2]).write_text(json.dumps(out, ensure_ascii=False, separators=(",", ":"), default=str))


if __name__ == "__main__":
    main()
