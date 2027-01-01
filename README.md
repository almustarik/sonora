# Sonora

A Windows music player for the library you own. It plays and organises local files, works offline, needs no account,
and only ever reads your music: files are never changed, moved, deleted or uploaded.

This is the first release's scope: playback with queue, shuffle and repeat; folder scanning; songs, albums, artists
and genres; search; playlists; favourites; listening history; and settings. See [docs/RESULTS.md](docs/RESULTS.md)
for what was measured and what is still untested.

**Plays:** MP3, FLAC, WAV, AAC, M4A (AAC and ALAC), OGG Vorbis, Opus and AIFF.
HE-AAC is not supported.

## Build it

Needs Rust 1.99, Node 24, pnpm 10 and Visual Studio Build Tools with the C++ workload. Tests also need `ffmpeg`,
which generates the audio fixtures. Commands run in Git Bash.

```bash
pnpm install
source scripts/env.sh          # puts Visual Studio's CMake on PATH
pnpm tauri dev                 # run it while developing
node scripts/make-notices.mjs  # after changing dependencies
pnpm tauri build               # target/release/bundle/nsis/
```

## Check it

```bash
bash scripts/check.sh all                                   # Rust and frontend tests, types, lint, format
pnpm tauri build --debug --no-bundle && pnpm exec playwright test    # drives the real app
cargo run --release -p sonora-core --example bench_library  # queries at 1k to 100k tracks
cargo run --release -p sonora-core --example bench_scan     # scanning 10,000 files
pnpm exec playwright test -c playwright.perf.config.ts      # the app at 100k; build it in release first
```

The app tests open a real window with a throwaway library, so they can run while you use Sonora.

The website is plain HTML in `site/`. Its pictures come from the real app:
`pnpm exec playwright test -c playwright.site.config.ts`.

## How it fits together

| Folder | What it holds |
|---|---|
| `crates/sonora-core` | Audio engine, scanner and database, with no knowledge of the window around them |
| `src-tauri` | The desktop app: commands, events, artwork, saved session |
| `src` | The interface, in React |
| `e2e` | Tests and measurements against the real app |

- The sound callback reads from a lock-free buffer and never waits, allocates or touches files. One engine thread
  decodes two seconds ahead.
- The interface never holds the library. Lists ask for the rows on screen, and the backend announces changes.
- Tracks join without a gap. Padding that MP3, AAC in MP4, Opus and Vorbis encoders add is cut, and the next track is
  decoded before the current one ends. Raw `.aac` files don't say how much padding they have, so a short gap remains.
- ReplayGain is read from the file when a track loads. The equaliser runs in the sound callback and lowers the overall
  level by as much as its curve rises, so boosts never distort.
- Media keys and the Windows volume panel control playback through the system's media session.
- When something fails, a report goes in the logs folder and the next start says so. Nothing is sent anywhere.
- Files that are moved or renamed are recognised by their size and time, and keep their playlists, favourites and
  history. So do folders that are removed and added again, even from another drive.
- Files that disappear are marked missing and keep their playlists and history. If a whole drive is away, its tracks
  are marked as such and nothing else changes.

Your library, artwork thumbnails and logs live in `%LOCALAPPDATA%\app.sonora.desktop`.
The library is checked and copied to `backups` there once a day, and the last three copies are kept. If it is ever
damaged, Sonora goes back to the newest good copy and keeps the damaged file in a `damaged-` folder.
Set `SONORA_DATA_DIR` to use another folder, and `SONORA_LOG=debug` for more detail in the log.
