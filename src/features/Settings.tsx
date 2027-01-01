import { FolderPlus, RefreshCw } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Button, PageTitle } from "../components/basics";
import { SoundControls } from "../components/Equaliser";
import { ConfirmDialog } from "../components/dialogs";
import { SHORTCUTS } from "../app/shortcuts";
import { count } from "../lib/format";
import { useLoad } from "../lib/hooks";
import { attempt, ipc } from "../lib/ipc";
import { useLibrary } from "../stores/library";
import { useUi } from "../stores/ui";
import { Select, chooseFolder } from "./pages";


function Section({ title, about, children }: { title: string; about?: string; children: ReactNode }) {
  return (
    <section className="max-w-3xl px-8 pb-10">
      <h2 className="text-lg">{title}</h2>
      {about && <p className="mt-1 max-w-[68ch] leading-relaxed text-soft">{about}</p>}
      <div className="mt-4">{children}</div>
    </section>
  );
}

export function Settings() {
  const revision = useLibrary((s) => s.revision);
  const scan = useLibrary((s) => s.scan);
  const { openDialog, toast } = useUi.getState();
  const folders = useLoad(ipc.folders, [revision]);
  const info = useLoad(ipc.appInfo, []);
  const [outputRevision, setOutputRevision] = useState(0);
  const outputs = useLoad(ipc.outputDevices, [outputRevision]);

  return (
    <div className="h-full overflow-y-auto">
      <PageTitle title="Settings" />
      <Section
        title="Music folders"
        about="Sonora checks these for changes each time it starts. It only reads your files. It never changes, moves or deletes them."
      >
        <ul className="divide-y divide-edge border-y border-edge empty:hidden">
          {folders?.map((f) => (
            <li key={f.id} className="flex items-center gap-4 py-3">
              <div className="min-w-0 flex-1 select-text">
                <p className="truncate" title={f.path}>{f.path}</p>
                <p className="tabular text-soft">
                  {count(f.trackCount, "track")}
                  {f.missingCount > 0 && `, ${f.missingCount.toLocaleString()} missing`}
                  {!f.online && <span className="text-fault">. Can't be reached right now</span>}
                </p>
              </div>
              <Button
                aria-label={`Remove ${f.path}`}
                onClick={() =>
                  openDialog(
                    <ConfirmDialog
                      title="Remove this folder?"
                      action="Remove folder"
                      run={async () => {
                        await ipc.removeFolder(f.id);
                        toast("Folder removed.", "plain", {
                          label: "Undo",
                          run: () => void attempt(ipc.addFolder(f.path)),
                        });
                      }}
                    >
                      Its {count(f.trackCount, "track")} leave your library and playlists. The files on disk are not
                      touched. If you add the music again, its favourites, history and playlist places come back.
                    </ConfirmDialog>,
                  )
                }
              >
                Remove
              </Button>
            </li>
          ))}
        </ul>
        <div className="mt-4 flex flex-wrap gap-2">
          <Button lit onClick={chooseFolder}><FolderPlus className="size-4" /> Add a folder</Button>
          {scan ? (
            <Button onClick={() => attempt(ipc.cancelScan())}>Stop scanning</Button>
          ) : (
            <Button disabled={!folders?.length} onClick={() => attempt(ipc.rescan())}>
              <RefreshCw className="size-4" /> Check for changes
            </Button>
          )}
        </div>
      </Section>

      <Section title="Sound output">
        <label className="flex flex-wrap items-center gap-3">
          <span className="text-soft">Play through</span>
          <Select
            value={outputs?.chosen ?? ""}
            onChange={async (id) => {
              await attempt(ipc.setOutputDevice(id || null));
              setOutputRevision((n) => n + 1);
            }}
          >
            <option value="">Windows default</option>
            {outputs?.devices.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
            {outputs?.chosen && !outputs.devices.some((d) => d.id === outputs.chosen) && (
              <option value={outputs.chosen}>Chosen output, not connected</option>
            )}
          </Select>
        </label>
      </Section>

      <Section title="Sound">
        <SoundControls />
      </Section>

      <Section title="Listening history" about="Kept on this computer and sent nowhere.">
        <Button
          onClick={() =>
            openDialog(
              <ConfirmDialog
                title="Clear listening history?"
                action="Clear history"
                run={async () => {
                  await ipc.clearHistory();
                  toast("Listening history cleared.");
                }}
              >
                Recently played will be empty. This can't be undone.
              </ConfirmDialog>,
            )
          }
        >
          Clear history
        </Button>
      </Section>

      <Section title="Keyboard shortcuts">
        <dl className="grid max-w-xl grid-cols-[1fr_auto] gap-y-2">
          {SHORTCUTS.map(([keys, what]) => (
            <div key={keys} className="contents">
              <dt className="text-soft">{what}</dt>
              <dd className="tabular text-right">{keys}</dd>
            </div>
          ))}
        </dl>
      </Section>

      <Section title="About">
        <p className="text-soft select-text">{info && `Sonora ${info.version}`}</p>
        <p className="mt-1 max-w-[68ch] leading-relaxed text-soft">
          Built with open-source software. Its licences are in THIRD-PARTY-NOTICES.txt, in the folder where Sonora is
          installed.
        </p>
        <h3 className="mt-6 font-semibold">If something goes wrong</h3>
        <p className="mt-1 max-w-[68ch] leading-relaxed text-soft">
          Sonora keeps logs and problem reports on this computer. They can include file and folder names, and are never
          sent unless you choose to share them.
        </p>
        <Button className="mt-3" onClick={() => attempt(ipc.showLogs())}>Open the logs folder</Button>
      </Section>
    </div>
  );
}
