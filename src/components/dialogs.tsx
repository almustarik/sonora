import { ListMusic } from "lucide-react";
import { type FormEvent, type ReactNode, useEffect, useRef, useState } from "react";
import type { Playlist } from "../lib/bindings/Playlist";
import type { Recovery } from "../lib/bindings/Recovery";
import { count } from "../lib/format";
import { attempt, ipc } from "../lib/ipc";
import { useLibrary } from "../stores/library";
import { useUi } from "../stores/ui";
import { Button } from "./basics";

export function DialogHost() {
  const dialog = useUi((s) => s.dialog);
  return dialog ? <>{dialog}</> : null;
}

function Dialog({ title, children }: { title: string; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  const close = useUi((s) => s.closeDialog);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    ref.current?.showModal();
    return () => before?.focus();
  }, []);
  return (
    <dialog
      ref={ref}
      aria-label={title}
      onClose={close}
      onClick={(e) => e.target === ref.current && close()}
      className="m-auto w-[min(26rem,calc(100vw-3rem))] rounded-lg border border-edge bg-plate p-0 text-ink backdrop:bg-black/55"
    >
      <div className="p-6">
        <h2 className="text-lg">{title}</h2>
        {children}
      </div>
    </dialog>
  );
}

const field =
  "mt-4 h-10 w-full rounded-md border border-edge bg-cabinet px-3 placeholder:text-soft focus-visible:outline-offset-0";

/** Names a new playlist, or renames one. */
export function NameDialog({ playlist, trackIds = [] }: { playlist?: Playlist; trackIds?: number[] }) {
  const [name, setName] = useState(playlist?.name ?? "");
  const { closeDialog, go } = useUi.getState();
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (playlist) {
      if (await attempt(ipc.renamePlaylist(playlist.id, name))) closeDialog();
      return;
    }
    let id = 0;
    if (await attempt(ipc.createPlaylist(name, trackIds).then((made) => { id = made; }))) {
      closeDialog();
      go({ name: "playlist", id });
    }
  };
  return (
    <Dialog title={playlist ? "Rename playlist" : "New playlist"}>
      <form onSubmit={submit}>
        <input
          autoFocus
          aria-label="Playlist name"
          placeholder="Playlist name"
          maxLength={200}
          value={name}
          onChange={(e) => setName(e.target.value)}
          className={field}
        />
        <div className="mt-5 flex justify-end gap-2">
          <Button onClick={closeDialog}>Cancel</Button>
          <Button lit type="submit" disabled={!name.trim()}>
            {playlist ? "Rename" : "Create"}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

export function AddToPlaylistDialog({ trackIds }: { trackIds: number[] }) {
  const playlists = useLibrary((s) => s.playlists);
  const { closeDialog, openDialog, toast } = useUi.getState();
  const add = async (p: Playlist) => {
    if (await attempt(ipc.addToPlaylist(p.id, trackIds))) {
      toast(`Added ${count(trackIds.length, "track")} to ${p.name}.`);
      closeDialog();
    }
  };
  return (
    <Dialog title={`Add ${count(trackIds.length, "track")} to a playlist`}>
      <div className="mt-4 max-h-72 overflow-y-auto">
        {playlists.map((p) => (
          <button
            key={p.id}
            type="button"
            onClick={() => add(p)}
            className="flex h-10 w-full items-center gap-3 rounded-md px-3 text-left hover:bg-raised"
          >
            <ListMusic className="size-4 shrink-0 text-soft" />
            <span className="truncate">{p.name}</span>
            <span className="tabular ml-auto text-soft">{p.trackCount}</span>
          </button>
        ))}
      </div>
      <div className="mt-5 flex justify-end gap-2">
        <Button onClick={closeDialog}>Cancel</Button>
        <Button lit onClick={() => openDialog(<NameDialog trackIds={trackIds} />)}>
          New playlist
        </Button>
      </div>
    </Dialog>
  );
}

export function ConfirmDialog({ title, action, run, children }: {
  title: string;
  action: string;
  run: () => Promise<unknown>;
  children: ReactNode;
}) {
  const close = useUi((s) => s.closeDialog);
  return (
    <Dialog title={title}>
      <p className="mt-3 leading-relaxed text-soft">{children}</p>
      <div className="mt-5 flex justify-end gap-2">
        <Button autoFocus onClick={close}>Cancel</Button>
        <Button lit onClick={async () => (await attempt(run())) && close()}>{action}</Button>
      </div>
    </Dialog>
  );
}

/** Shown once, after the library file was found damaged at start-up. */
export function RecoveryDialog({ recovery }: { recovery: Recovery }) {
  const close = useUi((s) => s.closeDialog);
  const restored = recovery.kind === "restored";
  const when = restored
    ? new Date(recovery.at).toLocaleString(undefined, { dateStyle: "long", timeStyle: "short" })
    : "";
  return (
    <Dialog title={restored ? "Your library was restored" : "Your library had to start again"}>
      <p className="mt-3 leading-relaxed text-soft">
        {restored
          ? `The library file was damaged, so Sonora went back to its copy from ${when}. Playlists, favourites and plays added after that are missing.`
          : "The library file was damaged and there was no copy to go back to. Add your music folder again to rebuild it. Playlists, favourites and history could not be saved."}
      </p>
      <p className="mt-3 leading-relaxed text-soft">Your music files are not affected. The damaged file was kept here:</p>
      <p className="mt-1 break-all select-text">{recovery.kept}</p>
      <div className="mt-5 flex justify-end">
        <Button lit autoFocus onClick={close}>Continue</Button>
      </div>
    </Dialog>
  );
}
