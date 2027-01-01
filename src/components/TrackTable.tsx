import { useVirtualizer } from "@tanstack/react-virtual";
import { ChevronDown, ChevronUp, Ellipsis } from "lucide-react";
import { type KeyboardEvent, type MouseEvent, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import type { Track } from "../lib/bindings/Track";
import type { TrackQuery } from "../lib/bindings/TrackQuery";
import type { TrackSort } from "../lib/bindings/TrackSort";
import { clock, unknownArtist } from "../lib/format";
import { useLoad, useRows, useSize } from "../lib/hooks";
import { attempt, ipc } from "../lib/ipc";
import { useLibrary } from "../stores/library";
import { usePlayer } from "../stores/player";
import { type MenuItem, routeKey, useUi } from "../stores/ui";
import { Artwork, FavouriteButton, IconButton, Link } from "./basics";
import { trackMenu } from "./menus";

const ROW = 52;
const HEADING = 36;

interface Props {
  query: TrackQuery;
  label: string;
  header: ReactNode;
  empty: ReactNode;
  /** Album pages number by track and drop what the header already says. */
  album?: boolean;
  onSort?: (sort: TrackSort, descending: boolean) => void;
  /** Present on playlists, where order belongs to the listener. */
  onMove?: (track: Track, to: number) => void;
  onRemove?: (tracks: Track[]) => void;
}

export function useListRevision(query: TrackQuery) {
  return useLibrary((s) => {
    const own = { favourites: s.favouriteRevision, history: s.historyRevision, playlist: s.playlistRevision };
    const kind = query.scope.kind;
    return `${s.revision}.${kind in own ? own[kind as keyof typeof own] : 0}`;
  });
}

export function TrackTable({ query, label, header, empty, album, onSort, onMove, onRemove }: Props) {
  const key = JSON.stringify(query);
  const revision = useListRevision(query);
  const summary = useLoad(() => ipc.summary(query), [JSON.stringify(query.scope), revision]);
  const { at, request } = useRows(key, revision, (o, l) => ipc.tracks(query, o, l));
  const total = summary?.count ?? 0;

  const scroller = useRef<HTMLDivElement>(null);
  const [top, { height: above }] = useSize<HTMLDivElement>();
  const page = useUi((s) => routeKey(s.route));
  const rows = useVirtualizer({
    count: total,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW,
    overscan: 8,
    scrollMargin: above + HEADING,
    scrollPaddingStart: HEADING,
  });
  const visible = rows.getVirtualItems();
  const [first, last] = [visible[0]?.index ?? 0, visible.at(-1)?.index ?? 0];
  useEffect(() => request(first, last), [first, last, key, revision, request]);

  const restored = useRef("");
  useEffect(() => {
    if (!total || restored.current === page) return;
    restored.current = page;
    scroller.current?.scrollTo(0, useUi.getState().scroll.get(page) ?? 0);
  }, [total, page]);

  const [chosen, setChosen] = useState<ReadonlySet<number>>(new Set());
  const [cursor, setCursor] = useState(-1);
  const anchor = useRef(0);
  useEffect(() => {
    setChosen(new Set());
    setCursor(-1);
  }, [key]);

  const nowPlaying = usePlayer((s) => s.state.current?.trackId);
  const play = (index: number) => void attempt(ipc.playList(query, index));

  const choose = (index: number, e: { shiftKey: boolean; ctrlKey: boolean }) => {
    setCursor(index);
    if (e.shiftKey) {
      const [a, b] = [Math.min(anchor.current, index), Math.max(anchor.current, index)];
      return setChosen(new Set(Array.from({ length: b - a + 1 }, (_, i) => a + i)));
    }
    anchor.current = index;
    if (!e.ctrlKey) return setChosen(new Set([index]));
    setChosen((old) => {
      const next = new Set(old);
      if (!next.delete(index)) next.add(index);
      return next;
    });
  };

  /** Selected tracks in list order, fetching any that have scrolled out of memory. */
  const gather = async (indexes: ReadonlySet<number>) => {
    const sorted = [...indexes].sort((a, b) => a - b);
    const found = new Map<number, Track>();
    for (const i of sorted) {
      if (found.has(i)) continue;
      const row = at(i);
      if (row) found.set(i, row);
      else (await ipc.tracks(query, i, 500)).forEach((t, n) => found.set(i + n, t));
    }
    return sorted.flatMap((i) => found.get(i) ?? []);
  };

  const openMenu = async (index: number, x: number, y: number) => {
    const picked = chosen.has(index) ? chosen : new Set([index]);
    if (picked !== chosen) {
      setChosen(picked);
      setCursor(index);
      anchor.current = index;
    }
    const tracks = await gather(picked);
    const only = tracks.length === 1 ? tracks[0]! : null;
    const extra: MenuItem[] = [];
    if (onMove && only) {
      extra.push(
        { label: "Move up", apart: true, disabled: index === 0, run: () => move(only, index, index - 1) },
        { label: "Move down", disabled: index >= total - 1, run: () => move(only, index, index + 1) },
      );
    }
    if (onRemove) {
      extra.push({
        label: "Remove from playlist",
        apart: !extra.length,
        run: () => remove(tracks),
      });
    }
    const items = trackMenu(tracks, extra);
    // Playing one row plays on through the list, not just that track.
    if (only) items[0] = { label: "Play now", run: () => play(index) };
    useUi.getState().openMenu({ x, y, items });
  };

  const move = (track: Track, from: number, to: number) => {
    if (!onMove || to === from || to < 0 || to >= total) return;
    onMove(track, to);
    setChosen(new Set([to]));
    setCursor(to);
    anchor.current = to;
  };
  const remove = (tracks: Track[]) => {
    onRemove?.(tracks);
    setChosen(new Set());
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.target !== e.currentTarget || !total) return;
    const screen = Math.max(1, Math.floor((scroller.current?.clientHeight ?? 0) / ROW) - 2);
    const steps: Record<string, number> = {
      ArrowDown: cursor + 1, ArrowUp: cursor - 1, PageDown: cursor + screen, PageUp: cursor - screen,
      Home: 0, End: total - 1,
    };
    const step = steps[e.key];
    if (step !== undefined) {
      if (e.ctrlKey) return;
      const to = Math.min(total - 1, Math.max(0, step));
      const track = cursor >= 0 ? at(cursor) : undefined;
      if (e.altKey && track && onMove) move(track, cursor, to);
      else choose(to, { shiftKey: e.shiftKey, ctrlKey: false });
      rows.scrollToIndex(to);
    } else if (e.key === "Enter" && cursor >= 0) play(cursor);
    else if (e.key === "a" && e.ctrlKey) setChosen(new Set(Array.from({ length: total }, (_, i) => i)));
    else if (e.key === "Escape") setChosen(new Set());
    else if (e.key === "Delete" && onRemove && chosen.size) void gather(chosen).then(remove);
    else if ((e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) && cursor >= 0) {
      const box = scroller.current?.querySelector(`[data-index="${cursor}"]`)?.getBoundingClientRect();
      void openMenu(cursor, (box?.left ?? 0) + 80, (box?.bottom ?? 0) - 8);
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const [dropAt, setDropAt] = useState<number | null>(null);
  const dragged = useRef<{ track: Track; index: number } | null>(null);

  // As the list narrows the album goes first, then the artist moves under the title.
  const frame = "grid items-center gap-3 px-8 grid-cols-[minmax(0,1fr)_3rem_2rem] @lg:gap-4";
  const columns = album
    ? "@lg:grid-cols-[3rem_minmax(0,2fr)_minmax(0,1fr)_4rem_2.25rem_2.25rem]"
    : "@lg:grid-cols-[3rem_minmax(0,2.2fr)_minmax(0,1.3fr)_4rem_2.25rem_2.25rem] @2xl:grid-cols-[3rem_minmax(0,2.2fr)_minmax(0,1.3fr)_minmax(0,1.5fr)_4rem_2.25rem_2.25rem]";
  const heading = useMemo(() => {
    const names: [TrackSort, string][] = album
      ? [["title", "Title"], ["artist", "Artist"], ["duration", "Time"]]
      : [["title", "Title"], ["artist", "Artist"], ["album", "Album"], ["duration", "Time"]];
    return names.map(([sort, name]) => {
      const active = query.sort === sort;
      const Way = query.descending ? ChevronDown : ChevronUp;
      const align = sort === "duration" ? "justify-end" : "";
      return (
        <span
          key={sort}
          role="columnheader"
          aria-sort={active ? (query.descending ? "descending" : "ascending") : undefined}
          className={`min-w-0 ${align} ${sort === "artist" ? "hidden @lg:flex" : sort === "album" ? "hidden @2xl:flex" : "flex"}`}
        >
          {onSort ? (
            <button
              type="button"
              className={`flex items-center gap-1 hover:text-ink ${active ? "text-ink" : ""}`}
              onClick={() => onSort(sort, active && !query.descending)}
            >
              {name}
              {active && <Way className="size-3.5" />}
            </button>
          ) : (
            name
          )}
        </span>
      );
    });
  }, [album, onSort, query.sort, query.descending]);

  return (
    <div
      ref={scroller}
      onScroll={(e) => useUi.getState().scroll.set(page, e.currentTarget.scrollTop)}
      className="@container h-full overflow-y-auto"
    >
      <div ref={top}>{header}</div>
      {summary && total === 0 ? (
        empty
      ) : (
        <div
          role="grid"
          aria-label={label}
          aria-rowcount={total + 1}
          aria-multiselectable
          aria-activedescendant={cursor >= 0 ? `row-${cursor}` : undefined}
          tabIndex={0}
          onKeyDown={onKeyDown}
          className="focus-visible:outline-none [&:focus-visible_[data-cursor]]:outline-2"
        >
          <div
            role="row"
            className={`sticky top-0 z-10 h-9 border-b border-edge bg-cabinet text-xs text-soft ${frame} ${columns}`}
          >
            <span role="columnheader" aria-label="Number" className="hidden @lg:block" />
            {heading}
            <span role="columnheader" aria-label="Favourite" className="hidden @lg:block" />
            <span role="columnheader" aria-label="More" />
          </div>
          <div className="relative" style={{ height: rows.getTotalSize() }}>
            {visible.map(({ index, start }) => {
              const track = at(index);
              const current = track?.id === nowPlaying;
              const away = track && track.status !== 0;
              return (
                <div
                  key={index}
                  id={`row-${index}`}
                  role="row"
                  aria-rowindex={index + 2}
                  aria-selected={chosen.has(index)}
                  data-index={index}
                  data-cursor={cursor === index || undefined}
                  draggable={Boolean(onMove && track)}
                  onDragStart={(e) => {
                    if (!track) return;
                    dragged.current = { track, index };
                    e.dataTransfer.effectAllowed = "move";
                    e.dataTransfer.setData("text/plain", track.title);
                  }}
                  onDragOver={(e) => {
                    if (!dragged.current) return;
                    e.preventDefault();
                    const box = e.currentTarget.getBoundingClientRect();
                    setDropAt(e.clientY > box.top + ROW / 2 ? index + 1 : index);
                  }}
                  onDrop={(e) => {
                    e.preventDefault();
                    const from = dragged.current;
                    if (from && dropAt !== null) move(from.track, from.index, dropAt > from.index ? dropAt - 1 : dropAt);
                  }}
                  onDragEnd={() => {
                    dragged.current = null;
                    setDropAt(null);
                  }}
                  onClick={(e: MouseEvent) => choose(index, e)}
                  onDoubleClick={() => play(index)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    void openMenu(index, e.clientX, e.clientY);
                  }}
                  style={{ transform: `translateY(${start - above - HEADING}px)`, height: ROW }}
                  className={`group absolute inset-x-0 outline-offset-[-2px] outline-amber ${frame} ${columns} ${
                    chosen.has(index) ? "bg-raised" : "hover:bg-plate"
                  } ${dropAt === index ? "shadow-[inset_0_2px_var(--color-amber)]" : ""} ${
                    dropAt === index + 1 ? "shadow-[inset_0_-2px_var(--color-amber)]" : ""
                  }`}
                >
                  {track && (
                    <>
                      <span role="gridcell" className="tabular hidden text-right text-soft @lg:block">
                        {current ? (
                          <span className="ml-auto block h-5 w-[3px] rounded-full bg-amber" title="Playing" />
                        ) : album ? (
                          track.trackNo
                        ) : (
                          (index + 1).toLocaleString()
                        )}
                      </span>
                      <span role="gridcell" className="flex min-w-0 items-center gap-3">
                        {!album && <Artwork hash={track.artwork} className={`size-9 ${away ? "opacity-40" : ""}`} />}
                        <span className="min-w-0">
                          <span className={`block truncate ${current ? "text-amber" : ""} ${away ? "text-soft" : ""}`}>
                            {track.title}
                          </span>
                          {!away && (
                            <span className="block truncate text-xs text-soft @lg:hidden">{track.artist || unknownArtist}</span>
                          )}
                          {away && (
                            <span className="block truncate text-xs text-fault">
                              {track.status === 1 ? "File missing" : "Drive not connected"}
                            </span>
                          )}
                        </span>
                      </span>
                      <span role="gridcell" className="hidden min-w-0 truncate text-soft @lg:block">
                        {track.artistId ? (
                          <Link to={{ name: "artist", id: track.artistId }} tabIndex={-1}>{track.artist}</Link>
                        ) : (
                          unknownArtist
                        )}
                      </span>
                      {!album && (
                        <span role="gridcell" className="hidden min-w-0 truncate text-soft @2xl:block">
                          {track.albumId && (
                            <Link to={{ name: "album", id: track.albumId }} tabIndex={-1}>{track.album}</Link>
                          )}
                        </span>
                      )}
                      <span role="gridcell" className="tabular text-right text-soft">{clock(track.durationMs)}</span>
                      <span role="gridcell" className="hidden @lg:block">
                        <FavouriteButton
                          track={track}
                          className="!size-8 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 aria-pressed:opacity-100"
                        />
                      </span>
                      <span role="gridcell">
                        <IconButton
                          label={`More for ${track.title}`}
                          className="!size-8 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
                          onClick={(e) => {
                            e.stopPropagation();
                            const box = e.currentTarget.getBoundingClientRect();
                            void openMenu(index, box.left, box.bottom + 4);
                          }}
                        >
                          <Ellipsis className="size-4" />
                        </IconButton>
                      </span>
                    </>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
