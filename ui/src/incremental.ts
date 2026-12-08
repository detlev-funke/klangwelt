// Incremental beats (Rhythm window, menu of drum notes): an edit in one bar of a drum clip
// also goes into the following bars that were the same at that spot – every bar is the one
// before plus its differences, so a variation is added or taken away just where it begins.
// A setting of this device (like the spacing), not of the project. The rhythm grid passes it
// to the core (rhythm_toggle `following`), edits in the timeline carry it over here.

import { carryToFollowingBars } from "./editmath.js";
import { signal } from "./signals.js";
import { project } from "./store.js";
import type { Note } from "./types.js";

const KEY = "klangwelt.inkrementell";

function stored(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

export const incremental = signal(stored());

export function setIncremental(on: boolean): void {
  incremental.value = on;
  try {
    if (on) localStorage.setItem(KEY, "1");
    else localStorage.removeItem(KEY);
  } catch {
    // storage blocked: until the page is closed
  }
}

/** The new notes of a clip – on a drum track with incremental beats on, the edit carried into the following bars. */
export function carried(trackId: number, clipLength: number, orig: readonly Note[], next: Note[]): Note[] {
  if (!incremental.peek()) return next;
  const p = project();
  const track = p?.tracks.find((x) => x.id === trackId);
  if (!p || track?.instrument?.kind !== "drums") return next;
  return carryToFollowingBars(orig, next, clipLength, Math.max(1, p.beatsPerBar));
}
