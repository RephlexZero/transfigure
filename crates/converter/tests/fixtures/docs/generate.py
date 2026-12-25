"""Fixtures for the document stream, made by other programs.

    uv run --with python-docx --with pillow python generate.py

Everything here is small. python-docx writes the DOCX files, LibreOffice
(`soffice`) turns them into ODT and RTF, and the HTML, Markdown and plain text
ones are written out by hand. Each corpus document carries unique tokens
(`Zq01`, `Zq02`, ...), which the tests look for, once each and in order; this
script asks LibreOffice for its own text export of every file and stops if
LibreOffice does not see the same tokens in the same order.
"""

import io
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile

import docx
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.oxml import OxmlElement
from docx.shared import Cm
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "corpus")


def path(name):
    return os.path.join(HERE, name)


def soffice(fmt, source, outdir):
    subprocess.run(
        ["soffice", "--headless", "--convert-to", fmt, "--outdir", outdir, source],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


# ── Pictures ─────────────────────────────────────────────


def jpeg_bytes():
    image = Image.new("RGB", (48, 32))
    for x in range(48):
        for y in range(32):
            image.putpixel((x, y), (x * 5 % 256, y * 8 % 256, 120))
    out = io.BytesIO()
    image.save(out, "JPEG", quality=90)
    return out.getvalue()


def emf_bytes():
    """The 88 bytes that start every EMF, which no document carries across."""
    header = (
        struct.pack("<II", 1, 88) + b"\0" * 32 + b" EMF" + b"\0\0\x01\0" + b"\0" * 44
    )
    return header


def pictures_docx():
    """A PNG at 4 cm, a JPEG at 2 cm, and an EMF, each with its own alt text."""
    d = docx.Document()
    d.core_properties.title = "Pictures"
    for text, file, width, alt in [
        ("PNG below", path("pic.png"), Cm(4), "Checker alt"),
        ("JPEG below", io.BytesIO(jpeg_bytes()), Cm(2), "Gradient alt"),
    ]:
        d.add_paragraph(text)
        run = d.add_paragraph().add_run()
        shape = run.add_picture(file, width=width)
        shape._inline.docPr.set("descr", alt)
    d.add_paragraph("EMF below")
    out = io.BytesIO()
    d.save(out)
    # The EMF cannot go through python-docx, so it is added by hand.
    src = zipfile.ZipFile(io.BytesIO(out.getvalue()))
    with zipfile.ZipFile(path("pictures.docx"), "w", zipfile.ZIP_DEFLATED) as z:
        for item in src.infolist():
            data = src.read(item.filename)
            if item.filename == "word/_rels/document.xml.rels":
                data = data.replace(
                    b"</Relationships>",
                    b'<Relationship Id="rIdEmf" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/logo.emf"/></Relationships>',
                )
            elif item.filename == "[Content_Types].xml":
                data = data.replace(
                    b"<Default ",
                    b'<Default Extension="emf" ContentType="image/x-emf"/><Default ',
                    1,
                )
            elif item.filename == "word/document.xml":
                drawing = (
                    b'<w:p><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">'
                    b'<wp:extent cx="720000" cy="720000"/><wp:docPr id="99" name="Logo" descr="Logo alt"/>'
                    b'<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">'
                    b'<pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="99" name="logo.emf"/><pic:cNvPicPr/></pic:nvPicPr>'
                    b'<pic:blipFill><a:blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="rIdEmf"/></pic:blipFill>'
                    b"<pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
                )
                data = data.replace(b"<w:sectPr", drawing + b"<w:sectPr", 1)
            z.writestr(item, data)
        z.writestr("word/media/logo.emf", emf_bytes())
    with open(path("pic.jpg"), "wb") as f:
        f.write(jpeg_bytes())


def vml_docx():
    """An old-style picture, as Word 2003 and many converters write them."""
    d = docx.Document()
    d.add_paragraph("VML picture below")
    out = io.BytesIO()
    d.save(out)
    src = zipfile.ZipFile(io.BytesIO(out.getvalue()))
    with zipfile.ZipFile(path("vml.docx"), "w", zipfile.ZIP_DEFLATED) as z:
        for item in src.infolist():
            data = src.read(item.filename)
            if item.filename == "word/_rels/document.xml.rels":
                data = data.replace(
                    b"</Relationships>",
                    b'<Relationship Id="rIdVml" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/old.png"/></Relationships>',
                )
            elif item.filename == "word/document.xml":
                pict = (
                    b'<w:p><w:r><w:pict xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office">'
                    b'<v:shape id="s1" type="#_x0000_t75" style="width:80pt;height:50pt">'
                    b'<v:imagedata r:id="rIdVml" o:title="Old alt" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/>'
                    b"</v:shape></w:pict></w:r></w:p>"
                )
                data = data.replace(b"<w:sectPr", pict + b"<w:sectPr", 1)
            z.writestr(item, data)
        z.write(path("pic.png"), "word/media/old.png")


# ── Tables, direction ────────────────────────────────────


def merged_docx():
    d = docx.Document()
    t = d.add_table(rows=4, cols=3)
    t.style = "Table Grid"
    values = [
        ["Wide heading", "", "Total"],
        ["Tall", "b2", "c2"],
        ["", "b3", "c3"],
        ["Left", "Join", ""],
    ]
    for r, row in enumerate(values):
        for c, text in enumerate(row):
            t.cell(r, c).text = text
    t.cell(0, 0).merge(t.cell(0, 1))
    t.cell(1, 0).merge(t.cell(2, 0))
    t.cell(3, 1).merge(t.cell(3, 2))
    d.save(path("merged.docx"))


def rtl_docx():
    d = docx.Document()
    p = d.add_paragraph()
    p._p.get_or_add_pPr().append(OxmlElement("w:bidi"))
    run = p.add_run("שלום עולם")
    run._r.get_or_add_rPr().append(OxmlElement("w:rtl"))
    q = d.add_paragraph()
    q._p.get_or_add_pPr().append(OxmlElement("w:bidi"))
    q.alignment = WD_ALIGN_PARAGRAPH.RIGHT
    r2 = q.add_run("مرحبا بالعالم")
    r2._r.get_or_add_rPr().append(OxmlElement("w:rtl"))
    d.add_paragraph("Left to right again")
    d.save(path("rtl.docx"))


# ── One document that carries every small thing ──────────

FEATURES_FODT = """<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.2" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<style:style style:name="Sup" style:family="text"><style:text-properties style:text-position="super 58%"/></style:style>
<style:style style:name="Sub" style:family="text"><style:text-properties style:text-position="sub 58%"/></style:style>
<text:list-style style:name="LN"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="." text:start-value="5"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:margin-left="1.2cm" fo:text-indent="-0.6cm"/></style:list-level-properties></text:list-level-style-number></text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:p>Scales: 10<text:span text:style-name="Sup">6</text:span> and H<text:span text:style-name="Sub">2</text:span>O.</text:p>
<text:p>First<text:note text:id="f1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>NOTE ONE</text:p></text:note-body></text:note> second<text:note text:id="f2" text:note-class="footnote"><text:note-citation>2</text:note-citation><text:note-body><text:p>NOTE TWO</text:p></text:note-body></text:note> third<text:note text:id="f3" text:note-class="footnote"><text:note-citation>3</text:note-citation><text:note-body><text:p>NOTE THREE</text:p></text:note-body></text:note> end.</text:p>
<text:list text:style-name="LN"><text:list-item><text:p>Item five</text:p></text:list-item><text:list-item><text:p>Item six</text:p></text:list-item></text:list>
</office:text></office:body></office:document>
"""

FEATURES_HTML = """<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>Features</title></head><body>
<p>Scales: 10<sup>6</sup> and H<sub>2</sub>O.</p>
<p>First<sup><a href="#n1">1</a></sup> second<sup><a href="#n2">2</a></sup> third<sup><a href="#n3">3</a></sup> end.</p>
<ol start="5"><li>Item five</li><li>Item six</li></ol>
<ol class="notes"><li id="n1">NOTE ONE</li><li id="n2">NOTE TWO</li><li id="n3">NOTE THREE</li></ol>
</body></html>
"""


def features(tmp):
    with open(path("features.html"), "w", encoding="utf-8") as f:
        f.write(FEATURES_HTML)
    source = os.path.join(tmp, "features.fodt")
    with open(source, "w", encoding="utf-8") as f:
        f.write(FEATURES_FODT)
    for fmt, ext in [
        ("odt", "odt"),
        ("docx:MS Word 2007 XML", "docx"),
        ("rtf:Rich Text Format", "rtf"),
    ]:
        soffice(fmt, source, tmp)
        shutil.copy(os.path.join(tmp, "features." + ext), path("features." + ext))


# ── The corpus: twenty small documents with tokens ───────

# Each document is a list of blocks. A block is (kind, ...). Tokens are the
# words `Zq` and two digits; the tests look for them in order, once each.
SPECS = {
    "memo": [
        ("h1", "Memo Zq01 on the new rota"),
        ("p", "Dear team Zq02, the rota changes from Monday."),
        ("ul", ["Early shift Zq03 starts at six", "Late shift Zq04 ends at ten"]),
        ("p", "Questions go to Zq05 by Friday."),
    ],
    "report": [
        ("h1", "Annual report Zq06"),
        ("h2", "Results Zq07"),
        ("p", "Sales rose Zq08 percent over the year."),
        (
            "table",
            [
                ["Region Zq09", "Sales Zq10"],
                ["North Zq11", "120"],
                ["South Zq12", "95"],
            ],
        ),
        ("quote", "We did well Zq13, said the chair."),
        ("ol", ["Hire Zq14", "Train Zq15", "Review Zq16"]),
    ],
    "minutes": [
        ("h1", "Minutes Zq17"),
        ("p", "Present: Ann Zq18, Bob Zq19 and Chi Zq20."),
        ("h2", "Actions Zq21"),
        ("ol", ["Ann writes Zq22", "Bob sends Zq23"]),
        ("p", "Next meeting Zq24 in March."),
    ],
    "recipe": [
        ("h1", "Soup Zq25"),
        ("p", "Serves Zq26 four."),
        ("ul", ["Onion Zq27", "Stock Zq28", "Pepper Zq29"]),
        ("pre", "simmer Zq30 for\n  twenty minutes"),
    ],
}


def tokens(spec):
    return re.findall(r"Zq\d\d", json.dumps(spec))


def make_docx(name, spec):
    d = docx.Document()
    for block in spec:
        kind = block[0]
        if kind == "h1":
            d.add_heading(block[1], 1)
        elif kind == "h2":
            d.add_heading(block[1], 2)
        elif kind == "p":
            d.add_paragraph(block[1])
        elif kind == "ul":
            for item in block[1]:
                d.add_paragraph(item, style="List Bullet")
        elif kind == "ol":
            for item in block[1]:
                d.add_paragraph(item, style="List Number")
        elif kind == "quote":
            d.add_paragraph(block[1], style="Quote")
        elif kind == "pre":
            for line in block[1].split("\n"):
                p = d.add_paragraph()
                p.add_run(line).font.name = "Courier New"
        elif kind == "table":
            rows = block[1]
            t = d.add_table(rows=len(rows), cols=len(rows[0]))
            t.style = "Table Grid"
            for r, row in enumerate(rows):
                for c, text in enumerate(row):
                    t.cell(r, c).text = text
    d.save(path(f"corpus/{name}.docx"))


def make_html(name, spec):
    out = [
        f'<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>{name}</title></head><body>'
    ]
    for block in spec:
        kind = block[0]
        if kind in ("h1", "h2"):
            out.append(f"<{kind}>{block[1]}</{kind}>")
        elif kind == "p":
            out.append(f"<p>{block[1]}</p>")
        elif kind in ("ul", "ol"):
            out.append(
                f"<{kind}>" + "".join(f"<li>{i}</li>" for i in block[1]) + f"</{kind}>"
            )
        elif kind == "quote":
            out.append(f"<blockquote><p>{block[1]}</p></blockquote>")
        elif kind == "pre":
            out.append(f"<pre>{block[1]}</pre>")
        elif kind == "table":
            rows = "".join(
                "<tr>" + "".join(f"<td>{c}</td>" for c in row) + "</tr>"
                for row in block[1]
            )
            out.append(f"<table>{rows}</table>")
    out.append("</body></html>")
    with open(path(f"corpus/{name}.html"), "w", encoding="utf-8") as f:
        f.write("\n".join(out))


def make_md(name, spec):
    out = []
    for block in spec:
        kind = block[0]
        if kind == "h1":
            out.append("# " + block[1])
        elif kind == "h2":
            out.append("## " + block[1])
        elif kind == "p":
            out.append(block[1])
        elif kind == "ul":
            out.append("\n".join("- " + i for i in block[1]))
        elif kind == "ol":
            out.append("\n".join(f"{n}. {i}" for n, i in enumerate(block[1], 1)))
        elif kind == "quote":
            out.append("> " + block[1])
        elif kind == "pre":
            out.append("```\n" + block[1] + "\n```")
        elif kind == "table":
            rows = block[1]
            lines = [
                "| " + " | ".join(rows[0]) + " |",
                "| " + " | ".join("---" for _ in rows[0]) + " |",
            ]
            lines += ["| " + " | ".join(r) + " |" for r in rows[1:]]
            out.append("\n".join(lines))
    with open(path(f"corpus/{name}.md"), "w", encoding="utf-8") as f:
        f.write("\n\n".join(out) + "\n")


def lo_tokens(file, tmp):
    """The tokens in LibreOffice's own text export of a file."""
    target = os.path.join(tmp, "lo")
    os.makedirs(target, exist_ok=True)
    soffice("txt:Text", file, target)
    base = os.path.splitext(os.path.basename(file))[0]
    with open(os.path.join(target, base + ".txt"), encoding="utf-8-sig") as f:
        return re.findall(r"Zq\d\d", f.read())


def corpus(tmp):
    os.makedirs(OUT, exist_ok=True)
    expected = {}
    for name, spec in SPECS.items():
        make_docx(name, spec)
        make_html(name, spec)
        make_md(name, spec)
        wanted = tokens(spec)
        for fmt, ext in [("odt", "odt"), ("rtf:Rich Text Format", "rtf")]:
            soffice(fmt, path(f"corpus/{name}.docx"), tmp)
            shutil.copy(
                os.path.join(tmp, f"{name}.{ext}"), path(f"corpus/{name}.{ext}")
            )
        for ext in ["docx", "odt", "rtf", "html"]:
            seen = lo_tokens(path(f"corpus/{name}.{ext}"), tmp)
            if seen != wanted:
                sys.exit(
                    f"LibreOffice reads {name}.{ext} differently: {seen} against {wanted}"
                )
        expected[name] = wanted
    with open(path("corpus/tokens.json"), "w") as f:
        json.dump(expected, f, indent=1)


# ── A book ───────────────────────────────────────────────

CONTAINER = """<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"""

OPF = """<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:test:book</dc:identifier><dc:title>The Short Book</dc:title><dc:language>en-GB</dc:language></metadata>
<manifest>
<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="cover" href="text/cover.xhtml" media-type="application/xhtml+xml"/>
<item id="c1" href="text/ch%201.xhtml" media-type="application/xhtml+xml"/>
<item id="c2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
<item id="aside" href="text/aside.xhtml" media-type="application/xhtml+xml"/>
<item id="img" href="images/pic%20one.png" media-type="image/png"/>
</manifest>
<spine><itemref idref="cover"/><itemref idref="c1"/><itemref idref="c2"/><itemref idref="aside" linear="no"/></spine>
</package>"""


def xhtml(body, title="x"):
    return (
        '<?xml version="1.0" encoding="utf-8"?><!DOCTYPE html>'
        '<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">'
        f"<head><title>{title}</title></head><body>{body}</body></html>"
    )


def book():
    with zipfile.ZipFile(path("book.epub"), "w") as z:
        z.writestr("mimetype", "application/epub+zip", zipfile.ZIP_STORED)
        z.writestr("META-INF/container.xml", CONTAINER, zipfile.ZIP_DEFLATED)
        z.writestr("OEBPS/content.opf", OPF, zipfile.ZIP_DEFLATED)
        z.writestr(
            "OEBPS/nav.xhtml",
            xhtml("<nav><ol><li>Contents Zq98</li></ol></nav>"),
            zipfile.ZIP_DEFLATED,
        )
        z.writestr(
            "OEBPS/text/cover.xhtml",
            xhtml(
                '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 160 100">'
                '<image width="160" height="100" xlink:href="../images/pic%20one.png"/></svg>'
            ),
            zipfile.ZIP_DEFLATED,
        )
        z.writestr(
            "OEBPS/text/ch 1.xhtml",
            xhtml(
                "<h1>Chapter Zq41</h1><p>First words Zq42 with a <em>mark</em> and a picture "
                '<img alt="Checker" src="../images/pic%20one.png"/> then Zq43.</p>'
            ),
            zipfile.ZIP_DEFLATED,
        )
        z.writestr(
            "OEBPS/text/ch2.xhtml",
            xhtml(
                "<h1>Chapter Zq44</h1><p>Second chapter Zq45.</p><ul><li>Item Zq46</li></ul>"
            ),
            zipfile.ZIP_DEFLATED,
        )
        z.writestr(
            "OEBPS/text/aside.xhtml",
            xhtml("<p>Not in the reading order Zq99.</p>"),
            zipfile.ZIP_DEFLATED,
        )
        z.write(path("pic.png"), "OEBPS/images/pic one.png", zipfile.ZIP_STORED)


if __name__ == "__main__":
    tmp = tempfile.mkdtemp()
    try:
        if not os.path.exists(path("pic.png")):
            sys.exit("pic.png is made by ../generate.py docs")
        pictures_docx()
        vml_docx()
        merged_docx()
        rtl_docx()
        features(tmp)
        corpus(tmp)
        book()
    finally:
        shutil.rmtree(tmp)
