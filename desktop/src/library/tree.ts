import type { CloudFile } from "engine-bridge";
import { folderOf } from "../ui/format";

export interface FolderRow {
  kind: "folder";
  /** Its path, unique in the list. */
  key: string;
  /** One name, or several where a folder holds nothing but the next one. */
  label: string;
  depth: number;
  /** Everything below it. */
  files: CloudFile[];
  open: boolean;
}

export interface FileRow {
  kind: "file";
  file: CloudFile;
  depth: number;
}

export type Row = FolderRow | FileRow;

interface Folder {
  key: string;
  label: string;
  folders: Map<string, Folder>;
  files: CloudFile[];
}

/** Whether folders tell files apart that a flat list would show alike. */
export function hasFolders(files: CloudFile[]): boolean {
  return new Set(files.map((file) => `${file.rootName}/${folderOf(file.name)}`)).size > 1;
}

function build(files: CloudFile[]): Folder {
  const top: Folder = { key: "", label: "", folders: new Map(), files: [] };
  const hasRoots = new Set(files.map((file) => file.rootName)).size > 1;
  for (const file of files) {
    const path = folderOf(file.name).split(/[\\/]/).filter(Boolean);
    let folder = top;
    for (const name of hasRoots ? [file.rootName, ...path] : path) {
      const key = `${folder.key}/${name}`;
      if (!folder.folders.has(name)) folder.folders.set(name, { key, label: name, folders: new Map(), files: [] });
      folder = folder.folders.get(name)!;
    }
    folder.files.push(file);
  }
  return top;
}

/** A folder that holds nothing but another one takes its place, with both names. */
function joined(folder: Folder): Folder {
  let last = folder;
  let label = folder.label;
  while (last.files.length === 0 && last.folders.size === 1) {
    last = [...last.folders.values()][0];
    label += `/${last.label}`;
  }
  return { ...last, label };
}

function below(folder: Folder): CloudFile[] {
  return [...folder.files, ...[...folder.folders.values()].flatMap(below)];
}

/** The files under their folders, each level in the order the two functions give, folders first. */
export function treeRows(
  files: CloudFile[],
  closed: ReadonlySet<string>,
  compareFiles: (a: CloudFile, b: CloudFile) => number,
  compareFolders: (a: FolderRow, b: FolderRow) => number,
): Row[] {
  const rows = (folder: Folder, depth: number): Row[] => [
    ...[...folder.folders.values()]
      .map(joined)
      .map((inner) => ({ inner, row: { kind: "folder" as const, key: inner.key, label: inner.label, depth, files: below(inner), open: !closed.has(inner.key) } }))
      .sort((a, b) => compareFolders(a.row, b.row))
      .flatMap(({ inner, row }) => (row.open ? [row, ...rows(inner, depth + 1)] : [row])),
    ...[...folder.files].sort(compareFiles).map((file) => ({ kind: "file" as const, file, depth })),
  ];
  return rows(build(files), 0);
}
