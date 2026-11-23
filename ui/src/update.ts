// A new version of the browser app. The service worker serves the page from its
// cache, so the first start after an update still shows the old version while the
// new worker caches the new one in the background; when it takes over, the web
// shell says so (web/host.ts, UPDATE_READY). Then:
//
// * nothing touched yet (no click, tap, key or wheel since the page loaded,
//   nothing playing or recording, no agent at work, no window open): reload right
//   away – the open project comes back as after a language switch (autosave.ts),
//   and the What's new note follows the new version,
// * otherwise a note with "Reload": the work isn't interrupted, and the next start
//   is the new version anyway.
//
// The browser looks for a new worker only when the page is loaded. An installed app on
// a phone is mostly brought back from the background instead, so it can stay on an old
// version for days. What's new therefore looks on the server when it opens (one small
// request for sw.js – nothing in the background) and offers "Update now"; only that
// downloads the new version (checkForUpdate, installUpdate).
//
// The desktop app updates as a whole (a new exe) – nothing to do there.

import { reloadKeepingProject } from "./autosave.js";
import { backend } from "./bridge.js";
import { t } from "./i18n.js";
import { chat, notify, status } from "./store.js";

/** Same name as UPDATE_READY in web/host.ts (not imported: that is the browser's shell). */
const UPDATE_READY = "klangwelt:update-ready";
/** sessionStorage: time of the last reload for an update – never two in a row. */
const RELOADED_KEY = "klangwelt.updateReloaded";
const AGAIN_MS = 60_000;

/** Message to the service worker: which version do you hold (web/sw.ts)? */
const VERSION_QUERY = "klangwelt:version";

let touched = false;
let handled = false;
/** "Update now" was pressed: installUpdate reloads once the new version took over. */
let requested = false;

/** Something on the page is in use: reloading now would interrupt it. */
function busy(): boolean {
  const s = status.peek();
  const c = chat.peek();
  return touched || s.playing || s.recording || !!s.previewing || c.agentWorking || c.agentListening || !!document.querySelector(".modal");
}

function reloadedJustNow(): boolean {
  try {
    return Date.now() - Number(sessionStorage.getItem(RELOADED_KEY) ?? 0) < AGAIN_MS;
  } catch {
    return false;
  }
}

function onUpdate(): void {
  if (handled || requested) return;
  handled = true;
  if (!busy() && !reloadedJustNow()) {
    try {
      sessionStorage.setItem(RELOADED_KEY, String(Date.now()));
    } catch {
      /* without storage the guard is this page's `handled` */
    }
    void reloadKeepingProject();
    return;
  }
  notify(t("A new version of Klangwelt is ready."), "info", { label: t("Reload"), run: () => void reloadKeepingProject() });
}

/** At start (browser only): watch for a newer version taking over. */
export function watchForUpdates(): void {
  if (backend.platform === "desktop") return;
  const touch = () => {
    touched = true;
  };
  for (const type of ["pointerdown", "keydown", "wheel"]) window.addEventListener(type, touch, { capture: true, passive: true, once: true });
  window.addEventListener(UPDATE_READY, onUpdate);
  // it may have happened before the app was up
  if (updateReady()) onUpdate();
}

/** A newer version took over already – this page is still the old one. */
function updateReady(): boolean {
  return "updateReady" in document.documentElement.dataset;
}

/** Whether this app can look for a newer version itself: the browser app under its service worker. */
export function canCheckForUpdates(): boolean {
  return backend.platform !== "desktop" && "serviceWorker" in navigator && !!navigator.serviceWorker.controller;
}

/** The version the running service worker holds (null: it doesn't say – an older worker). */
function workerVersion(worker: ServiceWorker): Promise<string | null> {
  return new Promise((resolve) => {
    const channel = new MessageChannel();
    const timer = window.setTimeout(() => resolve(null), 3000);
    channel.port1.onmessage = (e: MessageEvent) => {
      clearTimeout(timer);
      resolve(typeof e.data === "string" ? e.data : null);
    };
    worker.postMessage(VERSION_QUERY, [channel.port2]);
  });
}

export type UpdateCheck = "current" | "available" | "ready" | "offline";

/** Looks on the server for a newer version: fetches sw.js (a few kilobytes) and compares its
 *  version with the running worker's. Downloads nothing else – that is installUpdate. */
export async function checkForUpdate(): Promise<UpdateCheck> {
  if (updateReady()) return "ready";
  const worker = navigator.serviceWorker?.controller;
  if (!worker) return "current";
  try {
    // past the browser's cache; the worker passes it on (sw.js isn't in its cache)
    const [res, mine] = await Promise.all([fetch(worker.scriptURL, { cache: "no-store" }), workerVersion(worker)]);
    if (!res.ok) return "offline";
    const theirs = /const VERSION = "([^"]*)"/.exec(await res.text())?.[1] ?? null;
    if (updateReady()) return "ready";
    return theirs !== null && theirs !== mine ? "available" : "current";
  } catch {
    return "offline";
  }
}

/** Downloads the newer version and reloads into it, keeping the open project. Resolves
 *  "reloading" when that starts, "current" when the server has nothing newer after all,
 *  "failed" when the download didn't work (no connection). */
export async function installUpdate(): Promise<"reloading" | "current" | "failed"> {
  requested = true;
  const reload = (): "reloading" => {
    void reloadKeepingProject();
    return "reloading";
  };
  if (updateReady()) return reload();
  try {
    const sw = navigator.serviceWorker;
    const reg = await sw.getRegistration();
    if (!reg) throw new Error("no service worker");
    const before = sw.controller;
    // the new worker is listed as installing once this resolves (or nothing changed)
    await reg.update();
    const worker = reg.installing ?? reg.waiting;
    if (!worker) {
      if (updateReady() || sw.controller !== before) return reload();
      requested = false;
      return "current";
    }
    // it downloads every file, then takes over (skipWaiting, clients.claim in web/sw.ts)
    const outcome = await new Promise<"ready" | "failed">((resolve) => {
      if (updateReady() || sw.controller !== before) return resolve("ready");
      sw.addEventListener("controllerchange", () => resolve("ready"), { once: true });
      worker.addEventListener("statechange", () => {
        if (worker.state === "activated") resolve("ready");
        else if (worker.state === "redundant") resolve("failed");
      });
    });
    if (outcome === "ready") return reload();
  } catch {
    /* offline, or the server refused */
  }
  requested = false;
  return "failed";
}
