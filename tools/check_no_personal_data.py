#!/usr/bin/env python3
"""Fails when the repository holds something that looks like personal data.

    python3 -I tools/check_no_personal_data.py            files in the working tree (tracked and new)
    python3 -I tools/check_no_personal_data.py --staged   what is about to be committed (pre-commit hook)
    python3 -I tools/check_no_personal_data.py --history  every file version and commit message in history (CI)

It looks for PANs (any case), Aadhaar numbers written in groups, Indian mobile
numbers, email addresses outside example.com/org/net and noreply addresses, and
common secret formats, in file contents and file names. Binary files are
scanned too.

* Made-up PANs used by tests are listed in tools/allowed-pans.txt and must start
  with AAA, ABC, BBB, XYZ or ZZZ.
* Statement-like files (PDF, spreadsheets, CSV, JSON data, databases, archives,
  keys) may only be committed when listed as "<sha256>  <path>" in
  tools/allowed-fixtures.txt.
* A line holding a number that only looks like a phone or Aadhaar number can
  carry the marker "personal-data: allow".

Standard library only, so it runs with the python3 that macOS ships with the
Xcode command line tools.
"""

from __future__ import annotations

import hashlib
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(subprocess.run(["git", "rev-parse", "--show-toplevel"], check=True,
                           capture_output=True, text=True).stdout.strip())

PAN = re.compile(rb"(?<![A-Za-z0-9])[A-Za-z]{3}[ABCFGHLJPTKabcfghljptk][A-Za-z][0-9]{4}[A-Za-z](?![A-Za-z0-9])")
AADHAAR = re.compile(rb"(?<![0-9A-Za-z])[2-9][0-9]{3}[ -][0-9]{4}[ -][0-9]{4}(?![0-9A-Za-z])")
MOBILE = re.compile(rb"(?<![0-9A-Za-z])(?:\+91[ -]?)?[6-9][0-9]{4}[ -]?[0-9]{5}(?![0-9A-Za-z])")
EMAIL = re.compile(rb"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}")
EMAIL_OK = re.compile(r"@(example\.(com|org|net)|users\.noreply\.github\.com)$|^no-?reply@|^git@github\.com$",
                      re.IGNORECASE)
SECRET = re.compile(rb"-----BEGIN [A-Z ]*PRIVATE KEY-----|GOCSPX-[A-Za-z0-9_-]{10,}|ya29\.[A-Za-z0-9_-]{20,}"
                    rb"|ghp_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|AKIA[0-9A-Z]{16}|sk-[A-Za-z0-9]{32,}")
ALLOW_MARK = b"personal-data: allow"
STATEMENT_FILE = re.compile(r"\.(pdf|xlsx?|csv|json|db|sqlite3?|zip|7z|tar|gz|tgz|eml|ofx|qif|p12|pfx|pem|key)$",
                            re.IGNORECASE)
NOT_STATEMENTS = re.compile(r"(^|/)(package(-lock)?\.json|tsconfig[^/]*\.json|components\.json|"
                            r"\.eslintrc\.json|manifest\.json)$")
# Generated files full of hashes: numbers and addresses in them are not people's.
NUMBERS_EXEMPT = re.compile(r"(^|/)(package-lock\.json|Cargo\.lock|allowed-fixtures\.txt)$")
FAKE_PAN = re.compile(r"^(AAA|ABC|BBB|XYZ|ZZZ)[A-Z]{2}[0-9]{4}[A-Z]$")


class Report:
    def __init__(self) -> None:
        self.errors: list[str] = []

    def fail(self, msg: str) -> None:
        self.errors.append(msg)


def git(*args: str) -> bytes:
    return subprocess.run(["git", "-C", str(ROOT), *args], check=True, capture_output=True).stdout


def load_allowed_pans(report: Report) -> set[str]:
    pans = set()
    for line in (ROOT / "tools/allowed-pans.txt").read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        pan = line.upper()
        if not FAKE_PAN.match(pan):
            report.fail(f"tools/allowed-pans.txt: {line!r} does not look obviously made up "
                        "(must start with AAA, ABC, BBB, XYZ or ZZZ)")
        pans.add(pan)
    return pans


def load_allowed_fixtures() -> set[tuple[str, str]]:
    allowed = set()
    for line in (ROOT / "tools/allowed-fixtures.txt").read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        digest, _, path = line.partition(" ")
        allowed.add((digest.lower(), path.strip()))
    return allowed


def short(line: bytes) -> str:
    return line.decode("utf-8", "replace").strip()[:140]


