import { platform } from "nsh";
import { t } from "nsh/i18n";

/** What this system calls the place deleted files go to. */
export function trashName(): string {
  if (platform.os === "macos") return t("trash.macos");
  return t(platform.os === "windows" ? "trash.windows" : "trash.linux");
}
