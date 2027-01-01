import { invoke } from "@tauri-apps/api/core";
import type { Album } from "./bindings/Album";
import type { AlbumSort } from "./bindings/AlbumSort";
import type { AppInfo } from "./bindings/AppInfo";
import type { Artist } from "./bindings/Artist";
import type { Folder } from "./bindings/Folder";
import type { Genre } from "./bindings/Genre";
import type { LibraryCounts } from "./bindings/LibraryCounts";
import type { ListSummary } from "./bindings/ListSummary";
import type { OutputChoice } from "./bindings/OutputChoice";
import type { PlayerAction } from "./bindings/PlayerAction";
import type { PlayerState } from "./bindings/PlayerState";
import type { Playlist } from "./bindings/Playlist";
import type { QueueEntry } from "./bindings/QueueEntry";
import type { QueuePlace } from "./bindings/QueuePlace";
import type { Recovery } from "./bindings/Recovery";
import type { SearchResults } from "./bindings/SearchResults";
import type { Sound } from "./bindings/Sound";
import type { Track } from "./bindings/Track";
import type { TrackQuery } from "./bindings/TrackQuery";

/** Every backend call goes through here, so command names and types live in one place. */
export const ipc = {
  appInfo: () => invoke<AppInfo>("app_info"),

  takeRecovery: () => invoke<Recovery | null>("take_recovery"),

  takeFaults: () => invoke<boolean>("take_faults"),
  reportFault: (message: string) => invoke<void>("report_fault", { message }),
  showLogs: () => invoke<void>("show_logs"),

  playerState: () => invoke<PlayerState>("player_state"),
  player: (action: PlayerAction) => invoke<void>("player_action", { action }),
  queuePage: (offset: number, limit: number) => invoke<QueueEntry[]>("queue_page", { offset, limit }),
  playList: (query: TrackQuery, start: number | null) => invoke<void>("play_list", { query, start }),
  playTracks: (ids: number[], start: number | null) => invoke<void>("play_tracks", { ids, start }),
  queueList: (query: TrackQuery, place: QueuePlace) => invoke<void>("queue_list", { query, place }),
  queueTracks: (ids: number[], place: QueuePlace) => invoke<void>("queue_tracks", { ids, place }),
  outputDevices: () => invoke<OutputChoice>("output_devices"),
  setOutputDevice: (id: string | null) => invoke<void>("set_output_device", { id }),

  sound: () => invoke<Sound>("sound"),
  setSound: (sound: Sound) => invoke<void>("set_sound", { sound }),

  folders: () => invoke<Folder[]>("folders"),
  addFolder: (path: string) => invoke<void>("add_folder", { path }),
  removeFolder: (id: number) => invoke<void>("remove_folder", { id }),
  rescan: () => invoke<void>("rescan"),
  cancelScan: () => invoke<void>("cancel_scan"),

  counts: () => invoke<LibraryCounts>("library_counts"),
  tracks: (query: TrackQuery, offset: number, limit: number) =>
    invoke<Track[]>("tracks", { query, offset, limit }),
  summary: (query: TrackQuery) => invoke<ListSummary>("track_summary", { query }),
  tracksById: (ids: number[]) => invoke<Track[]>("tracks_by_id", { ids }),
  albums: (sort: AlbumSort, descending: boolean, offset: number, limit: number) =>
    invoke<Album[]>("albums", { sort, descending, offset, limit }),
  album: (id: number) => invoke<Album | null>("album", { id }),
  artists: (offset: number, limit: number) => invoke<Artist[]>("artists", { offset, limit }),
  artist: (id: number) => invoke<Artist | null>("artist", { id }),
  artistAlbums: (id: number) => invoke<Album[]>("artist_albums", { id }),
  genres: () => invoke<Genre[]>("genres"),
  search: (text: string) => invoke<SearchResults>("search", { text }),

  playlists: () => invoke<Playlist[]>("playlists"),
  createPlaylist: (name: string, trackIds: number[]) =>
    invoke<number>("create_playlist", { name, trackIds }),
  renamePlaylist: (id: number, name: string) => invoke<void>("rename_playlist", { id, name }),
  deletePlaylist: (id: number) => invoke<void>("delete_playlist", { id }),
  addToPlaylist: (id: number, trackIds: number[]) => invoke<void>("add_to_playlist", { id, trackIds }),
  removeFromPlaylist: (id: number, entryIds: number[]) =>
    invoke<void>("remove_from_playlist", { id, entryIds }),
  moveInPlaylist: (id: number, entryId: number, to: number) =>
    invoke<void>("move_in_playlist", { id, entryId, to }),
  setFavourite: (id: number, favourite: boolean) => invoke<void>("set_favourite", { id, favourite }),
  clearHistory: () => invoke<void>("clear_history"),
};

/** Runs a backend call for its effect and tells the listener if it fails. */
export async function attempt(work: Promise<unknown>): Promise<boolean> {
  try {
    await work;
    return true;
  } catch (error) {
    const { useUi } = await import("../stores/ui");
    useUi.getState().toast(String(error), "fault");
    return false;
  }
}
