import { create } from "zustand";
import type { Playlist } from "../lib/bindings/Playlist";
import type { ScanEvent } from "../lib/bindings/ScanEvent";
import type { ScanProgress } from "../lib/bindings/ScanProgress";
import { count } from "../lib/format";
import { ipc } from "../lib/ipc";
import { useUi } from "./ui";

interface Library {
  /** Bumped when lists should be fetched again. */
  revision: number;
  historyRevision: number;
  favouriteRevision: number;
  playlistRevision: number;
  /** Hearts changed since rows were fetched. */
  favourites: Map<number, boolean>;
  playlists: Playlist[];
  scan: ScanProgress | null;
  refreshPlaylists: () => void;
  libraryChanged: () => void;
  favouriteChanged: (id: number, favourite: boolean) => void;
  receiveScan: (event: ScanEvent) => void;
}

export const useLibrary = create<Library>((set, get) => ({
  revision: 0,
  historyRevision: 0,
  favouriteRevision: 0,
  playlistRevision: 0,
  favourites: new Map(),
  playlists: [],
  scan: null,

  refreshPlaylists: () => {
    ipc.playlists().then(
      (playlists) => set((s) => ({ playlists, playlistRevision: s.playlistRevision + 1 })),
      () => {},
    );
  },
  libraryChanged: () => {
    set((s) => ({ revision: s.revision + 1 }));
    get().refreshPlaylists();
  },
  favouriteChanged: (id, favourite) =>
    set((s) => ({
      favourites: new Map(s.favourites).set(id, favourite),
      favouriteRevision: s.favouriteRevision + 1,
    })),

  receiveScan: (event) => {
    const { toast } = useUi.getState();
    if (event.type === "progress") return set({ scan: event.progress });
    set({ scan: null });
    if (event.type === "failed") return toast(`The folder could not be scanned. ${event.message}`, "fault");
    const { outcome, added, updated, moved, missing } = event.report;
    if (outcome === "offline") {
      return toast("A music folder can't be reached. Its tracks return when it does.", "fault");
    }
    if (outcome === "cancelled") return toast("Scan stopped. What was found is in your library.");
    const parts = [
      added && `${count(added, "track")} added`,
      updated && `${updated.toLocaleString()} updated`,
      moved && `${moved.toLocaleString()} moved`,
      missing && `${missing.toLocaleString()} missing`,
    ].filter(Boolean);
    if (parts.length) toast(`Scan finished: ${parts.join(", ")}.`);
  },
}));

export const useFavourite = (track: { id: number; favourite: boolean } | null | undefined) =>
  useLibrary((s) => (track ? (s.favourites.get(track.id) ?? track.favourite) : false));
