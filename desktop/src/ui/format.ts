import { locale } from "nsh";

const units = ["B", "KB", "MB", "GB"];

export function formatSize(bytes: number): string {
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? value : value.toFixed(1)} ${units[unit]}`;
}

export function formatTime(milliseconds: number | null | undefined): string {
  if (milliseconds == null) return "–";
  return new Date(milliseconds).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" });
}

/** With seconds, to tell apart things made in the same minute. */
export function formatExactTime(milliseconds: number): string {
  return new Date(milliseconds).toLocaleString(locale(), { dateStyle: "medium", timeStyle: "medium" });
}

/** The time of day to the millisecond, as logs show it. */
export function formatClock(milliseconds: number): string {
  const time = new Date(milliseconds);
  const pad = (value: number, length = 2) => String(value).padStart(length, "0");
  return `${pad(time.getHours())}:${pad(time.getMinutes())}:${pad(time.getSeconds())}.${pad(time.getMilliseconds(), 3)}`;
}

export function formatDuration(milliseconds: number): string {
  return milliseconds < 1000 ? `${Math.round(milliseconds)} ms` : `${(milliseconds / 1000).toFixed(1)} s`;
}

// Cloud file names use either slash.
function lastSlash(path: string): number {
  return Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
}

export function baseName(path: string): string {
  return path.slice(lastSlash(path) + 1);
}

export function folderOf(path: string): string {
  return path.slice(0, Math.max(0, lastSlash(path)));
}

/** What went wrong, in the words of the engine. */
export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
