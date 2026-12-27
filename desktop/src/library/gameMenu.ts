import { openUrl } from "nsh";
import { AlertDialog } from "nsh/base";
import { openPath, type MenuItem } from "nsh/desktop";
import { t } from "nsh/i18n";
import type { Game } from "engine-bridge";
import { backUp, dialog, gameStates, gameTitle, openGame, openRules, pickAndUpload, preferences, saveCopies, steam, switchCloud, syncAgain } from "../state";
import { errorText } from "../ui/format";
import { copyItem, grouped, item } from "../ui/popup";

async function toggleCloud(game: Game, enabled: boolean) {
  try {
    await switchCloud(game, enabled);
  } catch (failure) {
    await AlertDialog.show({ title: t("menu.cloudFailed", { name: gameTitle(game) }), description: errorText(failure), actions: [{ id: "close", label: t("action.close"), role: "cancel" }] });
  }
}

async function retrySync(game: Game) {
  try {
    openGame(game, "syncs");
    await syncAgain(game);
  } catch (failure) {
    await AlertDialog.show({ title: t("menu.syncFailed", { name: gameTitle(game) }), description: errorText(failure), actions: [{ id: "close", label: t("action.close"), role: "cancel" }] });
  }
}

/** Everything that can be done with a game. */
export function gameMenu(game: Game): MenuItem[] {
  const syncs = gameStates()?.get(game.appId)?.sync !== "disabled";
  return grouped(
    [
      item("archive", t("action.backup"), () => backUp(game)),
      item("rotate-ccw", t("menu.restore"), () => openGame(game, "backups")),
      item("download", t("action.saveCopies"), () => saveCopies(game)),
      preferences().cloudChanges ? item("upload", t("action.uploadFiles"), () => pickAndUpload(game)) : null,
    ],
    [
      item("file", t("section.files"), () => openGame(game, "files")),
      item("activity", t("section.syncs"), () => openGame(game, "syncs")),
      item("folder-open", t("menu.locations"), () => dialog.set({ kind: "locations", game })),
      game.installFolder ? item("folder-open", t("menu.installFolder"), () => openPath(game.installFolder!)) : null,
      item("settings", t("rules.title"), () => openRules(game)),
    ],
    [
      steam()?.reachable ? { label: t("menu.cloudSync"), checked: syncs, disabled: steam()?.cloudEnabled === false, onSelect: () => void toggleCloud(game, !syncs) } : null,
      steam()?.online && syncs && game.installed ? item("refresh-cw", t("menu.syncAgain"), () => retrySync(game)) : null,
      item("steam", t("menu.inLibrary"), () => openUrl(`steam://nav/games/details/${game.appId}`)),
      item("cloud", t("menu.gameCloudPage"), () => openUrl(`steam://openurl/https://store.steampowered.com/account/remotestorageapp/?appid=${game.appId}`)),
      item("house", t("menu.storePage"), () => openUrl(`https://store.steampowered.com/app/${game.appId}`)),
      copyItem([
        [t("menu.gameName"), gameTitle(game)],
        ["App ID", String(game.appId)],
      ]),
    ],
  );
}
