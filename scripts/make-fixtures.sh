#!/usr/bin/env bash
# Generates short tagged test files with ffmpeg. No real music is involved.
set -euo pipefail
out="${1:-$(dirname "$0")/../fixtures/generated}"
mkdir -p "$out"; cd "$out"
[ -f .complete-v1 ] && exit 0
ff() { ffmpeg -hide_banner -loglevel error -y "$@"; }
# A 440 Hz tone: 4 seconds, peak about 0.5, so tests can check length, pitch and level.
tone() { echo "aevalsrc=0.5*sin(440*2*PI*t)|0.5*sin(440*2*PI*t):s=$1:d=4"; }
tags=(-metadata title="Test Tone" -metadata artist="Fixture Artist" -metadata album="Fixture Album"
      -metadata album_artist="Fixture Band" -metadata genre="Electronic" -metadata date=2021 -metadata track=3/9 -metadata disc=1/2)
ff -f lavfi -i "color=c=orange:s=640x640" -frames:v 1 cover.jpg
make() { local file="$1" rate="$2"; shift 2; ff -f lavfi -i "$(tone "$rate")" "${tags[@]}" "$@" "$file"; }
make tone.wav 44100 -c:a pcm_s16le &
make tone.aiff 44100 -c:a pcm_s16be -write_id3v2 1 &
make tone24.flac 96000 -c:a flac -sample_fmt s32 &
make tone.ogg 44100 -c:a libvorbis -q:a 5 &
make tone.opus 48000 -c:a libopus -b:a 128k &
make tone.aac 44100 -c:a aac -b:a 192k &
make tone.m4a 44100 -c:a aac -b:a 192k &
make alac.m4a 44100 -c:a alac &
wait
art=(-i cover.jpg -map 0:a -map 1:v -disposition:v attached_pic)
ff -f lavfi -i "$(tone 44100)" "${art[@]}" "${tags[@]}" -c:a libmp3lame -b:a 192k -id3v2_version 3 tone.mp3 &
ff -f lavfi -i "$(tone 44100)" "${art[@]}" "${tags[@]}" -c:a flac tone.flac &
ff -f lavfi -i "$(tone 44100)" -map_metadata -1 -fflags +bitexact -c:a libmp3lame untagged.mp3 &
ff -f lavfi -i "$(tone 44100)" -metadata title="夜に駆ける" -metadata artist="Björk Ólafur" -metadata album="Ünïcode" -c:a flac "夜に駆ける – Björk.flac" &
wait
head -c 20000 /dev/urandom > corrupt.mp3
head -c 30000 tone.flac > truncated.flac
touch .complete-v1
