import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { CloudFile, Game } from "engine-bridge";
import { syncText } from "../history/SyncHistory";
import { gameSection, gameStates } from "../state";
import { Icon } from "../ui/Icon";
import { Button } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatSize, formatTime } from "../ui/format";
import { shownVersion } from "./status";
import { needsUser, syncLooks } from "./syncState";

/** Whether this game's saves are in order: where its sync stands, and when it was last synced and backed up. */
export function GameSummary(props: { game: Game; files: CloudFile[] | null }) {
  const state = () => gameStates()?.get(props.game.appId) ?? null;
  const sync = () => state()?.sync ?? "unknown";
  const meaning = () => (needsUser(sync()) || sync() === "changesInCloud" || sync() === "inProgress" ? t(`syncMeaning.${sync()}`) : null);
  const facts = () => {
    const known = state();
    if (!known) return "";
    const { lastSync, lastBackup } = known;
    const size = (props.files ?? []).reduce((sum, file) => sum + (shownVersion(file)?.size ?? 0), 0);
    return [
      props.files ? counted("files.checked", props.files.length, { size: formatSize(size) }) : null,
      lastSync ? t("summary.lastSync", { time: formatTime(lastSync.time), what: syncText(lastSync) }) : t("summary.noSync"),
      lastBackup ? t("summary.lastBackup", { time: formatTime(lastBackup) }) : t("summary.noBackup"),
    ]
      .filter((fact) => fact !== null)
      .join(" · ");
  };
  return (
    <View class="flex-row items-center gap-3 px-4 pt-3">
      <Icon name={syncLooks[sync()].icon} tone={syncLooks[sync()].tone} size={20} spin={sync() === "inProgress"} />
      <View class="flex-1 gap-0.5">
        <Text class="text-sm font-semibold text-foreground">{t(`syncState.${sync()}`)}</Text>
        {meaning() ? <Text class="text-sm text-muted-foreground">{meaning()!}</Text> : null}
        <Text class="text-xs tabular-nums text-muted-foreground">{facts()}</Text>
      </View>
      {sync() === "failed" && gameSection() !== "syncs" ? <Button label={t("home.why")} onPress={() => gameSection.set("syncs")} /> : null}
    </View>
  );
}
