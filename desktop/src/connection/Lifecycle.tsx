import { Text, View, signal } from "nsh";
import { t } from "nsh/i18n";
import { Dialogs, Settings, Steam, type StageState, type StageStatus } from "engine-bridge";
import { dialog, loadGames, refreshSteam, running, steam } from "../state";
import { Icon, type IconName, type Tone } from "../ui/Icon";
import { Button } from "../ui/controls";
import { errorText, formatClock } from "../ui/format";

export function stageLook(state: StageState): { name: IconName; tone: Tone; spin?: boolean } {
  switch (state) {
    case "ready":
      return { name: "circle-check", tone: "synced" };
    case "pending":
      return { name: "circle-dashed", tone: "muted-foreground" };
    case "interfaceStarting":
      return { name: "loader-circle", tone: "local", spin: true };
    default:
      return { name: "circle-alert", tone: "local" };
  }
}

/** Closes Steam if it runs and starts it in debug mode, and says why when that fails. */
export function useRestart() {
  const busy = signal(false);
  const error = signal<string | null>(null);
  const restart = async () => {
    busy.set(true);
    error.set(null);
    try {
      await Steam.restartInDebugMode();
      await refreshSteam();
    } catch (failure) {
      error.set(errorText(failure));
    }
    busy.set(false);
  };
  return { busy, error, restart };
}

/** What stands between the app and live cloud data: every stage, since when it is so, and the way past the one that blocks. */
export function Lifecycle(props: { detailed?: boolean }) {
  const stages = () => steam()?.stages ?? [];
  return (
    <View>
      {stages().map((status, index) => (
        <Stage status={status} last={index === stages().length - 1} detailed={props.detailed ?? false} />
      ))}
    </View>
  );
}

type Blocked = Exclude<StageState, "ready" | "pending">;

/** What a blocked stage means and the button that gets past it. */
export function Remedy(props: { status: StageStatus }) {
  const { busy, error, restart } = useRestart();
  const state = () => props.status.state as Blocked;
  const choose = async () => {
    error.set(null);
    const folder = await Dialogs.pickFolder(t("settings.steamFolder"));
    if (!folder) return;
    const problem = await Settings.setSteamFolder(folder);
    if (problem) error.set(t(`steamFolder.${problem}`));
    else await Promise.all([refreshSteam(), loadGames()]);
  };
  return (
    <View class="gap-2">
      <View class="flex-row items-center gap-3">
        <Text class="flex-1 select-text text-sm text-muted-foreground">{t(`stageHelp.${state()}`, { port: String(steam()?.port ?? "") })}</Text>
        {state() === "notFound" ? <Button icon="folder-open" label={t("setup.choose")} onPress={() => void choose()} /> : null}
        {state() === "notRunning" || state() === "noDebugMode" ? (
          <Button
            variant="primary"
            busy={busy()}
            disabled={running().length > 0}
            label={t(state() === "notRunning" ? "setup.start" : "setup.restart")}
            onPress={() => void restart()}
          />
        ) : null}
        {state() === "portTaken" ? <Button label={t("connection.changePort")} onPress={() => dialog.set({ kind: "settings", section: "steam" })} /> : null}
      </View>
      {error() ? <Text class="select-text text-sm text-destructive">{error()!}</Text> : null}
    </View>
  );
}

function Stage(props: { status: StageStatus; last: boolean; detailed: boolean }) {
  const icon = () => stageLook(props.status.state);
  const facts = () =>
    [
      props.status.detail,
      props.detailed && props.status.since != null ? t("connection.since", { time: formatClock(props.status.since).slice(0, 8) }) : null,
      props.detailed && props.status.state !== "pending" ? t("connection.checkedIn", { ms: Math.max(1, Math.round(props.status.checkedInMs)) }) : null,
    ]
      .filter(Boolean)
      .join(" · ");
  const problem = () => props.status.state as Blocked;
  const port = () => String(steam()?.port ?? "");
  const blocked = () => props.status.state !== "ready" && props.status.state !== "pending";
  return (
    <View class="flex-row gap-3">
      <View class="items-center">
        <View class="h-5 justify-center">
          <Icon {...icon()} />
        </View>
        {props.last ? null : <View class="my-1 min-h-3 w-px flex-1 bg-border" />}
      </View>
      <View class={`flex-1 flex-row items-center gap-3 ${props.last ? "" : "pb-3"}`}>
        <View class="flex-1 gap-0.5" accessibilityState={{ checked: props.status.state === "ready" }}>
          <Text class={`text-sm ${props.status.state === "pending" ? "text-muted-foreground" : "font-medium text-foreground"}`}>
            {blocked() ? t(`stageProblem.${problem()}`, { port: port() }) : t(`stage.${props.status.stage}`)}
          </Text>
          {blocked() ? <Remedy status={props.status} /> : null}
          {facts() ? <Text class="select-text font-mono text-xs text-muted-foreground">{facts()}</Text> : null}
        </View>
      </View>
    </View>
  );
}
