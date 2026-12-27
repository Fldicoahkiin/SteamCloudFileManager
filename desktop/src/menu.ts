import { effect, openUrl, platform } from "nsh";
import { Menu, openPath, type MenuItem } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Settings } from "engine-bridge";
import { tasks } from "./home/tasks";
import { syncStates } from "./library/syncState";
import { quitSafely } from "./quit";
import {
  REPOSITORY,
  backUp,
  backUpAccount,
  dialog,
  gameSection,
  gameStates,
  gameTitle,
  goHome,
  refreshGames,
  openRules,
  page,
  pickAndUpload,
  preferences,
  release,
  saveCopies,
  saveReport,
  selectedGame,
  shownSync,
  showWindow,
  steam,
  type SettingsSection,
} from "./state";

const CLOUD_PAGE = "https://store.steampowered.com/account/remotestorage";

type Items = (MenuItem | null)[];

const separator: MenuItem = { type: "separator" };
const isMac = platform.os === "macos";

async function openSteamLogs() {
  const { steamLogs } = await Settings.folders();
  if (steamLogs) await openPath(steamLogs);
}

const showSettings = (section?: SettingsSection) => () => dialog.set({ kind: "settings", section });
const settingsItem = (): MenuItem => ({ label: `${t("settings.title")}…`, shortcut: "mod+,", onSelect: showSettings() });
const updateItem = (): MenuItem => ({
  label: release() ? t("settings.newVersion", { version: release()!.version }) : t("menu.checkUpdates"),
  onSelect: showSettings("about"),
});

const aboutItem = (): MenuItem => ({
  label: t("menu.about"),
  onSelect: () => {
    showWindow();
    showSettings("about")();
  },
});

/** macOS keeps these under the app's own name. */
function appMenu(): MenuItem {
  return {
    label: t("app.name"),
    submenu: [
      aboutItem(),
      updateItem(),
      separator,
      settingsItem(),
      separator,
      { role: "hide", label: t("menu.hide") },
      { role: "hideOthers" },
      { role: "showAll" },
      separator,
      { role: "quit", label: t("menu.quitApp") },
    ],
  };
}

function fileMenu(): MenuItem {
  const game = selectedGame();
  const forGame = (run: (game: NonNullable<ReturnType<typeof selectedGame>>) => unknown) => ({
    disabled: !game,
    onSelect: () => {
      if (game) void run(game);
    },
  });
  const items: Items = [
    { label: game ? t("commands.backup", { name: gameTitle(game) }) : t("menu.backupGame"), shortcut: "mod+b", ...forGame((open) => backUp(open)) },
    { label: t("action.backupAccount"), shortcut: "mod+shift+b", onSelect: () => void backUpAccount() },
    { label: t("menu.restore"), ...forGame(() => gameSection.set("backups")) },
    separator,
    { label: t("action.saveCopies"), shortcut: "mod+shift+s", ...forGame((open) => saveCopies(open)) },
    preferences().cloudChanges ? { label: t("action.uploadFiles"), shortcut: "mod+u", ...forGame(pickAndUpload) } : null,
    separator,
    { label: t("menu.backupFolder"), onSelect: () => void Settings.folders().then((folders) => openPath(folders.backups)) },
    ...(isMac ? [] : [separator, settingsItem(), separator, { label: t("menu.quit"), shortcut: "mod+q", onSelect: () => void quitSafely() }]),
  ];
  return { label: t("menu.file"), submenu: items };
}

function editMenu(): MenuItem {
  return {
    label: t("menu.edit"),
    submenu: [{ role: "undo" }, { role: "redo" }, separator, { role: "cut" }, { role: "copy" }, { role: "paste" }],
  };
}

function viewMenu(): MenuItem {
  const states = [...(gameStates()?.values() ?? [])].map((state) => state.sync);
  return {
    label: t("menu.view"),
    submenu: [
      { label: t("home.title"), shortcut: "mod+1", onSelect: goHome },
      { label: t("setup.title"), shortcut: "mod+2", onSelect: () => page.set("connection") },
      { label: t("activity.title"), shortcut: "mod+3", onSelect: () => page.set("activity") },
      separator,
      { label: t("commands.title"), shortcut: "mod+k", onSelect: () => dialog.set({ kind: "commands" }) },
      {
        label: t("menu.showGames"),
        submenu: [
          { label: t("menu.allGames"), checked: !shownSync(), onSelect: () => shownSync.set(null) },
          separator,
          ...syncStates
            .filter((sync) => states.includes(sync))
            .map((sync) => ({ label: t(`syncState.${sync}`), checked: shownSync() === sync, onSelect: () => shownSync.set(sync) })),
        ],
      },
      { label: t("games.refresh"), shortcut: "mod+shift+r", onSelect: () => void refreshGames() },
      separator,
      { role: "toggleFullScreen" },
    ],
  };
}

function steamMenu(): MenuItem {
  const game = selectedGame();
  return {
    label: "Steam",
    submenu: [
      { label: t("home.connection"), onSelect: () => page.set("connection") },
      { label: t("settings.debugPort"), onSelect: showSettings("steam") },
      separator,
      { label: t("locations.title"), disabled: !game, onSelect: () => game && dialog.set({ kind: "locations", game }) },
      { label: t("rules.title"), disabled: !game, onSelect: () => game && openRules(game) },
      { label: t("menu.cloudPage"), onSelect: () => void openUrl(CLOUD_PAGE) },
      {
        label: t("menu.steamFolder"),
        disabled: !steam()?.path,
        onSelect: () => steam()?.path && void openPath(steam()!.path!),
      },
      { label: t("menu.steamLogs"), disabled: !steam()?.path, onSelect: () => void openSteamLogs() },
    ],
  };
}

function helpMenu(): MenuItem {
  return {
    label: t("menu.help"),
    submenu: [
      ...tasks.map((task) => ({ label: t(`task.${task.id}`), onSelect: () => dialog.set({ kind: "task", task: task.id }) })),
      separator,
      { label: t("menu.welcome"), onSelect: () => dialog.set({ kind: "welcome" }) },
      { label: "GitHub", onSelect: () => void openUrl(REPOSITORY) },
      separator,
      { label: `${t("settings.report")}…`, onSelect: () => void saveReport() },
      { label: t("menu.reportIssue"), onSelect: () => void openUrl(`${REPOSITORY}/issues`) },
      ...(isMac ? [] : [separator, updateItem(), aboutItem()]),
    ],
  };
}

function menus(): MenuItem[] {
  const shared = [fileMenu(), editMenu(), viewMenu(), steamMenu()];
  if (!isMac) return [...shared, helpMenu()];
  // AppKit adds its window commands to the menu that closes windows.
  const windowMenu: MenuItem = { label: t("menu.window"), submenu: [{ role: "minimize" }, { role: "zoom" }, separator, { role: "close" }] };
  return [appMenu(), ...shared, windowMenu, helpMenu()];
}

/** Keeps the menus in step with the open game, the settings and the language. */
export function followMenu() {
  effect(() => {
    // Windows and Linux do not show it, but its shortcuts work there too.
    Menu.setApplicationMenu(menus());
    Menu.setDockMenu([
      { label: t("action.backupAccount"), onSelect: () => void backUpAccount() },
      { label: t("setup.title"), onSelect: () => page.set("connection") },
      { label: t("activity.title"), onSelect: () => page.set("activity") },
    ]);
  });
}

/** The same menus from a button, where the system shows no menu bar. */
export function popUpMenus(at: { x: number; y: number }) {
  void Menu.popup(menus(), at);
}
