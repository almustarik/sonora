import { useEffect, useState } from "react";
import { Artwork, Empty, FavouriteButton, PageTitle } from "../components/basics";
import { CardRow, albumCard, artistCard } from "../components/CardGrid";
import { trackMenu } from "../components/menus";
import type { SearchResults } from "../lib/bindings/SearchResults";
import { clock, unknownArtist } from "../lib/format";
import { attempt, ipc } from "../lib/ipc";
import { useLibrary } from "../stores/library";
import { usePlayer } from "../stores/player";
import { useUi } from "../stores/ui";

export function Search({ text }: { text: string }) {
  const revision = useLibrary((s) => s.revision);
  const [found, setFound] = useState<{ text: string; results: SearchResults } | null>(null);
  const nowPlaying = usePlayer((s) => s.state.current?.trackId);
  useEffect(() => {
    let current = true;
    // No typing delay: a search takes about 20 ms at 100,000 tracks, and late answers are dropped.
    ipc.search(text).then((results) => current && setFound({ text, results }), () => {});
    return () => {
      current = false;
    };
  }, [text, revision]);

  if (!found) return null;
  const { tracks, albums, artists } = found.results;
  const ids = tracks.map((t) => t.id);
  if (!tracks.length && !albums.length && !artists.length) {
    return (
      <Empty title={`Nothing matches “${found.text}”`}>
        Try fewer letters, or part of an artist, album or track name.
      </Empty>
    );
  }
  return (
    <div className="h-full overflow-y-auto pb-10" data-testid="results" data-for={found.text}>
      <PageTitle title={`Results for “${found.text}”`} />
      {artists.length > 0 && (
        <section className="pb-7">
          <h2 className="px-8 pb-3 text-lg">Artists</h2>
          <CardRow cards={artists.map(artistCard)} />
        </section>
      )}
      {albums.length > 0 && (
        <section className="pb-7">
          <h2 className="px-8 pb-3 text-lg">Albums</h2>
          <CardRow cards={albums.map(albumCard)} />
        </section>
      )}
      {tracks.length > 0 && (
        <section>
          <h2 className="px-8 pb-2 text-lg">Tracks</h2>
          <ul>
            {tracks.map((t, index) => (
              <li
                key={t.id}
                className="group flex h-13 items-center gap-3 px-8 hover:bg-plate"
                onContextMenu={(e) => {
                  e.preventDefault();
                  useUi.getState().openMenu({ x: e.clientX, y: e.clientY, items: trackMenu([t]) });
                }}
              >
                <button
                  type="button"
                  aria-label={`Play ${t.title}`}
                  onClick={() => attempt(ipc.playTracks(ids, index))}
                  className="flex min-w-0 flex-1 items-center gap-3 text-left"
                >
                  <Artwork hash={t.artwork} className="size-9" />
                  <span className="min-w-0 flex-1">
                    <span className={`block truncate ${t.id === nowPlaying ? "text-amber" : ""}`}>{t.title}</span>
                    <span className="block truncate text-xs text-soft">
                      {t.artist || unknownArtist}
                      {t.album && `, ${t.album}`}
                    </span>
                  </span>
                  <span className="tabular text-soft">{clock(t.durationMs)}</span>
                </button>
                <FavouriteButton track={t} className="!size-8" />
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
