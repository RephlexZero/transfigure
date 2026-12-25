#!/usr/bin/env python3
"""Small files in the less common kinds of input, for tests/audio.rs. Needs
ffmpeg; writes next to itself.

Where the sound is plain (ALAC, ADPCM, MP2), `<name>.wav` beside the file is
what ffmpeg decodes from it (for ALAC, the sound it was made from). The two MP4 files and the MOV carry a picture
track as well as the sound, and `two_tracks.mp4` has a second sound track.
"""

import os
import subprocess

HERE = os.path.dirname(os.path.abspath(__file__))


def sound(rate, hz=440):
    return ["-f", "lavfi", "-i", f"sine=f={hz}:d=0.3:r={rate}"]


def picture():
    return ["-f", "lavfi", "-i", "color=c=red:s=32x32:r=10:d=0.3"]


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *args], check=True)


def out(name):
    return os.path.join(HERE, name)


def main():
    # ffmpeg writes the old QuickTime form of the ALAC cookie into CAF.
    ffmpeg(*sound(8000), "-c:a", "alac", out("alac.caf"))
    ffmpeg(*sound(8000), "-c:a", "adpcm_ima_wav", out("adpcm_ima.wav"))
    ffmpeg(*sound(8000), "-c:a", "adpcm_ms", out("adpcm_ms.wav"))
    ffmpeg(*sound(24000), "-c:a", "mp2", "-b:a", "48k", "-f", "mp2", out("mp2.mp3"))
    ffmpeg(
        *sound(8000),
        "-c:a",
        "flac",
        "-sample_fmt",
        "s32",
        "-strict",
        "-2",
        out("s32.flac"),
    )
    for name in ["adpcm_ima.wav", "adpcm_ms.wav", "mp2.mp3"]:
        ffmpeg("-i", out(name), "-c:a", "pcm_s16le", out(name + ".wav"))
    # ALAC is lossless, so the sound it came from is what it must give back.
    # (ffmpeg's own CAF reader stops after 704 of its 2400 frames.)
    ffmpeg(*sound(8000), "-c:a", "pcm_s16le", out("alac.caf.wav"))

    video = ["-c:v", "mpeg4", "-c:a", "aac", "-b:a", "24k", "-shortest"]
    ffmpeg(*picture(), *sound(16000), *video, out("video.mp4"))
    ffmpeg(*picture(), *sound(16000), *video, out("video.mov"))
    ffmpeg(*picture(), *sound(16000), *sound(16000, 880),
           "-map", "0:v", "-map", "1:a", "-map", "2:a", *video, out("two_tracks.mp4"))  # fmt: skip
    # Four seconds of 64 kbps AAC, long enough for its bitrate to show.
    ffmpeg("-f", "lavfi", "-i", "aevalsrc=0.4*sin(2*PI*300*t)+0.2*sin(2*PI*1900*t)*sin(2*PI*3*t)"
           "+0.05*(random(0)-0.5)|0.4*sin(2*PI*420*t)+0.05*(random(1)-0.5):s=44100:d=4",
           "-c:a", "aac", "-b:a", "64k", out("aac64.m4a"))  # fmt: skip
    ffmpeg(
        "-i", out("video.mp4"), "-map", "0:a", "-c:a", "pcm_s16le", out("video.mp4.wav")
    )


if __name__ == "__main__":
    main()
