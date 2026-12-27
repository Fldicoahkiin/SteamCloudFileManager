import { Notifications, Scroll, Text, View, openUrl, platform, resource, signal } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Dialog, Input } from "nsh/base";
import { Application, openPath, revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Backups, Dialogs, Locations, Settings, Support, type LudusaviReport, type SteamFolderProblem } from "engine-bridge";
import { REPOSITORY, checkForRelease, copyBackups, dialog, gameTitle, games, loadGames, openRules, page, preferences, refreshSteam, release, resetPreferences, running, savePreferences, saveReport, steam, type SettingsSection } from "../state";
import { Icon } from "../ui/Icon";
import { Button, IconButton, Segments, Switch } from "../ui/controls";
import { Accounts } from "./Accounts";
import { useRestart } from "../connection/Lifecycle";
import { errorText } from "../ui/format";
import { trashName } from "../ui/platform";

export function SettingsDialog(props: { section: SettingsSection }) {
  const section = signal<SettingsSection>(props.section);
  const close = () => dialog.set(null);
  return (
    <Dialog
      open
      animation="fade"
      accessibilityLabel={t("settings.title")}
      onOpenChange={close}
      backdropClass="bg-backdrop"
      class="m-auto w-[600px] gap-4 rounded-xl border border-border bg-popover p-5 shadow-xl"
    >
      <View class="flex-row items-center">
        <Text role="header" class="flex-1 text-base font-semibold text-foreground">{t("settings.title")}</Text>
        <IconButton icon="x" label={t("action.close")} onPress={close} />
      </View>
      <Segments<SettingsSection>
        label={t("settings.sections")}
        value={section()}
        onChange={(next) => section.set(next)}
        items={(["general", "steam", "backups", "experiments", "about"] as const).map((id) => ({ id, label: t(`settings.${id}`) }))}
      />
      <Scroll class="h-[420px]">
        <View class="gap-5 pr-1">
          {section() === "general" ? <General /> : null}
          {section() === "steam" ? <SteamSettings /> : null}
          {section() === "backups" ? <BackupSettings /> : null}
          {section() === "experiments" ? <Experiments /> : null}
          {section() === "about" ? <About /> : null}
        </View>
      </Scroll>
    </Dialog>
  );
}

function General() {
  return (
    <>
      <Row title={t("settings.theme")}>
        <Segments
          label={t("settings.theme")}
          value={preferences().theme}
          onChange={(theme) => void savePreferences({ theme })}
          items={[
            { id: "system", label: t("settings.system") },
            { id: "light", label: t("settings.light") },
            { id: "dark", label: t("settings.dark") },
          ]}
        />
      </Row>
      <Row title={t("settings.language")}>
        <Segments
          label={t("settings.language")}
          value={preferences().language}
          onChange={(language) => void savePreferences({ language })}
          items={[
            { id: "auto", label: t("settings.system") },
            { id: "zh", label: "中文" },
            { id: "en", label: "English" },
          ]}
        />
      </Row>
      <NotificationSwitch />
      <Row title={t("settings.keepRunning")} text={t(platform.os === "macos" ? "settings.keepRunningMac" : "settings.keepRunningText")}>
        <Switch checked={preferences().keepRunning} label={t("settings.keepRunning")} onChange={(keepRunning) => void savePreferences({ keepRunning })} />
      </Row>
      <LoginSwitch />
    </>
  );
}

/** The system keeps this one, and the user may change it there too. */
function LoginSwitch() {
  const on = resource(() => Application.launchAtLogin());
  const error = signal<string | null>(null);
  const change = async (enabled: boolean) => {
    error.set(null);
    await Application.setLaunchAtLogin(enabled).catch((failure) => error.set(errorText(failure)));
    await on.refetch();
  };
  return (
    <Row title={t("settings.login")} text={error() ?? t(preferences().keepRunning ? "settings.loginTray" : "settings.loginText")}>
      <Switch checked={on() ?? false} label={t("settings.login")} onChange={(enabled) => void change(enabled)} />
    </Row>
  );
}

function SteamSettings() {
  const folders = resource(() => Settings.folders());
  const problem = signal<SteamFolderProblem | null>(null);
  const use = async (path: string | null) => {
    problem.set((await Settings.setSteamFolder(path)) ?? null);
    if (problem()) return;
    await Promise.all([folders.refetch(), refreshSteam(), loadGames()]);
  };
  return (
    <>
      <Row title={t("settings.steamFolder")} text={steam()?.path ?? t("steam.notFound")}>
        <View class="flex-row gap-2">
          {folders()?.steam ? <Button variant="ghost" label={t("settings.automatic")} onPress={() => void use(null)} /> : null}
          <Button
            icon="folder-open"
            label={t("action.choose")}
            onPress={async () => {
              const folder = await Dialogs.pickFolder(t("settings.steamFolder"));
              if (folder) await use(folder);
            }}
          />
        </View>
      </Row>
      {problem() ? <Text class="text-sm text-destructive">{t(`steamFolder.${problem()!}`)}</Text> : null}
      <Row title={t("setup.title")} text={t("settings.connectionText")}>
        <Button
          label={t("action.open")}
          onPress={() => {
            dialog.set(null);
            page.set("connection");
          }}
        />
      </Row>
      <DebugPort />
      <Row title={t("settings.startSteam")} text={t("settings.startSteamText")}>
        <Switch checked={preferences().startSteam} label={t("settings.startSteam")} onChange={(startSteam) => void savePreferences({ startSteam })} />
      </Row>
      <Accounts />
    </>
  );
}

