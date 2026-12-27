import { locale, signal } from "nsh";
import { checkForUpdate, downloadUpdate, installAndRestart, installOnQuit } from "nsh/updater";
import { Support } from "engine-bridge";
import { errorText } from "./ui/format";

/** A newer version this copy can put in its own place, from finding it to installing it. */
export type Update =
  | { kind: "available"; version: string }
  | { kind: "downloading"; version: string; received: number; total: number | null }
  | { kind: "ready"; version: string }
  /** It takes this copy's place when the app quits. */
  | { kind: "onQuit"; version: string }
  | { kind: "failed"; version: string; error: string };

export const update = signal<Update | null>(null);

const isUnderWay = () => update() !== null && update()!.kind !== "available" && update()!.kind !== "failed";

export function forgetUpdate() {
  if (!isUnderWay()) update.set(null);
}

/** Looks for a download that can replace this copy; what a package manager installed is left to it. */
export async function findUpdate() {
  if (isUnderWay() || (await Support.about()).managed) return;
  try {
    const found = await checkForUpdate({ locale: locale() });
    if (!isUnderWay()) update.set(found?.canInstall ? { kind: "available", version: found.version } : null);
  } catch (error) {
    // The release page is still there.
    console.warn("Installable update:", error);
  }
}

let download: AbortController | null = null;

export async function fetchUpdate(version: string) {
  const mine = new AbortController();
  download = mine;
  update.set({ kind: "downloading", version, received: 0, total: null });
  try {
    await downloadUpdate(({ received, total }) => {
      if (download === mine) update.set({ kind: "downloading", version, received, total: total ?? null });
    }, { signal: mine.signal });
    update.set({ kind: "ready", version });
  } catch (error) {
    if (!mine.signal.aborted) update.set({ kind: "failed", version, error: errorText(error) });
  }
  if (download === mine) download = null;
}

export async function stopFetching() {
  download?.abort();
  download = null;
  update.set(null);
  await findUpdate();
}

export async function install(version: string, when: "now" | "onQuit") {
  try {
    if (when === "now") await installAndRestart();
    else {
      await installOnQuit();
      update.set({ kind: "onQuit", version });
    }
  } catch (error) {
    update.set({ kind: "failed", version, error: errorText(error) });
  }
}
