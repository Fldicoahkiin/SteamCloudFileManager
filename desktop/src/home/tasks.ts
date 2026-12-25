import type { GameSection, Task } from "../state";
import type { IconName } from "../ui/Icon";

/** What people come here to do, and where in a game each of them happens. */
export const tasks: { id: Task; icon: IconName; section: GameSection; changesCloud: boolean }[] = [
  { id: "delete", icon: "trash-2", section: "files", changesCloud: true },
  { id: "restore", icon: "rotate-ccw", section: "backups", changesCloud: false },
  { id: "upload", icon: "upload", section: "files", changesCloud: true },
  { id: "sync", icon: "activity", section: "syncs", changesCloud: false },
];

export function taskOf(id: Task) {
  return tasks.find((task) => task.id === id)!;
}
