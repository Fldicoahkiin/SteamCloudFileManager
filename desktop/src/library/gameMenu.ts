import { openUrl } from "nsh";
import type { MenuItem } from "nsh/desktop";
import { t } from "nsh/i18n";
import type { Game } from "engine-bridge";
import { backUp, dialog, gameTitle, openGame, openRules, pickAndUpload, preferences, saveCopies } from "../state";
import { copyItem, grouped, item } from "../ui/popup";

/** Everything that can be done with a game. */
export function gameMenu(game: Game): MenuItem[] {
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
      item("settings", t("rules.title"), () => openRules(game)),
    ],
    [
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
