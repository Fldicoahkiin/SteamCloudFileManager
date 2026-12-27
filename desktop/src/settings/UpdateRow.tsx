import { View, openUrl, resource, signal } from "nsh";
import { t } from "nsh/i18n";
import { Support } from "engine-bridge";
import { checkForRelease, release, running } from "../state";
import { Button, ProgressBar } from "../ui/controls";
import { errorText, formatSize } from "../ui/format";
import { fetchUpdate, findUpdate, install, stopFetching, update } from "../updates";
import { Row } from "./SettingsDialog";

/** Whether there is a newer version, and the way to it: installed from here, by a package manager, or from its page. */
export function UpdateRow() {
  const about = resource(() => Support.about());
  // The app remembers a release from an earlier check, but not whether it can install it.
  resource(
    () => release()?.version,
    () => findUpdate(),
  );
  const checking = signal(false);
  const checked = signal(false);
  const failure = signal<string | null>(null);
  const check = async () => {
    checking.set(true);
    failure.set(null);
    try {
      await checkForRelease();
      checked.set(true);
    } catch (error) {
      failure.set(errorText(error));
    }
    checking.set(false);
  };
  const isBusy = () => running().some((operation) => !operation.automatic);
  const text = () => {
    const now = update();
    if (failure()) return failure()!;
    if (now) {
      const { version } = now;
      switch (now.kind) {
        case "available":
          return t("settings.updateFound", { version });
        case "downloading":
          return now.total
            ? t("settings.updateLoading", { version, done: formatSize(now.received), total: formatSize(now.total) })
            : t("settings.updateStarting", { version });
        case "ready":
          return t(isBusy() ? "settings.updateWaits" : "settings.updateReady", { version });
        case "onQuit":
          return t("settings.updateOnQuit", { version });
        case "failed":
          return t("settings.updateFailed", { version, error: now.error });
      }
    }
    if (release()) {
      const command = about()?.upgradeCommand;
      const version = release()!.version;
      if (command) return t("settings.updateCommand", { version, command });
      return t(about()?.managed ? "settings.updateManaged" : "settings.updateFound", { version });
    }
    return checked() ? t("settings.upToDate") : undefined;
  };
  const loading = () => {
    const now = update();
    return now?.kind === "downloading" && now.total ? (now.received / now.total) * 100 : 0;
  };
  const notes = () => (release() ? <Button variant="ghost" label={t("settings.releasePage")} onPress={() => void openUrl(release()!.url)} /> : null);
  const buttons = () => {
    const now = update();
    switch (now?.kind) {
      case "available":
        return (
          <>
            {notes()}
            <Button variant="primary" icon="download" label={t("settings.updateLoad")} onPress={() => void fetchUpdate(now.version)} />
          </>
        );
      case "downloading":
        return <Button label={t("action.cancel")} onPress={() => void stopFetching()} />;
      case "ready":
        return (
          <>
            <Button label={t("settings.installOnQuit")} onPress={() => void install(now.version, "onQuit")} />
            <Button variant="primary" label={t("settings.installNow")} disabled={isBusy()} onPress={() => void install(now.version, "now")} />
          </>
        );
      case "onQuit":
        return null;
      case "failed":
        return (
          <>
            {notes()}
            <Button label={t("action.retry")} onPress={() => void findUpdate().then(() => fetchUpdate(now.version))} />
          </>
        );
      default:
        return release() ? (
          <Button variant="primary" label={t("settings.releasePage")} onPress={() => void openUrl(release()!.url)} />
        ) : (
          <Button busy={checking()} label={t("settings.checkUpdates")} onPress={() => void check()} />
        );
    }
  };
  return (
    <View class="gap-2">
      <Row title={t("settings.updates")} text={text()}>
        <View class="flex-row gap-2">{buttons()}</View>
      </Row>
      {update()?.kind === "downloading" ? <ProgressBar value={loading()} label={t("settings.updates")} /> : null}
    </View>
  );
}

/** The update in the words of the sidebar. */
export function updateText(): string {
  const now = update();
  if (now?.kind === "downloading") return t("settings.updateLoadingShort", { percent: now.total ? Math.round((now.received / now.total) * 100) : 0 });
  if (now?.kind === "ready") return t("settings.updateReadyShort", { version: now.version });
  if (now?.kind === "onQuit") return t("settings.updateOnQuitShort", { version: now.version });
  return t("settings.newVersion", { version: now?.version ?? release()!.version });
}
