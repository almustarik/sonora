import { useVirtualizer } from "@tanstack/react-virtual";
import { X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { clock, count, unknownArtist } from "../lib/format";
import { useRows } from "../lib/hooks";
import { ipc } from "../lib/ipc";
import { useLibrary } from "../stores/library";
import { usePlayer } from "../stores/player";
import { Artwork, Button, IconButton } from "./basics";

const ROW = 52;

export function QueuePanel() {
  const { queueLength, queueRevision, queueIndex, current } = usePlayer((s) => s.state);
  const act = usePlayer((s) => s.act);
  const revision = useLibrary((s) => s.revision);
  const scroller = useRef<HTMLDivElement>(null);
  const { at, request } = useRows("queue", `${queueRevision}.${revision}`, ipc.queuePage);
  const rows = useVirtualizer({
    count: queueLength,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW,
    overscan: 6,
  });
  const visible = rows.getVirtualItems();
  const [first, last] = [visible[0]?.index ?? 0, visible.at(-1)?.index ?? 0];
  useEffect(() => request(first, last), [first, last, queueRevision, revision, request]);
  useEffect(() => {
    if (queueIndex !== null) rows.scrollToIndex(queueIndex, { align: "start" });
    // Only when the track changes, so browsing the queue is left alone.
  }, [queueIndex, rows]);

  const dragged = useRef<{ uid: number; index: number } | null>(null);
  const [dropAt, setDropAt] = useState<number | null>(null);

  return (
    <aside aria-label="Queue" className="flex min-h-0 w-64 shrink-0 lg:w-80 flex-col border-l border-edge">
      <div className="flex items-end justify-between px-5 pt-6 pb-4">
        <div>
          <h2 className="text-lg">Queue</h2>
          <p className="tabular text-soft">{count(queueLength, "track")}</p>
        </div>
        <Button disabled={queueLength < 2} onClick={() => act({ type: "clearOthers" })}>Clear</Button>
      </div>
      {queueLength === 0 && (
        <p className="px-5 leading-relaxed text-soft">
          Play an album or a playlist and its tracks line up here.
        </p>
      )}
      <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto">
        <div role="list" className="relative" style={{ height: rows.getTotalSize() }}>
          {visible.map(({ index, start }) => {
            const entry = at(index);
            if (!entry) return null;
            const { uid } = entry.item;
            const playing = uid === current?.uid;
            const title = entry.track?.title ?? "No longer in your library";
            return (
              <div
                key={uid}
                role="listitem"
                draggable
                onDragStart={(e) => {
                  dragged.current = { uid, index };
                  e.dataTransfer.effectAllowed = "move";
                  e.dataTransfer.setData("text/plain", title);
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
                  if (!from || dropAt === null) return;
                  const to = dropAt > from.index ? dropAt - 1 : dropAt;
                  if (to !== from.index) act({ type: "move", uid: from.uid, to });
                }}
                onDragEnd={() => {
                  dragged.current = null;
                  setDropAt(null);
                }}
                style={{ transform: `translateY(${start}px)`, height: ROW }}
                className={`group absolute inset-x-0 flex items-center gap-1 pr-3 pl-5 hover:bg-plate ${
                  dropAt === index ? "shadow-[inset_0_2px_var(--color-amber)]" : ""
                } ${dropAt === index + 1 ? "shadow-[inset_0_-2px_var(--color-amber)]" : ""}`}
              >
                {playing && <span className="absolute left-1.5 h-6 w-[3px] rounded-full bg-amber" />}
                <button
                  type="button"
                  aria-label={`Play ${title}`}
                  aria-current={playing || undefined}
                  onClick={() => act({ type: "jumpTo", uid })}
                  className={`flex min-w-0 flex-1 items-center gap-3 text-left ${index < (queueIndex ?? 0) ? "opacity-55" : ""}`}
                >
                  <Artwork hash={entry.track?.artwork} className="size-9" />
                  <span className="min-w-0 flex-1">
                    <span className={`block truncate ${playing ? "text-amber" : ""}`}>{title}</span>
                    <span className="block truncate text-xs text-soft">{entry.track?.artist || unknownArtist}</span>
                  </span>
                  <span className="tabular text-xs text-soft">{clock(entry.track?.durationMs ?? 0)}</span>
                </button>
                <IconButton
                  label={`Remove ${title} from the queue`}
                  className="!size-7 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
                  onClick={() => act({ type: "remove", uid })}
                >
                  <X className="size-3.5" />
                </IconButton>
              </div>
            );
          })}
        </div>
      </div>
    </aside>
  );
}
