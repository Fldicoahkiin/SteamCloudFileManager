import { effect, openUrl } from "nsh";
import { Menu } from "nsh/desktop";
import { t } from "nsh/i18n";
import {
  backUp,
  backUpAccount,
  dialog,
  loadGames,
  pickAndUpload,
  preferences,
  saveCopies,
  saveReport,
  selectedGame,
  showsActivity,
} from "./state";

/** Keeps the application menu in step with the open game, the settings and the language. */
export function followMenu() {
  effect(() => {
    const game = selectedGame();
    const forGame = (run: (game: NonNullable<ReturnType<typeof selectedGame>>) => unknown) => ({
      disabled: !game,
      onSelect: () => {
        if (game) void run(game);
      },
    });
    Menu.setApplicationMenu([
      {
        label: "Steam Cloud File Manager",
        submenu: [
          { role: "about" },
          { type: "separator" },
          { label: `${t("settings.title")}…`, shortcut: "mod+,", onSelect: () => dialog.set({ kind: "settings" }) },
          { type: "separator" },
          { role: "hide" },
          { role: "hideOthers" },
          { role: "showAll" },
          { type: "separator" },
          { role: "quit" },
        ],
      },
      {
        label: t("menu.file"),
        submenu: [
          { label: t("action.backupAll"), shortcut: "mod+b", ...forGame((game) => backUp(game)) },
          { label: t("action.backupAccount"), shortcut: "mod+shift+b", onSelect: () => void backUpAccount() },
          { type: "separator" },
          { label: t("action.saveCopies"), shortcut: "mod+shift+s", ...forGame((game) => saveCopies(game)) },
          preferences().cloudChanges ? { label: t("action.uploadFiles"), shortcut: "mod+u", ...forGame(pickAndUpload) } : null,
          { type: "separator" },
          { role: "close" },
        ],
      },
      {
        label: t("menu.edit"),
        submenu: [
          { role: "undo" },
          { role: "redo" },
          { type: "separator" },
          { role: "cut" },
          { role: "copy" },
          { role: "paste" },
        ],
      },
      {
        label: t("menu.view"),
        submenu: [
          { label: t("commands.title"), shortcut: "mod+k", onSelect: () => dialog.set({ kind: "commands" }) },
          { label: t("activity.title"), shortcut: "mod+shift+a", onSelect: () => showsActivity.set(true) },
          { label: t("locations.title"), ...forGame((game) => dialog.set({ kind: "locations", game })) },
          { label: t("games.refresh"), shortcut: "mod+shift+r", onSelect: () => void loadGames() },
          { type: "separator" },
          { role: "toggleFullScreen" },
        ],
      },
      { label: t("menu.window"), submenu: [{ role: "minimize" }, { role: "zoom" }] },
      {
        label: t("menu.help"),
        submenu: [
          { label: t("setup.title"), onSelect: () => dialog.set({ kind: "setup" }) },
          { label: t("menu.welcome"), onSelect: () => dialog.set({ kind: "welcome" }) },
          { type: "separator" },
          { label: `${t("settings.report")}…`, onSelect: () => void saveReport() },
          {
            label: t("menu.reportIssue"),
            onSelect: () => void openUrl("https://github.com/Fldicoahkiin/SteamCloudFileManager/issues"),
          },
        ],
      },
    ]);
  });
}
