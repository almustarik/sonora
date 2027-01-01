import type { ReactNode } from "react";
import { create } from "zustand";

export type Route =
  | { name: "home" | "songs" | "albums" | "artists" | "genres" | "favourites" | "history" | "settings" }
  | { name: "album" | "artist" | "genre" | "playlist"; id: number }
  | { name: "search"; text: string };

export interface Toast {
  id: number;
  text: string;
  tone: "plain" | "fault";
  action?: { label: string; run: () => void };
}

export interface MenuItem {
  label: string;
  run: () => void;
  disabled?: boolean;
  /** Draws a line above this item. */
  apart?: boolean;
}

export interface Menu {
  x: number;
  y: number;
  items: MenuItem[];
}

interface Ui {
  back: Route[];
  route: Route;
  forward: Route[];
  /** Scroll offsets, so going back returns to the same place. */
  scroll: Map<string, number>;
  queueOpen: boolean;
  menu: Menu | null;
  dialog: ReactNode;
  toasts: Toast[];

  go: (route: Route) => void;
  goBack: () => void;
  goForward: () => void;
  toggleQueue: () => void;
  openMenu: (menu: Menu) => void;
  closeMenu: () => void;
  openDialog: (dialog: ReactNode) => void;
  closeDialog: () => void;
  toast: (text: string, tone?: Toast["tone"], action?: Toast["action"]) => void;
  dismiss: (id: number) => void;
}

export const routeKey = (route: Route) => JSON.stringify(route);

let nextToast = 0;
const MAX_HISTORY = 50;

export const useUi = create<Ui>((set, get) => ({
  back: [],
  route: { name: "home" },
  forward: [],
  scroll: new Map(),
  queueOpen: false,
  menu: null,
  dialog: null,
  toasts: [],

  go: (route) =>
    set((s) => {
      if (routeKey(s.route) === routeKey(route)) return s;
      // Typing in the search box refines one page rather than adding many.
      if (s.route.name === "search" && route.name === "search") return { route };
      s.scroll.delete(routeKey(route));
      return { route, back: [...s.back, s.route].slice(-MAX_HISTORY), forward: [] };
    }),
  goBack: () =>
    set((s) => {
      const route = s.back.at(-1);
      return route ? { route, back: s.back.slice(0, -1), forward: [s.route, ...s.forward] } : s;
    }),
  goForward: () =>
    set((s) => {
      const [route, ...forward] = s.forward;
      return route ? { route, forward, back: [...s.back, s.route] } : s;
    }),
  toggleQueue: () => set((s) => ({ queueOpen: !s.queueOpen })),
  openMenu: (menu) => set({ menu }),
  closeMenu: () => set({ menu: null }),
  openDialog: (dialog) => set({ dialog, menu: null }),
  closeDialog: () => set({ dialog: null }),
  toast: (text, tone = "plain", action) => {
    const id = ++nextToast;
    set((s) => ({ toasts: [...s.toasts.filter((t) => t.text !== text), { id, text, tone, action }].slice(-3) }));
    setTimeout(() => get().dismiss(id), action ? 12_000 : tone === "fault" ? 8000 : 4000);
  },
  dismiss: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),
}));
