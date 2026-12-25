import { Text, View, resource, signal } from "nsh";
import { Dialog } from "nsh/base";
import { t } from "nsh/i18n";
import { Settings } from "engine-bridge";
import { dialog, games, savePreferences, steam } from "../state";
import { Icon, type IconName } from "../ui/Icon";
import { Button } from "../ui/controls";
import { counted } from "../ui/counted";
import { CloudChangesSwitch, NotificationSwitch, Row } from "./SettingsDialog";
import { Lifecycle } from "../connection/Lifecycle";

const pages = ["library", "connect", "safety"] as const;

/** The first launch: what the app found, how to see the cloud live, and what keeps files safe. */
export function WelcomeDialog() {
  const index = signal(0);
  const page = () => pages[index()];
  const last = () => index() === pages.length - 1;
  const finish = () => {
    dialog.set(null);
    void savePreferences({ welcomed: true });
  };
  return (
    <Dialog
      open
      animation="fade"
      accessibilityLabel={t("welcome.title")}
      closeOnBackdropPress={false}
      onOpenChange={finish}
      backdropClass="bg-backdrop"
      class="m-auto w-[580px] rounded-xl border border-border bg-popover shadow-xl"
    >
      <View class="min-h-[410px] gap-5 p-6">
        <View class="gap-1">
          <Text class="text-xs text-muted-foreground">{t("welcome.step", { step: index() + 1, total: pages.length })}</Text>
          <Text role="header" class="text-lg font-semibold text-foreground">{t(`welcome.${page()}.title`)}</Text>
          <Text class="text-sm text-muted-foreground">{t(`welcome.${page()}.text`)}</Text>
        </View>
        {page() === "library" ? <Found /> : null}
        {page() === "connect" ? <Lifecycle /> : null}
        {page() === "safety" ? <Safety /> : null}
      </View>
      <View class="flex-row items-center gap-2 border-t border-border px-6 py-4">
        <View class="flex-1 flex-row gap-1.5" accessibilityElementsHidden>
          {pages.map((_, dot) => (
            <View class={`h-1.5 rounded-full transition-all ${dot === index() ? "w-5 bg-primary" : "w-1.5 bg-input"}`} />
          ))}
        </View>
        {index() > 0 ? <Button variant="ghost" label={t("welcome.back")} onPress={() => index.set(index() - 1)} /> : null}
        <Button
          variant="primary"
          label={t(last() ? "welcome.start" : page() === "connect" && !steam()?.online ? "welcome.skip" : "welcome.next")}
          onPress={() => (last() ? finish() : index.set(index() + 1))}
        />
      </View>
    </Dialog>
  );
}

function Found() {
  return (
    <View class="gap-3">
      {steam() && !steam()!.path ? (
        <Lifecycle />
      ) : (
        <Point
          icon="circle-check"
          title={games() ? counted("welcome.found", games()!.length) : t("games.loading")}
          text={steam()?.userName ? t("welcome.account", { name: steam()!.userName! }) : (steam()?.path ?? "")}
        />
      )}
      <Point icon="file" title={t("welcome.files")} text={t("welcome.filesText")} />
      <Point icon="clock" title={t("welcome.history")} text={t("welcome.historyText")} />
    </View>
  );
}

function Safety() {
  const folders = resource(() => Settings.folders());
  return (
    <View class="gap-4">
      <Point icon="archive" title={t("welcome.backup")} text={t("welcome.backupText", { path: folders()?.backups ?? "…" })} />
      <Point icon="rotate-ccw" title={t("welcome.restore")} text={t("welcome.restoreText")} />
      <View class="gap-4 border-t border-border pt-4">
        <Row title={t("settings.cloudChanges")} text={t("settings.cloudChangesText")}>
          <CloudChangesSwitch />
        </Row>
        <NotificationSwitch />
      </View>
    </View>
  );
}

function Point(props: { icon: IconName; title: string; text: string }) {
  return (
    <View class="flex-row gap-3">
      <View class="h-5 justify-center">
        <Icon name={props.icon} tone="muted-foreground" />
      </View>
      <View class="flex-1 gap-0.5">
        <Text class="text-sm font-medium text-foreground">{props.title}</Text>
        <Text class="text-sm text-muted-foreground">{props.text}</Text>
      </View>
    </View>
  );
}
