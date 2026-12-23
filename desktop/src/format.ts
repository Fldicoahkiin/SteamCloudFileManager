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

export function formatTime(milliseconds: number): string {
  return new Date(milliseconds).toLocaleString(undefined, { dateStyle: "short", timeStyle: "short" });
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
