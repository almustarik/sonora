import {
  ListMusic, Pause, Play, Repeat, Repeat1, Shuffle, SkipBack, SkipForward, Volume1, Volume2, VolumeX,
} from "lucide-react";
import type { CSSProperties } from "react";
import { clock, quality, unknownArtist } from "../lib/format";
import { useSize } from "../lib/hooks";
import { usePlayer } from "../stores/player";
import { useUi } from "../stores/ui";
import { Artwork, FavouriteButton, IconButton, Link } from "./basics";
import { TunerDial } from "./TunerDial";

const REPEATS = {
  off: { next: "all", label: "Repeat is off" },
  all: { next: "one", label: "Repeating the queue" },
  one: { next: "off", label: "Repeating this track" },
} as const;

export function PlayerBar() {
  const { state, track, act, setVolume, toggleMute } = usePlayer();
  const queueOpen = useUi((s) => s.queueOpen);
  const toggleQueue = useUi((s) => s.toggleQueue);
  const [dial, { width }] = useSize<HTMLDivElement>();

  const playing = state.status === "playing";
  const loaded = state.current !== null;
  const duration = state.durationMs || track?.durationMs || 0;
  const repeat = REPEATS[state.repeat];
  const Volume = state.volume === 0 ? VolumeX : state.volume < 0.5 ? Volume1 : Volume2;
  const lit = (on: boolean) => (on ? "!text-amber" : "");

  return (
    <section
      aria-label="Player"
      className="grid grid-cols-[minmax(200px,1fr)_minmax(340px,2.2fr)_minmax(150px,1fr)] items-center gap-6 border-t border-edge bg-plate px-4 py-3"
    >
      <div className="flex min-w-0 items-center gap-3">
        <Artwork hash={track?.artwork} className="size-16" />
        {track ? (
          <>
            <div className="min-w-0">
              <p className="truncate font-semibold" data-testid="now-playing" title={track.title}>
                {track.title}
              </p>
              {track.artistId ? (
                <Link to={{ name: "artist", id: track.artistId }} className="block text-soft">
                  {track.artist}
                </Link>
              ) : (
                <p className="truncate text-soft">{unknownArtist}</p>
              )}
              <p className="tabular truncate text-xs text-soft">{quality(track)}</p>
            </div>
            <FavouriteButton track={track} />
          </>
        ) : (
          <p className="text-soft">Nothing playing</p>
        )}
      </div>

      <div className="min-w-0">
        <div className="grid grid-cols-[3.25rem_1fr_3.25rem] items-end gap-3">
          <span className="tabular pb-0.5 text-right text-xs" data-testid="position">
            {clock(state.positionMs)}
          </span>
          <div ref={dial}>
            <TunerDial
              positionMs={state.positionMs}
              durationMs={duration}
              width={width}
              disabled={!loaded}
              onSeek={(positionMs) => act({ type: "seek", positionMs: Math.round(positionMs) })}
            />
          </div>
          <span className="tabular pb-0.5 text-xs text-soft">{clock(duration)}</span>
        </div>
        <div className="mt-1 flex items-center justify-center gap-1">
          <IconButton
            label={state.shuffle ? "Shuffle is on" : "Shuffle is off"}
            aria-pressed={state.shuffle}
            className={lit(state.shuffle)}
            onClick={() => act({ type: "shuffle", on: !state.shuffle })}
          >
            <Shuffle className="size-4" />
          </IconButton>
          <IconButton label="Previous" disabled={!loaded} onClick={() => act({ type: "previous" })}>
            <SkipBack className="size-5" fill="currentColor" />
          </IconButton>
          <button
            type="button"
            aria-label={playing ? "Pause" : "Play"}
            title={playing ? "Pause" : "Play"}
            disabled={!loaded}
            onClick={() => act({ type: "toggle" })}
            className="mx-1 grid size-10 place-items-center rounded-full bg-ink text-cabinet transition hover:brightness-110 disabled:opacity-35"
          >
            {playing ? (
              <Pause className="size-5" fill="currentColor" strokeWidth={0} />
            ) : (
              <Play className="size-5 translate-x-px" fill="currentColor" strokeWidth={0} />
            )}
          </button>
          <IconButton label="Next" disabled={!loaded} onClick={() => act({ type: "next" })}>
            <SkipForward className="size-5" fill="currentColor" />
          </IconButton>
          <IconButton
            label={repeat.label}
            aria-pressed={state.repeat !== "off"}
            className={lit(state.repeat !== "off")}
            onClick={() => act({ type: "repeat", repeat: repeat.next })}
          >
            {state.repeat === "one" ? <Repeat1 className="size-4" /> : <Repeat className="size-4" />}
          </IconButton>
        </div>
      </div>

      <div className="flex items-center justify-end gap-1">
        <IconButton label={state.volume === 0 ? "Unmute" : "Mute"} onClick={toggleMute}>
          <Volume className="size-4" />
        </IconButton>
        <input
          type="range"
          aria-label="Volume"
          className="fader w-28 min-w-0"
          style={{ "--level": `${state.volume * 100}%` } as CSSProperties}
          min={0}
          max={100}
          value={Math.round(state.volume * 100)}
          onChange={(e) => setVolume(Number(e.target.value) / 100)}
          onWheel={(e) => setVolume(state.volume - Math.sign(e.deltaY) * 0.05)}
        />
        <IconButton
          label={queueOpen ? "Hide the queue" : "Show the queue"}
          aria-pressed={queueOpen}
          className={lit(queueOpen)}
          onClick={toggleQueue}
        >
          <ListMusic className="size-4" />
        </IconButton>
      </div>
    </section>
  );
}
