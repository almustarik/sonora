import { create } from "zustand";
import type { PlayerAction } from "../lib/bindings/PlayerAction";
import type { PlayerEvent } from "../lib/bindings/PlayerEvent";
import type { PlayerState } from "../lib/bindings/PlayerState";
import type { Track } from "../lib/bindings/Track";
import { attempt, ipc } from "../lib/ipc";
import { useUi } from "./ui";

interface Player {
  state: PlayerState;
  track: Track | null;
  /** Volume to return to when unmuting. */
  loud: number;
  receive: (event: PlayerEvent) => void;
  adopt: (state: PlayerState) => void;
  refreshTrack: () => void;
  act: (action: PlayerAction) => void;
  setVolume: (volume: number) => void;
  toggleMute: () => void;
}

const silent: PlayerState = {
  status: "stopped",
  current: null,
  queueIndex: null,
  queueLength: 0,
  queueRevision: 0,
  positionMs: 0,
  durationMs: 0,
  volume: 0.8,
  shuffle: false,
  repeat: "off",
};

export const usePlayer = create<Player>((set, get) => ({
  state: silent,
  track: null,
  loud: 0.8,

  adopt: (state) => {
    const before = get().state.current?.trackId;
    set({ state });
    if (state.current?.trackId !== before || (state.current && !get().track)) get().refreshTrack();
  },

  refreshTrack: () => {
    const id = get().state.current?.trackId;
    if (id === undefined) return set({ track: null });
    ipc.tracksById([id]).then(
      ([track]) => {
        if (get().state.current?.trackId === id) set({ track: track ?? null });
      },
      () => {},
    );
  },

  receive: (event) => {
    switch (event.type) {
      case "state":
        return get().adopt(event.state);
      case "position":
        return set((s) => ({ state: { ...s.state, positionMs: event.positionMs } }));
      case "notice":
        return useUi.getState().toast(event.message, "fault");
      case "trackFailed":
        ipc.tracksById([event.trackId]).then(([track]) => {
          const name = track ? `“${track.title}” can't be played.` : "A track can't be played.";
          useUi.getState().toast(`${name} ${event.message}`, "fault");
        }, () => {});
        return;
      case "played":
        return;
    }
  },

  act: (action) => void attempt(ipc.player(action)),

  setVolume: (volume) => {
    const level = Math.min(1, Math.max(0, volume));
    // Shown at once; the engine confirms with its next state.
    set((s) => ({ state: { ...s.state, volume: level }, loud: level > 0 ? level : s.loud }));
    get().act({ type: "volume", volume: level });
  },

  toggleMute: () => {
    const { state, loud, setVolume } = get();
    if (state.volume > 0) {
      set({ loud: state.volume });
      get().act({ type: "volume", volume: 0 });
    } else {
      setVolume(loud || 0.8);
    }
  },
}));
