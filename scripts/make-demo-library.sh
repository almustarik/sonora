#!/usr/bin/env bash
# A small made-up library (invented names, synthesised tones and covers) for UI tests.
set -euo pipefail
out="${1:-$(dirname "$0")/../fixtures/generated/demo}"
[ -f "$out/.complete-v1" ] && exit 0
mkdir -p "$out"; cd "$out"
ff() { ffmpeg -hide_banner -loglevel error -y "$@"; }
album() { # artist|album|year|genre|colour1|colour2|tone|titles...
  IFS='|' read -r artist album year genre c1 c2 hz titles <<<"$1"
  local dir="$artist/$album"; mkdir -p "$dir"
  ff -f lavfi -i "gradients=s=800x800:c0=$c1:c1=$c2:x0=0:y0=0:x1=800:y1=800:d=1:r=1" -frames:v 1 "$dir/cover.jpg"
  local n=0 title
  IFS=';' read -ra list <<<"$titles"
  for title in "${list[@]}"; do
    n=$((n + 1))
    ff -f lavfi -i "sine=f=$((hz + n * 20)):d=$((40 + n * 7)):r=44100" -af volume=0.3 -ac 2 -c:a flac \
      -metadata title="$title" -metadata artist="$artist" -metadata album="$album" -metadata album_artist="$artist" \
      -metadata date="$year" -metadata genre="$genre" -metadata track="$n" "$dir/$(printf %02d $n) $title.flac"
  done
}
export -f album ff
printf '%s\0' \
 "Harbour Lights|Slow Tide|2019|Ambient|0x0b3954|0xbfd7ea|220|Ebb;Salt Window;The Long Pier;Night Ferry" \
 "Harbour Lights|Breakwater|2022|Ambient|0x5b2a86|0xf9c80e|230|Undertow;Lantern;Signal Hill" \
 "Mara Okonedo|Kitchen Radio|1974|Soul|0x9b2915|0xe9b44c|330|Sunday Plates;Turn It Up, Marlene;Coffee and Rain;One More Verse;Back Door Blues" \
 "The Paper Kites Club|Fold Here|2011|Indie|0x1b998b|0xfffd82|262|Crease;Origami Heart;Tear Along the Line" \
 "Émile Lavoisier|Études pour la pluie|1998|Classical|0x2d3047|0x93b7be|294|Première étude;Deuxième étude;Troisième étude;Quatrième étude" \
 "夜行電車|終点まで|2020|Electronic|0xd7263d|0x02182b|392|始発;窓;トンネル" \
 "Dust & Ember|Songs for an Unreasonably Long Drive Through the Desert at Night|2016|Folk|0x6b2d5c|0xf0386b|196|Mile Marker;Motel Sign;Static" |
 xargs -0 -P 4 -I{} bash -c 'album "$1"' _ {}
touch .complete-v1
