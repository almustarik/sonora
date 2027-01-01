import { open } from "@tauri-apps/plugin-dialog";
import { FolderPlus, Play, Shuffle } from "lucide-react";
import { type ReactNode, useState } from "react";
import type { AlbumSort } from "../lib/bindings/AlbumSort";
import type { TrackQuery } from "../lib/bindings/TrackQuery";
import type { TrackScope } from "../lib/bindings/TrackScope";
import type { TrackSort } from "../lib/bindings/TrackSort";
import { Artwork, Button, Empty, Link, PageTitle } from "../components/basics";
import { CardGrid, CardRow, CardTile, albumCard, artistCard } from "../components/CardGrid";
import { playlistMenu } from "../components/menus";
import { TrackTable, useListRevision } from "../components/TrackTable";
import { count, span, unknownArtist } from "../lib/format";
import { useLoad } from "../lib/hooks";
import { attempt, ipc } from "../lib/ipc";
import { useLibrary } from "../stores/library";
import { usePlayer } from "../stores/player";
import { useUi } from "../stores/ui";

export async function chooseFolder() {
  const path = await open({ directory: true, title: "Choose a music folder" });
  if (typeof path === "string") await attempt(ipc.addFolder(path));
}

const naturally = (scope: TrackScope): TrackQuery => ({ scope, sort: "natural", descending: false });

function PlayButtons({ query, disabled }: { query: TrackQuery; disabled: boolean }) {
  const shuffled = async () => {
    await ipc.player({ type: "shuffle", on: true });
    await ipc.playList(query, null);
  };
  const inOrder = async () => {
    if (usePlayer.getState().state.shuffle) await ipc.player({ type: "shuffle", on: false });
    await ipc.playList(query, 0);
  };
  return (
    <>
      <Button lit disabled={disabled} onClick={() => attempt(inOrder())}>
        <Play className="size-4" fill="currentColor" strokeWidth={0} /> Play
      </Button>
      <Button disabled={disabled} onClick={() => attempt(shuffled())}>
        <Shuffle className="size-4" /> Shuffle
      </Button>
    </>
  );
}

function NoMusic() {
  const scan = useLibrary((s) => s.scan);
  return (
    <div className="px-8 py-14">
      <h1 className="text-[2.5rem] leading-tight">{scan ? "Reading your music" : "Bring in your music"}</h1>
      <p className="mt-4 max-w-[52ch] text-base leading-relaxed text-soft">
        {scan
          ? "Albums appear here as they are found. You can start playing straight away."
          : "Choose the folder where you keep it. Sonora reads the files where they are and never changes, moves or uploads them."}
      </p>
      {!scan && (
        <Button lit className="mt-8 h-11 px-5 text-base" onClick={chooseFolder}>
          <FolderPlus className="size-5" /> Choose a folder
        </Button>
      )}
    </div>
  );
}

/** A list of tracks with a plain title above it. */
function TrackPage({ title, scope, sorts, empty, buttons = true, children, ...rest }: {
  title: string;
  scope: TrackScope;
  sorts?: boolean;
  empty: ReactNode;
  buttons?: boolean;
  children?: ReactNode;
} & Pick<Parameters<typeof TrackTable>[0], "onMove" | "onRemove">) {
  const [order, setOrder] = useState<{ sort: TrackSort; descending: boolean }>(
    sorts ? { sort: "title", descending: false } : { sort: "natural", descending: false },
  );
  const query = { scope, ...order };
  const revision = useListRevision(query);
  const summary = useLoad(() => ipc.summary(query), [JSON.stringify(scope), revision]);
  return (
    <TrackTable
      query={query}
      label={title}
      empty={empty}
      onSort={sorts ? (sort, descending) => setOrder({ sort, descending }) : undefined}
      header={
        <PageTitle
          title={title}
          detail={summary && summary.count > 0 && `${count(summary.count, "track")}, ${span(summary.durationMs)}`}
        >
          {children}
          {buttons && <PlayButtons query={query} disabled={!summary?.count} />}
        </PageTitle>
      }
      {...rest}
    />
  );
}