const DEFAULT_PORT = 8080;
const LOWEST_PORT = 1024;
const HIGHEST_PORT = 65535;

function DebugPort() {
  const typed = signal<string | null>(null);
  const value = () => typed() ?? String(preferences().debugPort ?? "");
  const wrong = signal(false);
  const save = async () => {
    if (typed() === null) return;
    const text = value().trim();
    const port = Number(text);
    wrong.set(text !== "" && !(Number.isInteger(port) && port >= LOWEST_PORT && port <= HIGHEST_PORT));
    if (wrong()) return;
    await savePreferences({ debugPort: text === "" ? null : port });
    typed.set(null);
    await refreshSteam();
  };
  return (
    <>
      <Row title={t("settings.debugPort")} text={t(wrong() ? "settings.debugPortWrong" : "settings.debugPortText")}>
        <Input
          value={value()}
          onChange={({ value: next }) => typed.set(next)}
          onBlur={() => void save()}
          placeholder={String(DEFAULT_PORT)}
          accessibilityLabel={t("settings.debugPort")}
          class="h-8 w-24 rounded-(--radius) border border-input bg-background px-2 font-mono text-sm text-foreground placeholder:text-muted-foreground focus:border-ring"
        />
      </Row>
      <PortInUse chosen={preferences().debugPort ?? DEFAULT_PORT} />
    </>
  );
}

/** Steam opens its port when it starts, so a newly chosen one waits for a restart. */
function PortInUse(props: { chosen: number }) {
  const { busy, error, restart } = useRestart();
  const waits = () => steam()?.reachable === true && steam()?.port !== props.chosen;
  return (
    <>
      {waits() || busy() ? (
        <Row
          title={t("settings.portWaits", { used: String(steam()?.port ?? ""), chosen: String(props.chosen) })}
          text={t("setup.restartEffect")}
        >
          <Button busy={busy()} disabled={running().length > 0} label={t("setup.restart")} onPress={() => void restart()} />
        </Row>
      ) : null}
      {error() ? <Text class="select-text text-sm text-destructive">{error()!}</Text> : null}
    </>
  );
}

const KEEP_CHOICES = [null, 30, 10] as const;

function BackupSettings() {
  const folders = resource(() => Settings.folders());
  const error = signal<string | null>(null);
  const use = async (path: string | null) => {
    error.set(null);
    try {
      await Settings.setBackupFolder(path);
      await folders.refetch();
    } catch (failure) {
      error.set(t("settings.backupFolderFailed", { error: errorText(failure) }));
    }
  };
  return (
    <>
      <View class="gap-1.5">
        <Row title={t("settings.backupFolder")} text={folders()?.backups}>
          <View class="flex-row gap-2">
            {folders()?.customBackups ? <Button variant="ghost" label={t("settings.usual")} onPress={() => void use(null)} /> : null}
            <IconButton icon="folder-open" label={t("action.open")} disabled={!folders()} onPress={() => void openPath(folders()!.backups)} />
            <Button
              label={t("action.choose")}
              onPress={async () => {
                const folder = await Dialogs.pickFolder(t("settings.backupFolder"));
                if (folder) await use(folder);
              }}
            />
          </View>
        </Row>
        {error() ? <Text class="select-text text-sm text-destructive">{error()!}</Text> : null}
        <Text class="text-xs text-muted-foreground">{t("settings.backupFolderText")}</Text>
      </View>
      <Row title={t("settings.afterPlaying")} text={t("settings.afterPlayingText")}>
        <Switch checked={preferences().backUpAfterPlaying} label={t("settings.afterPlaying")} onChange={(backUpAfterPlaying) => void savePreferences({ backUpAfterPlaying })} />
      </Row>
      <Row title={t("settings.daily")} text={t("settings.dailyText")}>
        <Switch checked={preferences().backUpDaily} label={t("settings.daily")} onChange={(backUpDaily) => void savePreferences({ backUpDaily })} />
      </Row>
      {(preferences().backUpAfterPlaying || preferences().backUpDaily) && !preferences().keepRunning ? (
        <Row title={t("settings.needsRunning")} text={t("settings.needsRunningText")}>
          <Button label={t("settings.keepRunning")} onPress={() => void savePreferences({ keepRunning: true })} />
        </Row>
      ) : null}
      <Row title={t("settings.keep")} text={t("settings.keepText", { bin: trashName() })}>
        <Segments
          label={t("settings.keep")}
          value={String(preferences().keepAutomatic ?? "all")}
          onChange={(id) => void savePreferences({ keepAutomatic: id === "all" ? null : Number(id) })}
          items={KEEP_CHOICES.map((keep) => ({
            id: String(keep ?? "all"),
            label: keep === null ? t("settings.keepAll") : String(keep),
          }))}
        />
      </Row>
      <Remote />
      <Ludusavi />
    </>
  );
}

