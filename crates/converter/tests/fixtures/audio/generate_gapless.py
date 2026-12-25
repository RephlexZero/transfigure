#!/usr/bin/env python3
"""Short lossy files with an encoder delay, and what ffmpeg decodes from them,
for the gapless tests in tests/audio.rs. Needs ffmpeg; writes next to itself.

The sound is 0.3 s at 8 kHz: silence, then a 440 Hz tone from 0.1 s on, so
that a shifted start shows in every sample. Each `gapless*` file has a
`.wav` beside it, which is what ffmpeg makes of it.
"""

import os
import struct
import subprocess
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
SOUND = [
    "-f", "lavfi", "-i",
    "aevalsrc='if(gte(t,0.1),0.5*sin(2*PI*440*t),0)':s=8000:d=0.3",
]  # fmt: skip


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *args], check=True)


def out(name):
    return os.path.join(HERE, name)


def atom(kind, payload):
    return struct.pack(">I", 8 + len(payload)) + kind + payload


def main():
    for name, codec in {
        "gapless.m4a": ["-c:a", "aac", "-b:a", "24k"],
        "gapless8k.mp3": ["-c:a", "libmp3lame", "-b:a", "16k"],
        "gapless.ogg": ["-c:a", "libvorbis", "-q:a", "0"],
    }.items():
        ffmpeg(*SOUND, *codec, out(name))

    # An M4A with the delay in iTunSMPB and no edit list, as older iTunes made
    # them. 1024 frames come first, the sound is 2400 long, and the encoder
    # kept going to a whole number of 1024-frame blocks (3 of them: 3072).
    ffmpeg(*SOUND, "-c:a", "aac", "-b:a", "24k", "-use_editlist", "0",
           "-map_metadata", "-1", "-fflags", "+bitexact", out("gapless_smpb.m4a"))  # fmt: skip
    smpb = " 00000000 00000400 00000000 0000000000000960 " + "00000000 " * 8
    item = atom(
        b"----",
        atom(b"mean", b"\0\0\0\0com.apple.iTunes")
        + atom(b"name", b"\0\0\0\0iTunSMPB")
        + atom(b"data", struct.pack(">II", 1, 0) + smpb.encode()),
    )
    meta = atom(
        b"meta",
        b"\0\0\0\0"
        + atom(b"hdlr", b"\0" * 8 + b"mdir" + b"\0" * 13)
        + atom(b"ilst", item),
    )
    data = bytearray(Path(out("gapless_smpb.m4a")).read_bytes())
    at = bytes(data).index(b"moov") - 4
    size = struct.unpack(">I", data[at : at + 4])[0]
    assert at + size == len(data), "moov is last"
    # ffmpeg leaves an empty udta behind; it goes, and ours takes its place.
    old = bytes(data).index(b"udta") - 4
    old_size = struct.unpack(">I", data[old : old + 4])[0]
    assert old + old_size == len(data), "udta is last"
    del data[old:]
    udta = atom(b"udta", meta)
    data[at : at + 4] = struct.pack(">I", size - old_size + len(udta))
    Path(out("gapless_smpb.m4a")).write_bytes(bytes(data) + udta)

    for name in ["gapless.m4a", "gapless8k.mp3", "gapless.ogg"]:
        ffmpeg("-i", out(name), "-c:a", "pcm_s16le", out(name + ".wav"))


if __name__ == "__main__":
    main()
