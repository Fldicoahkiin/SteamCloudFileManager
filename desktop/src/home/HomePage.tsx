import { Image, Scroll, Text, View, computed, resource } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Button as BaseButton, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { History, type Game, type GameState } from "engine-bridge";
import { syncText, troubled } from "../history/SyncHistory";
import { steamStateText } from "../library/Sidebar";
import { backUpAccount, dialog, gameTitle, games, openGame, operations, page, running, steam } from "../state";
import { Icon, type IconName, type Tone } from "../ui/Icon";
import app from "../ui/icons/app.png";
import { Button } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatTime } from "../ui/format";
import { tasks } from "./tasks";

const RECENT = 5;
const TROUBLED = 3;

interface Known {
  game: Game;
  state: GameState;
}

/** What needs the user, what they can do here, and what changed lately, across all games. */
export function HomePage() {
  const source = computed(() => {
    const ended = operations().filter((operation) => operation.state !== "running").length;
    return `${(games() ?? []).map((game) => game.appId).join(",")}:${ended}`;
  });
  const states = resource(source, () => History.overview((games() ?? []).map((game) => game.appId)));
  const known = computed<Known[]>(() => {
    const byId = new Map((states() ?? []).map((state) => [state.appId, state]));
    return (games() ?? []).flatMap((game) => {
      const state = byId.get(game.appId);
      return state ? [{ game, state }] : [];
    });
  });
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12 flex-row items-center border-b border-border">
        <Text role="header" class="flex-1 px-4 text-base font-semibold text-foreground">{t("home.title")}</Text>
      </TitleBar>
      <Scroll class="flex-1">
        <View class="mx-auto w-full max-w-[760px] gap-7 px-8 py-7">
          <Identity />
          <State known={known()} failed={states.error() != null} />
          <Tasks />
          <Recent known={known()} />
        </View>
      </Scroll>
    </View>
  );
}

function Identity() {
  const files = () => (games() ?? []).reduce((sum, game) => sum + game.fileCount, 0);
  return (
    <View class="flex-row items-center gap-3">
      <Image src={app} style={{ width: 48, height: 48 }} />
      <View class="flex-1 gap-0.5">
        <Text class="text-lg font-semibold text-foreground">{t("app.name")}</Text>
        <Text class="text-sm text-muted-foreground">
          {games() ? t("home.summary", { games: games()!.length, files: files() }) : t("games.loading")}
        </Text>
      </View>
    </View>
  );
}

function Group(props: { title: string; children: JSX.Element }) {
  return (
    <View class="gap-2">
      <Text role="header" class="text-sm font-medium text-muted-foreground">{props.title}</Text>
      <View class="overflow-hidden rounded-xl border border-border bg-card">{props.children}</View>
    </View>
  );
}

function Line(props: { icon: IconName; tone?: Tone; title: string; text?: string; first?: boolean; children?: JSX.Element }) {
  return (
    <View class={`min-h-14 flex-row items-center gap-3 px-4 py-2.5 ${props.first ? "" : "border-t border-border"}`}>
      <Icon name={props.icon} tone={props.tone ?? "muted-foreground"} />
      <View class="flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{props.title}</Text>
        {props.text ? <Text class="text-xs text-muted-foreground">{props.text}</Text> : null}
      </View>
      {props.children}
    </View>
  );
}

function State(props: { known: Known[]; failed: boolean }) {
  const unsaved = () => props.known.filter(({ game, state }) => game.fileCount > 0 && state.lastBackup == null).length;
  const latest = () => Math.max(0, ...props.known.map(({ state }) => state.lastBackup ?? 0));
  const problems = () => props.known.filter(({ state }) => troubled(state.lastSync));
  const backingUp = () => running().some((operation) => operation.kind === "accountBackup");
  return (
    <Group title={t("home.state")}>
      {steam() && !steam()!.online ? (
        <Line first icon="cloud-off" title={steamStateText()} text={t(steam()!.path ? "home.offlineText" : "stageHelp.notFound")}>
          <Button label={t("home.why")} onPress={() => page.set("connection")} />
        </Line>
      ) : null}
      <Line
        first={steam()?.online !== false}
        icon={unsaved() > 0 ? "archive" : "shield-check"}
        tone={unsaved() > 0 ? "local" : "synced"}
        title={
          props.known.length === 0
            ? t(games()?.length === 0 ? "games.empty" : props.failed ? "backups.failed" : "backups.loading")
            : unsaved() > 0
              ? counted("home.unsaved", unsaved())
              : t("home.allSaved", { time: formatTime(latest()) })
        }
        text={t("home.backupText")}
      >
        <Button
          icon="archive"
          variant={unsaved() > 0 ? "primary" : "secondary"}
          label={t("action.backupAccount")}
          busy={backingUp()}
          disabled={!games()?.length}
          onPress={() => void backUpAccount()}
        />
      </Line>
      {problems().slice(0, TROUBLED).map(({ game, state }) => (
        <Line
          icon="triangle-alert"
          tone="local"
          title={t("home.problem", { name: gameTitle(game), what: syncText(state.lastSync!) })}
          text={t("health.when", { time: formatTime(state.lastSync!.time) })}
        >
          <Button label={t("action.details")} onPress={() => openGame(game, "syncs")} />
        </Line>
      ))}
      {props.known.length > 0 && problems().length === 0 ? <Line icon="circle-check" tone="synced" title={t("home.noProblem")} /> : null}
      {problems().length > TROUBLED ? <Line icon="ellipsis" title={t("home.moreProblems", { count: problems().length - TROUBLED })} /> : null}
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
