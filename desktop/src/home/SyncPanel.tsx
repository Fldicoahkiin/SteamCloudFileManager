import { Text, View, computed, token } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { t } from "nsh/i18n";
import type { Game, GameState, SyncState } from "engine-bridge";
import { NetworkCheckButton, NetworkCheckResult, useNetworkCheck } from "../connection/NetworkCheck";
import { syncText } from "../history/SyncHistory";
import { needsUser, syncLooks, syncStates } from "../library/syncState";
import { gameStates, gameTitle, games, openGame, shownSync, steam } from "../state";
import { Icon } from "../ui/Icon";
import { Button } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatTime } from "../ui/format";
import { Group, Line } from "./Group";

const LISTED = 4;

export interface Known {
  game: Game;
  state: GameState;
}

/** Where every game's saves stand, which ones need the user, and what Steam did last. */
export function SyncPanel(props: { known: Known[] }) {
  const check = useNetworkCheck();
  const counts = computed(() =>
    syncStates.map((sync) => ({ sync, count: props.known.filter(({ state }) => state.sync === sync).length })).filter(({ count }) => count > 0),
  );
  const urgent = computed(() =>
    props.known
      .filter(({ state }) => needsUser(state.sync))
      .sort((a, b) => syncStates.indexOf(a.state.sync) - syncStates.indexOf(b.state.sync)),
  );
  const busy = () => props.known.filter(({ state }) => state.sync === "inProgress");
  const latest = computed(() =>
    props.known.reduce<Known | null>((last, item) => ((item.state.lastSync?.time ?? 0) > (last?.state.lastSync?.time ?? 0) ? item : last), null),
  );
  const unrecorded = () => props.known.every(({ state }) => state.sync === "unknown");
  const off = () => steam()?.cloudEnabled === false;
  const title = () => {
    if (off()) return t("home.cloudOff");
    if (busy().length > 0) return t("home.syncing", { name: busy().map(({ game }) => gameTitle(game)).join(t("listSeparator")) });
    if (!gameStates()) return t("sync.loading");
    if (urgent().length > 0) return counted("home.urgent", urgent().length);
    return t(unrecorded() ? "home.noRecord" : "home.calm");
  };
  const text = () => {
    if (off()) return t("home.cloudOffText");
    const last = latest();
    if (!last && unrecorded()) return t("home.noRecordText");
    return last ? t("home.lastSync", { name: gameTitle(last.game), time: formatTime(last.state.lastSync!.time), what: syncText(last.state.lastSync!) }) : "";
  };
  const look = () => {
    if (off()) return { name: "cloud-off" as const, tone: "local" as const };
    if (busy().length > 0) return { name: "loader-circle" as const, tone: "cloud" as const, spin: true };
    if (urgent().length === 0 && unrecorded()) return { name: "circle-dashed" as const, tone: "muted-foreground" as const };
    return urgent().length > 0 ? { name: "triangle-alert" as const, tone: "local" as const } : { name: "circle-check" as const, tone: "synced" as const };
  };
  return (
    <Group title={t("home.sync")}>
      <View class="flex-row items-center gap-3 px-4 py-3">
        <Icon {...look()} size={20} />
        <View class="flex-1 gap-0.5">
          <Text class="text-base font-semibold text-foreground">{title()}</Text>
          <Text class="text-xs text-muted-foreground">{text()}</Text>
        </View>
        <NetworkCheckButton check={check} />
      </View>
      {check.probes() ? (
        <View class="px-4 pb-3">
          <NetworkCheckResult check={check} />
        </View>
      ) : null}
      {counts().length > 0 ? (
        <View class="gap-3 border-t border-border px-4 py-3">
          <View class="h-2 flex-row gap-0.5 overflow-hidden rounded-full" accessibilityElementsHidden>
            {counts().map(({ sync, count }) => (
              <View style={{ flexGrow: count, flexBasis: 0, backgroundColor: token(syncLooks[sync].tone) }} />
            ))}
          </View>
          <View class="-mx-1.5 flex-row flex-wrap gap-y-1">
            {counts().map(({ sync, count }) => (
              <Tally sync={sync} count={count} />
            ))}
          </View>
          {shownSync() ? <Text class="text-xs text-muted-foreground">{t(`syncMeaning.${shownSync()!}`)}</Text> : null}
        </View>
      ) : null}
      {urgent().slice(0, LISTED).map(({ game, state }) => (
        <Line
          icon={syncLooks[state.sync].icon}
          tone={syncLooks[state.sync].tone}
          title={t("home.problem", { name: gameTitle(game), what: t(`syncState.${state.sync}`) })}
          text={[t(`syncMeaning.${state.sync}`), state.lastSync ? formatTime(state.lastSync.time) : ""].filter(Boolean).join(" · ")}
        >
          <Button label={t(state.sync === "failed" ? "home.why" : "home.compare")} onPress={() => openGame(game, state.sync === "failed" ? "syncs" : "files")} />
        </Line>
      ))}
      {urgent().length > LISTED ? <Line icon="ellipsis" title={counted("home.moreProblems", urgent().length - LISTED)} /> : null}
    </Group>
  );
}

/** How many games are in one state; pressing it lists only those in the sidebar. */
function Tally(props: { sync: SyncState; count: number }) {
  const chosen = () => shownSync() === props.sync;
  return (
    <BaseButton
      onPress={() => shownSync.set(chosen() ? null : props.sync)}
      accessibilityState={{ selected: chosen() }}
      accessibilityHint={t("home.showOnly")}
      class={`h-7 flex-row items-center gap-1.5 rounded-md px-1.5 transition-colors focus-visible:ring-2 focus-visible:ring-ring ${chosen() ? "bg-accent" : "hover:bg-accent/60"}`}
    >
      <Icon name={syncLooks[props.sync].icon} tone={syncLooks[props.sync].tone} size={14} />
      <Text class="text-sm text-foreground">{t(`syncState.${props.sync}`)}</Text>
      <Text class="text-sm text-muted-foreground">{String(props.count)}</Text>
    </BaseButton>
  );
}

/** The games Steam knows a state for. */
export function knownGames(): Known[] {
  const states = gameStates();
  return (games() ?? []).flatMap((game) => {
    const state = states?.get(game.appId);
    return state ? [{ game, state }] : [];
  });
}
