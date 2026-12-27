"""Times the Python app and Dhanboard on the same made-up demo database, call for call.

The read steps are the ones the parity recordings pair up (tools/parity/reference/api): each names
the Python calls a screen made and the one Dhanboard call that answers the same. Imports time the
preview of the made-up statements the parity tests use. Both servers must already run, on
copies of the demo database (tools/bench/run.sh starts them).

  python3 -I tools/bench/compare.py [--reads-only] PYTHON_URL RUST_URL OUT.json

--reads-only times the reads alone and changes nothing, for a pair of servers on real data; the
imports add a made-up member and are for the demo database only. A server with a token gets it
from PYTHON_API_TOKEN or DHANBOARD_API_TOKEN in the environment.
"""
import json
import statistics
import sys
import time
import urllib.request
import os
import uuid
from pathlib import Path

REF = Path(__file__).resolve().parent.parent / "parity" / "reference"
ROUNDS = 7
# The made-up PAN of the parity tests' statements (tools/allowed-pans.txt).
STATEMENT_PAN = "ABCDE1234F"


TOKENS = {}


def signed(req, base):
    if TOKENS.get(base):
        req.add_header("Authorization", f"Bearer {TOKENS[base]}")
    return req


def call(base, method, path, body=None, kind=None):
    req = signed(urllib.request.Request(base + "/api" + path, data=body, method=method), base)
    if kind:
        req.add_header("Content-Type", kind)
    start = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            data = r.read()
            status = r.status
    except urllib.error.HTTPError as e:
        data, status = e.read(), e.code
    return time.perf_counter() - start, status, len(data)


def multipart(file):
    boundary = uuid.uuid4().hex
    data = (REF / file).read_bytes()
    head = (f"--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; "
            f"filename=\"{Path(file).name}\"\r\nContent-Type: application/octet-stream\r\n\r\n")
    body = head.encode() + data + f"\r\n--{boundary}--\r\n".encode()
    return body, f"multipart/form-data; boundary={boundary}"


def median_ms(samples):
    return round(statistics.median(samples) * 1000, 1)


def reads(py, rust):
    steps = []
    for name, key in (("portfolio", "demo"), ("tax", "household")):
        for s in json.loads((REF / "api" / f"{name}.json").read_text())[key]:
            if s.get("rust") and s["rust"][0] == "GET" and all(c[0] == "GET" for c in s["py"]):
                steps.append((name, s))
    out = []
    for group, s in steps:
        py_times, rust_times = [], []
        for _ in range(ROUNDS):
            py_times.append(sum(call(py, "GET", p[1])[0] for p in s["py"]))
            rust_times.append(call(rust, "GET", s["rust"][1])[0])
        out.append({"group": group, "name": s["name"], "python_calls": len(s["py"]),
                    "python_ms": median_ms(py_times), "rust_ms": median_ms(rust_times)})
    return out


IMPORTS = [
    ("ppf", "csv", "csv/ppf_statement.csv"),
    ("nps", "csv", "csv/nps_tier1.csv"),
    ("epf", "pdf", "c6b/epf0.pdf"),
    ("sbi_fd", "pdf", "c6/sbi_fd0.pdf"),
    ("cas", "pdf", "mf/cas0.pdf"),
]


def member(base):
    """The made-up member the parity statements belong to; made when missing."""
    req = signed(urllib.request.Request(base + "/api/members"), base)
    with urllib.request.urlopen(req) as r:
        for m in json.loads(r.read()):
            if m["pan"] == STATEMENT_PAN:
                return m["id"]
    body = json.dumps({"name": "Asha", "pan": STATEMENT_PAN}).encode()
    req = signed(urllib.request.Request(base + "/api/members", data=body, method="POST"), base)
    req.add_header("Content-Type", "application/json")
    with urllib.request.urlopen(req) as r:
        return json.loads(r.read())["id"]


def imports(py, rust):
    ids = {"python": member(py), "rust": member(rust)}
    out = []
    for source, fmt, file in IMPORTS:
        row = {"file": file}
        for who, base, path in (
            ("python", py, f"/import/preview-file?source={source}&format={fmt}&member_id={ids['python']}"),
            ("rust", rust, f"/imports/preview?source={source}&format={fmt}&member_id={ids['rust']}"),
        ):
            times = []
            for _ in range(ROUNDS):
                body, kind = multipart(file)
                t, status, _ = call(base, "POST", path, body, kind)
                if status != 200:
                    raise SystemExit(f"{who} preview of {file} answered {status}")
                times.append(t)
            row[f"{who}_ms"] = median_ms(times)
        out.append(row)
    return out


def main():
    args = sys.argv[1:]
    reads_only = "--reads-only" in args
    args = [a for a in args if a != "--reads-only"]
    py, rust, dest = args[0], args[1], Path(args[2])
    TOKENS[py] = os.environ.get("PYTHON_API_TOKEN", "")
    TOKENS[rust] = os.environ.get("DHANBOARD_API_TOKEN", "")
    # One round first, so neither side is timed cold.
    for base, path in ((py, "/returns/overview"), (rust, "/portfolio")):
        call(base, "GET", path)
    result = {"rounds": ROUNDS, "reads": reads(py, rust),
              "imports": [] if reads_only else imports(py, rust)}
    dest.write_text(json.dumps(result, indent=1) + "\n")
    r = result["reads"]
    print(f"reads: {len(r)} steps, python {sum(x['python_ms'] for x in r):.0f} ms "
          f"({sum(x['python_calls'] for x in r)} calls), rust {sum(x['rust_ms'] for x in r):.0f} ms")
    for i in result["imports"]:
        print(f"preview {i['file']}: python {i['python_ms']} ms, rust {i['rust_ms']} ms")


if __name__ == "__main__":
    main()
