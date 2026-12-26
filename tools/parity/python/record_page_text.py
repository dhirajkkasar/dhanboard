"""Records what BeautifulSoup's html.parser get_text() gives for made-up
HTML, for crates/dhan-pytext's parity test. Run from the Python backend:
    uv run --frozen python /path/to/record_page_text.py OUT.jsonl
"""
import json
import random
import sys

from bs4 import BeautifulSoup

PIECES = [
    "<div>", "</div>", "<p class=\"x\">", "</p>", "<b>", "</b>", "<br/>", "<td>", "</td>",
    "<script>var a='<b>1</b>';</script>", "<style>p{x:1}</style>", "<!-- note -->",
    "<span title='a>b'>", "</span>", "22K Gold", " /g ", "₹", "&#8377;", "&#x20b9;", "&nbsp;",
    "&amp;", "&lt;", "&gt;", "&quot;", "7,150", "24K Gold /g ₹7,800", "1g<2", " < ", "&",
    "&copy", "&notit;", "&#128;", "\n", "\t", "text", "<SCRIPT type=x>y</SCRIPT>", "<!doctype html>",
    "<a href=\"/x\">link</a>", "&ensp;", "&thinsp;", "<img src=x>", "<template><i>t</i></template>",
    "<script>", "</script>", "</style>", "<pre>", "</pre>", "  ", "<textarea>", "</textarea>", "&#x",
    "&#12", "&#0;", "&#xD800;", "&#99999999999;", "&nbsp", "&rupee;", "&a.b-c;", "&#;", "</ b>", "<>",
    "<?php x ?>", "<![CDATA[c]]>", "\r\n", "&ensp", "<p\nclass=y>",
]


def main(out):
    rng = random.Random(7)
    cases = []
    for _ in range(1500):
        page = "".join(rng.choice(PIECES) for _ in range(rng.randint(1, 14)))
        cases.append({"html": page, "text": BeautifulSoup(page, "html.parser").get_text()})
    with open(out, "w", encoding="utf-8") as f:
        for c in cases:
            f.write(json.dumps(c, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main(sys.argv[1])
