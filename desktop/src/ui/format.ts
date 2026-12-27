import { locale } from "nsh";
import { t } from "nsh/i18n";

const units = ["B", "KB", "MB", "GB"];

export function formatSize(bytes: number | null | undefined): string {
  if (bytes == null) return "–";
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? value : value.toFixed(1)} ${units[unit]}`;
}

const DAY = 24 * 60 * 60 * 1000;

/** "Today 10:04" and "Yesterday 10:04"; the year only when it is another one. */
export function formatTime(milliseconds: number | null | undefined): string {
  if (milliseconds == null) return "–";
  const time = new Date(milliseconds);
  const now = new Date(Date.now());
  const startOf = (day: Date) => new Date(day.getFullYear(), day.getMonth(), day.getDate()).getTime();
  // Rounded, because a day with a clock change has 23 or 25 hours.
  const daysAgo = Math.round((startOf(now) - startOf(time)) / DAY);
  if (daysAgo === 0 || daysAgo === 1) {
    return t(daysAgo === 0 ? "time.today" : "time.yesterday", { time: time.toLocaleString(locale(), { timeStyle: "short" }) });
  }
  if (time.getFullYear() === now.getFullYear()) {
    return time.toLocaleString(locale(), { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
  }
  return time.toLocaleString(locale(), { dateStyle: "medium", timeStyle: "short" });
}

/** As short as a date and a time can be, for narrow columns. */
export function formatShortTime(milliseconds: number | null | undefined): string {
  if (milliseconds == null) return "–";
  return new Date(milliseconds).toLocaleString(locale(), { dateStyle: "short", timeStyle: "short" });
}

export function formatDate(milliseconds: number): string {
  return new Date(milliseconds).toLocaleString(locale(), { dateStyle: "medium" });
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
  if (milliseconds >= 60_000) return formatSpan(milliseconds);
  return milliseconds < 1000 ? `${Math.round(milliseconds)} ms` : `${(milliseconds / 1000).toFixed(1)} s`;
}

/** A length of time in its two largest units, such as 2 min 33 s. */
export function formatSpan(milliseconds: number): string {
  const seconds = Math.max(0, Math.round(milliseconds / 1000));
  const parts = [
    { count: Math.floor(seconds / 86400), text: "span.days" as const },
    { count: Math.floor(seconds / 3600) % 24, text: "span.hours" as const },
    { count: Math.floor(seconds / 60) % 60, text: "span.minutes" as const },
    { count: seconds % 60, text: "span.seconds" as const },
  ];
  const first = parts.findIndex((part) => part.count > 0);
  if (first < 0) return t("span.seconds", { count: 0 });
  return parts
    .slice(first, first + 2)
    .filter((part) => part.count > 0)
    .map((part) => t(part.text, { count: part.count }))
    .join(" ");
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

/** Play time as Steam's library shows it: minutes at first, then hours with one digit. */
export function formatPlayTime(milliseconds: number): string {
  const minutes = Math.round(milliseconds / 60_000);
  if (minutes < 60) return t("span.minutes", { count: minutes });
  return t("span.hours", { count: Number((minutes / 60).toFixed(1)) });
}
