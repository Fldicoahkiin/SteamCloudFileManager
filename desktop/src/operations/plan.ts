import type { CloudFile, LocalFile, OperationKind, Place, PlannedChange, SeenFile, SnapshotFile, Version } from "engine-bridge";

/** Which side a restored file goes to. */
export type Target = "both" | "local" | "cloud";

/** One file as the preview lists it. */
export interface PlannedFile {
  cloudName: string;
  size: number;
  change: PlannedChange;
  /** Takes the place of another version, on the side it goes to. */
  replaces: boolean;
}

function seen(version: Version | null | undefined): SeenFile | null {
  return version?.size != null ? { size: version.size, time: version.time ?? null } : null;
}

function base(file: CloudFile): PlannedChange {
  return {
    cloudName: file.cloudName,
    cloudSeen: file.cloud?.sha1 ?? null,
    localSeen: seen(file.local),
    cloud: null,
    local: null,
    source: null,
    sourceSha1: null,
    sourceTime: null,
  };
}

export type SelectionKind = Extract<OperationKind, "cloudDelete" | "localDelete" | "forget" | "upload" | "download">;

/** Whether `kind` makes sense for the file as it is now. */
export function applies(kind: SelectionKind, file: CloudFile): boolean {
  switch (kind) {
    case "cloudDelete":
    case "forget":
      return file.cloud?.sha1 != null;
    case "localDelete":
      return file.status === "localOnly" && file.localPath != null;
    case "upload":
      return file.local != null && file.localPath != null && file.status !== "synced";
    case "download":
      return file.cloud?.sha1 != null && file.localPath != null && file.status !== "synced";
  }
}

/** Steam uploads a file with unsynced changes again as soon as the cloud's copy is gone. */
export function comesBack(file: CloudFile): boolean {
  return file.cloud != null && (file.status === "localNewer" || file.status === "different");
}

/** How to word `kind`: nothing is replaced when no file is on the side it changes. */
export function wording(kind: SelectionKind, files: CloudFile[]): SelectionKind | "uploadNew" | "downloadNew" {
  if (kind === "upload" && files.every((file) => !file.cloud)) return "uploadNew";
  if (kind === "download" && files.every((file) => !file.local)) return "downloadNew";
  return kind;
}

export function planSelection(kind: SelectionKind, files: CloudFile[], trashLocal: boolean): PlannedFile[] {
  return files.map((file) => {
    const change = base(file);
    const shown = kind === "upload" || kind === "localDelete" ? file.local : file.cloud;
    switch (kind) {
      case "cloudDelete":
        change.cloud = "delete";
        change.local = trashLocal && file.local && file.localPath ? "trash" : null;
        break;
      case "localDelete":
        change.local = "trash";
        break;
      case "forget":
        change.cloud = "forget";
        break;
      case "upload":
        change.cloud = "upload";
        change.source = file.localPath ?? null;
        change.sourceTime = file.local?.time ?? null;
        break;
      case "download":
        change.local = "writeCloud";
        break;
    }
    return {
      cloudName: file.cloudName,
      size: shown?.size ?? 0,
      change,
      replaces: kind === "upload" ? file.cloud != null : kind === "download" ? file.local != null : false,
    };
  });
}

/** Files from this computer, put into the cloud under `folder`; `renamed` has the whole cloud name of some, by their path here. */
export function planUpload(files: LocalFile[], typed: string, existing: CloudFile[], renamed: ReadonlyMap<string, string> = new Map()): PlannedFile[] {
  // `%GameInstall%Saves` means the folder, with or without the slash; a bare root needs none.
  const folder = typed === "" || /([\\/]|^%[^%]+%)$/.test(typed) ? typed : `${typed}/`;
  return files.map((file) => {
    const cloudName = renamed.get(file.path) ?? folder + file.name;
    const now = existing.find((item) => item.cloudName === cloudName);
    return {
      cloudName,
      size: file.size,
      replaces: now?.cloud != null,
      change: {
        cloudName,
        cloudSeen: now?.cloud?.sha1 ?? null,
        localSeen: null,
        cloud: "upload",
        local: null,
        source: file.path,
        sourceSha1: null,
        sourceTime: file.time ?? null,
      },
    };
  });
}

/** `unknown`: the same size, with nothing to compare the content by. `unread`: that side could not be looked at. */
export type Relation = "same" | "differs" | "missing" | "unknown" | "unread";

/** How a version compares with the one kept in a backup. */
export function compare(kept: SnapshotFile, now: Version | null | undefined): Relation {
  if (!now) return "missing";
  if (kept.sha1 && now.sha1) return kept.sha1 === now.sha1 ? "same" : "differs";
  return kept.size === now.size ? "unknown" : "differs";
}

/** Files of a backup, put back where `target` says; a file with no place on this computer goes to the cloud alone, and one that is no save of the game is left out. */
export function planRestore(files: SnapshotFile[], target: Target, cloud: CloudFile[], places: Place[]): PlannedFile[] {
  return files.flatMap((file) => {
    const inCloud = cloud.find((item) => item.cloudName === file.cloudName)?.cloud ?? null;
    const place = places.find((item) => item.cloudName === file.cloudName);
    if (!place?.isSave) return [];
    // A side that already holds this version stays as it is.
    const isAlready = (version: Version | null | undefined) => file.sha1 != null && version?.sha1 === file.sha1;
    const toCloud = target !== "local" && !isAlready(inCloud);
    const toLocal = target !== "cloud" && place.path != null && !isAlready(place.file);
    if (!toCloud && !toLocal) return [];
    return [
      {
        cloudName: file.cloudName,
        size: file.size,
        replaces: (toCloud && inCloud != null) || (toLocal && place.file != null),
        change: {
          cloudName: file.cloudName,
          cloudSeen: inCloud?.sha1 ?? null,
          localSeen: seen(place.file),
          cloud: toCloud ? ("upload" as const) : null,
          local: toLocal ? ("write" as const) : null,
          source: file.path,
          sourceSha1: file.sha1 ?? null,
          sourceTime: null,
        },
      },
    ];
  });
}

/** The folder part of a cloud name, with its root: `%GameInstall%Saves/`. */
export function cloudFolder(cloudName: string): string {
  const root = /^%[^%]+%/.exec(cloudName)?.[0] ?? "";
  const name = cloudName.slice(root.length);
  return root + name.slice(0, Math.max(name.lastIndexOf("/"), name.lastIndexOf("\\")) + 1);
}

/** The requests a plan sends, in order. */
export function requestsOf(changes: PlannedChange[]): string[] {
  const changesCloud = changes.some((change) => change.cloud);
  const downloads = changesCloud || changes.some((change) => change.local === "writeCloud");
  const needsCloud = downloads || changes.some((change) => change.local === "trash");
  if (!needsCloud) return [];
  return [
    "Cloud.EnumerateUserFiles#1",
    ...(downloads ? ["HTTPS GET + SHA-1"] : []),
    ...(changesCloud ? ["Cloud.BeginAppUploadBatch#1"] : []),
    ...(changes.some((change) => change.cloud === "upload")
      ? ["Cloud.ClientBeginFileUpload#1", "HTTPS PUT", "Cloud.ClientCommitFileUpload#1"]
      : []),
    ...(changes.some((change) => change.cloud === "delete" || change.cloud === "forget")
      ? ["Cloud.ClientDeleteFile#1"]
      : []),
    ...(changesCloud ? ["Cloud.CompleteAppUploadBatchBlocking#1", "Cloud.EnumerateUserFiles#1"] : []),
  ];
}
