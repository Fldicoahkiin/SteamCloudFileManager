import { effect, platform } from "nsh";
import { Application, Tray } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Steam } from "engine-bridge";
import { steamStateText } from "./library/Sidebar";
import { quitSafely } from "./quit";
import { backUpAccount, preferences, showWindow, windowOpen } from "./state";
import app from "./ui/icons/app.png";
import mark from "./ui/icons/mark.svg";

// macOS draws the mark in the menu bar's color and opens the menu at a click; elsewhere a click opens the window.
const isMac = platform.os === "macos";

/** Keeps the app and its tray icon going without a window, when the user wants that. */
export function followTray() {
  effect(() => {
    const stays = preferences().keepRunning;
    Application.setQuitMode(stays ? "explicit" : "platform");
    if (!stays) return Tray.set(null);
    Tray.set({
      icon: isMac ? mark : app,
      tooltip: t("app.name"),
      menu: [
        { label: `Steam: ${steamStateText()}`, disabled: true },
        { type: "separator" },
        { label: t("tray.open"), onSelect: showWindow },
        { label: t("action.backupAccount"), onSelect: () => void backUpAccount() },
        { type: "separator" },
        { label: t("menu.quit"), onSelect: () => void quitSafely() },
      ],
      onClick: isMac ? undefined : showWindow,
    });
  });
  effect(() => Steam.setSeen(windowOpen()));
}
