#!/usr/bin/env python3
"""Short Opus files in each of its modes, and what libopus decodes from them,
for tests/audio.rs. Needs ffmpeg built with libopus; writes next to itself.

`opus_*.ogg` is 0.25 s of a few tones and a little noise. `opus_*.ogg.flac`
beside each is what libopus makes of it, with the pre-skip and the end
trimmed as the Ogg pages say.
"""

import os
import subprocess
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
SOUND = [
    "-f", "lavfi", "-i",
    ("aevalsrc='0.3*sin(2*PI*220*t)+0.2*sin(2*PI*1330*t)*(0.6+0.4*sin(2*PI*5*t))"
    "+0.1*sin(2*PI*5200*t)*lt(t,0.1)+0.03*(random(0)-0.5)|"
    "0.25*sin(2*PI*330*t)+0.2*sin(2*PI*2100*t)*(0.6+0.4*sin(2*PI*4*t))+0.03*(random(1)-0.5)'"
    ":s=48000:d=0.25"),
]  # fmt: skip
MONO = ["-af", "pan=mono|c0=c0"]

MODES = {
    # A SILK-only packet has a TOC configuration of 0 to 11, hybrid 12 to 15,
    # CELT-only 16 to 31.
    "opus_celt_stereo.ogg": ["-application", "lowdelay", "-b:a", "96k"],
    "opus_celt_mono.ogg": [*MONO, "-application", "lowdelay", "-b:a", "48k"],
    "opus_silk_mono.ogg": [*MONO, "-application", "voip", "-b:a", "12k", "-cutoff", "8000"],
    "opus_silk_stereo.ogg": ["-application", "voip", "-b:a", "24k", "-cutoff", "8000"],
    "opus_hybrid_mono.ogg": [*MONO, "-application", "voip", "-b:a", "28k", "-cutoff", "12000"],
    "opus_silk_60ms.ogg": [*MONO, "-application", "voip", "-b:a", "12k", "-cutoff", "8000", "-frame_duration", "60"],
    "opus_celt_2_5ms.ogg": [*MONO, "-application", "lowdelay", "-b:a", "64k", "-frame_duration", "2.5"],
    "opus_hybrid_stereo.ogg": ["-application", "voip", "-b:a", "40k", "-cutoff", "12000", "-frame_duration", "40"],
}  # fmt: skip


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *args], check=True)


def modes(path):
    """The TOC configuration of each audio packet."""
    data = Path(path).read_bytes()
    out, at, packet = [], 0, b""
    page = 0
    while at < len(data):
        n = data[at + 26]
        lacing = data[at + 27 : at + 27 + n]
        at += 27 + n
        for size in lacing:
            packet += data[at : at + size]
            at += size
            if size < 255:
                if page >= 2:
                    out.append(packet[0] >> 3)
                packet = b""
        page += 1
    return out


def main():
    for name, options in MODES.items():
        path = os.path.join(HERE, name)
        ffmpeg(*SOUND, "-c:a", "libopus", *options, path)
        ffmpeg("-c:a", "libopus", "-i", path, "-c:a", "flac", path + ".flac")
        configs = set(modes(path))
        print(name, sorted(configs))
    # Surround Opus (channel mapping family 1) isn't read.
    ffmpeg("-f", "lavfi", "-i", "aevalsrc=0.2*sin(2*PI*300*t)|0.2*sin(2*PI*500*t)|0.2*sin(2*PI*700*t)"
           "|0.2*sin(2*PI*900*t)|0.2*sin(2*PI*1100*t)|0.2*sin(2*PI*1300*t):c=5.1:s=48000:d=0.1",
           "-c:a", "libopus", "-b:a", "128k", os.path.join(HERE, "opus_surround.ogg"))  # fmt: skip


if __name__ == "__main__":
    main()