export function Home() {
  const revision = useLibrary((s) => s.revision);
  const history = useLibrary((s) => s.historyRevision);
  const counts = useLoad(ipc.counts, [revision]);
  const added = useLoad(() => ipc.albums("added", true, 0, 12), [revision]);
  const recent = useLoad(() => ipc.tracks(naturally({ kind: "history" }), 0, 60), [revision, history]);
  if (!counts) return null;
  if (counts.tracks === 0) return <NoMusic />;
  const albums = new Map(
    (recent ?? []).flatMap((t) =>
      t.albumId === null
        ? []
        : [[t.albumId, { id: t.albumId, title: t.album, artist: t.artist || null, artistId: t.artistId, year: t.year, artwork: t.artwork, trackCount: 0 }] as const],
    ).reverse(),
  );
  const played = [...albums.values()].reverse().slice(0, 12);
  return (
    <div className="h-full overflow-y-auto pb-10">
      <PageTitle
        title="Home"
        detail={`${count(counts.tracks, "track")} on ${count(counts.albums, "album")} by ${count(counts.artists, "artist")}`}
      >
        <PlayButtons query={naturally({ kind: "all" })} disabled={false} />
      </PageTitle>
      {played.length > 0 && (
        <section className="mt-3 mb-9">
          <h2 className="px-8 pb-3 text-lg">Played recently</h2>
          <CardRow cards={played.map(albumCard)} />
        </section>
      )}
      {!!added?.length && (
        <section className="mt-3">
          <h2 className="px-8 pb-3 text-lg">New in your library</h2>
          <CardRow cards={added.map(albumCard)} />
        </section>
      )}
    </div>
  );
}

export const Songs = () => <TrackPage title="Songs" scope={{ kind: "all" }} sorts empty={<NoMusic />} />;

export const Favourites = () => (
  <TrackPage
    title="Favourites"
    scope={{ kind: "favourites" }}
    empty={<Empty title="No favourites yet">Press the heart beside a track and it is kept here, newest first.</Empty>}
  />
);

export const History = () => (
  <TrackPage
    title="Recently played"
    scope={{ kind: "history" }}
    empty={
      <Empty title="Nothing played yet">
        Tracks appear here once you have heard half of them, or 30 seconds. This stays on your computer.
      </Empty>
    }
  />
);

const ALBUM_SORTS: [AlbumSort, string, boolean][] = [
  ["title", "Title", false],
  ["artist", "Artist", false],
  ["year", "Newest release", true],
  ["added", "Recently added", true],
];

export function Albums() {
  const [chosen, setChosen] = useState<AlbumSort>("title");
  const revision = useLibrary((s) => s.revision);
  const counts = useLoad(ipc.counts, [revision]);
  const descending = ALBUM_SORTS.find(([sort]) => sort === chosen)?.[2] ?? false;
  if (!counts) return null;
  if (counts.albums === 0) {
    return counts.tracks === 0 ? <NoMusic /> : (
      <Empty title="No albums">Your tracks have no album tags, so they are listed under Songs.</Empty>
    );
  }
  return (
    <CardGrid
      key={chosen}
      name={`albums-${chosen}`}
      label="Albums"
      total={counts.albums}
      revision={revision}
      fetch={(o, l) => ipc.albums(chosen, descending, o, l)}
      card={albumCard}
      header={
        <PageTitle title="Albums" detail={count(counts.albums, "album")}>
          <label className="flex items-center gap-2 text-soft">
            Sort by
            <Select value={chosen} onChange={(v) => setChosen(v as AlbumSort)}>
              {ALBUM_SORTS.map(([sort, name]) => <option key={sort} value={sort}>{name}</option>)}
            </Select>
          </label>
        </PageTitle>
      }
    />
  );
}

export function Select({ value, onChange, children }: {
  value: string;
  onChange: (value: string) => void;
  children: ReactNode;
}) {
  return (
    <select
      value={value}
      onChange={(e) => onChange(e.target.value)}
      className="h-9 max-w-[min(20rem,100%)] rounded-md border border-edge bg-plate px-2 text-ink"
    >
      {children}
    </select>
  );
}

export function Artists() {
  const revision = useLibrary((s) => s.revision);
  const counts = useLoad(ipc.counts, [revision]);
  if (!counts) return null;
  if (counts.artists === 0) {
    return counts.tracks === 0 ? <NoMusic /> : (
      <Empty title="No artists">Your tracks have no artist tags, so they are listed under Songs.</Empty>
    );
  }
  return (
    <CardGrid
      name="artists"
      label="Artists"
      total={counts.artists}
      revision={revision}
      fetch={ipc.artists}
      card={artistCard}
      header={<PageTitle title="Artists" detail={count(counts.artists, "artist")} />}
    />
  );
}

