import { useVirtualizer } from "@tanstack/react-virtual";
import { type MouseEvent, type ReactNode, useEffect, useRef } from "react";
import type { Album } from "../lib/bindings/Album";
import type { Artist } from "../lib/bindings/Artist";
import { count, unknownArtist } from "../lib/format";
import { useRows, useSize } from "../lib/hooks";
import { attempt, ipc } from "../lib/ipc";
import { type Route, routeKey, useUi } from "../stores/ui";
import { Artwork } from "./basics";
import { listMenu } from "./menus";

const GAP = 24;
const TEXT = 62;
const MIN = 168;

export interface Card {
  key: string;
  to: Route;
  title: string;
  detail: string;
  artwork: string | null;
  round?: boolean;
  play: () => void;
  menu: (e: MouseEvent) => void;
}

export function albumCard(album: Album): Card {
  const query = { scope: { kind: "album", id: album.id }, sort: "natural", descending: false } as const;
  return {
    key: `album-${album.id}`,
    to: { name: "album", id: album.id },
    title: album.title,
    detail: [album.artist ?? unknownArtist, album.year].filter(Boolean).join(", "),
    artwork: album.artwork,
    play: () => void attempt(ipc.playList(query, null)),
    menu: (e) => useUi.getState().openMenu({ x: e.clientX, y: e.clientY, items: listMenu(query, album.title) }),
  };
}

export function artistCard(artist: Artist): Card {
  const query = { scope: { kind: "artist", id: artist.id }, sort: "natural", descending: false } as const;
  return {
    key: `artist-${artist.id}`,
    to: { name: "artist", id: artist.id },
    title: artist.name,
    detail: artist.albumCount ? count(artist.albumCount, "album") : count(artist.trackCount, "track"),
    artwork: artist.artwork,
    round: true,
    play: () => void attempt(ipc.playList(query, null)),
    menu: (e) => useUi.getState().openMenu({ x: e.clientX, y: e.clientY, items: listMenu(query, artist.name) }),
  };
}

export function CardTile({ card }: { card: Card }) {
  const go = useUi((s) => s.go);
  return (
    <button
      type="button"
      onClick={() => go(card.to)}
      onContextMenu={(e) => {
        e.preventDefault();
        card.menu(e);
      }}
      className="group block w-full min-w-0 rounded-[3px] text-left focus-visible:-outline-offset-2"
    >
      <Artwork
        hash={card.artwork}
        large
        className={`aspect-square w-full transition-[filter] group-hover:brightness-110 ${card.round ? "!rounded-full" : ""}`}
      />
      <span className={`mt-2.5 block truncate font-medium ${card.round ? "text-center" : ""}`}>{card.title}</span>
      <span className={`block truncate text-soft ${card.round ? "text-center" : ""}`}>{card.detail}</span>
    </button>
  );
}

/** A short row of cards that never wraps; whatever does not fit is left out. */
export function CardRow({ cards }: { cards: Card[] }) {
  return (
    <div className="grid auto-rows-[0] grid-cols-[repeat(auto-fill,minmax(168px,1fr))] grid-rows-[auto] gap-x-6 overflow-hidden px-8">
      {cards.map((card) => <CardTile key={card.key} card={card} />)}
    </div>
  );
}

/** Every card in a long list, drawing only the rows on screen. */
export function CardGrid<T>({ name, total, revision, fetch, card, header, label }: {
  name: string;
  total: number;
  revision: string | number;
  fetch: (offset: number, limit: number) => Promise<T[]>;
  card: (item: T) => Card;
  header: ReactNode;
  label: string;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const [top, { height: above }] = useSize<HTMLDivElement>();
  const [body, { width }] = useSize<HTMLDivElement>();
  const inner = Math.max(MIN, width - 64);
  const across = Math.max(1, Math.floor((inner + GAP) / (MIN + GAP)));
  const size = (inner - GAP * (across - 1)) / across + TEXT + GAP;
  const { at, request } = useRows(name, revision, fetch);
  const rows = useVirtualizer({
    count: Math.ceil(total / across),
    getScrollElement: () => scroller.current,
    estimateSize: () => size,
    overscan: 2,
    scrollMargin: above,
  });
  useEffect(() => rows.measure(), [size, rows]);
  const visible = rows.getVirtualItems();
  const first = (visible[0]?.index ?? 0) * across;
  const last = Math.min(total - 1, ((visible.at(-1)?.index ?? 0) + 1) * across - 1);
  useEffect(() => request(first, Math.max(first, last)), [first, last, name, revision, request]);

  const page = useUi((s) => routeKey(s.route));
  const restored = useRef(false);
  useEffect(() => {
    if (!total || !width || restored.current) return;
    restored.current = true;
    scroller.current?.scrollTo(0, useUi.getState().scroll.get(page) ?? 0);
  }, [total, width, page]);

  return (
    <div
      ref={scroller}
      onScroll={(e) => useUi.getState().scroll.set(page, e.currentTarget.scrollTop)}
      className="h-full overflow-y-auto"
    >
      <div ref={top}>{header}</div>
      <div ref={body} role="list" aria-label={label} className="relative" style={{ height: rows.getTotalSize() }}>
        {width > 0 && visible.map((row) => (
          <div
            key={row.index}
            className="absolute inset-x-8 grid gap-6"
            style={{
              transform: `translateY(${row.start - above}px)`,
              gridTemplateColumns: `repeat(${across}, minmax(0, 1fr))`,
            }}
          >
            {Array.from({ length: Math.min(across, total - row.index * across) }, (_, n) => {
              const item = at(row.index * across + n);
              return <div key={n} role="listitem">{item && <CardTile card={card(item)} />}</div>;
            })}
          </div>
        ))}
      </div>
    </div>
  );
}
