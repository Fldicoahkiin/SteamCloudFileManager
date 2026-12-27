import type { CloudFile, SyncStatus } from "engine-bridge";
import type { IconName, Tone } from "../ui/Icon";

export const statusIcons: Record<SyncStatus, { name: IconName; tone: Tone }> = {
  synced: { name: "check", tone: "synced" },
  localNewer: { name: "arrow-up", tone: "local" },
  cloudNewer: { name: "arrow-down", tone: "cloud" },
  different: { name: "triangle-alert", tone: "local" },
  cloudOnly: { name: "cloud", tone: "cloud" },
  localOnly: { name: "hard-drive", tone: "local" },
  recordOnly: { name: "circle-dashed", tone: "muted-foreground" },
};

/** Every state of a file, the ones where the two sides differ first. */
export const statuses: SyncStatus[] = ["different", "localNewer", "cloudNewer", "localOnly", "cloudOnly", "recordOnly", "synced"];

/** The version the list shows: the cloud's, or this computer's when the cloud has none. */
export function shownVersion(file: CloudFile) {
  return file.cloud ?? file.local ?? null;
}
