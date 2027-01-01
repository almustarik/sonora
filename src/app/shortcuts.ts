import { usePlayer } from "../stores/player";
import { useUi } from "../stores/ui";

/** Shown in Settings. */
export const SHORTCUTS: [string, string][] = [
  ["Space", "Play or pause"],
  ["Ctrl + →", "Next track"],
  ["Ctrl + ←", "Previous track"],
  ["Shift + →", "Forward 10 seconds"],
  ["Shift + ←", "Back 10 seconds"],
  ["Ctrl + ↑", "Louder"],
  ["Ctrl + ↓", "Quieter"],
  ["Ctrl + M", "Mute"],
  ["Ctrl + F", "Search"],
  ["Ctrl + Q", "Show or hide the queue"],
  ["Alt + ←", "Back a page"],
  ["Alt + →", "Forward a page"],
  ["Enter", "Play the selected track"],
  ["Alt + ↑ or ↓", "Move a track within a playlist"],
  ["Delete", "Remove tracks from a playlist"],
];

const SEEK_MS = 10_000;

export function handleShortcut(e: KeyboardEvent) {
  const target = e.target as HTMLElement;
  const range = target instanceof HTMLInputElement && target.type === "range";
  const typing = !range && target.matches("input, textarea, select, [contenteditable]");
  if (document.querySelector("dialog[open]")) return;
  const { state, act, setVolume, toggleMute } = usePlayer.getState();
  const ui = useUi.getState();
  const combo = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.key.length === 1 ? e.key.toLowerCase() : e.key]
    .filter(Boolean)
    .join("+");
  const seek = (by: number) =>
    state.current && act({ type: "seek", positionMs: Math.max(0, Math.round(state.positionMs + by)) });

  const anywhere: Record<string, () => unknown> = {
    "Ctrl+f": () => document.querySelector<HTMLInputElement>("#search")?.select(),
    "Ctrl+q": ui.toggleQueue,
    "Ctrl+m": toggleMute,
    "Alt+ArrowLeft": ui.goBack,
    "Alt+ArrowRight": ui.goForward,
  };
  const outsideText: Record<string, () => unknown> = {
    "Ctrl+ArrowRight": () => act({ type: "next" }),
    "Ctrl+ArrowLeft": () => act({ type: "previous" }),
    "Shift+ArrowRight": () => seek(SEEK_MS),
    "Shift+ArrowLeft": () => seek(-SEEK_MS),
    "Ctrl+ArrowUp": () => setVolume(state.volume + 0.05),
    "Ctrl+ArrowDown": () => setVolume(state.volume - 0.05),
  };
  // Space belongs to a focused button; everywhere else it plays and pauses.
  if (!target.matches("button, a")) outsideText[" "] = () => state.current && act({ type: "toggle" });

  const run = anywhere[combo] ?? (typing ? undefined : outsideText[combo]);
  if (!run) return;
  e.preventDefault();
  run();
}
