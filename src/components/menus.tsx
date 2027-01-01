import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Playlist } from "../lib/bindings/Playlist";
import type { QueuePlace } from "../lib/bindings/QueuePlace";
import type { Track } from "../lib/bindings/Track";
import type { TrackQuery } from "../lib/bindings/TrackQuery";
import { count } from "../lib/format";
import { attempt, ipc } from "../lib/ipc";
import { useLibrary } from "../stores/library";
import { type MenuItem, useUi } from "../stores/ui";
import { AddToPlaylistDialog, ConfirmDialog, NameDialog } from "./dialogs";

export function MenuHost() {
  const menu = useUi((s) => s.menu);
  const close = useUi((s) => s.closeMenu);
  const ref = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState({ left: 0, top: 0 });

  useLayoutEffect(() => {
    const box = ref.current?.getBoundingClientRect();
    if (!menu || !box) return;
    setPlace({
      left: Math.max(8, Math.min(menu.x, innerWidth - box.width - 8)),
      top: Math.max(8, Math.min(menu.y, innerHeight - box.height - 8)),
    });
    const before = document.activeElement as HTMLElement | null;
    ref.current?.querySelector<HTMLElement>("button:not(:disabled)")?.focus();
    return () => before?.focus({ preventScroll: true });
  }, [menu]);

  useEffect(() => {
    if (!menu) return;
    const outside = (e: Event) => {
      if (!ref.current?.contains(e.target as Node)) close();
    };
    addEventListener("pointerdown", outside, true);
    addEventListener("blur", close);
    addEventListener("resize", close);
    return () => {
      removeEventListener("pointerdown", outside, true);
      removeEventListener("blur", close);
      removeEventListener("resize", close);
    };
  }, [menu, close]);

  if (!menu) return null;
  const onKeyDown = (e: React.KeyboardEvent) => {
    e.stopPropagation();
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      return close();
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const all = [...(ref.current?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? [])];
    const now = all.indexOf(document.activeElement as HTMLElement);
    all[(now + step + all.length) % all.length]?.focus();
  };
  return (
    <div
      ref={ref}
      role="menu"
      style={place}
      onKeyDown={onKeyDown}
      onContextMenu={(e) => e.preventDefault()}
      className="fixed z-50 min-w-52 rounded-lg border border-edge bg-raised p-1.5 shadow-xl shadow-black/40"
    >
      {menu.items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          disabled={item.disabled}
          onClick={() => {
            close();
            item.run();
          }}
          className={`flex h-8 w-full items-center rounded px-3 text-left whitespace-nowrap hover:bg-edge focus-visible:bg-edge focus-visible:outline-none disabled:opacity-40 ${item.apart ? "relative mt-2.5 before:absolute before:inset-x-2 before:-top-1.5 before:border-t before:border-edge" : ""}`}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}

async function enqueue(tracks: Track[], place: QueuePlace) {
  if (await attempt(ipc.queueTracks(tracks.map((t) => t.id), place))) {
    const what = tracks.length === 1 ? `“${tracks[0]!.title}”` : count(tracks.length, "track");
    useUi.getState().toast(place === "next" ? `${what} will play next.` : `${what} added to the queue.`);
  }
}

export function trackMenu(tracks: Track[], extra: MenuItem[] = []): MenuItem[] {
  const { go, openDialog } = useUi.getState();
  const first = tracks[0];
  if (!first) return [];
  const ids = tracks.map((t) => t.id);
  const hearts = useLibrary.getState().favourites;
  const all = tracks.every((t) => hearts.get(t.id) ?? t.favourite);
  const { albumId, artistId } = first;
  return [
    { label: "Play now", run: () => void attempt(ipc.playTracks(ids, 0)) },
    { label: "Play next", run: () => void enqueue(tracks, "next") },
    { label: "Add to queue", run: () => void enqueue(tracks, "end") },
    { label: "Add to playlist…", apart: true, run: () => openDialog(<AddToPlaylistDialog trackIds={ids} />) },
    {
      label: all ? "Remove from favourites" : "Add to favourites",
      run: () => void attempt(Promise.all(ids.map((id) => ipc.setFavourite(id, !all)))),
    },
    ...(tracks.length === 1
      ? [
          {
            label: "Go to album",
            apart: true,
            disabled: albumId === null,
            run: () => albumId !== null && go({ name: "album", id: albumId }),
          },
          {
            label: "Go to artist",
            disabled: artistId === null,
            run: () => artistId !== null && go({ name: "artist", id: artistId }),
          },
        ]
      : []),
    ...extra,
  ];
}

/** For a whole album, artist or genre. */
export function listMenu(query: TrackQuery, name: string): MenuItem[] {
  const add = async (place: QueuePlace) => {
    if (await attempt(ipc.queueList(query, place))) {
      useUi.getState().toast(place === "next" ? `${name} will play next.` : `${name} added to the queue.`);
    }
  };
  return [
    { label: "Play now", run: () => void attempt(ipc.playList(query, 0)) },
    { label: "Play next", run: () => void add("next") },
    { label: "Add to queue", run: () => void add("end") },
  ];
}

export function playlistMenu(playlist: Playlist): MenuItem[] {
  const { openDialog, route, go } = useUi.getState();
  const query: TrackQuery = { scope: { kind: "playlist", id: playlist.id }, sort: "natural", descending: false };
  return [
    ...listMenu(query, playlist.name),
    { label: "Rename…", apart: true, run: () => openDialog(<NameDialog playlist={playlist} />) },
    {
      label: "Delete…",
      run: () =>
        openDialog(
          <ConfirmDialog
            title={`Delete ${playlist.name}?`}
            action="Delete playlist"
            run={async () => {
              await ipc.deletePlaylist(playlist.id);
              if (route.name === "playlist" && route.id === playlist.id) go({ name: "home" });
            }}
          >
            The playlist is removed for good. Its tracks stay in your library.
          </ConfirmDialog>,
        ),
    },
  ];
}
