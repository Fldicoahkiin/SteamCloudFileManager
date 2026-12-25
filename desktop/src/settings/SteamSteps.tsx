import { Text, View, signal } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { t } from "nsh/i18n";
import { Dialogs, Settings, Steam } from "engine-bridge";
import { loadGames, refreshSteam, running, steam } from "../state";
import { Icon } from "../ui/Icon";
import { Button } from "../ui/controls";
import { errorText } from "../ui/format";

/** What stands between the app and live cloud data, checked while it shows, with the way past each. */
export function SteamSteps() {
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
  const choose = async () => {
    error.set(null);
    const folder = await Dialogs.pickFolder(t("settings.steamFolder"));
    if (!folder) return;
    const problem = await Settings.setSteamFolder(folder);
    if (problem) error.set(t(`steamFolder.${problem}`));
    else await Promise.all([refreshSteam(), loadGames()]);
  };
  const found = () => steam()?.path != null;
  const onlineText = () => {
    if (steam()?.online) return steam()?.userName ?? "";
    return t(steam()?.waitsForSignIn ? "setup.signInHelp" : "setup.onlineHelp");
  };
  return (
    <View class="gap-3">
      <Check done={found()} title={t("setup.found")} text={steam()?.path ?? t("setup.foundHelp")}>
        {steam() && !found() ? <Button icon="folder-open" label={t("setup.choose")} onPress={() => void choose()} /> : null}
      </Check>
      <Check done={steam()?.running === true} title={t("setup.running")} text={t("setup.runningHelp")} />
      <Check done={steam()?.reachable === true} title={t("setup.debug")} text={t("setup.debugHelp")} />
      {steam()?.reachable ? <Check done={steam()!.online} title={t("setup.online")} text={onlineText()} /> : null}
      {found() && !steam()?.online && !steam()?.waitsForSignIn ? (
        <View class="flex-row items-center gap-3 rounded-(--radius) bg-muted p-3">
          <Text class="flex-1 text-sm text-foreground">{t(steam()?.running ? "setup.restartEffect" : "setup.startEffect")}</Text>
          <Button
            variant={steam()?.reachable ? "secondary" : "primary"}
            busy={busy()}
            disabled={running().length > 0}
            label={t(steam()?.running ? "setup.restart" : "setup.start")}
            onPress={() => void restart()}
          />
        </View>
      ) : null}
      {error() ? <Text class="select-text text-sm text-destructive">{error()!}</Text> : null}
    </View>
  );
}

function Check(props: { done: boolean; title: string; text: string; children?: JSX.Element }) {
  return (
    <View class="flex-row gap-3">
      <View class="h-5 justify-center">
        <Icon name={props.done ? "circle-check" : "circle-dashed"} tone={props.done ? "synced" : "muted-foreground"} />
      </View>
      <View class="flex-1 gap-0.5" accessibilityState={{ checked: props.done }}>
        <Text class="text-sm font-medium text-foreground">{props.title}</Text>
        <Text class="select-text text-sm text-muted-foreground">{props.text}</Text>
      </View>
      {props.children}
    </View>
  );
}
