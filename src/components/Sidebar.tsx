import {
  Clock, Disc3, Heart, House, ListMusic, type LucideIcon, MicVocal, Music, Plus, Settings, Shapes,
} from "lucide-react";
import { useLibrary } from "../stores/library";
import { type Route, routeKey, useUi } from "../stores/ui";
import { IconButton } from "./basics";
import { NameDialog } from "./dialogs";
import { playlistMenu } from "./menus";

const LIBRARY: [Route, string, LucideIcon][] = [
  [{ name: "home" }, "Home", House],
  [{ name: "songs" }, "Songs", Music],
  [{ name: "albums" }, "Albums", Disc3],
  [{ name: "artists" }, "Artists", MicVocal],
  [{ name: "genres" }, "Genres", Shapes],
];
const YOURS: [Route, string, LucideIcon][] = [
  [{ name: "favourites" }, "Favourites", Heart],
  [{ name: "history" }, "Recently played", Clock],
];

function Item({ to, label, icon: Icon, onContextMenu }: {
  to: Route;
  label: string;
  icon: LucideIcon;
  onContextMenu?: (e: React.MouseEvent) => void;
}) {
  const active = useUi((s) => routeKey(s.route) === routeKey(to));
  const go = useUi((s) => s.go);
  return (
    <button
      type="button"
      aria-current={active ? "page" : undefined}
      onClick={() => go(to)}
      onContextMenu={onContextMenu}
      className={`relative flex h-9 w-full items-center gap-3 rounded-md pr-3 pl-4 text-left transition-colors hover:bg-plate hover:text-ink ${active ? "font-medium text-ink" : "text-soft"}`}
    >
      {active && <span className="absolute left-0 h-5 w-[3px] rounded-full bg-amber" />}
      <Icon className="size-4 shrink-0" />
      <span className="truncate">{label}</span>
    </button>
  );
}

export function Sidebar() {
  const playlists = useLibrary((s) => s.playlists);
  const scan = useLibrary((s) => s.scan);
  const { openDialog, openMenu } = useUi.getState();
  return (
    <nav aria-label="Library" className="flex min-h-0 flex-col gap-5 overflow-y-auto px-3 pt-5 pb-3">
      <p className="px-4 text-xl font-semibold [font-stretch:125%]">Sonora</p>
      <div>{LIBRARY.map(([to, label, icon]) => <Item key={label} {...{ to, label, icon }} />)}</div>
      <div>{YOURS.map(([to, label, icon]) => <Item key={label} {...{ to, label, icon }} />)}</div>
      <div>
        <div className="flex items-center justify-between pl-4">
          <h2 className="text-[0.875rem]">Playlists</h2>
          <IconButton
            label="New playlist"
            className="size-8"
            onClick={() => openDialog(<NameDialog />)}
          >
            <Plus className="size-4" />
          </IconButton>
        </div>
        {playlists.map((p) => (
          <Item
            key={p.id}
            to={{ name: "playlist", id: p.id }}
            label={p.name}
            icon={ListMusic}
            onContextMenu={(e) => {
              e.preventDefault();
              openMenu({ x: e.clientX, y: e.clientY, items: playlistMenu(p) });
            }}
          />
        ))}
      </div>
      <div className="mt-auto">
        {scan && (
          <p role="status" className="tabular px-4 pb-2 text-xs text-soft">
            {scan.phase === "finding"
              ? `Finding music, ${scan.done.toLocaleString()} files so far`
              : `Reading ${scan.done.toLocaleString()} of ${scan.total.toLocaleString()} files`}
          </p>
        )}
        <Item to={{ name: "settings" }} label="Settings" icon={Settings} />
      </div>
    </nav>
  );
}