def check(where: str, path: str, content: bytes, ctx: dict) -> None:
    """Checks one file version (or a commit message when path is empty)."""
    report: Report = ctx["report"]
    pans: set[str] = ctx["pans"]

    if path:
        for m in PAN.finditer(path.encode()):
            if m.group().decode().upper() not in pans:
                report.fail(f"{where}: possible PAN in the file name")
        if STATEMENT_FILE.search(path) and not NOT_STATEMENTS.search(path):
            digest = hashlib.sha256(content).hexdigest()
            if (digest, path) not in ctx["fixtures"]:
                report.fail(f"{where}: statement-like file not listed in tools/allowed-fixtures.txt "
                            f"(add '{digest}  {path}' only if it is made up)")

    if path == "tools/allowed-pans.txt":
        return
    numbers_exempt = bool(path) and bool(NUMBERS_EXEMPT.search(path))
    for n, line in enumerate(content.split(b"\n"), 1):
        at = f"{where}:{n}"
        for m in PAN.finditer(line):
            if m.group().decode().upper() not in pans:
                report.fail(f"{at}: possible PAN: {short(line)}")
        for m in SECRET.finditer(line):
            report.fail(f"{at}: possible secret: {m.group()[:24].decode('latin-1')}...")
        if numbers_exempt:
            continue
        for m in EMAIL.finditer(line):
            addr = m.group().decode("latin-1")
            if not EMAIL_OK.search(addr):
                report.fail(f"{at}: email address outside example domains: {addr}")
        if ALLOW_MARK in line:
            continue
        if AADHAAR.search(line):
            report.fail(f"{at}: possible Aadhaar number: {short(line)}")
        if MOBILE.search(line):
            report.fail(f"{at}: possible mobile number: {short(line)}")


def scan_tree(ctx: dict) -> None:
    for raw in git("ls-files", "-z", "-co", "--exclude-standard").split(b"\0"):
        if not raw:
            continue
        path = raw.decode("utf-8", "surrogateescape")
        full = ROOT / path
        if full.is_symlink() or not full.is_file():
            continue  # deleted in the working tree, or a link: nothing to publish here
        check(path, path, full.read_bytes(), ctx)


def scan_staged(ctx: dict) -> None:
    out = git("diff", "--cached", "--name-only", "-z", "--no-renames", "--diff-filter=ACMRT")
    for raw in out.split(b"\0"):
        if not raw:
            continue
        path = raw.decode("utf-8", "surrogateescape")
        check(f"staged {path}", path, git("cat-file", "blob", f":{path}"), ctx)


def scan_history(ctx: dict) -> None:
    seen: set[tuple[str, str]] = set()
    objects = git("rev-list", "--all", "--objects").decode("utf-8", "surrogateescape").splitlines()
    blobs = []
    for line in objects:
        sha, _, path = line.partition(" ")
        if path and (sha, path) not in seen:
            seen.add((sha, path))
            blobs.append((sha, path))
    # Read every candidate object in one batch; trees and commits are skipped by type.
    proc = subprocess.Popen(["git", "-C", str(ROOT), "cat-file", "--batch"],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    assert proc.stdin and proc.stdout
    for sha, path in blobs:
        proc.stdin.write(sha.encode() + b"\n")
        proc.stdin.flush()
        header = proc.stdout.readline().split()
        size = int(header[2])
        data = proc.stdout.read(size)
        proc.stdout.read(1)
        if header[1] == b"blob":
            check(f"history {sha[:10]} {path}", path, data, ctx)
    proc.stdin.close()
    proc.wait()
    log = git("log", "--all", "--format=%H%x00%B%x01")
    for entry in log.split(b"\x01"):
        sha, _, message = entry.strip().partition(b"\0")
        if sha:
            check(f"commit message {sha[:10].decode()}", "", message, ctx)


def main() -> int:
    mode = sys.argv[1] if len(sys.argv) > 1 else "tree"
    report = Report()
    ctx = {"report": report, "pans": load_allowed_pans(report), "fixtures": load_allowed_fixtures()}
    if mode == "tree":
        scan_tree(ctx)
    elif mode == "--staged":
        scan_staged(ctx)
    elif mode == "--history":
        scan_history(ctx)
    else:
        print(__doc__)
        return 2
    for error in report.errors:
        print(f"error: {error}")
    if report.errors:
        print(f"{len(report.errors)} possible piece(s) of personal data found; nothing should be committed or pushed until each is removed")
        return 1
    print("no personal data found")
    return 0


if __name__ == "__main__":
    sys.exit(main())
