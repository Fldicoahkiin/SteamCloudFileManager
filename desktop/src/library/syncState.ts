import type { CloudFile, SyncState } from "engine-bridge";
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

// Steam knows these better than a look at the files does.
const recorded: ReadonlySet<SyncState> = new Set<SyncState>(["conflict", "failed", "inProgress", "disabled"]);

/** Where a game's sync stands by its files as they are now; Steam's own record can be older. */
export function syncByFiles(record: SyncState, files: CloudFile[]): SyncState {
  if (recorded.has(record) || files.length === 0) return record;
  const has = (...statuses: CloudFile["status"][]) => files.some((file) => statuses.includes(file.status));
  // A save Steam has not seen yet; one it forgot has a record.
  const isLocalNewer = has("localNewer") || files.some((file) => file.status === "localOnly" && file.syncState == null);
  const isCloudNewer = has("cloudNewer");
  if (has("different") || (isLocalNewer && isCloudNewer)) return "changesOnBoth";
  if (isLocalNewer) return "changesLocally";
  if (isCloudNewer) return "changesInCloud";
  // Saves of another system stay in the cloud; only Steam knows whether these are to come down.
  return has("cloudOnly") ? record : "synchronized";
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
