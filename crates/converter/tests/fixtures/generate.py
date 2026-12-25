#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["pillow>=11", "pillow-heif>=1", "openpyxl>=3.1"]
# ///
"""Regenerate the conversion test fixtures in this directory.

The fixtures are small files produced by *other* tools (ffmpeg, LibreOffice,
Pillow, libheif) so the converter is tested against real-world encoders
rather than only against its own output. They are committed; CI does not run
this script.

Requirements: uv, ffmpeg (with libmp3lame, libvorbis, flac, aac, alac and
x265-free HEIC support comes from pillow-heif), and LibreOffice (`soffice`,
with Writer and Calc). Python dependencies are declared inline and installed
by uv:

    uv run crates/converter/tests/fixtures/generate.py

Lint and type-check with `ruff check`, `ruff format` and `ty check`.
"""

import base64
import datetime
import json
import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

import openpyxl
import openpyxl.utils.datetime
import pillow_heif
from PIL import Image, ImageCms, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
MARKER = "Transfigure fixture — Café naïve 42"
# Spreadsheets know nothing of time zones.
SPREADSHEET_NOON = datetime.datetime(2024, 3, 1, 12, 30)  # noqa: DTZ001


def out(name):
    return os.path.join(HERE, name)


def write(name, text):
    with open(out(name), "w", encoding="utf-8", newline="") as f:
        f.write(text)


def run(*cmd):
    subprocess.run(
        cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
    )


# ── Images ──────────────────────────────────────────────


