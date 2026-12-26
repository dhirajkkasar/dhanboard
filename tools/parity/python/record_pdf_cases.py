"""Hand-built PDFs that reach the parts of pdfminer.six and pdfplumber the Python test
suite never reached: other font kinds, CID fonts, text operators, rotated pages, form
XObjects, inline images, split content streams. All text is made up.

Writes tools/parity/reference/pdf_cases/<name>.pdf and <name>.json, the json holding what
pdfplumber returns for each page, as the suite's own recordings do.

Run from the backend directory of the Python app:
  PYTHONPATH=/path/to/tools/parity/python uv run --frozen python -m record_pdf_cases OUT_DIR
"""
import io
import json
import sys
import zlib
from pathlib import Path

import pdfplumber


class Builder:
    def __init__(self):
        self.objects: list[bytes | None] = []

    def reserve(self) -> int:
        self.objects.append(None)
        return len(self.objects)

    def add(self, body: bytes, num: int | None = None) -> int:
        if num is None:
            self.objects.append(body)
            return len(self.objects)
        self.objects[num - 1] = body
        return num

    def stream(self, data: bytes, extra: bytes = b"", flate: bool = False) -> int:
        if flate:
            data = zlib.compress(data)
            extra += b" /Filter /FlateDecode"
        return self.add(b"<< /Length %d%s >>\nstream\n" % (len(data), extra) + data + b"\nendstream")

    def build(self, root: int, info: int | None = None) -> bytes:
        out = io.BytesIO()
        out.write(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
        offsets = []
        for i, body in enumerate(self.objects, 1):
            offsets.append(out.tell())
            out.write(b"%d 0 obj\n" % i + (body or b"null") + b"\nendobj\n")
        xref = out.tell()
        out.write(b"xref\n0 %d\n0000000000 65535 f \n" % (len(self.objects) + 1))
        for off in offsets:
            out.write(b"%010d 00000 n \n" % off)
        trailer = b"<< /Size %d /Root %d 0 R" % (len(self.objects) + 1, root)
        if info:
            trailer += b" /Info %d 0 R" % info
        out.write(b"trailer\n" + trailer + b" >>\nstartxref\n%d\n%%%%EOF\n" % xref)
        return out.getvalue()


HELV = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"
HELVB = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"


def simple(pages: list[dict], page_attrs: bytes = b"", tree_attrs: bytes = b"", info: bytes | None = None) -> bytes:
    """pages: [{"content": bytes | [bytes], "fonts": {name: body}, "xobjects": {...}, "attrs": bytes}]"""
    b = Builder()
    catalog = b.reserve()
    tree = b.reserve()
    kids = []
    for page in pages:
        font_refs = b" ".join(b"/%s %d 0 R" % (k.encode(), b.add(v)) for k, v in page.get("fonts", {}).items())
        xobj_refs = b" ".join(b"/%s %d 0 R" % (k.encode(), v) for k, v in page.get("xobjects", {}).items())
        contents = page["content"]
        if isinstance(contents, list):
            ids = [b.stream(c, flate=page.get("flate", False)) for c in contents]
            content_ref = b"[" + b" ".join(b"%d 0 R" % i for i in ids) + b"]"
        else:
            content_ref = b"%d 0 R" % b.stream(contents, flate=page.get("flate", False))
        resources = b"<< /Font << %s >> /XObject << %s >> >>" % (font_refs, xobj_refs)
        if page.get("no_resources"):
            resources = b""
        res_part = b" /Resources " + resources if resources else b""
        kids.append(b.add(b"<< /Type /Page /Parent %d 0 R%s /Contents %s %s >>" % (tree, res_part, content_ref, page.get("attrs", b""))))
    b.add(b"<< /Type /Pages /Kids [%s] /Count %d %s %s >>" % (b" ".join(b"%d 0 R" % k for k in kids), len(kids), page_attrs, tree_attrs), tree)
    b.add(b"<< /Type /Catalog /Pages %d 0 R >>" % tree, catalog)
    info_id = b.add(info) if info else None
    return b.build(catalog, info_id)


def tounicode(b: Builder, body: bytes) -> int:
    cmap = (
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n"
        b"/CMapName /Test-UCS def /CMapType 2 def\n"
        b"1 begincodespacerange <0000> <FFFF> endcodespacerange\n" + body + b"\nendcmap CMapName currentdict /CMap defineresource pop end end"
    )
    return b.stream(cmap)


def cases() -> dict[str, bytes]:
    out = {}
    MB = b"/MediaBox [0 0 595 842]"

    # Text operators: kerning, spacing, scaling, leading, quotes, rise.
    out["operators"] = simple([{
        "fonts": {"F1": HELV, "F2": HELVB},
        "content": b"""BT /F1 12 Tf 72 760 Td (Opening balance) Tj
0 -16 Td [(Ke) 120 (rned) -300 (text) 1200 (far)] TJ
14 TL T* (After T star) Tj (\\101\\102C \\(paren\\)) '
3 1 (Quoted with spacing) "
0 -20 TD (Moved with TD) Tj T* (Leading from TD) Tj
/F2 10 Tf 150 Tz 0 -14 Td (Wide bold) Tj 100 Tz
2 Tc 0 -14 Td (Char spaced) Tj 0 Tc
6 Tw 0 -14 Td (Word spaced words here) Tj 0 Tw
5 Ts 0 -14 Td (Risen) Tj 0 Ts ( and back) Tj
ET
BT /F1 9 Tf 72 500 Td (Total) Tj 200 0 Td (1,23,456.00) Tj ET
BT /F1 9 Tf 72 501.5 Td (Units) Tj 300 0 Td (12.345) Tj ET""",
        "attrs": MB,
    }], info=b"<< /CreationDate (D:20260101000000+05'30') /Producer (Made up) >>")

    # Rotated text and a matrix on the page.
    out["rotated_text"] = simple([{
        "fonts": {"F1": HELV},
        "content": b"""BT /F1 10 Tf 0 1 -1 0 300 300 Tm (Up the page) Tj ET
BT /F1 10 Tf 0.7071 0.7071 -0.7071 0.7071 100 100 Tm (Slanted) Tj ET
BT /F1 10 Tf 0 -1 1 0 400 600 Tm (Down the page) Tj ET
q 1 0 0 1 50 -20 cm BT /F1 11 Tf 72 700 Td (Shifted by cm) Tj ET Q
BT /F1 11 Tf 72 680 Td (Not shifted) Tj ET
BT /F1 10 Tf -1 0 0 -1 500 400 Tm (Upside down) Tj ET""",
        "attrs": MB,
    }])

    # Page rotation and offset media boxes, inherited from the page tree.
    pages = []
    for rot in (0, 90, 180, 270, -90):
        pages.append({
            "fonts": {"F1": HELV},
            "content": b"BT /F1 12 Tf 80 700 Td (Rotate %d) Tj 0 -20 Td (Second line) Tj ET" % rot,
            "attrs": b"/Rotate %d" % rot,
        })
    pages.append({
        "fonts": {"F1": HELV},
        "content": b"BT /F1 12 Tf 80 700 Td (Offset box) Tj 0 -20 Td (Second line) Tj ET",
        "attrs": b"/MediaBox [40 30 635 872]",
    })
    out["page_boxes"] = simple(pages, page_attrs=b"/MediaBox [0 0 612 792]")

    # Form XObjects: a matrix, own resources, nested, inherited resources, and a loop.
    b = Builder()
    catalog, tree, page = b.reserve(), b.reserve(), b.reserve()
    f1 = b.add(HELV)
    f2 = b.add(HELVB)
    inner = b.stream(b"BT /G 9 Tf 0 0 Td (Inner form) Tj ET", b" /Type /XObject /Subtype /Form /BBox [0 0 200 50] /Resources << /Font << /G %d 0 R >> >>" % f2)
    outer = b.reserve()
    b.add(b"<< /Length 0 >>", outer)
    body = b"BT /F1 10 Tf 0 30 Td (Outer form) Tj ET q 1 0 0 1 0 -20 cm /In Do Q /Self Do"
    b.objects[outer - 1] = (b"<< /Type /XObject /Subtype /Form /BBox [0 0 300 100] /Matrix [1 0 0 1 100 400] "
                            b"/Resources << /Font << /F1 %d 0 R >> /XObject << /In %d 0 R /Self %d 0 R >> >> /Length %d >>\nstream\n" % (f1, inner, outer, len(body)) + body + b"\nendstream")
    noform = b.stream(b"BT /F1 8 Tf 0 0 Td (Uses page fonts) Tj ET", b" /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Matrix [2 0 0 2 300 200]")
    content = b.stream(b"BT /F1 12 Tf 72 750 Td (Page text) Tj ET /Outer Do /NoRes Do /Missing Do BT /F1 12 Tf 72 100 Td (Page end) Tj ET")
    b.add(b"<< /Type /Page /Parent %d 0 R /Contents %d 0 R >>" % (tree, content), page)
    b.add(b"<< /Type /Pages /Kids [%d 0 R] /Count 1 /MediaBox [0 0 595 842] /Resources << /Font << /F1 %d 0 R >> /XObject << /Outer %d 0 R /NoRes %d 0 R >> >> >>" % (page, f1, outer, noform), tree)
    b.add(b"<< /Type /Catalog /Pages %d 0 R >>" % tree, catalog)
    out["forms"] = b.build(catalog)

    # Content split across streams mid-token, an inline image, and odd syntax.
    out["streams"] = simple([{
        "fonts": {"F1": HELV},
        "content": [
            b"BT /F1 12 Tf 72 700 Td (Split ac",
            b"ross) Tj 0 -14 Td <48657820737472696e67> Tj 0 -14 Td <4f6464206469676974 3> Tj ET\n% a comment (Not text) Tj\n",
            b"q 10 0 0 10 72 500 cm BI /W 4 /H 1 /BPC 8 /CS /G ID \x00EI\xffEIX EI\nQ BT /F1#20 12 Tf 72 480 Td (After image) Tj ET",
            b"BT /F1 12 Tf 72 460 Td [(Nested ) [(array)] (ok)] TJ 1 2 3 ET BT /F1 12 Tf 72 440 Td (Leftover args) Tj ET",
        ],
        "attrs": MB,
        "flate": True,
    }])
    # The font named with an escape is not in the resources: pdfminer uses a default font.

    # A CID font with a ToUnicode map, widths, and an empty and a doubled mapping.
    b = Builder()
    catalog, tree, page = b.reserve(), b.reserve(), b.reserve()
    tu = tounicode(b, b"""4 beginbfchar
<0003> <0020>
<0010> <0052006500700061006900640020>
<0011> <>
<0012> <FB01>
endbfchar
3 beginbfrange
<0020> <0029> <0030>
<0040> <0042> [<0041> <0042> <00430044>]
<0050> <0059> <0061>
endbfrange
1 begincidrange <0060> <0062> 120 endcidrange
""")
    desc = b.add(b"<< /Type /FontDescriptor /FontName /MadeUp /Flags 4 /FontBBox [0 -200 1000 800] /Ascent 800 /Descent -200 /ItalicAngle 0 /StemV 80 >>")
    cid = b.add(b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /MadeUp /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor %d 0 R /DW 500 /W [32 [600 600 600] 80 89 450 16 [250]] >>" % desc)
    t0 = b.add(b"<< /Type /Font /Subtype /Type0 /BaseFont /MadeUp /Encoding /Identity-H /DescendantFonts [%d 0 R] /ToUnicode %d 0 R >>" % (cid, tu))
    cidv = b.add(b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /MadeUpV /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor %d 0 R /W2 [80 [-1000 500 880]] >>" % desc)
    t0v = b.add(b"<< /Type /Font /Subtype /Type0 /BaseFont /MadeUpV /Encoding /Identity-V /DescendantFonts [%d 0 R] /ToUnicode %d 0 R >>" % (cidv, tu))
    t0n = b.add(b"<< /Type /Font /Subtype /Type0 /BaseFont /MadeUp /Encoding /Identity-H /DescendantFonts [%d 0 R] /ToUnicode /Identity-H >>" % cid)
    # Adobe's bundled CJK CMaps (UniJIS-UCS2-H and the like) are not read: none of the
    # statements Dhanboard imports use them.
    content = b.stream(
        b"BT /C 12 Tf 72 700 Td <0050005100520003005300540055> Tj 0 -16 Td <00200021002200030023> Tj "
        b"0 -16 Td <0040004100420003004100630012> Tj 0 -16 Td <001000580011005900030057> Tj "
        b"0 -16 Td [<0050> -500 <0051> 2000 <0052>] TJ 5 Tw 0 -16 Td <00500003005100030052> Tj ET "
        b"BT /V 12 Tf 400 700 Td <0050005100520053> Tj ET "
        b"BT /N 12 Tf 72 500 Td <004100420043> Tj ET "
        b"BT /C 12 Tf 72 460 Td <006000610062006300ff> Tj ET",
        flate=True,
    )
    b.add(b"<< /Type /Page /Parent %d 0 R /Contents %d 0 R /Resources << /Font << /C %d 0 R /V %d 0 R /N %d 0 R >> >> >>" % (tree, content, t0, t0v, t0n), page)
    b.add(b"<< /Type /Pages /Kids [%d 0 R] /Count 1 /MediaBox [0 0 595 842] >>" % page, tree)
    b.add(b"<< /Type /Catalog /Pages %d 0 R >>" % tree, catalog)
    out["cid_fonts"] = b.build(catalog)

    # Simple fonts that are not one of the standard 14: widths, Differences, ToUnicode.
    b = Builder()
    catalog, tree, page = b.reserve(), b.reserve(), b.reserve()
    widths = b"[" + b" ".join(b"%d" % (400 + (i * 37) % 300) for i in range(95)) + b"]"
    tt = b.add(b"<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+MadeUpSans /FirstChar 32 /LastChar 126 /Widths %s /FontDescriptor << /Descent 180 /MissingWidth 333 >> >>" % widths)
    diff = b.add(b"<< /Type /Font /Subtype /Type1 /BaseFont /MadeUpSerif /FirstChar 32 /Widths %s /Encoding << /BaseEncoding /MacRomanEncoding /Differences [65 /uni0905 /uni0915094D /f_f /a.sc /rupee /u20B9 /nonsense 128 /Euro] >> >>" % widths)
    tu = tounicode(b, b"2 beginbfchar <41> <20B9> <42> <00A0> endbfchar")
    over = b.add(b"<< /Type /Font /Subtype /Type1 /BaseFont /MadeUpMono /Encoding /WinAnsiEncoding /ToUnicode %d 0 R >>" % tu)
    bare = b.add(b"<< /Type /Font /Subtype /Type1 >>")
    times = b.add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>")
    arial = b.add(b"<< /Type /Font /Subtype /TrueType /BaseFont /Arial,Bold >>")
    t3 = b.add(b"<< /Type /Font /Subtype /Type3 /FontBBox [0 -100 1000 900] /FontMatrix [0.002 0 0 0.002 0 0] /CharProcs << >> /Encoding << /Differences [65 /A /B /C] >> /FirstChar 65 /LastChar 67 /Widths [500 500 500] /Resources << >> >>")
    content = b.stream(
        b"BT /T 11 Tf 72 720 Td (TrueType with widths ~ and \\200 \\377) Tj ET "
        b"BT /D 11 Tf 72 700 Td (ABCDEFGH\\200\\216xyz) Tj ET "
        b"BT /O 11 Tf 72 680 Td (AB price AB) Tj ET "
        b"BT /Z 11 Tf 72 660 Td (No base font means no width) Tj ET "
        b"BT /R 11 Tf 72 640 Td (Times words \\222quoted\\223) Tj ET "
        b"BT /A 11 Tf 72 620 Td (Arial alias \\200) Tj ET "
        b"BT /E 11 Tf 72 600 Td (Unknown font) Tj ET "
        b"BT /F3 20 Tf 72 580 Td (ABCABC) Tj ET"
    )
    b.add(b"<< /Type /Page /Parent %d 0 R /Contents %d 0 R /Resources << /Font << /T %d 0 R /D %d 0 R /O %d 0 R /Z %d 0 R /R %d 0 R /A %d 0 R /F3 %d 0 R >> >> >>" % (tree, content, tt, diff, over, bare, times, arial, t3), page)
    b.add(b"<< /Type /Pages /Kids [%d 0 R] /Count 1 /MediaBox [0 0 595 842] >>" % page, tree)
    b.add(b"<< /Type /Catalog /Pages %d 0 R >>" % tree, catalog)
    out["simple_fonts"] = b.build(catalog)

    # Grouping: lines close together, columns, drawing order, spaces and ligatures.
    lines = []
    for i, (x, y, text) in enumerate([
        (300, 700, b"Right column"), (72, 700.5, b"Left column"), (72, 702.9, b"Close above"),
        (72, 690, b"Next   line"), (200, 690, b"far word"), (72, 676, b"Tight"), (101, 676, b"Join"),
        (72, 660, b"Over"), (60, 660, b"lap"), (72, 640, b"Tab\\tbed"), (72, 620, b"\\240nbsp\\240"),
    ]):
        lines.append(b"BT /F1 10 Tf %g %g Td (%s) Tj ET" % (x, y, text))
    out["grouping"] = simple([{"fonts": {"F1": HELV}, "content": b"\n".join(lines), "attrs": MB}])

    # Tables: ruled grids drawn as lines, rectangles and curves, slightly off so they snap and
    # join, with merged cells, two tables on a page, text over two lines, and a rotated page.
    def grid(x0, y0, widths, heights, how):
        ops = []
        xs = [x0]
        for w in widths:
            xs.append(xs[-1] + w)
        ys = [y0]
        for h in heights:
            ys.append(ys[-1] - h)
        if how == "lines":
            for i, y in enumerate(ys):
                jitter = 0.4 if i % 2 else 0
                ops.append(b"%g %g m %g %g l S" % (xs[0] - 0.5, y + jitter, xs[-1] + 0.5, y + jitter))
            for i, x in enumerate(xs):
                # each vertical drawn in two pieces with a small gap, to be joined
                mid = (ys[0] + ys[-1]) / 2
                ops.append(b"%g %g m %g %g l S %g %g m %g %g l S" % (x + 0.3 * (i % 2), ys[0], x + 0.3 * (i % 2), mid + 1, x, mid - 1, x, ys[-1]))
        elif how == "rects":
            for r in range(len(heights)):
                for c in range(len(widths)):
                    ops.append(b"%g %g %g %g re S" % (xs[c], ys[r + 1], widths[c], heights[r]))
        elif how == "curves":
            ops.append(b"%g %g m" % (xs[0], ys[0]) + b"".join(b" %g %g l" % (x, ys[0]) for x in xs[1:]) +
                       b" %g %g l %g %g l h S" % (xs[-1], ys[-1], xs[0], ys[-1]))
            for y in ys[1:-1]:
                ops.append(b"%g %g m %g %g l %g %g l S" % (xs[0], y, (xs[0] + xs[-1]) / 2, y, xs[-1], y))
            for x in xs[1:-1]:
                ops.append(b"%g %g m %g %g l S" % (x, ys[0], x, ys[-1]))
        return xs, ys, b"\n".join(ops)

    def fill(xs, ys, rows, size=8):
        out = []
        for r, row in enumerate(rows):
            for c, text in enumerate(row):
                if text is None:
                    continue
                for k, line in enumerate(text.split("\n")):
                    out.append(b"BT /F1 %d Tf %g %g Td (%s) Tj ET" % (size, xs[c] + 2, ys[r] - size - 2 - k * (size + 1), line.encode("latin-1")))
        return b"\n".join(out)

    rows = [["Date", "Scheme", "Units", "Amount"], ["01-Apr-2025", "Made Up Fund\nGrowth", "12.345", "1,000.00"],
            ["15-Apr-2025", "Sample Index Fund", "", "2,500.50"], ["Total", None, "", "3,500.50"]]
    pages = []
    for how in ("lines", "rects", "curves"):
        xs, ys, ops = grid(60, 760, [80, 150, 60, 80], [16, 26, 16, 16], how)
        body = ops + b"\n" + fill(xs, ys, rows)
        if how == "lines":
            xs2, ys2, ops2 = grid(60, 500, [100, 100], [14, 14], "rects")
            body += b"\n" + ops2 + b"\n" + fill(xs2, ys2, [["Opening", "10.000"], ["Closing", "12.500"]])
        pages.append({"fonts": {"F1": HELV}, "content": body, "attrs": MB})
    # Merged cell: a row whose middle vertical is missing, and a diagonal line nearby.
    xs, ys, ops = grid(60, 700, [100, 100, 100], [16, 16, 16], "rects")
    merged = b"%g %g %g %g re S" % (xs[0], ys[2], 300, 16)
    body = b"\n".join(o for o in ops.split(b"\n") if not o.startswith(b"%g %g" % (xs[1], ys[2])) and not o.startswith(b"%g %g" % (xs[0], ys[2])) and not o.startswith(b"%g %g" % (xs[2], ys[2])))
    body += b"\n" + merged + b"\n100 100 m 300 300 l S\n" + fill(xs, ys, [["A", "B", "C"], ["Spans all three", None, None], ["x", "y", "z"]])
    pages.append({"fonts": {"F1": HELV}, "content": body, "attrs": MB})
    xs, ys, ops = grid(60, 560, [120, 120], [20, 20], "rects")
    pages.append({"fonts": {"F1": HELV}, "content": ops + b"\n" + fill(xs, ys, [["Rotated", "page"], ["cell", "text"]]),
                  "attrs": b"/MediaBox [0 0 842 595] /Rotate 90"})
    out["tables"] = simple(pages)

    # A real embedded TrueType subset (DejaVu Sans, under its permissive Bitstream Vera
    # licence), as fpdf2 writes it: Type0, Identity-H, a ToUnicode map and W widths.
    ttf = Path("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf")
    if ttf.exists():
        import datetime

        import fpdf

        doc = fpdf.FPDF()
        doc.set_creation_date(datetime.datetime(2026, 1, 1, tzinfo=datetime.timezone.utc))
        doc.add_font("DejaVu", fname=str(ttf))
        doc.add_page()
        doc.set_font("DejaVu", size=10)
        rows = [
            ("Statement of account", "", ""),
            ("Date", "Narration", "Amount (\u20b9)"),
            ("01-04-2025", "Opening balance", "1,00,000.00"),
            ("15-04-2025", "Interest credit \u2013 FD 4417", "2,345.50"),
            ("30-04-2025", "Fees and charges \u2014 \ufb01xed", "-118.00"),
            ("", "Closing balance \u00b7 total", "1,02,227.50"),
        ]
        for a, b2, c in rows:
            doc.cell(30, 6, a)
            doc.cell(90, 6, b2)
            doc.cell(40, 6, c, align="R", new_x="LMARGIN", new_y="NEXT")
        doc.set_font("Helvetica", size=8)
        doc.cell(0, 6, "Core font after an embedded one", new_x="LMARGIN", new_y="NEXT")
        doc.add_page(orientation="L")
        doc.set_font("DejaVu", size=12)
        doc.cell(0, 8, "Landscape page with \u20b9 5,000", new_x="LMARGIN", new_y="NEXT")
        out["embedded_ttf"] = bytes(doc.output())

    return out


def main() -> None:
    out_dir = Path(sys.argv[1])
    out_dir.mkdir(parents=True, exist_ok=True)
    built = cases()
    for name, data in built.items():
        (out_dir / f"{name}.pdf").write_bytes(data)
    # Hand-made reproducers from code reviews, kept as files: extra_<name>.pdf.
    extras = {p.stem: p.read_bytes() for p in sorted(out_dir.glob("extra_*.pdf"))}
    for name, data in {**built, **extras}.items():
        try:
            with pdfplumber.open(io.BytesIO(data)) as pdf:
                meta = pdf.metadata or {}
                record = {
                    "pages": [{"text": p.extract_text(), "tables": p.extract_tables()} for p in pdf.pages],
                    "creation_date": str(meta.get("CreationDate", "")),
                    "password": None,
                }
        except Exception as exc:  # noqa: BLE001 - recorded like the suite's own
            record = {"error": type(exc).__name__, "password": None}
        (out_dir / f"{name}.json").write_text(json.dumps(record, indent=1, ensure_ascii=False) + "\n")
        print(name, "error" in record)


if __name__ == "__main__":
    main()
