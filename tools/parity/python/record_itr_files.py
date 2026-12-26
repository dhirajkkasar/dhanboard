"""Records the Python app's ITR-1 and ITR-2 files, and their checks, on generated returns.

Run by record.sh from the backend directory of the clone:
  uv run python -m record_itr_files <output json>

The returns come from record_itr_draft's generator with a seed of their own, so two runs
write the same file. Each draft is built as ITR-1 and as ITR-2 for its year, and every file
is checked against the bundled schema and the tie-out rules. Only made-up details.
"""
import json
import sys
from datetime import date
from pathlib import Path

import record_itr_draft as gen
from app.engine.itr.builders import get_builder
from app.engine.itr.schema_validation import validate_itr_json

gen.rng.seed(20261230)
DAYS = [date(2026, 5, 2), date(2026, 5, 2), date(2025, 1, 1)]
# What a file's values are changed to, to try every rule of the schema check.
ODD = ["", " ", "x" * 130, "Y", "N\n", "ABCDE1234F", "ZZZPZ9999Z\n", "²", "İ", "a\x1cb", "2026-13-01",
       -1, 0, 7, 3.0, 1.5, 0.1, 2.675, 39653.026, -0.0, 1e16, 1.5e-07, 12345678901234567890, 10 ** 15,
       True, False, None, [], [1, "a"], {}, {"Zzz": 1.25}]


def build(form, ay, draft, inp, day):
    try:
        doc = get_builder(form, ay).build(draft, inp, generated_on=day)
    except Exception as exc:  # noqa: BLE001 - the Rust side matches the message or the crash
        kind = "error" if isinstance(exc, ValueError) else "crash"
        return {kind: f"{type(exc).__name__}: {exc}" if kind == "crash" else str(exc)}
    report = validate_itr_json(doc, ay, form)
    return {"ok": doc, "issues": [[i.rule, i.path, i.message] for i in report.issues]}


def nodes(value, path=()):
    """Every place in a file, as a path of keys and indexes."""
    yield path
    if isinstance(value, dict):
        for k, v in value.items():
            yield from nodes(v, path + (k,))
    elif isinstance(value, list):
        for i, v in enumerate(value):
            yield from nodes(v, path + (i,))


def mutated(doc, form, ay):
    """A few changed copies of a good file, and what the check says of each."""
    out = []
    places = [p for p in nodes(doc) if len(p) > 2]
    for _ in range(gen.rng.randrange(1, 5)):
        copy = json.loads(json.dumps(doc))
        changes = []
        for _ in range(gen.rng.randrange(1, 4)):
            path = list(gen.rng.choice(places))
            parent = copy
            try:
                for step in path[:-1]:
                    parent = parent[step]
                roll = gen.rng.random()
                if roll < 0.15 and isinstance(parent, dict):
                    parent.pop(path[-1], None)
                    changes.append([path, "del", None])
                elif roll < 0.25 and isinstance(parent, dict):
                    parent["Zzz" + str(path[-1])[:3]] = 1
                    changes.append([path[:-1] + ["Zzz" + str(path[-1])[:3]], "set", 1])
                else:
                    value = gen.rng.choice(ODD)
                    parent[path[-1]] = value
                    changes.append([path, "set", value])
            except (KeyError, IndexError, TypeError):
                continue
        try:
            report = validate_itr_json(copy, ay, form)
        except Exception as exc:  # noqa: BLE001 - Python fails on some odd values; Rust must not
            out.append({"changes": changes, "crash": f"{type(exc).__name__}: {exc}"})
            continue
        out.append({"changes": changes, "issues": [[i.rule, i.path, i.message] for i in report.issues]})
    return out


def main():
    out = {"files": []}
    while len(out["files"]) < 160:
        c = gen.case()
        try:
            inp, draft = gen.draft_of(c)
        except ValueError:
            continue
        day = gen.rng.choice(DAYS)
        c["generated_on"] = day.isoformat()
        c["built"] = [
            {"form": form, "out": build(form, draft.ay_label, draft, inp, day)}
            for form in ("ITR-1", "ITR-2")
        ]
        for b in c["built"]:
            if "ok" in b["out"] and gen.rng.random() < 0.6:
                b["mutated"] = mutated(b["out"]["ok"], b["form"], draft.ay_label)
        out["files"].append(c)
    Path(sys.argv[1]).write_text(json.dumps(out, ensure_ascii=False, separators=(",", ":")))


if __name__ == "__main__":
    main()
