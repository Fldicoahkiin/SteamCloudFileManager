import { Text, View, resource, signal } from "nsh";
import { t } from "nsh/i18n";
import { Locations, Steam, type CloudFile, type Game } from "engine-bridge";
import { isRoutine, syncText } from "../history/SyncHistory";
import { gameSection, gameStates, isUnsynced, steam, switchCloud, syncAgain } from "../state";
import { Icon } from "../ui/Icon";
import { Button, Switch } from "../ui/controls";
import { counted } from "../ui/counted";
import { errorText, formatSize, formatTime } from "../ui/format";
import { needsUser, syncLooks } from "./syncState";

/** Whether this game's saves are in order: where its sync stands, and when it was last synced and backed up. */
export function GameSummary(props: { game: Game; files: CloudFile[] | null }) {
  const state = () => gameStates()?.get(props.game.appId) ?? null;
  const sync = () => state()?.sync ?? "unknown";
  const limits = resource(
    () => props.game.appId,
    (appId) => Locations.read(appId),
  );
  const used = () => {
    const files = props.files?.filter((file) => file.cloud) ?? [];
    const size = formatSize(files.reduce((sum, file) => sum + (file.cloud?.size ?? 0), 0));
    const quota = limits()?.quota;
    return quota ? t("summary.used", { size, quota: formatSize(quota) }) : size;
  };
  const meaning = () => {
    if (isUnsynced(props.game)) return t("summary.unsynced");
    if (sync() === "changesInCloud") return t("summary.changesInCloud");
    if (sync() === "disabled") return t("summary.disabled");
    return needsUser(sync()) || sync() === "inProgress" ? t(`syncMeaning.${sync()}`) : null;
  };
  const facts = () => {
    const { lastSync = null, lastBackup = null } = state() ?? {};
    return [
      props.files ? counted("files.checked", props.files.length, { size: used() }) : null,
      !lastSync
        ? t("summary.noSync")
        : isRoutine(lastSync)
          ? t("summary.lastQuietSync", { time: formatTime(lastSync.time) })
          : t("summary.lastSync", { time: formatTime(lastSync.time), what: syncText(lastSync) }),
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
      {sync() === "failed" && gameSection() !== "syncs" ? <Button variant="ghost" label={t("home.why")} onPress={() => gameSection.set("syncs")} /> : null}
      {sync() === "failed" && steam()?.online ? <SyncAgain game={props.game} /> : null}
      <CloudSwitch game={props.game} />
    </View>
  );
}

function SyncAgain(props: { game: Game }) {
  const busy = signal(false);
  const error = signal<string | null>(null);
  const start = async () => {
    busy.set(true);
    error.set(null);
    try {
      await syncAgain(props.game);
    } catch (failure) {
      error.set(errorText(failure));
    }
    busy.set(false);
  };
  return (
    <View class="items-end gap-1">
      <Button icon="refresh-cw" busy={busy()} label={t("summary.syncAgain")} onPress={() => void start()} />
      {error() ? <Text class="text-xs text-destructive">{error()!}</Text> : null}
    </View>
  );
}

/** Steam's own switch for this game, while Steam can be asked. */
function CloudSwitch(props: { game: Game }) {
  const cloud = resource(
    () => steam()?.reachable && `${props.game.appId}:${gameStates()?.get(props.game.appId)?.sync === "disabled"}`,
    () => Steam.gameCloud(props.game.appId),
  );
  const wanted = signal<boolean | null>(null);
  const error = signal<string | null>(null);
  const change = async (enabled: boolean) => {
    wanted.set(enabled);
    error.set(null);
    try {
      await switchCloud(props.game, enabled);
      await cloud.refetch();
    } catch (failure) {
      error.set(errorText(failure));
    }
    wanted.set(null);
  };
  return (
    <>
      {cloud()?.available ? (
        <View class="items-end gap-1">
          <View class="flex-row items-center gap-2" tooltip={t("summary.cloudHint")}>
            <Text class="text-sm text-muted-foreground">{t("home.sync")}</Text>
            <Switch checked={wanted() ?? cloud()!.enabled} disabled={wanted() !== null || steam()?.cloudEnabled === false} label={t("home.sync")} onChange={(on) => void change(on)} />
          </View>
          {error() ? <Text class="text-xs text-destructive">{error()!}</Text> : null}
        </View>
      ) : null}
    </>
  );
}
