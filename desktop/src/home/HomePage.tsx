import { Scroll, Text, View, computed, resource } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Button as BaseButton, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { Support } from "engine-bridge";
import { syncText } from "../history/SyncHistory";
import { outcomeText } from "../operations/OperationResult";
import { progressText } from "../operations/progress";
import { backUpAccount, dialog, followedOperation, gameStates, gameTitle, games, gamesError, openGame, running, steam } from "../state";
import { Icon } from "../ui/Icon";
import { Button } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatTime } from "../ui/format";
import { Group, Line } from "./Group";
import { SteamPanel } from "./SteamPanel";
import { SyncPanel, knownGames, type Known } from "./SyncPanel";
import { tasks } from "./tasks";

const RECENT = 5;

/** The state of Steam and of every game's sync, what the user can do here, and what changed lately. */
export function HomePage() {
  const known = computed(knownGames);
  const isUnread = computed(() => !games() && gamesError() !== null);
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12 flex-row items-center border-b border-border">
        <Text role="header" class="flex-1 px-4 text-base font-semibold text-foreground">{t("home.title")}</Text>
      </TitleBar>
      <Scroll class="flex-1">
        <View class="mx-auto w-full max-w-[760px] gap-7 px-8 py-7">
          <Identity />
          <SteamPanel />
          {isUnread() ? null : <SyncPanel known={known()} />}
          {isUnread() ? null : <Backups known={known()} />}
          <Tasks />
          <Recent known={known()} />
        </View>
      </Scroll>
    </View>
  );
}

function Identity() {
  const about = resource(() => Support.about());
  const files = () => (games() ?? []).reduce((sum, game) => sum + game.fileCount, 0);
  const summary = () => {
    if (games()) return `${counted("home.games", games()!.length)} · ${counted("game.count", files())}`;
    if (!gamesError()) return t("games.loading");
    return steam()?.path == null ? t("steam.notFound") : gamesError()!;
  };
  return (
    <View class="flex-row items-center gap-3">
      <Icon name="mark" size={60} />
      <View class="flex-1 gap-0.5">
        <View class="flex-row items-baseline gap-2">
          <Text class="text-lg font-semibold text-foreground">{t("app.name")}</Text>
          <Text class="select-text text-sm tabular-nums text-muted-foreground">{about()?.version ?? ""}</Text>
        </View>
        <Text class="text-sm text-muted-foreground">{summary()}</Text>
      </View>
    </View>
  );
}

function Backups(props: { known: Known[] }) {
  const unsaved = () => props.known.filter(({ game, state }) => game.fileCount > 0 && state.lastBackup == null).length;
  const latest = () => Math.max(0, ...props.known.map(({ state }) => state.lastBackup ?? 0));
  const current = computed(() => running().find((operation) => operation.kind === "accountBackup") ?? null);
  const isBackingUp = computed(() => current() !== null);
  const title = () => {
    if (games()?.length === 0) return t("games.empty");
    if (!gameStates()) return t("backups.loading");
    return unsaved() > 0 ? counted("home.unsaved", unsaved()) : t("home.allSaved", { time: formatTime(latest()) });
  };
  return (
    <Group title={t("section.backups")}>
      {isBackingUp() ? (
        <Line first icon="loader-circle" spin tone="foreground" title={outcomeText(current()!)} text={progressText(current()!, Date.now())}>
          <Button label={t("home.showBackup")} onPress={() => followedOperation.set(current()!.id)} />
        </Line>
      ) : (
        <Line first icon={unsaved() > 0 ? "archive" : "shield-check"} tone={unsaved() > 0 ? "local" : "synced"} title={title()} text={t("home.backupText")}>
          <Button icon="archive" label={t("action.backupAccount")} disabled={!games()?.length} onPress={() => void backUpAccount()} />
        </Line>
      )}
    </Group>
  );
}

function Pressable(props: { first?: boolean; onPress: () => void; children: JSX.Element }) {
  return (
    <BaseButton
      onPress={props.onPress}
      class={`min-h-14 flex-row items-center gap-3 px-4 py-2.5 transition-colors hover:bg-accent/60 focus-visible:ring-2 focus-visible:ring-ring ${props.first ? "" : "border-t border-border"}`}
    >
      {props.children}
      <Icon name="chevron-right" size={14} tone="muted-foreground" />
    </BaseButton>
  );
}

function Tasks() {
  return (
    <Group title={t("home.tasks")}>
      {tasks.map((task, index) => (
        <Pressable first={index === 0} onPress={() => dialog.set({ kind: "task", task: task.id })}>
          <Icon name={task.icon} tone="muted-foreground" />
          <View class="flex-1 gap-0.5">
            <Text class="text-sm font-medium text-foreground">{t(`task.${task.id}`)}</Text>
            <Text class="text-xs text-muted-foreground">{t(`task.${task.id}.text`)}</Text>
          </View>
        </Pressable>
      ))}
    </Group>
  );
}

function Recent(props: { known: Known[] }) {
  const recent = () =>
    props.known
      .filter(({ state }) => state.lastChange)
      .sort((a, b) => b.state.lastChange!.time - a.state.lastChange!.time)
      .slice(0, RECENT);
  return (
    <>
      {recent().length === 0 ? null : (
        <Group title={t("home.recent")}>
          {recent().map(({ game, state }, index) => (
            <Pressable first={index === 0} onPress={() => openGame(game, "syncs")}>
              <View class="flex-1 gap-0.5">
                <Text class="truncate text-sm text-foreground">{gameTitle(game)}</Text>
                <Text class="truncate text-xs text-muted-foreground">{syncText(state.lastChange!)}</Text>
              </View>
              <Text class="text-xs text-muted-foreground">{formatTime(state.lastChange!.time)}</Text>
            </Pressable>
          ))}
        </Group>
      )}
    </>
  );
}
