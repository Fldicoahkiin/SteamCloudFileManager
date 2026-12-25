import type { SyncState } from "engine-bridge";
import type { IconName, Tone } from "../ui/Icon";

/** Every state, the ones that need the user first. */
export const syncStates: SyncState[] = [
  "conflict",
  "failed",
  "changesOnBoth",
  "changesLocally",
  "inProgress",
  "changesInCloud",
  "synchronized",
  "disabled",
  "unknown",
];

type Urgent = Extract<SyncState, "conflict" | "failed" | "changesOnBoth" | "changesLocally">;

const urgent: ReadonlySet<SyncState> = new Set<Urgent>(["conflict", "failed", "changesOnBoth", "changesLocally"]);

/** Saves are at stake until the user or the next sync does something. */
export function needsUser(state: SyncState): state is Urgent {
  return urgent.has(state);
}

export const syncLooks: Record<SyncState, { icon: IconName; tone: Tone }> = {
  conflict: { icon: "triangle-alert", tone: "destructive" },
  failed: { icon: "circle-x", tone: "destructive" },
  changesOnBoth: { icon: "triangle-alert", tone: "local" },
  changesLocally: { icon: "arrow-up", tone: "local" },
  inProgress: { icon: "loader-circle", tone: "cloud" },
  changesInCloud: { icon: "arrow-down", tone: "cloud" },
  synchronized: { icon: "check", tone: "synced" },
  disabled: { icon: "cloud-off", tone: "muted-foreground" },
  unknown: { icon: "circle-dashed", tone: "muted-foreground" },
};
