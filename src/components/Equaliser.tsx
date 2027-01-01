import { useEffect, useState } from "react";
import type { EvenVolume } from "../lib/bindings/EvenVolume";
import type { Sound } from "../lib/bindings/Sound";
import { attempt, ipc } from "../lib/ipc";
import { Select } from "../features/pages";

const BANDS = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];

type Bands = Sound["bands"];

const PRESETS: [string, Bands][] = [
  ["Flat", [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]],
  ["More bass", [6, 5, 4, 2, 0, 0, 0, 0, 0, 0]],
  ["Less bass", [-6, -5, -4, -2, 0, 0, 0, 0, 0, 0]],
  ["More treble", [0, 0, 0, 0, 0, 1, 2, 4, 5, 6]],
  ["Clearer voices", [-3, -2, -1, 0, 2, 4, 4, 2, 0, -1]],
  ["Quiet listening", [5, 4, 2, 0, -1, -1, 0, 1, 3, 4]],
];

const same = (a: Bands, b: Bands) => a.every((n, i) => n === b[i]);
const decibels = (db: number) => `${db > 0 ? "+" : db < 0 ? "−" : ""}${Math.abs(db)} dB`;

/** Even volume and the equaliser. */
export function SoundControls() {
  const [sound, setSound] = useState<Sound | null>(null);
  useEffect(() => {
    void attempt(ipc.sound().then(setSound));
  }, []);
  if (!sound) return null;

  const change = (next: Partial<Sound>) => {
    const all = { ...sound, ...next };
    setSound(all);
    void attempt(ipc.setSound(all));
  };
  const preset = PRESETS.find(([, bands]) => same(bands, sound.bands))?.[0] ?? "";
  const choose = (name: string) => {
    const bands = PRESETS.find(([n]) => n === name)?.[1];
    if (bands) change({ bands, equaliser: true });
  };
  const setBand = (i: number, db: number, more: Partial<Sound> = {}) =>
    change({ ...more, bands: sound.bands.map((old, n) => (n === i ? db : old)) as Bands });

  return (
    <>
      <label className="flex flex-wrap items-center gap-3">
        <span className="text-soft">Even out the volume</span>
        <Select value={sound.evenVolume} onChange={(v) => change({ evenVolume: v as EvenVolume })}>
          <option value="off">Off</option>
          <option value="track">Between songs</option>
          <option value="album">Between albums</option>
        </Select>
      </label>
      <p className="mt-2 max-w-[68ch] leading-relaxed text-soft">
        Uses the ReplayGain values saved in your files. Files without them play at their own volume.
      </p>

      <div className="mt-6 flex flex-wrap items-center gap-x-6 gap-y-3">
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            className="size-4 accent-amber"
            checked={sound.equaliser}
            onChange={(e) => change({ equaliser: e.target.checked })}
          />
          Equaliser
        </label>
        <label className="flex items-center gap-3">
          <span className="text-soft">Preset</span>
          <Select value={preset} onChange={choose}>
            {!preset && <option value="">Your own</option>}
            {PRESETS.map(([name]) => <option key={name}>{name}</option>)}
          </Select>
        </label>
      </div>
      <div
        role="group"
        aria-label="Equaliser bands"
        className={`mt-4 grid max-w-xl grid-cols-10 rounded-md bg-plate px-2 py-4 transition-opacity ${
          sound.equaliser ? "" : "opacity-50"
        }`}
      >
        {BANDS.map((name, i) => {
          const db = sound.bands[i] ?? 0;
          return (
          <label key={name} className="flex flex-col items-center gap-2">
            <span className="tabular text-xs whitespace-nowrap">{decibels(db).replace(" dB", "")}</span>
            <input
              type="range"
              className="band-fader"
              aria-label={`${name.replace("k", " kilo")}${name.endsWith("k") ? "hertz" : " hertz"}`}
              aria-valuetext={decibels(db)}
              min={-12}
              max={12}
              step={1}
              value={db}
              onDoubleClick={() => setBand(i, 0)}
              onChange={(e) => setBand(i, Number(e.target.value), { equaliser: true })}
            />
            <span className="tabular text-xs text-soft">{name}</span>
          </label>
          );
        })}
      </div>
      <p className="mt-2 max-w-[68ch] leading-relaxed text-soft">
        Boosting a band lowers the others a little, so loud music doesn't distort. Double-click a slider to reset it.
      </p>
    </>
  );
}
