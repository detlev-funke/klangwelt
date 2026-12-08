// Windows of Klangwelt and their default layout in the docking system.

import "./components/tracks.js";
import "./components/timeline.js";
import "./components/inspector.js";
import "./components/help.js";
import "./components/studio.js";
import { Dock, type Layout, type PanelDef, split, stack } from "./dock.js";
import { dropdown, h, icon } from "./dom.js";
import { t } from "./i18n.js";
import { effect } from "./signals.js";
import { chatUnread, libraryBusy, panelEmphasis, panelRequest, visiblePanels } from "./store.js";
import { density } from "./uiprefs.js";

function panel(tab: string): HTMLElement {
  const el = document.createElement("kw-panel");
  el.setAttribute("tab", tab);
  return el;
}

const PANELS: PanelDef[] = [
  {
    id: "spuren", title: t("Tracks"), icon: "wave", closable: false, minWidth: 520, minHeight: 200,
    create: () => {
      const ws = h("main", { class: "workspace" }, document.createElement("kw-tracks"), document.createElement("kw-timeline"));
      // narrow window (phone): the track headers become a slim column (styles.css ".workspace.narrow")
      new ResizeObserver(() => {
        if (ws.clientWidth) ws.classList.toggle("narrow", ws.clientWidth <= 600);
      }).observe(ws);
      return ws;
    },
  },
  { id: "clip", title: t("Clip"), icon: "clip", closable: true, create: () => panel("clip") },
  { id: "analyse", title: t("Analysis"), icon: "chart", closable: true, create: () => panel("analyse") },
  { id: "klang", title: t("Sound"), icon: "dial", closable: true, create: () => panel("klang") },
  {
    id: "rhythmus", title: t("Rhythm"), icon: "grid", closable: true, minWidth: 360, minHeight: 180,
    place: { near: "klang", zone: "center" }, create: () => panel("rhythmus"),
  },
  {
    id: "song", title: t("Song"), icon: "song", closable: true, minWidth: 420, minHeight: 200,
    place: { near: "klang", zone: "center" }, create: () => panel("song"),
  },
  {
    id: "historie", title: t("History"), icon: "history", closable: true, minWidth: 420, minHeight: 160,
    place: { near: "song", zone: "center" }, create: () => panel("historie"),
  },
  { id: "bibliothek", title: t("Library"), icon: "book", closable: true, create: () => panel("bibliothek") },
  { id: "agent", title: t("Agent"), icon: "sparkle", closable: true, create: () => panel("agent") },
  {
    id: "harmonie", title: t("Harmony"), icon: "fifths", closable: true, minWidth: 260, minHeight: 240,
    place: { near: "agent", zone: "top" }, create: () => panel("harmonie"),
  },
  {
    id: "fuge", title: t("Fugue"), icon: "fugue", closable: true, minWidth: 320, minHeight: 200,
    place: { near: "clip", zone: "center" }, create: () => panel("fuge"),
  },
  {
    id: "raum", title: t("Room"), icon: "room", closable: true, minWidth: 360, minHeight: 240,
    place: { near: "klang", zone: "center" }, create: () => panel("raum"),
  },
  {
    id: "hilfe", title: t("Help"), icon: "help", closable: true, minWidth: 220, minHeight: 120, startClosed: true,
    float: (w, h) => ({ w: 340, h: 260, x: Math.max(0, w - 356), y: Math.max(0, h - 350) }),
    create: () => document.createElement("kw-help"),
  },
];

/** Tracks on top, tools below as tabs; on the right circle of fifths and agent chat. */
function defaults(): Layout {
  return {
    root: split("row", [
      split("col", [stack(["spuren"]), stack(["clip", "analyse", "klang", "rhythmus", "song", "historie", "bibliothek", "fuge", "raum"])], [0.68, 0.32]),
      split("col", [stack(["harmonie"]), stack(["agent"])], [0.6, 0.4]),
    ], [0.72, 0.28]),
    floats: [],
    closed: ["hilfe"],
    homes: {},
  };
}

let dock: Dock | null = null;

export function initLayout(host: HTMLElement): void {
  dock = new Dock(host, {
    panels: PANELS,
    defaults,
    storageKey: "klangwelt.dock.v1",
    onVisible: (ids) => (visiblePanels.value = ids),
  });
  // Run outside the effect so that it depends only on the request.
  effect(() => {
    const r = panelRequest.value;
    if (r) queueMicrotask(() => dock?.show(r.id));
  });
  // after showing (same microtask order): first open, then enlarge
  effect(() => {
    const e = panelEmphasis.value;
    queueMicrotask(() => dock?.emphasize(e?.id ?? null, { minWidth: e?.minWidth }));
  });
  // spacing changed in the gear menu: gutters and margins measured anew
  let firstDensity = true;
  effect(() => {
    density.value;
    if (firstDensity) firstDensity = false;
    else dock?.refit();
  });
  effect(() => dock?.setBadge("agent", chatUnread.value > 0));
  effect(() => dock?.setBadge("bibliothek", libraryBusy.value));
  effect(() => {
    if (visiblePanels.value.has("agent")) chatUnread.value = 0;
  });
}

/** "Windows ▾" button: show/hide windows, reset the layout. */
export function windowMenu(): HTMLElement {
  const btn = h("button", { class: "btn win-btn", "data-help": "fenster", title: t("Show/hide windows, reset layout") }, icon("layout"), h("span", { class: "lbl" }, t("Windows")), " ", h("span", { class: "caret" }, "▾"));
  return dropdown(btn, "win-menu", (menu, close) => {
    if (!dock) return;
    const d = dock;
    const m = d.mode();
    menu.replaceChildren(
      ...d.list().map((p) =>
        h(
          "button",
          {
            class: `menu-item win${p.open ? " open" : ""}`,
            title: p.closable ? (p.open ? t("Hide") : t("Show")) : t("Main window – can't be closed"),
            onclick: () => {
              if (p.closable) d.toggle(p.id);
              else d.show(p.id);
              close();
            },
          },
          h("b", { class: "check" }, p.open ? "✓" : ""),
          icon(p.icon),
          h("em", {}, p.title),
        ),
      ),
      h("div", { class: "menu-sep" }),
      h("button", { class: "menu-item", onclick: () => { d.reset(); close(); } }, h("b", { class: "check" }), icon("layout"), h("em", {}, t("Reset layout"))),
      // small screen: compact view (tabs) or the free layout as on a large screen
      ...(m.mode !== "dock" || (m.small && m.free)
        ? [h("button", { class: `menu-item win free-layout${m.free ? " open" : ""}`, onclick: () => { d.setFreeLayout(!m.free); close(); } },
            h("b", { class: "check" }, m.free ? "✓" : ""), icon("grid"), h("em", {}, t("Dock windows freely")))]
        : []),
      h("div", { class: "menu-hint" }, m.mode !== "dock"
        ? t("Small screen: the windows are shown as tabs. \"Dock windows freely\" arranges and resizes them as on a large screen.")
        : t("Drag a tab to dock it, group it with other tabs or let it float freely.")),
    );
  });
}