function Remote() {
  const typed = signal<string | null>(null);
  const value = () => typed() ?? preferences().remote ?? "";
  const error = signal<string | null>(null);
  const save = async () => {
    if (typed() === null) return;
    error.set(null);
    const before = preferences().remote ?? null;
    try {
      await savePreferences({ remote: value().trim() || null });
    } catch (failure) {
      preferences.set({ ...preferences(), remote: before });
      error.set(errorText(failure));
    }
  };
  const copy = async (fetch: boolean) => {
    await save();
    if (error()) return;
    await copyBackups(fetch);
    dialog.set(null);
  };
  return (
    <View class="gap-2">
      <Row title={t("settings.remote")} text={t("settings.remoteText")} />
      <View class="flex-row items-center gap-2">
        <Input
          value={value()}
          onChange={({ value: next }) => typed.set(next)}
          onBlur={() => void save()}
          placeholder="nas:steam-saves"
          accessibilityLabel={t("settings.remote")}
          class="h-8 flex-1 rounded-(--radius) border border-input bg-background px-2 font-mono text-xs text-foreground placeholder:text-muted-foreground focus:border-ring"
        />
        <Button label={t("action.fetchBackups")} disabled={!value().trim()} onPress={() => void copy(true)} />
        <Button label={t("action.sendBackups")} disabled={!value().trim()} onPress={() => void copy(false)} />
      </View>
      {error() ? <Text class="select-text text-xs text-destructive">{error()!}</Text> : null}
    </View>
  );
}

function Ludusavi() {
  const report = signal<LudusaviReport | null>(null);
  const error = signal<string | null>(null);
  const busy = signal(false);
  const run = async (work: (folder: string) => Promise<LudusaviReport>) => {
    const folder = await Dialogs.pickFolder(t("settings.ludusavi"));
    if (!folder) return;
    busy.set(true);
    error.set(null);
    try {
      report.set(await work(folder));
    } catch (failure) {
      error.set(errorText(failure));
    }
    busy.set(false);
  };
  return (
    <View class="gap-2">
      <Row title={t("settings.ludusavi")} text={t("settings.ludusaviText")}>
        <View class="flex-row gap-2">
          <Button busy={busy()} label={t("action.import")} onPress={() => void run((folder) => Backups.importLudusavi(folder))} />
          <Button busy={busy()} label={t("action.exportTo")} onPress={() => void run((folder) => Backups.exportLudusavi(folder))} />
        </View>
      </Row>
      {report() ? (
        <View class="gap-0.5">
          <Text class="text-xs text-foreground">{t("ludusavi.done", { count: report()!.backups })}</Text>
          {report()!.skipped.length > 0 ? (
            <Text class="text-xs text-muted-foreground">{t("ludusavi.skipped", { count: report()!.skipped.length })}</Text>
          ) : null}
          {report()!.skipped.map((item) => (
            <Text class="select-text text-xs text-muted-foreground">{`${item.name}: ${item.reason}`}</Text>
          ))}
        </View>
      ) : null}
      {error() ? <Text class="select-text text-xs text-destructive">{error()!}</Text> : null}
    </View>
  );
}

function Experiments() {
  return (
    <>
      <View class="gap-1.5">
        <Row title={t("settings.cloudChanges")} text={t("settings.cloudChangesText")}>
          <CloudChangesSwitch />
        </Row>
        <Text class="text-xs text-muted-foreground">{t("change.verified")}</Text>
      </View>
      <View class="gap-1.5">
        <Row title={t("settings.ownRules")} text={t("settings.ownRulesText")}>
          <Switch checked={preferences().ownRules} label={t("settings.ownRules")} onChange={(ownRules) => void savePreferences({ ownRules })} />
        </Row>
        {preferences().ownRules ? <GamesWithRules /> : null}
      </View>
    </>
  );
}

