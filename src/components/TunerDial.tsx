import { useMemo, useState } from "react";
import { clock } from "../lib/format";

const STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];

/** How close, in pixels, the needle may come to a label before the label steps aside. */
const NEEDLE_ROOM = 18;

/** Ticks every few seconds with a numbered one each fifth, like a radio's tuning scale. */
export function scale(durationMs: number, width: number) {
  const seconds = durationMs / 1000;
  if (seconds <= 0 || width <= 0) return [];
  const room = width / seconds;
  const minor = STEPS.find((s) => s * room >= 7) ?? 7200;
  const major = STEPS.find((s) => s % minor === 0 && s * room >= 64) ?? minor * 5;
  const ticks = [];
  for (let at = 0; at <= seconds; at += minor) {
    const isMajor = at % major === 0;
    // The last label would run off the end of the scale.
    const fits = at * room < width - 18;
    ticks.push({ at: at / seconds, label: isMajor && at > 0 && fits ? clock(at * 1000) : null, isMajor });
  }
  return ticks;
}

interface Props {
  positionMs: number;
  durationMs: number;
  width: number;
  disabled: boolean;
  onSeek: (ms: number) => void;
}

export function TunerDial({ positionMs, durationMs, width, disabled, onSeek }: Props) {
  /** Where the needle is being dragged to; the track only moves when it is let go. */
  const [drag, setDrag] = useState<number | null>(null);
  const ticks = useMemo(() => scale(durationMs, width), [durationMs, width]);
  const shown = drag ?? positionMs;
  const at = durationMs > 0 ? Math.min(1, shown / durationMs) : 0;
  const release = () => {
    if (drag !== null) onSeek(drag);
    setDrag(null);
  };

  return (
    <div className="relative h-9 rounded-[3px] has-focus-visible:outline-2 has-focus-visible:outline-offset-4 has-focus-visible:outline-amber">
      <svg className="absolute inset-0 size-full overflow-visible" aria-hidden>
        <line x1="0" x2="100%" y1="26" y2="26" className="stroke-edge" />
        {ticks.map((t) => (
          <g key={t.at} className={t.at <= at ? "fill-amber stroke-amber" : "fill-soft stroke-edge"}>
            <line x1={`${t.at * 100}%`} x2={`${t.at * 100}%`} y1={t.isMajor ? 16 : 21} y2="26" />
            {t.label && (disabled || Math.abs(t.at - at) * width > NEEDLE_ROOM) && (
              <text
                x={`${t.at * 100}%`}
                y="11"
                textAnchor="middle"
                stroke="none"
                className="tabular text-[10px]"
              >
                {t.label}
              </text>
            )}
          </g>
        ))}
        {!disabled && (
          <line
            x1={`${at * 100}%`}
            x2={`${at * 100}%`}
            y1="0"
            y2="34"
            strokeWidth="2.5"
            strokeLinecap="round"
            className="stroke-amber drop-shadow-[0_0_5px_var(--color-amber)]"
          />
        )}
      </svg>
      <input
        type="range"
        aria-label="Position in track"
        aria-valuetext={`${clock(shown)} of ${clock(durationMs)}`}
        className="absolute inset-0 size-full cursor-default opacity-0"
        min={0}
        max={Math.max(1, durationMs)}
        step={1000}
        value={shown}
        disabled={disabled}
        onChange={(e) => setDrag(Number(e.target.value))}
        onPointerUp={release}
        onKeyUp={release}
        onBlur={release}
      />
    </div>
  );
}
