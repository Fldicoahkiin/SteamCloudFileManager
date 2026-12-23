import { Text, View, signal } from "nsh";
import { Dialog } from "nsh/base";
import { t } from "nsh/i18n";
import { Steam } from "engine-bridge";
import { dialog, refreshSteam, steam } from "../state";
import { Icon } from "../ui/Icon";
import { Button, IconButton } from "../ui/controls";

/** The three things the live view of the cloud needs, checked while the guide is open. */
export function SetupDialog() {
  const busy = signal(false);
  const error = signal<string | null>(null);
  const close = () => dialog.set(null);
  const restart = async () => {
    busy.set(true);
    error.set(null);
    try {
      await Steam.restartInDebugMode();
      await refreshSteam();
    } catch (failure) {
      error.set(String(failure));
    }
    busy.set(false);
  };
  return (
    <Dialog
      open
      animation="fade"
      accessibilityLabel={t("setup.title")}
      onOpenChange={close}
      backdropClass="bg-backdrop"
      class="m-auto w-[520px] gap-4 rounded-xl border border-border bg-popover p-5 shadow-xl"
    >
      <View class="flex-row items-start">
        <View class="flex-1 gap-1">
          <Text role="header" class="text-base font-semibold text-foreground">{t("setup.title")}</Text>
          <Text class="text-sm text-muted-foreground">{t("setup.text")}</Text>
        </View>
        <IconButton icon="x" label={t("action.close")} onPress={close} />
      </View>
      <View class="gap-3">
        <Check done={steam()?.path != null} title={t("setup.found")} text={steam()?.path ?? t("setup.foundHelp")} />
        <Check done={steam()?.running === true} title={t("setup.running")} text={t("setup.runningHelp")} />
        <Check done={steam()?.reachable === true} title={t("setup.debug")} text={t("setup.debugHelp")} />
      </View>
      {error() ? <Text class="select-text text-sm text-destructive">{error()!}</Text> : null}
      {steam()?.path && !steam()?.reachable ? (
        <View class="gap-3 border-t border-border pt-4">
          <Text class="text-sm text-foreground">{t(steam()?.running ? "setup.restartEffect" : "setup.startEffect")}</Text>
          <View class="flex-row justify-end gap-2">
            <Button label={t("setup.later")} onPress={close} />
            <Button
              variant="primary"
              busy={busy()}
              label={t(steam()?.running ? "setup.restart" : "setup.start")}
              onPress={() => void restart()}
            />
          </View>
        </View>
      ) : (
        <View class="flex-row justify-end">
          <Button variant="primary" label={t("action.done")} onPress={close} />
        </View>
      )}
    </Dialog>
  );
}

function Check(props: { done: boolean; title: string; text: string }) {
  return (
    <View class="flex-row gap-3">
      <View class="h-5 justify-center">
        <Icon name={props.done ? "circle-check" : "circle-dashed"} tone={props.done ? "synced" : "muted-foreground"} />
      </View>
      <View class="flex-1 gap-0.5">
        <Text class="text-sm font-medium text-foreground">{props.title}</Text>
        <Text class="select-text text-sm text-muted-foreground">{props.text}</Text>
      </View>
    </View>
  );
}
