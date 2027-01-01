import { ChevronLeft, ChevronRight, Search as SearchIcon, X } from "lucide-react";
import { useEffect } from "react";
import { IconButton } from "../components/basics";
import { DialogHost } from "../components/dialogs";
import { MenuHost } from "../components/menus";
import { PlayerBar } from "../components/PlayerBar";
import { QueuePanel } from "../components/QueuePanel";
import { Sidebar } from "../components/Sidebar";
import {
  AlbumPage, Albums, ArtistPage, Artists, Favourites, GenrePage, Genres, History, Home, PlaylistPage, Songs,
} from "../features/pages";
import { Search } from "../features/Search";
import { Settings } from "../features/Settings";
import { type Route, useUi } from "../stores/ui";
import { connect } from "./connect";
import { handleShortcut } from "./shortcuts";

function Page({ route }: { route: Route }) {
  switch (route.name) {
    case "home": return <Home />;
    case "songs": return <Songs />;
    case "albums": return <Albums />;
    case "artists": return <Artists />;
    case "genres": return <Genres />;
    case "favourites": return <Favourites />;
    case "history": return <History />;
    case "settings": return <Settings />;
    case "album": return <AlbumPage key={route.id} id={route.id} />;
    case "artist": return <ArtistPage key={route.id} id={route.id} />;
    case "genre": return <GenrePage key={route.id} id={route.id} />;
    case "playlist": return <PlaylistPage key={route.id} id={route.id} />;
    case "search": return <Search text={route.text} />;
  }
}

function TopBar() {
  const { route, back, forward, go, goBack, goForward } = useUi();
  const text = route.name === "search" ? route.text : "";
  const change = (value: string) => {
    if (value.trim()) go({ name: "search", text: value });
    else if (route.name === "search") goBack();
  };
  return (
    <div className="flex items-center gap-1 px-6 pt-4">
      <IconButton label="Back" disabled={!back.length} onClick={goBack}><ChevronLeft className="size-5" /></IconButton>
      <IconButton label="Forward" disabled={!forward.length} onClick={goForward}>
        <ChevronRight className="size-5" />
      </IconButton>
      <search className="relative ml-2 w-full max-w-md">
        <SearchIcon className="pointer-events-none absolute top-2.5 left-3 size-4 text-soft" />
        <input
          id="search"
          type="text"
          aria-label="Search your library"
          placeholder="Search your library"
          spellCheck={false}
          autoComplete="off"
          value={text}
          onChange={(e) => change(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") change("");
          }}
          className="h-9 w-full rounded-md bg-plate pr-9 pl-9 placeholder:text-soft"
        />
        {text && (
          <IconButton label="Clear search" className="absolute top-0.5 right-0.5 !size-8" onClick={() => change("")}>
            <X className="size-4" />
          </IconButton>
        )}
      </search>
    </div>
  );
}

function Toasts() {
  const { toasts, dismiss } = useUi();
  return (
    <div aria-live="polite" className="pointer-events-none fixed right-6 bottom-32 z-40 flex flex-col items-end gap-2">
      {toasts.map((t) => (
        <div
          key={t.id}
          role={t.tone === "fault" ? "alert" : undefined}
          className={`pointer-events-auto flex max-w-sm items-start gap-2 rounded-lg border bg-raised py-2 pr-2 pl-4 shadow-lg shadow-black/40 ${t.tone === "fault" ? "border-fault" : "border-edge"}`}
        >
          <p className="py-1 leading-snug">{t.text}</p>
          {t.action && (
            <button
              type="button"
              className="rounded px-2 py-1 leading-snug font-medium text-amber hover:bg-edge"
              onClick={() => {
                dismiss(t.id);
                t.action?.run();
              }}
            >
              {t.action.label}
            </button>
          )}
          <IconButton label="Dismiss" className="!size-7" onClick={() => dismiss(t.id)}>
            <X className="size-3.5" />
          </IconButton>
        </div>
      ))}
    </div>
  );
}

export function App() {
  const route = useUi((s) => s.route);
  const queueOpen = useUi((s) => s.queueOpen);
  useEffect(() => {
    connect();
    const quiet = (e: Event) => {
      if (!(e.target as HTMLElement).matches("input")) e.preventDefault();
    };
    addEventListener("keydown", handleShortcut);
    addEventListener("contextmenu", quiet);
    return () => {
      removeEventListener("keydown", handleShortcut);
      removeEventListener("contextmenu", quiet);
    };
  }, []);
  return (
    <div className="grid h-full grid-rows-[minmax(0,1fr)_auto]">
      <div className="grid min-h-0 grid-cols-[11.5rem_minmax(0,1fr)_auto] grid-rows-[minmax(0,1fr)] lg:grid-cols-[13.5rem_minmax(0,1fr)_auto]">
        <Sidebar />
        <main className="flex min-h-0 min-w-0 flex-col border-l border-edge">
          <TopBar />
          <div className="min-h-0 flex-1"><Page route={route} /></div>
        </main>
        {queueOpen && <QueuePanel />}
      </div>
      <PlayerBar />
      <Toasts />
      <MenuHost />
      <DialogHost />
    </div>
  );
}