export function Genres() {
  const revision = useLibrary((s) => s.revision);
  const genres = useLoad(ipc.genres, [revision]);
  const go = useUi((s) => s.go);
  if (!genres) return null;
  return (
    <div className="h-full overflow-y-auto pb-10">
      <PageTitle title="Genres" detail={genres.length > 0 && count(genres.length, "genre")} />
      {genres.length === 0 && <Empty title="No genres">None of your tracks have a genre tag.</Empty>}
      <ul className="columns-[15rem] gap-6 px-5">
        {genres.map((g) => (
          <li key={g.id} className="break-inside-avoid">
            <button
              type="button"
              onClick={() => go({ name: "genre", id: g.id })}
              className="flex h-10 w-full items-center justify-between gap-3 rounded-md px-3 text-left hover:bg-plate"
            >
              <span className="truncate text-base">{g.name}</span>
              <span className="tabular text-soft">{g.trackCount.toLocaleString()}</span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

const Gone = ({ what }: { what: string }) => (
  <Empty title={`This ${what} is no longer in your library`}>It may have been removed, or its tags changed.</Empty>
);

export function GenrePage({ id }: { id: number }) {
  const revision = useLibrary((s) => s.revision);
  const genres = useLoad(ipc.genres, [revision]);
  const genre = genres?.find((g) => g.id === id);
  if (!genres) return null;
  return genre ? <TrackPage title={genre.name} scope={{ kind: "genre", id }} empty={null} /> : <Gone what="genre" />;
}

export function AlbumPage({ id }: { id: number }) {
  const revision = useLibrary((s) => s.revision);
  const query = naturally({ kind: "album", id });
  const album = useLoad(() => ipc.album(id), [id, revision]);
  const summary = useLoad(() => ipc.summary(query), [id, revision]);
  if (album === undefined) return null;
  if (album === null) return <Gone what="album" />;
  return (
    <TrackTable
      album
      query={query}
      label={album.title}
      empty={null}
      header={
        <header className="flex flex-wrap items-end gap-7 px-8 pt-6 pb-7">
          <Artwork hash={album.artwork} large className="size-56 max-[900px]:size-36" />
          <div className="min-w-0">
            <h1 className="line-clamp-3 text-[2.25rem] leading-[1.15] text-balance">{album.title}</h1>
            {album.artistId ? (
              <Link to={{ name: "artist", id: album.artistId }} className="mt-2 text-base">{album.artist}</Link>
            ) : (
              <p className="mt-2 text-base">{unknownArtist}</p>
            )}
            <p className="tabular mt-1 text-soft">
              {[album.year, count(album.trackCount, "track"), summary && span(summary.durationMs)].filter(Boolean).join(", ")}
            </p>
            <div className="mt-5 flex gap-2"><PlayButtons query={query} disabled={!album.trackCount} /></div>
          </div>
        </header>
      }
    />
  );
}

export function ArtistPage({ id }: { id: number }) {
  const revision = useLibrary((s) => s.revision);
  const query = naturally({ kind: "artist", id });
  const artist = useLoad(() => ipc.artist(id), [id, revision]);
  const albums = useLoad(() => ipc.artistAlbums(id), [id, revision]);
  const summary = useLoad(() => ipc.summary(query), [id, revision]);
  if (artist === undefined) return null;
  if (artist === null) return <Gone what="artist" />;
  return (
    <TrackTable
      query={query}
      label={`Tracks by ${artist.name}`}
      empty={null}
      header={
        <>
          <PageTitle
            title={artist.name}
            detail={summary && `${count(summary.count, "track")}, ${span(summary.durationMs)}`}
          >
            <PlayButtons query={query} disabled={!summary?.count} />
          </PageTitle>
          {!!albums?.length && (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(168px,1fr))] gap-6 px-8 pt-1 pb-8">
              {albums.map((a) => <CardTile key={a.id} card={albumCard(a)} />)}
            </div>
          )}
        </>
      }
    />
  );
}

export function PlaylistPage({ id }: { id: number }) {
  const playlists = useLibrary((s) => s.playlists);
  const loaded = useLibrary((s) => s.playlistRevision > 0);
  const openMenu = useUi((s) => s.openMenu);
  const playlist = playlists.find((p) => p.id === id);
  if (!playlist) return loaded ? <Gone what="playlist" /> : null;
  return (
    <TrackPage
      title={playlist.name}
      scope={{ kind: "playlist", id }}
      onMove={(track, to) => track.entryId !== null && void attempt(ipc.moveInPlaylist(id, track.entryId, to))}
      onRemove={(tracks) =>
        void attempt(ipc.removeFromPlaylist(id, tracks.flatMap((t) => t.entryId ?? [])))
      }
      empty={
        <Empty title="This playlist is empty">
          Right-click any track and choose Add to playlist.
        </Empty>
      }
    >
      <Button
        onClick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          openMenu({ x: box.left, y: box.bottom + 4, items: playlistMenu(playlist).slice(1) });
        }}
      >
        More
      </Button>
    </TrackPage>
  );
}
