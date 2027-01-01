# What was measured, and what wasn't

Measured on 1 January 2027 with release builds of version 0.1.0.

**Machine:** AMD Ryzen 5 7535HS (6 cores), 16 GB memory, SK hynix PC801 NVMe SSD, Radeon and RTX 2050 graphics,
Windows 11 Home build 26300, balanced power plan.

## Against the targets in the product document

The library held 100,000 generated tracks (9,090 albums, 1,666 artists).

| Target | Limit | Measured | |
|---|---:|---:|---|
| Cold startup | 1.5 s | 3.1 to 3.6 s, first run of a new build | **Missed**, see below |
| Warm startup | 0.8 s | 1.0 to 1.3 s | **Missed**, see below |
| Playback start | 150 ms | 4 to 8 ms to first sound (debug build, sound device open) | Met |
| Click to "playing" on screen | 150 ms | median 18 ms, worst 116 ms | Met |
| Indexed search, query alone | 100 ms | worst 26 ms | Met |
| Typing to results on screen | 100 ms | median 63 ms, worst 76 ms | Met |
| Jump to a far part of the list | 100 ms | median 26 ms, worst 31 ms | Met |
| Opening Songs, Albums or Artists | 50 ms | medians 34 to 46 ms, worst 118 ms | Met typically, not always |
| Idle processor use | near 0% | 0.5% of one core when paused | Met |

Scrolling 100,000 songs drew a frame every 7 ms on average, with none over 34 ms in 395.
Memory was 388 MB when idle and 562 MB when playing. Sonora itself used 39 MB of that; the rest is WebView2, the
Windows component that draws the interface.

### Why startup misses

Sonora's own start-up work takes about 15 ms. WebView2 takes about 480 ms to start, and then about 450 ms more before
it can paint, which is the graphics driver starting. Turning graphics acceleration off brought warm startup to about
0.7 s, and so did an old Direct3D 9 mode. Neither is used: the first makes the processor do all the drawing, and the
second relies on a legacy path that may not work on every PC.

The cold figure is the first run of a freshly built program with a new browser profile, so it probably includes a
virus scan. Startup straight after restarting Windows was not measured.

### Library queries by size

Worst of 15 runs, in milliseconds.

| | 1,000 | 10,000 | 50,000 | 100,000 |
|---|---:|---:|---:|---:|
| First page of songs | 13 | 11 | 24 | 18 |
| Last page, slowest sort | 1 | 2 | 6 | 13 |
| Slowest search | 2 | 6 | 17 | 26 |
| Albums by artist, last page | 1 | 2 | 11 | 22 |
| Queue the whole library | 1 | 8 | 41 | 84 |

### Scanning

10,000 tagged MP3 files of about 100 KB: 1.4 s the first time, 0.12 s when nothing had changed. At that rate 100,000
files would take about 14 s, but that is **extrapolated, not measured**, and it is a best case. The files were small,
had no cover art and had just been written, so Windows still held them in memory. Expect a real library to be slower,
and much slower on a hard disk.

## Automated checks

- 56 Rust tests and 6 frontend tests, types, lint and formatting.
- Two tests drive the real app. One goes from an empty library through scanning, playing, seeking, searching and
  making a playlist to a restart. The other uses only the keyboard for playback, then covers the smallest window,
  dragging in the queue, switching sound outputs, a damaged file, stopping a scan and removing a folder.
- Music files are hashed before and after scanning and playing to prove they are unchanged.
- The sound callback is tested to prove it never allocates memory. A 6-second silent run on the real sound device had
  no dropouts.
- `scripts/test-installer.ps1` installs Sonora, runs the first app test against the installed copy and uninstalls it.
- No known vulnerabilities in the npm or Rust dependencies. One build-time package that ships on Windows, `paste`
  (used by `lofty`), is no longer maintained. Three more are only used on Linux.
- Every dependency's licence allows commercial distribution. Some are MPL-2.0, including Symphonia: changes to those
  files must be published. The notices ship with the app in `THIRD-PARTY-NOTICES.txt`.

## Listening check

The owner played their own music on 1 January 2027 and reported that it sounds good. The automated tests run muted, so
repeat this check by ear before each release.

## Not tested

- **Network and external drives,** and very large real collections. Speed was measured on generated libraries.
- **Windows 10.** Everything ran on Windows 11.
- **Unplugging a sound device** while playing was tested with a simulated device only.
- **HE-AAC** files are not supported. Some may play with dull treble rather than being refused.

## Before selling it

The installer is unsigned, so Windows SmartScreen will warn people who download it. That needs a code-signing
certificate. There is no automatic update yet.