def test_pattern(w=48, h=32, alpha=False):
    """Gradient with a solid block, so orientation and channels are checkable."""
    mode = "RGBA" if alpha else "RGB"
    img = Image.new(mode, (w, h))
    px = img.load()
    assert px is not None
    for y in range(h):
        for x in range(w):
            a = 255 if not alpha else (255 if x < w // 2 else 96)
            px[x, y] = (x * 255 // (w - 1), y * 255 // (h - 1), 128, a)[: len(mode)]
    ImageDraw.Draw(img).rectangle([4, 4, 11, 11], fill=(255, 0, 0, 255)[: len(mode)])
    return img


def images():
    rgb = test_pattern()
    rgba = test_pattern(alpha=True)

    rgba.save(out("image-rgba.png"))
    rgb.convert("L").save(out("image-gray.png"))
    rgb.convert("P", palette=Image.Palette.ADAPTIVE, colors=16).save(
        out("image-palette.png")
    )
    # 16-bit per channel PNG via ffmpeg (Pillow can't write 48-bit RGB).
    rgb.save(out("_tmp.png"))
    run(
        "ffmpeg",
        "-y",
        "-i",
        out("_tmp.png"),
        "-pix_fmt",
        "rgb48be",
        out("image-16bit.png"),
    )
    os.remove(out("_tmp.png"))

    rgb.save(out("image.jpg"), quality=90)
    rgb.convert("CMYK").save(out("image-cmyk.jpg"), quality=90)
    rgb.save(out("image-lossy.webp"), quality=80)
    rgba.save(out("image-lossless.webp"), lossless=True)
    rgb.save(out("image.bmp"))
    rgb.save(out("image.tiff"), compression="tiff_lzw")
    rgba.save(out("image.tga"))
    rgba.save(out("image.qoi"))
    rgba.save(out("image.ico"), sizes=[(16, 16), (32, 32), (48, 48)])
    rgba.save(out("image.dds"))
    rgba.save(out("image-bc1.dds"), pixel_format="DXT1")
    rgba.save(out("image-bc3.dds"), pixel_format="DXT5")

    frames = [test_pattern().rotate(i * 90, expand=False) for i in range(3)]
    frames[0].save(
        out("image-animated.gif"),
        save_all=True,
        append_images=frames[1:],
        duration=100,
        loop=0,
    )

    heif = pillow_heif.from_pillow(rgb)
    heif.save(out("image.heic"), quality=90)

    # OpenEXR and Radiance HDR via ffmpeg.
    rgb.save(out("_tmp.png"))
    run(
        "ffmpeg", "-y", "-i", out("_tmp.png"), "-pix_fmt", "gbrpf32le", out("image.exr")
    )
    run("ffmpeg", "-y", "-i", out("_tmp.png"), out("image.hdr"))
    os.remove(out("_tmp.png"))

    write(
        "image.svg",
        '<svg xmlns="http://www.w3.org/2000/svg" width="48" height="32" viewBox="0 0 48 32">'
        '<rect width="48" height="32" fill="#1c1917"/>'
        '<circle cx="16" cy="16" r="10" fill="#d98014"/>'
        '<path d="M30 6 42 26H18Z" fill="none" stroke="#fff" stroke-width="2"/>'
        "</svg>\n",
    )


# ── Colour, photo details, pages and frames ─────────────

PROFILES = "/usr/share/color/icc/colord/"


def images_path(name):
    return os.path.join(HERE, "images", name)


def patches():
    """Flat colours, big enough that chroma subsampling leaves their middles alone."""
    img = Image.new("RGB", (96, 64))
    colours = [
        (220, 40, 40), (40, 180, 60), (40, 60, 200),
        (240, 200, 40), (128, 128, 128), (200, 120, 90),
    ]  # fmt: skip
    for i, colour in enumerate(colours):
        img.paste(colour, (i % 3 * 32, i // 3 * 32, i % 3 * 32 + 32, i // 3 * 32 + 32))
    return img


def as_srgb(img, profile):
    """`img` as Little CMS shows it, with the settings Photoshop starts with."""
    return ImageCms.profileToProfile(
        img, profile, ImageCms.createProfile("sRGB"), outputMode="RGB",
        renderingIntent=ImageCms.Intent.RELATIVE_COLORIMETRIC,
        flags=ImageCms.Flags.BLACKPOINTCOMPENSATION,
    )  # fmt: skip


def heic(png, name, *options):
    run("heif-enc", "-q", "95", *options, "-o", images_path(name), png)


def photo_details(name, *more):
    """Everything a phone or camera writes that points at a place or a person."""
    run(
        "exiftool", "-overwrite_original", "-n",
        "-Make=Acme", "-Model=Acme One", "-LensModel=Acme 24mm",
        "-DateTimeOriginal=2024:06:01 12:34:56", "-OffsetTimeOriginal=+01:00",
        "-ExposureTime=0.008", "-FNumber=1.8", "-ISO=64", "-FocalLength=6.8",
        "-GPSLatitude=51.3801", "-GPSLatitudeRef=N",
        "-GPSLongitude=2.3602", "-GPSLongitudeRef=W",
        "-SerialNumber=SECRET-body", "-LensSerialNumber=SECRET-lens",
        "-OwnerName=SECRET-owner", "-Artist=SECRET-artist",
        "-Copyright=SECRET-copyright", "-UserComment=SECRET-comment",
        "-ImageDescription=SECRET-description", "-ImageUniqueID=SECRET-id",
        "-XMP-photoshop:City=SECRET-city", "-XMP-dc:Creator=SECRET-creator",
        *more, images_path(name),
    )  # fmt: skip


def images_edge():
    os.makedirs(images_path(""), exist_ok=True)
    tmp = tempfile.mkdtemp()
    png = os.path.join(tmp, "in.png")
    try:
        flat = patches()
        flat.save(images_path("patches.png"))
        flat.save(png)
        heic(png, "c422.heic", "-p", "chroma=422")
        heic(png, "c444.heic", "-p", "chroma=444")
        heic(png, "p3-nclx.heic", "--colour_primaries", "12",
             "--transfer_characteristic", "13")  # fmt: skip
        flat.convert("L").save(png)
        heic(png, "grey.heic")
        clear = flat.convert("RGBA")
        clear.paste((40, 60, 200, 0), (64, 0, 96, 32))
        clear.save(images_path("patches-alpha.png"))
        heic(images_path("patches-alpha.png"), "alpha.heic")

        p3 = images_path("p3.icc")
        with open(p3, "rb") as f:
            p3_bytes = f.read()
        as_srgb(flat, p3).save(images_path("p3-as-srgb.png"))
        for ext, options in [
            ("jpg", {"quality": 97, "subsampling": 0}),
            ("png", {}),
            ("webp", {"lossless": True}),
            ("tiff", {"compression": "tiff_lzw"}),
        ]:
            flat.save(images_path("p3." + ext), icc_profile=p3_bytes, **options)
        flat.save(png, icc_profile=p3_bytes)
        heic(png, "p3.heic")

        fogra = PROFILES + "FOGRA39L_coated.icc"
        with open(fogra, "rb") as f:
            fogra_bytes = f.read()
        ink = ImageCms.profileToProfile(
            flat, ImageCms.createProfile("sRGB"), fogra, outputMode="CMYK"
        )
        assert ink is not None
        ink.save(images_path("cmyk.jpg"), quality=97, icc_profile=fogra_bytes)
        ink.save(images_path("cmyk.tiff"), compression="tiff_lzw",
                 icc_profile=fogra_bytes)  # fmt: skip
        as_srgb(ink, fogra).save(images_path("cmyk-as-srgb.png"))

        thumb = os.path.join(tmp, "thumb.jpg")
        flat.resize((48, 32)).save(thumb, comment=b"SECRET-thumbnail")
        flat.save(images_path("phone.jpg"), quality=90, comment=b"SECRET-jpeg-comment")
        photo_details("phone.jpg", "-Orientation=6", "-IPTC:City=SECRET-iptc",
                      f"-ThumbnailImage<={thumb}")  # fmt: skip
        with open(images_path("phone.jpg"), "ab") as f:
            f.write(b"SECRET-motion-photo")
        flat.save(images_path("upright.jpg"), quality=90)
        photo_details("upright.jpg", "-IPTC:City=SECRET-iptc")
        flat.save(images_path("phone.png"))
        photo_details("phone.png", "-PNG:Comment=SECRET-png-comment")
        flat.save(images_path("phone.webp"), quality=90)
        photo_details("phone.webp")
        flat.save(images_path("phone.tiff"), compression="tiff_lzw")
        photo_details("phone.tiff")
        flat.save(png)
        heic(png, "phone.heic")
        photo_details("phone.heic")

        pages = [Image.new("RGB", (60, 80), c) for c in ["red", "lime", "blue"]]
        pages[0].save(images_path("pages.tiff"), save_all=True,
                      append_images=pages[1:], compression="tiff_lzw")  # fmt: skip
        for ext in ["webp", "png"]:
            pages[0].save(images_path("moving." + ext), save_all=True,
                          append_images=pages[1:], duration=200)  # fmt: skip

        whole = Image.effect_noise((256, 256), 60).convert("RGB")
        whole.save(os.path.join(tmp, "whole.jpg"), quality=80)
        with open(os.path.join(tmp, "whole.jpg"), "rb") as f:
            data = f.read()
        with open(images_path("cut-short.jpg"), "wb") as f:
            f.write(data[: len(data) // 2])
        with open(images_path("no-end-marker.jpg"), "wb") as f:
            f.write(data[:-2])
    finally:
        shutil.rmtree(tmp)


def deep_png(path, size, pixels, fmt="rgb48be"):
    """A PNG of 16-bit samples, which Pillow can't write."""
    raw = b"".join(struct.pack(">H", v) for v in pixels)
    subprocess.run(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", fmt,
         "-s", f"{size[0]}x{size[1]}", "-i", "-", path],
        input=raw, check=True,
    )  # fmt: skip


def hdr_sample(rgb, curve):
    """An sRGB colour as BT.2020 light, with white at 203 nits (BT.2408)."""

    def light(v):
        v /= 255
        return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4

    r, g, b = (light(v) for v in rgb)
    wide = [
        0.627404 * r + 0.329283 * g + 0.043313 * b,
        0.069097 * r + 0.919540 * g + 0.011362 * b,
        0.016391 * r + 0.088013 * g + 0.895595 * b,
    ]
    if curve == "pq":

        def code(v):
            y = (v * 203 / 10000) ** 0.1593017578125
            return ((0.8359375 + 18.8515625 * y) / (1 + 18.6875 * y)) ** 78.84375

        return [round(code(v) * 65535) for v in wide]
    # The display light of a 1000 nit screen, back to what the camera saw.
    nits = [v * 0.203 for v in wide]
    luma = 0.2627 * nits[0] + 0.6780 * nits[1] + 0.0593 * nits[2]
    scene = [v * luma ** (1 / 1.2 - 1) if luma else 0 for v in nits]

    def hlg(v):
        if v <= 1 / 12:
            return (3 * v) ** 0.5
        return 0.17883277 * math.log(12 * v - 0.28466892) + 0.55991073

    return [round(min(hlg(v), 1) * 65535) for v in scene]


def pictures():
    """Kinds of TIFF, deep and HDR pictures, and animations."""
    tmp = tempfile.mkdtemp()
    png = os.path.join(tmp, "in.png")
    try:
        flat = patches()
        flat.save(png)
        flat.quantize(8).save(images_path("palette.tiff"), compression="tiff_lzw")
        for kind in ["webp", "zstd"]:
            run("magick", png, "-compress", kind, images_path(kind + ".tiff"))
        lab = ImageCms.profileToProfile(
            flat, ImageCms.createProfile("sRGB"), ImageCms.createProfile("LAB"),
            outputMode="LAB",
        )  # fmt: skip
        assert lab is not None
        lab.save(images_path("lab.tiff"), compression="tiff_lzw")
        see_through = flat.convert("LA")
        see_through.putalpha(Image.linear_gradient("L").resize((96, 64)))
        see_through.save(images_path("grey-alpha.tiff"), compression="tiff_lzw")
        for name, *options in [
            ("palette4.tiff", "-colors", "6", "-depth", "4", "-type", "Palette"),
            ("planar.tiff", "-interlace", "plane"),
            ("tiled.tiff", "-define", "tiff:tile-geometry=32x32"),
        ]:  # fmt: skip
            run("magick", png, *options, "-compress", "LZW", images_path(name))
        run("magick", png, "-monochrome", "-compress", "Group4",
            images_path("bilevel.tiff"))  # fmt: skip
        run("magick", png, "-colorspace", "CMYK", "-depth", "16", "-compress", "LZW",
            images_path("cmyk16.tiff"))  # fmt: skip

        ppm, scans = os.path.join(tmp, "in.ppm"), os.path.join(tmp, "scans")
        flat.save(ppm)
        with open(scans, "w") as f:
            f.write("0;\n1;\n2;\n")
        run("cjpeg", "-quality", "90", "-sample", "2x2", "-scans", scans,
            "-outfile", images_path("apart.jpg"), ppm)  # fmt: skip

        ramp = [v for _ in range(8) for x in range(1024) for v in [x * 65535 // 1023]]
        deep_png(images_path("grey16.png"), (1024, 8), ramp, "gray16be")
        deep_png(png, (1024, 8), [v for v in ramp for _ in range(3)])
        run("heif-enc", "-L", "-b", "10", "-p", "chroma=444",
            "-o", images_path("ten.heic"), png)  # fmt: skip
        px = list(zip(*[iter(flat.tobytes())] * 3))
        for curve, transfer in [("pq", "16"), ("hlg", "18")]:
            deep_png(png, flat.size, [v for p in px for v in hdr_sample(p, curve)])
            run("heif-enc", "-q", "95", "-b", "10", "-p", "chroma=444",
                "--matrix_coefficients", "9", "--colour_primaries", "9",
                "--transfer_characteristic", transfer,
                "-o", images_path(curve + ".heic"), png)  # fmt: skip

        # A block one step further along in every frame says which frame it is.
        steps = []
        for i in range(24):
            step = Image.new("RGB", (96, 16), (20, 40, 90))
            step.paste((250, 220, 40), (i * 4, 4, i * 4 + 4, 12))
            steps.append(step)
        steps[0].save(images_path("steps.gif"), save_all=True, append_images=steps[1:],
                      duration=[20 + i % 7 * 30 for i in range(24)],
                      loop=3)  # fmt: skip
        ghosts = []
        for i in range(5):
            ghost = Image.new("RGBA", (64, 32), (0, 0, 0, 0))
            ImageDraw.Draw(ghost).ellipse([i * 12, 8, i * 12 + 11, 23], (200, 30, 60))
            ghosts.append(ghost)
        ghosts[0].save(images_path("ghosts.webp"), save_all=True,
                       append_images=ghosts[1:], duration=[33, 33, 34, 125, 1000],
                       loop=0, lossless=True)  # fmt: skip
    finally:
        shutil.rmtree(tmp)


# ── Audio ───────────────────────────────────────────────


def audio():
    # 0.6 s: 440 Hz left, 660 Hz right. Mono variant is 440 Hz.
    stereo = [
        "-f",
        "lavfi",
        "-i",
        "sine=f=440:d=0.6:r=44100",
        "-f",
        "lavfi",
        "-i",
        "sine=f=660:d=0.6:r=44100",
        "-filter_complex",
        "[0][1]amerge=inputs=2[a]",
        "-map",
        "[a]",
    ]
    mono = ["-f", "lavfi", "-i", "sine=f=440:d=0.6:r=44100"]
    jobs = [
        ("audio-stereo.mp3", stereo, ["-c:a", "libmp3lame", "-b:a", "96k"]),
        ("audio-mono.mp3", mono, ["-c:a", "libmp3lame", "-b:a", "64k"]),
        ("audio.flac", stereo, ["-c:a", "flac"]),
        ("audio.ogg", stereo, ["-c:a", "libvorbis", "-q:a", "2"]),
        ("audio-24bit.wav", stereo, ["-c:a", "pcm_s24le"]),
        ("audio-aac.m4a", stereo, ["-c:a", "aac", "-b:a", "96k"]),
        ("audio-alac.m4a", stereo, ["-c:a", "alac"]),
        ("audio.aac", stereo, ["-c:a", "aac", "-b:a", "96k", "-f", "adts"]),
        ("audio.aiff", stereo, ["-c:a", "pcm_s16be"]),
    ]
    for name, src, codec in jobs:
        run("ffmpeg", "-y", *src, *codec, out(name))


# ── Documents ───────────────────────────────────────────

MARKDOWN = f"""# {MARKER}

A paragraph with **bold**, *italic*, `code` and a [link](https://example.com).

## Lists

- First item
- Second item with ünïcödé
  - Nested item

1. One
2. Two

> A quotation.

| Name | Value |
| ---- | ----: |
| alpha | 1 |
| beta | 2 |

```
fn main() {{}}
```

---

Last paragraph.
"""

HTML = f"""<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>Fixture</title>
<style>body {{ font-family: serif; }}</style>
<script>console.log("should not appear in text");</script></head>
<body>
<h1>{MARKER}</h1>
<p>A paragraph with <strong>bold</strong>, <em>italic</em>, <code>code</code> and a
<a href="https://example.com">link</a>. Ampersand &amp; entity &eacute;.</p>
<h2>Lists</h2>
<ul><li>First item</li><li>Second item</li></ul>
<ol><li>One</li><li>Two</li></ol>
<table><tr><th>Name</th><th>Value</th></tr><tr><td>alpha</td><td>1</td></tr></table>
</body></html>
"""


def audio_path(name):
    return os.path.join(HERE, "audio", name)


def tones(layout, count, seconds=0.5):
    """A different tone in each channel: 300 Hz, 500 Hz, 700 Hz and so on."""
    parts = "|".join(f"0.25*sin(2*PI*{300 + 200 * i}*t)" for i in range(count))
    return ["-f", "lavfi", "-i",
            f"aevalsrc={parts}:c={layout}:s=48000:d={seconds}"]  # fmt: skip


def audio_edge():
    os.makedirs(audio_path(""), exist_ok=True)
    cover = audio_path("_cover.jpg")
    patches().save(cover)
    six, four, two = tones("5.1", 6), tones("quad", 4), tones("stereo", 2)
    tags = ["-metadata", "title=Song", "-metadata", "artist=Singer"]
    for name, options in {
        "surround.ogg": [*six, "-c:a", "libvorbis", "-q:a", "6"],
        "surround.m4a": [*six, "-c:a", "aac", "-b:a", "192k"],
        "surround.flac": [*six, "-sample_fmt", "s16"],
        "quad.flac": [*four, "-sample_fmt", "s16"],
        "alac24.m4a": [*two, "-c:a", "alac", "-sample_fmt", "s32p"],
        "float.wav": [*two, "-c:a", "pcm_f32le"],
        "adpcm.wav": [*two, "-c:a", "adpcm_ms"],
        "opus.ogg": [*two, "-c:a", "libopus"],
        "gapless.mp3": [*two, "-c:a", "libmp3lame", "-b:a", "128k"],
        "tagged.mp3": [*two, "-i", cover, "-map", "0", "-map", "1",
                       "-c:v", "copy", *tags],
    }.items():  # fmt: skip
        run("ffmpeg", "-y", *options, audio_path(name))
    os.remove(cover)


def documents():
    write("doc.md", MARKDOWN)
    write("doc.html", HTML)
    write("doc.txt", f"{MARKER}\n\nSecond paragraph of plain text.\nThird line.\n")

    tmp = tempfile.mkdtemp()
    try:
        src = os.path.join(tmp, "doc.html")
        with open(src, "w", encoding="utf-8") as f:
            f.write(HTML)
        for fmt, name in [
            ("docx:MS Word 2007 XML", "doc.docx"),
            ("odt", "doc.odt"),
            ("rtf:Rich Text Format", "doc.rtf"),
            ("pdf:writer_pdf_Export", "doc.pdf"),
        ]:
            run("soffice", "--headless", "--convert-to", fmt, "--outdir", tmp, src)
            ext = name.split(".")[1]
            shutil.copy(os.path.join(tmp, "doc." + ext), out(name))
    finally:
        shutil.rmtree(tmp)


# ── Data ────────────────────────────────────────────────

ROWS = [
    ["id", "name", "zip", "price", "note"],
    ["1", "Café", "00501", "9.99", "plain"],
    ["2", "Naïve, Inc.", "10001", "12", 'has "quotes"'],
    ["3", "Ωmega", "02134", "0.5", ""],
]


def data():
    import csv

    with open(out("data.csv"), "w", encoding="utf-8", newline="") as f:
        csv.writer(f).writerows(ROWS)
    with open(out("data.tsv"), "w", encoding="utf-8", newline="") as f:
        csv.writer(f, delimiter="\t", lineterminator="\n").writerows(ROWS)

    records: list[dict[str, object]] = [
        {
            "id": int(r[0]),
            "name": r[1],
            "zip": r[2],
            "price": float(r[3]),
            "note": r[4],
        }
        for r in ROWS[1:]
    ]
    with open(out("data.json"), "w", encoding="utf-8") as f:
        json.dump(records, f, ensure_ascii=False, indent=2)

    config = {
        "title": MARKER,
        "version": 3,
        "enabled": True,
        "ratio": 0.75,
        "tags": ["a", "b", "c"],
        "owner": {"name": "Tom", "email": "tom@example.com"},
        "servers": [{"host": "alpha", "port": 8001}, {"host": "beta", "port": 8002}],
        "empty_list": [],
        "tricky": "yes: no # not a comment",
        "numeric_string": "007",
    }
    with open(out("config.json"), "w", encoding="utf-8") as f:
        json.dump(config, f, ensure_ascii=False, indent=2)
    write(
        "config.yaml",
        f"""# comment
title: "{MARKER}"
version: 3
enabled: true
ratio: 0.75
tags: [a, b, c]
owner:
  name: Tom
  email: tom@example.com
servers:
  - host: alpha
    port: 8001
  - host: beta
    port: 8002
empty_list: []
tricky: "yes: no # not a comment"
numeric_string: "007"
""",
    )
    write(
        "config.toml",
        f"""# comment
title = "{MARKER}"
version = 3
enabled = true
ratio = 0.75
tags = ["a", "b", "c"]
empty_list = []
tricky = "yes: no # not a comment"
numeric_string = "007"

[owner]
name = "Tom"
email = "tom@example.com"

[[servers]]
host = "alpha"
port = 8001

[[servers]]
host = "beta"
port = 8002
""",
    )
    write(
        "config.xml",
        f"""<?xml version="1.0" encoding="UTF-8"?>
<config version="3">
  <title>{MARKER}</title>
  <enabled>true</enabled>
  <tags><tag>a</tag><tag>b</tag></tags>
  <owner name="Tom"><email>tom@example.com</email></owner>
</config>
""",
    )

    wb = openpyxl.Workbook()
    ws = wb.active
    ws.title = "People"
    for r in ROWS:
        ws.append(r)
    ws["D2"] = 9.99
    ws2 = wb.create_sheet("Second")
    ws2.append(["only", "sheet two"])
    wb.save(out("data.xlsx"))

    tmp = tempfile.mkdtemp()
    try:
        for fmt, ext in [("ods", "ods"), ("xls:MS Excel 97", "xls")]:
            run(
                "soffice",
                "--headless",
                "--convert-to",
                fmt,
                "--outdir",
                tmp,
                out("data.xlsx"),
            )
            shutil.copy(os.path.join(tmp, "data." + ext), out("data." + ext))
    finally:
        shutil.rmtree(tmp)

    write("data.base64", base64.b64encode(MARKER.encode()).decode() + "\n")


# ── Data edge cases ─────────────────────────────────────
#
# Kept in `data/` so the conversion matrix, which walks this directory, does
# not try to treat them as typical files. `tests/data.rs` reads them.

EDGE = os.path.join(HERE, "data")


def edge(name):
    os.makedirs(EDGE, exist_ok=True)
    return os.path.join(EDGE, name)


def through_soffice(source, fmt, ext):
    tmp = tempfile.mkdtemp()
    try:
        run("soffice", "--headless", "--convert-to", fmt, "--outdir", tmp, source)
        stem = os.path.splitext(os.path.basename(source))[0]
        shutil.copy(os.path.join(tmp, stem + "." + ext), edge(f"{stem}.{ext}"))
    finally:
        shutil.rmtree(tmp)


def hide_every_sheet(path):
    """openpyxl refuses to save a workbook with no visible sheet."""
    import zipfile

    with zipfile.ZipFile(path) as zin:
        members = [(i, zin.read(i.filename)) for i in zin.infolist()]
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as zout:
        for info, body in members:
            if info.filename == "xl/workbook.xml":
                body = body.replace(b'state="visible" r:id', b'state="hidden" r:id')
            zout.writestr(info, body)


def write_ods(path, sheets):
    """A bare-bones ODS, for sheet names that no spreadsheet program would
    let a person type."""
    import zipfile
    from xml.sax.saxutils import quoteattr

    tables = "".join(
        f"<table:table table:name={quoteattr(name)}>"
        + "".join(
            "<table:table-row>"
            + "".join(
                f'<table:table-cell office:value-type="string"><text:p>{cell}</text:p></table:table-cell>'
                for cell in row
            )
            + "</table:table-row>"
            for row in rows
        )
        + "</table:table>"
        for name, rows in sheets
    )
    content = (
        '<?xml version="1.0" encoding="UTF-8"?>'
        '<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
        'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" '
        'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2">'
        f"<office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body>"
        "</office:document-content>"
    )
    manifest = (
        '<?xml version="1.0" encoding="UTF-8"?>'
        '<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2">'
        '<manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/>'
        '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>'
        "</manifest:manifest>"
    )
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(
            "mimetype",
            "application/vnd.oasis.opendocument.spreadsheet",
            zipfile.ZIP_STORED,
        )
        z.writestr("META-INF/manifest.xml", manifest, zipfile.ZIP_DEFLATED)
        z.writestr("content.xml", content, zipfile.ZIP_DEFLATED)


def data_edge():

    from openpyxl.workbook.workbook import Workbook

    # The first sheet sorts after the second, which XLS and ODS readers once
    # turned upside down.
    wb = Workbook()
    first = wb.active
    first.title = "Sales"
    first.append(["item", "qty"])
    first.append(["real data", 1])
    second = wb.create_sheet("Archive")
    second.append(["old archive"])
    wb.save(edge("order.xlsx"))
    through_soffice(edge("order.xlsx"), "ods", "ods")
    through_soffice(edge("order.xlsx"), "xls:MS Excel 97", "xls")

    wb = Workbook()
    wb.active.title = "Visible"
    wb.active.append(["shown"])
    wb.active.append([1])
    rates = wb.create_sheet("Rates")
    rates.append(["SECRET"])
    rates.sheet_state = "hidden"
    internal = wb.create_sheet("Internal")
    internal.append(["ALSO SECRET"])
    internal.sheet_state = "veryHidden"
    wb.save(edge("hidden.xlsx"))

    write_ods(
        edge("names.ods"),
        [
            ("Q1/Q2: [plan]?", [["one"]]),
            ("A very long sheet name that goes past thirty one characters", [["two"]]),
            ("A very long sheet name that goes past thirty one more", [["three"]]),
            ("Data", [["four"]]),
            ("DATA", [["five"]]),
            ("'quoted'", [["six"]]),
        ],
    )

    wb = Workbook()
    wb.active.title = "Readme"
    wb.create_sheet("Notes")
    data = wb.create_sheet("Data")
    data.append(["a", "b"])
    data.append([1, 2])
    wb.save(edge("empty-first.xlsx"))

    wb = Workbook()
    wb.active.title = "Only"
    wb.active.append(["lonely"])
    wb.create_sheet("Other").append(["x"])
    wb.save(edge("all-hidden.xlsx"))
    hide_every_sheet(edge("all-hidden.xlsx"))

    wb = Workbook()
    wb.epoch = openpyxl.utils.datetime.CALENDAR_MAC_1904
    wb.active.append(["when"])
    wb.active.append([datetime.date(2024, 2, 29)])
    wb.save(edge("d1904.xlsx"))

    wb = Workbook()
    ws = wb.active
    ws.append(["kind", "value"])
    ws.append(["date", datetime.date(2024, 2, 29)])
    ws.append(
        [
            "almost midnight",
            datetime.datetime.fromisoformat("2024-12-31T23:59:59.600000"),
        ]
    )
    ws.append(
        ["rounds up", datetime.datetime.fromisoformat("2024-12-31T23:59:59.999600")]
    )
    ws.append(["millis", datetime.datetime.fromisoformat("2024-03-01T01:02:03.456000")])
    ws.append(["datetime", datetime.datetime.fromisoformat("2024-03-01T12:30:00")])
    ws.append(["time", datetime.time(8, 15, 30)])
    ws.append(["first day", datetime.date(1900, 1, 1)])
    ws.append(["duration", datetime.timedelta(hours=36, minutes=5, seconds=7)])
    ws["B9"].number_format = "[h]:mm:ss"
    wb.save(edge("dates.xlsx"))

    wb = Workbook()
    ws = wb.active
    ws.append(["what", "result"])
    for label, value in [
        ("div", "#DIV/0!"),
        ("na", "#N/A"),
        ("name", "#NAME?"),
        ("null", "#NULL!"),
        ("num", "#NUM!"),
        ("ref", "#REF!"),
        ("value", "#VALUE!"),
    ]:
        ws.append([label, value])
        ws.cell(ws.max_row, 2).data_type = "e"
    wb.save(edge("errors.xlsx"))

    wb = Workbook()
    ws = wb.active
    ws.append(["title", None, "note"])
    ws.append(["merged across two", None, "x"])
    ws.merge_cells("A2:B2")
    wb.save(edge("merged.xlsx"))

    wb = Workbook()
    ws = wb.active
    ws.append(["qty", "price", "total"])
    ws.append([2, 3, "=A2*B2"])
    ws.append([4, 5, "=A3*B3"])
    wb.save(edge("formulas.xlsx"))

    # The same workbook after a spreadsheet program has saved the results.
    shutil.copy(edge("formulas.xlsx"), edge("formulas-source.xlsx"))
    saved = tempfile.mkdtemp()
    try:
        run(
            "soffice",
            "--headless",
            "--convert-to",
            "xlsx:Calc MS Excel 2007 XML",
            "--outdir",
            saved,
            edge("formulas-source.xlsx"),
        )
        shutil.copy(
            os.path.join(saved, "formulas-source.xlsx"), edge("formulas-saved.xlsx")
        )
    finally:
        shutil.rmtree(saved)
        os.remove(edge("formulas-source.xlsx"))


# ── Documents with the awkward parts ─────────────────────
#
# These go in a subfolder so the every-conversion matrix, which reads the
# files next to this script, does not run them. `tests/docs.rs` does.

DOCS = os.path.join(HERE, "docs")


def docs_path(name):
    return os.path.join(DOCS, name)


def checker_png():
    def chunk(kind, data):
        crc = zlib.crc32(kind + data)
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", crc)

    rows = b""
    for y in range(100):
        row = b"\0"
        for x in range(160):
            row += bytes((220, 40, 40) if (x // 20 + y // 20) % 2 else (40, 60, 200))
        rows += row
    header = struct.pack(">IIBBBBB", 160, 100, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )


RICH_FODT = """<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.2" office:mimetype="application/vnd.oasis.opendocument.text">
<office:styles>
<style:style style:name="Standard" style:family="paragraph"/>
<style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:parent-style-name="Standard" style:default-outline-level="1"><style:text-properties fo:font-size="20pt" fo:font-weight="bold"/></style:style>
<style:style style:name="Heading_20_2" style:display-name="Heading 2" style:family="paragraph" style:parent-style-name="Standard" style:default-outline-level="2"><style:text-properties fo:font-size="16pt" fo:font-weight="bold"/></style:style>
</office:styles>
<office:automatic-styles>
<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin="2cm"/><style:header-style/><style:footer-style/></style:page-layout>
<style:style style:name="B" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
<style:style style:name="I" style:family="text"><style:text-properties fo:font-style="italic"/></style:style>
<style:style style:name="S" style:family="text"><style:text-properties style:text-line-through-style="solid"/></style:style>
<style:style style:name="U" style:family="text"><style:text-properties style:text-underline-style="solid"/></style:style>
<style:style style:name="Sup" style:family="text"><style:text-properties style:text-position="super 58%"/></style:style>
<style:style style:name="Sub" style:family="text"><style:text-properties style:text-position="sub 58%"/></style:style>
<style:style style:name="Red" style:family="text"><style:text-properties fo:color="#ff0000"/></style:style>
<style:style style:name="Ctr" style:family="paragraph"><style:paragraph-properties fo:text-align="center"/></style:style>
<style:style style:name="RTL" style:family="paragraph"><style:paragraph-properties fo:text-align="end" style:writing-mode="rl-tb"/></style:style>
<style:style style:name="PB" style:family="paragraph"><style:paragraph-properties fo:break-before="page"/></style:style>
<text:list-style style:name="LB"><text:list-level-style-bullet text:level="1" text:bullet-char="•"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:margin-left="1.2cm" fo:text-indent="-0.6cm"/></style:list-level-properties></text:list-level-style-bullet><text:list-level-style-bullet text:level="2" text:bullet-char="◦"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:margin-left="2.2cm" fo:text-indent="-0.6cm"/></style:list-level-properties></text:list-level-style-bullet><text:list-level-style-number text:level="3" style:num-format="1" style:num-suffix="."><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:margin-left="3.2cm" fo:text-indent="-0.6cm"/></style:list-level-properties></text:list-level-style-number></text:list-style>
<text:list-style style:name="LN"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="." text:start-value="5"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:margin-left="1.2cm" fo:text-indent="-0.6cm"/></style:list-level-properties></text:list-level-style-number></text:list-style>
</office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"><style:header><text:p>HEADERTEXT Annual report</text:p></style:header><style:footer><text:p>FOOTERTEXT page <text:page-number>1</text:page-number></text:p></style:footer></style:master-page></office:master-styles>
<office:body><office:text>
<text:h text:style-name="Heading_20_1" text:outline-level="1">Annual report 2026</text:h>
<text:p>Plain, <text:span text:style-name="B">bold</text:span>, <text:span text:style-name="I">italic</text:span>, <text:span text:style-name="S">struck</text:span>, <text:span text:style-name="U">underlined</text:span>, <text:span text:style-name="Red">red</text:span>, H<text:span text:style-name="Sub">2</text:span>O, E=mc<text:span text:style-name="Sup">2</text:span>. A <text:a xlink:type="simple" xlink:href="https://example.com/a?b=1&amp;c=2">web link</text:a>.</text:p>
<text:p>Footnoted claim<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>FOOTNOTEBODY source is Smith 2024.</text:p></text:note-body></text:note> continues here.</text:p>
<text:p text:style-name="Ctr">Centred line</text:p>
<text:p>Image below:</text:p>
<text:p><draw:frame draw:name="Pic" text:anchor-type="as-char" svg:width="4cm" svg:height="2.5cm"><draw:image><office:binary-data>@@B64@@</office:binary-data></draw:image><svg:title>Checker picture</svg:title></draw:frame></text:p>
<text:h text:style-name="Heading_20_2" text:outline-level="2">Lists</text:h>
<text:list text:style-name="LB"><text:list-item><text:p>Fruit</text:p><text:list><text:list-item><text:p>Apple</text:p><text:list><text:list-item><text:p>Cox</text:p></text:list-item><text:list-item><text:p>Gala</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>Pear</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>Veg</text:p></text:list-item></text:list>
<text:list text:style-name="LN"><text:list-item><text:p>Item five</text:p></text:list-item><text:list-item><text:p>Item six</text:p></text:list-item></text:list>
<text:p>Interruption between list parts.</text:p>
<text:list text:style-name="LN" text:continue-numbering="true"><text:list-item><text:p>Item seven</text:p></text:list-item></text:list>
<text:h text:style-name="Heading_20_2" text:outline-level="2">Merged table</text:h>
<table:table table:name="T"><table:table-column table:number-columns-repeated="3"/><table:table-row><table:table-cell table:number-columns-spanned="2" office:value-type="string"><text:p>Wide heading</text:p></table:table-cell><table:covered-table-cell/><table:table-cell office:value-type="string"><text:p>Total</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell table:number-rows-spanned="2" office:value-type="string"><text:p>Tall</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>b2</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>c2</text:p></table:table-cell></table:table-row><table:table-row><table:covered-table-cell/><table:table-cell office:value-type="string"><text:p>b3</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>c3</text:p></table:table-cell></table:table-row></table:table>
<text:h text:style-name="Heading_20_2" text:outline-level="2">Languages</text:h>
<text:p>Polski: Zażółć gęślą jaźń. Čeština: příliš žluťoučký kůň. Türkçe: İstanbul ığ. Tiếng Việt: Nguyễn Đức.</text:p>
<text:p>Русский: Привет, мир. Ελληνικά: Καλημέρα κόσμε.</text:p>
<text:p>中文：你好，世界。日本語：こんにちは。한국어: 안녕하세요.</text:p>
<text:p text:style-name="RTL">العربية: مرحبا بالعالم 123</text:p>
<text:p text:style-name="RTL">עברית: שלום עולם</text:p>
<text:p>Emoji: 😀 🚀 👨‍👩‍👧 done. Maths: ∑ ≤ ≠ √ ∞ → α.</text:p>
<text:p text:style-name="PB">After page break.</text:p>
</office:text></office:body></office:document>"""


def word_docx():
    import zipfile

    ns = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"'
    t = lambda s, p="": (
        f'<w:r>{"<w:rPr>" + p + "</w:rPr>" if p else ""}<w:t xml:space="preserve">{s}</w:t></w:r>'
    )
    p = lambda c, pp="": f"<w:p>{'<w:pPr>' + pp + '</w:pPr>' if pp else ''}{c}</w:p>"
    li = lambda s, l, n: p(
        t(s),
        f'<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="{l}"/><w:numId w:val="{n}"/></w:numPr>',
    )
    tc = lambda c, pr="": f"<w:tc><w:tcPr>{pr}</w:tcPr>{c}</w:tc>"
    body = "".join(
        [
            p(t("Word features"), '<w:pStyle w:val="Title"/>'),
            p(t("Styled heading by basedOn"), '<w:pStyle w:val="MyHead"/>'),
            p(
                t("H")
                + t("2", '<w:vertAlign w:val="subscript"/>')
                + t("O E=mc")
                + t("2", '<w:vertAlign w:val="superscript"/>')
                + t(" caps", "<w:caps/>")
                + t(" HIDDENTEXT", "<w:vanish/>")
                + t(" normal.")
            ),
            p(
                t("Footnote here")
                + '<w:r><w:footnoteReference w:id="2"/></w:r>'
                + t(" and endnote")
                + '<w:r><w:endnoteReference w:id="2"/></w:r>'
                + t(".")
            ),
            p(
                '<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK "https://field.example.com" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>'
                + t("Field link")
                + '<w:r><w:fldChar w:fldCharType="end"/></w:r>'
            ),
            p(
                t("Tracked: ")
                + '<w:del w:id="1" w:author="x"><w:r><w:delText>DELETED</w:delText></w:r></w:del><w:ins w:id="2" w:author="x">'
                + t("inserted")
                + '</w:ins><w:moveTo w:id="3" w:author="x">'
                + t(" MOVEDTO text")
                + "</w:moveTo>"
            ),
            p(
                t("Symbol: ")
                + '<w:r><w:sym w:font="Symbol" w:char="F061"/></w:r>'
                + t(" co")
                + "<w:r><w:softHyphen/></w:r>"
                + t("operate")
            ),
            p(t("Math: ") + "<m:oMath><m:r><m:t>a+b=c</m:t></m:r></m:oMath>"),
            p(
                '<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:txbx><w:txbxContent>'
                + p(t("TEXTBOX words"))
                + "</w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:textbox><w:txbxContent>"
                + p(t("TEXTBOX words"))
                + "</w:txbxContent></v:textbox></w:pict></mc:Fallback></mc:AlternateContent></w:r>"
                + t("Para with text box")
            ),
            p(
                '<w:r><w:drawing><wp:inline><wp:extent cx="1524000" cy="952500"/><wp:docPr id="1" name="P" descr="Checker alt"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="P"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId5"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1524000" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>'
            ),
            li("One", 0, 1),
            li("One a", 1, 1),
            li("One a i", 2, 1),
            li("Two", 0, 1),
            p(t("Paragraph interrupting the list.")),
            li("Three (continues numbering)", 0, 1),
            p(t("Style-numbered item A"), '<w:pStyle w:val="ListNumber"/>'),
            p(t("Style-numbered item B"), '<w:pStyle w:val="ListNumber"/>'),
            p(t("Style bullet item"), '<w:pStyle w:val="ListBullet"/>'),
            p(t("Next heading section"), '<w:pStyle w:val="Heading1"/>'),
            "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/><w:gridCol/><w:gridCol/></w:tblGrid>"
            "<w:tr>"
            + tc(p(t("Wide")), '<w:gridSpan w:val="2"/>')
            + tc(p(t("Total")))
            + "</w:tr>"
            "<w:tr>"
            + tc(p(t("Tall")), '<w:vMerge w:val="restart"/>')
            + tc(p(t("b2")))
            + tc(li("cell bullet", 0, 2) + li("cell bullet2", 0, 2))
            + "</w:tr>"
            "<w:tr>"
            + tc(p(""), "<w:vMerge/>")
            + tc(p(t("b3")))
            + tc(
                "<w:tbl><w:tblPr/><w:tr>"
                + tc(p(t("NESTEDTABLE cell")))
                + "</w:tr></w:tbl>"
                + p("")
            )
            + "</w:tr></w:tbl>",
            p(
                t("Right to left: ") + t("مرحبا بالعالم", "<w:rtl/>"),
                '<w:bidi/><w:jc w:val="right"/>',
            ),
            p(t("Centred"), '<w:jc w:val="center"/>'),
            p(t("Whole paragraph from bold style"), '<w:pStyle w:val="BoldPara"/>'),
            p(
                t("Tab")
                + "<w:r><w:tab/></w:r>"
                + t("separated")
                + "<w:r><w:tab/></w:r>"
                + t("values")
            ),
            p('<w:r><w:br w:type="page"/></w:r>'),
            p(t("After page break")),
            '<w:sectPr><w:headerReference w:type="default" r:id="rId6"/></w:sectPr>',
        ]
    )
    styles = f"""<?xml version="1.0"?><w:styles {ns}><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
    <w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/></w:style>
    <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>
    <w:style w:type="paragraph" w:styleId="MyHead"><w:name w:val="My Head"/><w:basedOn w:val="Heading1"/></w:style>
    <w:style w:type="paragraph" w:styleId="BoldPara"><w:name w:val="Bold Para"/><w:basedOn w:val="Normal"/><w:rPr><w:b/></w:rPr></w:style>
    <w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/></w:style>
    <w:style w:type="paragraph" w:styleId="ListNumber"><w:name w:val="List Number"/><w:pPr><w:numPr><w:numId w:val="3"/></w:numPr></w:pPr></w:style>
    <w:style w:type="paragraph" w:styleId="ListBullet"><w:name w:val="List Bullet"/><w:pPr><w:numPr><w:numId w:val="2"/></w:numPr></w:pPr></w:style></w:styles>"""
    lv = lambda i, f, x: (
        f'<w:lvl w:ilvl="{i}"><w:start w:val="1"/><w:numFmt w:val="{f}"/><w:lvlText w:val="{x}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{720 * (i + 1)}" w:hanging="360"/></w:pPr></w:lvl>'
    )
    num = (
        f'<?xml version="1.0"?><w:numbering {ns}><w:abstractNum w:abstractNumId="0">'
        + lv(0, "decimal", "%1.")
        + lv(1, "lowerLetter", "%2)")
        + lv(2, "lowerRoman", "%3.")
        + '</w:abstractNum><w:abstractNum w:abstractNumId="1">'
        + lv(0, "bullet", "•")
        + '</w:abstractNum><w:abstractNum w:abstractNumId="2">'
        + lv(0, "decimal", "%1.")
        + "</w:abstractNum>"
        + "".join(
            f'<w:num w:numId="{i + 1}"><w:abstractNumId w:val="{i}"/></w:num>'
            for i in range(3)
        )
        + "</w:numbering>"
    )
    O = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
    rels = lambda l: (
        '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        + "".join(
            f'<Relationship Id="{i}" Type="{O}{k}" Target="{g}"/>' for i, k, g in l
        )
        + "</Relationships>"
    )
    M = "application/vnd.openxmlformats-officedocument.wordprocessingml."
    ct = (
        '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>'
        + "".join(
            f'<Override PartName="/word/{f}.xml" ContentType="{M}{k}+xml"/>'
            for f, k in [
                ("document", "document.main"),
                ("styles", "styles"),
                ("numbering", "numbering"),
                ("footnotes", "footnotes"),
                ("endnotes", "endnotes"),
                ("header1", "header"),
            ]
        )
        + "</Types>"
    )
    note = lambda T, x, s: (
        f'<?xml version="1.0"?><w:{T}s {ns}><w:{T} w:type="separator" w:id="0"><w:p/></w:{T}><w:{T} w:id="2">{p(t(s))}</w:{T}></w:{T}s>'
    )
    with zipfile.ZipFile(docs_path("word.docx"), "w", zipfile.ZIP_DEFLATED) as z:
        W = lambda n, s: z.writestr(n, s)
        W("[Content_Types].xml", ct)
        W("_rels/.rels", rels([("rId1", "officeDocument", "word/document.xml")]))
        W(
            "word/_rels/document.xml.rels",
            rels(
                [
                    ("rId1", "styles", "styles.xml"),
                    ("rId2", "numbering", "numbering.xml"),
                    ("rId3", "footnotes", "footnotes.xml"),
                    ("rId4", "endnotes", "endnotes.xml"),
                    ("rId5", "image", "media/i.png"),
                    ("rId6", "header", "header1.xml"),
                ]
            ),
        )
        W(
            "word/document.xml",
            f'<?xml version="1.0"?><w:document {ns}><w:body>{body}</w:body></w:document>',
        )
        W("word/styles.xml", styles)
        W("word/numbering.xml", num)
        W("word/footnotes.xml", note("footnote", "", "FOOTNOTEBODY text"))
        W("word/endnotes.xml", note("endnote", "", "ENDNOTEBODY text"))
        W(
            "word/header1.xml",
            f'<?xml version="1.0"?><w:hdr {ns}>{p(t("HEADERTEXT"))}</w:hdr>',
        )
        z.write(docs_path("pic.png"), "word/media/i.png")


# Backslashes and braces are RTF's own; the bytes below are written out as the
# word processors write them.
HAND_RTF = rb"""{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Calibri;}{\f1 Courier New;}}{\colortbl;\red255\green0\blue0;}
{\header\pard HEADERTEXT\par}
{\info{\title INFOTITLE}{\author Someone}}
\pard\sa200\fs22 Caf\'e9 \'93quoted\'94 \'80 5 \u268?\u243? \u20320?\u22909? \u-10179?\u-8704? end\par
\pard {\b bold} {\i ital} {\ul under} {\strike gone} H{\sub 2}O \emdash  dash \rquote  \bullet  \~nbsp\par
\pard {\field{\*\fldinst{HYPERLINK "https://example.com"}}{\fldrslt{link text}}}\par
{\pard\pntext\f0 1.\tab}\pard\ls1 First\par
{\listtext\f1 \'b7\tab}\pard\ls1\ilvl0 Bullet item\par
\trowd\cellx2000\cellx4000\intbl A1\cell B1\cell\row
\trowd\cellx2000\cellx4000\intbl A2\cell B2\cell\row
\pard line one\line line two\tab tabbed\par
Note{\footnote\pard FOOTNOTEBODY\par} after\par
{\pict\pngblip\picw10\pich10 89504e470d0a1a0a}\par
\pard\qr\rtlpar \u1605?\u1585?\u1581?\u1576?\u1575?\par
}"""

SIMPLE_RTF = (
    rb"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}\f0\fs22 First paragraph.\par Second \u8364? euro.\par"
    + b"\n"
    + rb"Third {\b bold} word.\par}"
)

# TextEdit ends each paragraph with a backslash and a newline instead of \par.
MAC_RTF = (
    b"{\\rtf1\\ansi\\ansicpg1252\\cocoartf2761\n"
    b"{\\fonttbl\\f0\\fswiss\\fcharset0 Helvetica;}\n"
    b"{\\colortbl;\\red255\\green255\\blue255;}\n"
    b"\\pard\\tx566\\pardirnatural\n"
    b"\\f0\\fs24 \\cf0 Mac line one\\\n"
    b"Mac line two with caf\\'e9 au lait\\\n"
    b"}"
)

WORDPAD_RTF = (
    b"{\\rtf1\\ansi\\ansicpg1252\\deff0\\nouicompat{\\fonttbl{\\f0\\fnil\\fcharset0 Calibri;}}\r\n"
    b"{\\*\\generator Riched20 10.0.19041}\\viewkind4\\uc1 \r\n"
    b"\\pard\\sa200\\sl276\\slmult1\\f0\\fs22\\lang9 WordPad line one\\par\r\n"
    b"Line two caf\\'e9 \\ldblquote quoted\\rdblquote  it\\rquote s\\par\r\n"
    b"}"
)


def shift_jis_rtf():
    escaped = b"".join(b"\\'%02x" % b for b in "日本語".encode("shift_jis"))
    return (
        b"{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl{\\f0\\fcharset0 Arial;}{\\f1\\fcharset128 MS Mincho;}}"
        b"\\f0 Plain \\f1 " + escaped + b"\\f0  end\\par}"
    )


def docs():
    os.makedirs(DOCS, exist_ok=True)
    png = checker_png()
    with open(docs_path("pic.png"), "wb") as f:
        f.write(png)
    b64 = base64.b64encode(png).decode()
    with open(docs_path("rich.fodt"), "w", encoding="utf-8") as f:
        f.write(RICH_FODT.replace("@@B64@@", b64))
    word_docx()
    for name, data in [
        ("hand.rtf", HAND_RTF),
        ("simple.rtf", SIMPLE_RTF),
        ("mac.rtf", MAC_RTF),
        ("wordpad.rtf", WORDPAD_RTF),
        ("shiftjis.rtf", shift_jis_rtf()),
    ]:
        with open(docs_path(name), "wb") as f:
            f.write(data)

    tmp = tempfile.mkdtemp()
    try:
        for fmt, ext in [
            ("odt", "odt"),
            ("docx:MS Word 2007 XML", "docx"),
            ("rtf:Rich Text Format", "rtf"),
        ]:
            run(
                "soffice", "--headless", "--convert-to", fmt,
                "--outdir", tmp, docs_path("rich.fodt"),
            )  # fmt: skip
            shutil.copy(os.path.join(tmp, "rich." + ext), docs_path("lo." + ext))
        hebrew = os.path.join(tmp, "hebrew.html")
        with open(hebrew, "w", encoding="utf-8") as f:
            f.write('<html dir="rtl"><meta charset="utf-8"><p>שלום עולם</p></html>')
        run(
            "soffice", "--headless", "--convert-to", "pdf:writer_web_pdf_Export",
            "--outdir", DOCS, hebrew,
        )  # fmt: skip
    finally:
        shutil.rmtree(tmp)


def soffice_to(source, fmt, target):
    """LibreOffice's copy of a file, saved as `target`."""
    tmp = tempfile.mkdtemp()
    try:
        run("soffice", "--headless", "--convert-to", fmt, "--outdir", tmp, source)
        stem = os.path.splitext(os.path.basename(source))[0]
        ext = os.path.splitext(target)[1]
        shutil.copy(os.path.join(tmp, stem + ext), target)
    finally:
        shutil.rmtree(tmp)


def data_workbooks():
    """Workbooks that keep dates, formats, merges and formulas, in the three
    spreadsheet formats. The XLSX is saved by LibreOffice so that its formulas
    carry results; the XLS and ODS are LibreOffice's copies of it."""

    from openpyxl.workbook.workbook import Workbook

    scratch = tempfile.mkdtemp()
    try:
        wb = Workbook()
        ws = wb.active
        ws.title = "Types"
        ws.append(["kind", "value"])
        rows = [
            ("date", datetime.date(2024, 2, 29), "yyyy-mm-dd"),
            ("datetime", SPREADSHEET_NOON, "yyyy-mm-dd hh:mm:ss"),
            (
                "millis",
                datetime.datetime.fromisoformat("2024-03-01T01:02:03.456000"),
                "yyyy-mm-dd hh:mm:ss.000",
            ),
            ("time", datetime.time(8, 15, 30), "hh:mm:ss"),
            (
                "duration",
                datetime.timedelta(hours=36, minutes=5, seconds=7),
                "[h]:mm:ss",
            ),
            ("a whole day", datetime.timedelta(hours=24), "[h]:mm:ss"),
            ("percent", 0.125, "0.0%"),
            ("padded", 420, "00000"),
            ("money", 1234.5, "#,##0.00"),
            ("science", 12345.678, "0.00E+00"),
            ("long id", 123456789012345678, "General"),
            ("yes", True, "General"),
            ("code", "007", "General"),
        ]
        for kind, value, code in rows:
            ws.append([kind, value])
            ws.cell(ws.max_row, 2).number_format = code
        ws.column_dimensions["A"].width = 24
        calc = wb.create_sheet("Calc")
        calc.append(["qty", "price", "total"])
        calc.append([2, 3.5, "=A2*B2"])
        calc.append([4, 5.25, "=A3*B3"])
        calc.append(["merged across two", None, None])
        calc.merge_cells("A4:B4")
        for r in (2, 3):
            calc.cell(r, 3).number_format = "0.00"
        calc.column_dimensions["A"].width = 30
        wb.create_sheet("Hidden").append(["SECRET"])
        wb["Hidden"].sheet_state = "hidden"
        source = os.path.join(scratch, "typed.xlsx")
        wb.save(source)
        soffice_to(source, "xlsx:Calc MS Excel 2007 XML", edge("typed.xlsx"))
        # Converting a copy keeps LibreOffice from reading its own output name.
        saved = os.path.join(scratch, "saved", "typed.xlsx")
        os.makedirs(os.path.dirname(saved))
        shutil.copy(edge("typed.xlsx"), saved)
        soffice_to(saved, "xls:MS Excel 97", edge("typed.xls"))
        soffice_to(saved, "ods", edge("typed.ods"))

        wb = Workbook()
        wb.epoch = openpyxl.utils.datetime.CALENDAR_MAC_1904
        ws = wb.active
        ws.append(["kind", "value"])
        ws.append(["date", datetime.date(2024, 2, 29)])
        ws.append(["datetime", SPREADSHEET_NOON.replace(second=15)])
        ws.append(["time", datetime.time(8, 15, 30)])
        ws.append(["duration", datetime.timedelta(hours=36, minutes=5, seconds=7)])
        for r, code in (
            (2, "yyyy-mm-dd"),
            (3, "yyyy-mm-dd hh:mm:ss"),
            (4, "hh:mm:ss"),
            (5, "[h]:mm:ss"),
        ):
            ws.cell(r, 2).number_format = code
        wb.save(edge("typed1904.xlsx"))
        soffice_to(edge("typed1904.xlsx"), "xls:MS Excel 97", edge("typed1904.xls"))

        # Identifiers longer than a double holds, stored as numbers and as text.
        wb = Workbook()
        ws = wb.active
        ws.append(["user", "tweet_id", "as text"])
        ws.append(["ann", 1234567890123456789, "1234567890123456789"])
        ws.append(["bob", 123456789012345678, "123456789012345678"])
        wb.save(edge("ids.xlsx"))

        # Dressed up: what the converter does not carry over.
        from openpyxl.styles import Border, Font, PatternFill, Side

        wb = Workbook()
        ws = wb.active
        ws.append(["head", "figure"])
        ws.append(["x", 1.5])
        ws["A1"].font = Font(bold=True, color="FF0000")
        ws["A1"].fill = PatternFill("solid", fgColor="FFFF00")
        ws["B2"].border = Border(left=Side(style="thin"))
        wb.save(edge("styled.xlsx"))
        soffice_to(edge("styled.xlsx"), "ods", edge("styled.ods"))
        soffice_to(edge("styled.xlsx"), "xls:MS Excel 97", edge("styled.xls"))

        # Errors and truth values, as LibreOffice writes them in its own formats.
        wb = Workbook()
        ws = wb.active
        ws.append(["what", "result"])
        for label, formula in [
            ("div", "=1/0"),
            ("na", "=NA()"),
            ("value", '="a"+1'),
            ("yes", "=TRUE()"),
            ("no", "=1>2"),
        ]:
            ws.append([label, formula])
        wb.save(os.path.join(scratch, "calc.xlsx"))
        for ext, fmt in (("ods", "ods"), ("xls", "xls:MS Excel 97")):
            soffice_to(os.path.join(scratch, "calc.xlsx"), fmt, edge(f"calc.{ext}"))
    finally:
        shutil.rmtree(scratch)


if __name__ == "__main__":
    if sys.argv[1:] == ["data-edge"]:
        data_edge()
    elif sys.argv[1:] == ["data-workbooks"]:
        data_workbooks()
    elif sys.argv[1:] == ["docs"]:
        docs()
    elif sys.argv[1:] == ["images-edge"]:
        images_edge()
    elif sys.argv[1:] == ["pictures"]:
        pictures()
    elif sys.argv[1:] == ["audio-edge"]:
        audio_edge()
    else:
        images()
        audio()
        documents()
        data()
        data_edge()
        data_workbooks()
        docs()
        images_edge()
        pictures()
        audio_edge()
    print("fixtures written to", HERE)