function GamesWithRules() {
  const found = resource(() => Locations.gamesWithOwnRules());
  const known = () => (games() ?? []).filter((game) => found()?.includes(game.appId));
  return (
    <View class="gap-1">
      {known().length === 0 ? <Text class="text-xs text-muted-foreground">{t("settings.noOwnRules")}</Text> : null}
      {known().map((game) => (
        <Row title={gameTitle(game)}>
          <Button label={t("rules.open")} onPress={() => openRules(game)} />
        </Row>
      ))}
    </View>
  );
}

export function CloudChangesSwitch() {
  return (
    <Switch
      checked={preferences().cloudChanges}
      label={t("settings.cloudChanges")}
      onChange={(cloudChanges) => void savePreferences({ cloudChanges })}
    />
  );
}

function About() {
  const about = resource(() => Support.about());
  const folders = resource(() => Settings.folders());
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
  const updateText = () => {
    if (failure()) return failure()!;
    if (release()) {
      const command = about()?.upgradeCommand;
      const version = release()!.version;
      if (command) return t("settings.updateCommand", { version, command });
      return t(about()?.managed ? "settings.updateManaged" : "settings.updateFound", { version });
    }
    return checked() ? t("settings.upToDate") : undefined;
  };
  return (
    <>
      <View class="flex-row items-center gap-4">
        <Icon name="mark" size={56} />
        <View class="flex-1 gap-0.5">
          <View class="flex-row items-baseline gap-2">
            <Text class="text-base font-semibold text-foreground">{t("app.name")}</Text>
            <Text class="select-text text-sm tabular-nums text-muted-foreground">{about()?.version ?? ""}</Text>
          </View>
          <Text class="text-xs text-muted-foreground">{t("about.license")}</Text>
          <Text class="text-xs text-muted-foreground">{t("about.valve")}</Text>
        </View>
        <Button label="GitHub" onPress={() => void openUrl(REPOSITORY)} />
      </View>
      <Row title={t("settings.updates")} text={updateText()}>
        {release() ? (
          <Button variant="primary" label={t("settings.releasePage")} onPress={() => void openUrl(release()!.url)} />
        ) : (
          <Button busy={checking()} label={t("settings.checkUpdates")} onPress={() => void check()} />
        )}
      </Row>
      <Row title={t("settings.report")} text={t("settings.reportText")}>
        <Button
          label={t("action.save")}
          onPress={async () => {
            const path = await saveReport();
            if (path) await revealPath(path);
          }}
        />
      </Row>
      <Row title={t("settings.logFiles")} text={folders()?.logs}>
        <View class="flex-row items-center gap-2">
          <IconButton icon="folder-open" label={t("action.open")} disabled={!folders()} onPress={() => void openPath(folders()!.logs)} />
          <Switch checked={preferences().logFiles} label={t("settings.logFiles")} onChange={(logFiles) => void savePreferences({ logFiles })} />
        </View>
      </Row>
      {folders()?.steamLogs ? (
        <Row title={t("settings.steamLogs")} text={folders()!.steamLogs!}>
          <IconButton icon="folder-open" label={t("action.open")} onPress={() => void openPath(folders()!.steamLogs!)} />
        </Row>
      ) : null}
      <Row title={t("settings.configFile")} text={folders()?.config}>
        <IconButton icon="folder-open" label={t("action.open")} disabled={!folders()} onPress={() => void openPath(folders()!.config)} />
      </Row>
      <Reset />
      <Text class="text-xs text-muted-foreground">{t("settings.license")}</Text>
    </>
  );
}

function Reset() {
  const asking = signal(false);
  return (
    <Row title={t("settings.reset")} text={t("settings.resetText")}>
      {asking() ? (
        <View class="flex-row gap-2">
          <Button variant="ghost" label={t("action.cancel")} onPress={() => asking.set(false)} />
          <Button
            variant="danger"
            label={t("settings.resetNow")}
            onPress={async () => {
              await resetPreferences();
              asking.set(false);
              await Promise.all([refreshSteam(), loadGames()]);
            }}
          />
        </View>
      ) : (
        <Button label={t("settings.resetAsk")} onPress={() => asking.set(true)} />
      )}
    </Row>
  );
}

export function NotificationSwitch() {
  const denied = signal(false);
  const change = async (on: boolean) => {
    denied.set(on && (await Notifications.requestPermission()) !== "granted");
    await savePreferences({ notifications: on && !denied() });
  };
  return (
    <Row title={t("settings.notifications")} text={t(denied() ? "settings.notificationsDenied" : "settings.notificationsText")}>
      <Switch checked={preferences().notifications} label={t("settings.notifications")} onChange={(on) => void change(on)} />
    </Row>
  );
}

export function Row(props: { title: string; text?: string; children?: JSX.Element }) {
  return (
    <View class="min-h-8 flex-row items-center gap-4">
      <View class="flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{props.title}</Text>
        {props.text ? <Text class="select-text text-xs text-muted-foreground">{props.text}</Text> : null}
      </View>
      {props.children}
    </View>
  );
}
