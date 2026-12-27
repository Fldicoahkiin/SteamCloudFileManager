import type { CloudFile, OwnRule, RulePreview } from "engine-bridge";
import { baseName } from "../ui/format";

export const systems = ["windows", "macos", "linux"] as const;
export type System = (typeof systems)[number];
export const systemName: Record<System, string> = { windows: "Windows", macos: "macOS", linux: "Linux" };

/** The systems as they are written, whatever Steam's data calls them. */
export function systemNames(platforms: string[]): string[] {
  return platforms.map((name) => {
    const lower = name.toLowerCase();
    if (lower.startsWith("win")) return systemName.windows;
    if (lower.startsWith("mac") || lower.startsWith("osx")) return systemName.macos;
    return lower.startsWith("linux") ? systemName.linux : name;
  });
}

const plain = (name: string) => name.replaceAll("\\", "/").toLowerCase();

/** Whether a rule takes a file with this name in the cloud. */
export function takes(rule: OwnRule, cloudFolder: string, cloudName: string): boolean {
  const [folder, name] = [plain(cloudFolder), plain(cloudName)];
  if (!name.startsWith(folder)) return false;
  const rest = name.slice(folder.length);
  if (!rule.recursive && rest.includes("/")) return false;
  const pattern = plain(["", "*.*"].includes(rule.pattern) ? "*" : rule.pattern).replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*");
  return new RegExp(`^${pattern}$`).test(baseName(rest));
}

export interface RuleRow {
  cloudName: string;
  size: number | null;
  /** How the file compares with the cloud; `null` while that is not known. */
  status: CloudFile["status"] | null;
}

/** Every file of a rule: what it finds here, and what the cloud already has of it. */
export function rowsOf(rule: OwnRule, preview: RulePreview, files: CloudFile[] | null): RuleRow[] {
  const known = new Map((files ?? []).map((file) => [plain(file.cloudName), file]));
  const rows = new Map<string, RuleRow>();
  for (const file of preview.files) {
    rows.set(plain(file.cloudName), { cloudName: file.cloudName, size: file.size, status: files ? (known.get(plain(file.cloudName))?.status ?? "localOnly") : null });
  }
  for (const file of files ?? []) {
    if (!preview.cloudFolder || rows.has(plain(file.cloudName)) || !takes(rule, preview.cloudFolder, file.cloudName)) continue;
    rows.set(plain(file.cloudName), { cloudName: file.cloudName, size: (file.cloud ?? file.local)?.size ?? null, status: file.status });
  }
  return [...rows.values()].sort((a, b) => a.cloudName.localeCompare(b.cloudName, undefined, { numeric: true }));
}

/** The endings of the files in a folder, the most common first, as patterns. */
export function patternsOf(names: string[]): { pattern: string; count: number }[] {
  const counts = new Map<string, number>();
  for (const name of names) {
    const ending = /\.[^.]+$/.exec(baseName(name))?.[0].toLowerCase();
    if (ending) counts.set(`*${ending}`, (counts.get(`*${ending}`) ?? 0) + 1);
  }
  return [...counts].map(([pattern, count]) => ({ pattern, count })).sort((a, b) => b.count - a.count || a.pattern.localeCompare(b.pattern));
}

/** The user's own folder as `~`, so that the part that matters shows. */
export function shortPath(path: string): string {
  return path.replace(/^(\/Users|\/home|[A-Z]:\\Users)[\\/][^\\/]+/, "~");
}
