#!/usr/bin/env python3
"""Small tagged sound files for tests/audio.rs, made by ffmpeg.

Every file says the same: title "Tëst Söng", artist "Ärtist 歌", album, album
artist, track 3/12, disc 1/2, date 2021, genre, composer and comment, with a
48x48 JPEG cover where the container can hold one. Usage: generate_tags.py
(run from anywhere; it needs ffmpeg and writes next to itself).
"""

import base64
import os
import shutil
import struct
import subprocess
import tempfile
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
TAGS = {
    "title": "Tëst Söng",
    "artist": "Ärtist 歌",
    "album": "Älbum",
    "album_artist": "Album Ärtist",
    "track": "3/12",
    "disc": "1/2",
    "date": "2021",
    "genre": "Jazz",
    "composer": "Cömposer",
    "comment": "A comment",
}


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *args], check=True)


def meta():
    return [x for k, v in TAGS.items() for x in ("-metadata", f"{k}={v}")]


def out(name):
    return os.path.join(HERE, name)


def main():
    tmp = tempfile.mkdtemp()
    cover = os.path.join(tmp, "cover.jpg")
    ffmpeg("-f", "lavfi", "-i", "color=c=0x2060c0:s=48x48", "-frames:v", "1", cover)
    sine = ["-f", "lavfi", "-i", "sine=f=440:d=0.3:r=16000"]
    pic = [*sine, "-i", cover, "-map", "0:a", "-map", "1:v", "-c:v", "copy",
           "-disposition:v", "attached_pic"]  # fmt: skip
    for name, codec in {
        "tags_v24.mp3": ["-c:a", "libmp3lame", "-b:a", "32k", "-id3v2_version", "4"],
        "tags_v23.mp3": ["-c:a", "libmp3lame", "-b:a", "32k", "-id3v2_version", "3"],
        "tags.m4a": ["-c:a", "aac", "-b:a", "32k"],
        "tags_alac.m4a": ["-c:a", "alac"],
        "tags.flac": ["-c:a", "flac"],
        "tags.aiff": ["-c:a", "pcm_s16be", "-write_id3v2", "1"],
    }.items():
        ffmpeg(*pic, *codec, *meta(), out(name))

    # Ogg keeps its cover in a comment, as a base64 FLAC picture block.
    jpeg = Path(cover).read_bytes()
    block = struct.pack(">I", 3)
    for part in (b"image/jpeg", b""):
        block += struct.pack(">I", len(part)) + part
    block += struct.pack(">IIII", 48, 48, 24, 0) + struct.pack(">I", len(jpeg)) + jpeg
    picture = [
        "-metadata",
        "METADATA_BLOCK_PICTURE=" + base64.b64encode(block).decode(),
    ]
    for name, codec in {
        "tags.ogg": ["-c:a", "libvorbis", "-q:a", "0"],
        "tags_opus.ogg": ["-c:a", "libopus", "-b:a", "16k"],
        "tags_flac.ogg": ["-c:a", "flac", "-f", "ogg"],
    }.items():
        ffmpeg(*sine, *codec, *meta(), *picture, out(name))

    # WAV: LIST INFO from ffmpeg, then the ID3v2.4 tag of the MP3 above in an
    # id3 chunk, which is where WAV files keep a cover.
    ffmpeg(*sine, "-c:a", "pcm_s16le", *meta(), out("tags_info.wav"))
    wav = Path(out("tags_info.wav")).read_bytes()
    mp3 = Path(out("tags_v24.mp3")).read_bytes()
    size = 0
    for b in mp3[6:10]:
        size = size << 7 | b
    tag = mp3[: 10 + size]
    chunk = (
        b"id3 " + struct.pack("<I", len(tag)) + tag + (b"\0" if len(tag) % 2 else b"")
    )
    Path(out("tags.wav")).write_bytes(
        wav[:4] + struct.pack("<I", len(wav) - 8 + len(chunk)) + wav[8:] + chunk
    )

    # ID3v1 alone: 30-character fields, the track in the comment's last byte.
    sound = mp3[10 + size :]
    v1 = (
        b"TAG"
        + b"".join(
            text.encode("latin-1")[:n].ljust(n, b"\0")
            for text, n in [
                ("Test Song", 30),
                ("Artist", 30),
                ("Album", 30),
                ("2021", 4),
                ("Note", 28),
            ]
        )
        + b"\0\x03\x08"
    )
    Path(out("tags_v1.mp3")).write_bytes(sound + v1)

    # What must stay behind: private frames and atoms around the same tags.
    def synchsafe(n):
        return bytes([n >> 21 & 127, n >> 14 & 127, n >> 7 & 127, n & 127])

    def frame(kind, payload):
        return kind + synchsafe(len(payload)) + b"\0\0" + payload

    private = frame(b"PRIV", b"buyer@example.com\0secret!!")
    geob = frame(b"GEOB", b"\0application/x-x\0\0\0hidden")
    body = mp3[10 : 10 + size] + private + geob
    Path(out("tags_private.mp3")).write_bytes(
        b"ID3\4\0\0" + synchsafe(len(body)) + body + mp3[10 + size :]
    )

    def atom(kind, payload):
        return struct.pack(">I", 8 + len(payload)) + kind + payload

    def text(kind, value):
        data = atom(b"data", struct.pack(">II", 1, 0) + value.encode())
        return atom(kind, data)

    m4a = Path(out("tags.m4a")).read_bytes()
    at = m4a.index(b"ilst") - 4
    ilst_size = struct.unpack(">I", m4a[at : at + 4])[0]
    extra = (
        text(b"apID", "buyer@example.com")
        + text(b"ownr", "Mr Buyer")
        + text(b"\xa9xyz", "+51.3811-002.3590/")
        + text(b"\xa9too", "Secret Encoder 9")
    )
    grow = len(extra)
    head = bytearray(
        m4a[:at]
        + struct.pack(">I", ilst_size + grow)
        + m4a[at + 4 : at + ilst_size]
        + extra
        + m4a[at + ilst_size :]
    )
    # moov, udta and meta each contain ilst and grow with it.
    for kind in (b"moov", b"udta", b"meta"):
        i = bytes(head).index(kind) - 4
        n = struct.unpack(">I", head[i : i + 4])[0]
        head[i : i + 4] = struct.pack(">I", n + grow)
    Path(out("tags_private.m4a")).write_bytes(bytes(head))
    shutil.copy(cover, out("tags_cover.jpg"))


if __name__ == "__main__":
    main()
