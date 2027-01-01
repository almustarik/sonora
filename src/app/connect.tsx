import { listen } from "@tauri-apps/api/event";
import type { PlayerEvent } from "../lib/bindings/PlayerEvent";
import type { ScanEvent } from "../lib/bindings/ScanEvent";
import { RecoveryDialog } from "../components/dialogs";
import { attempt, ipc } from "../lib/ipc";
import { useLibrary } from "../stores/library";
import { usePlayer } from "../stores/player";
import { useUi } from "../stores/ui";

let connected = false;

/** Wires backend events to the stores. Nothing polls. */
export function connect() {
  if (connected) return;
  connected = true;
  const library = useLibrary.getState();
  const player = usePlayer.getState();
  const ready = Promise.all([
    listen<PlayerEvent>("player", (e) => player.receive(e.payload)),
    listen<ScanEvent>("scan", (e) => library.receiveScan(e.payload)),
    listen("library-changed", () => {
      library.libraryChanged();
      player.refreshTrack();
    }),
    listen("playlists-changed", () => library.refreshPlaylists()),
    listen<[number, boolean]>("favourite-changed", (e) => library.favouriteChanged(...e.payload)),
    listen("history-changed", () =>
      useLibrary.setState((s) => ({ historyRevision: s.historyRevision + 1 })),
    ),
  ]);
  void ready.then(async () => {
    player.adopt(await ipc.playerState());
    library.refreshPlaylists();
    const recovery = await ipc.takeRecovery();
    if (recovery) useUi.getState().openDialog(<RecoveryDialog recovery={recovery} />);
    if (await ipc.takeFaults()) {
      useUi.getState().toast("Sonora ran into a problem last time. A report was saved on this computer.", "fault", {
        label: "Show",
        run: () => void attempt(ipc.showLogs()),
      });
    }
    // Pick up anything that changed while Sonora was closed.
    await attempt(ipc.rescan());
  });
}
