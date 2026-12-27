import { Text, View, computed, effect, keymap, linkedSignal, resource, signal, untracked, type Resource } from "nsh";
import { Button as BaseButton, ResizablePanel, ResizablePanelGroup, TitleBar } from "nsh/base";
import { revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import type { JSX } from "nsh/jsx-runtime";
import { Dialogs, Library, type CloudFile, type Game, type GameFiles, type SyncStatus } from "engine-bridge";
import { SnapshotList } from "../history/SnapshotList";
import { SyncHistory } from "../history/SyncHistory";
import { taskOf } from "../home/tasks";
import { applies, wording, type SelectionKind } from "../operations/plan";
import { backUp, dialog, gameSection, gameStates, gameTitle, noteFiles, operations, pickAndUpload, preferences, page, review, saveCopies, steam, task, type GameSection, type Task } from "../state";
import { Icon, type IconName } from "../ui/Icon";
import { Button, Empty, IconButton, Loading, SearchField, Segments } from "../ui/controls";
import { counted } from "../ui/counted";
import { baseName, errorText, folderOf, formatDate, formatPlayTime, formatSize } from "../ui/format";
import { copyItem, grouped, item, popUp } from "../ui/popup";
import { FileTable } from "./FileTable";
import { GameSummary } from "./GameSummary";
import { Inspector } from "./Inspector";
import { gameMenu } from "./gameMenu";
import { hasFolders } from "./tree";
import { statusIcons, statuses } from "./status";

export function GameView(props: { game: Game }) {
  // Read again when an operation on this game ends, when Steam has moved its files, and when Steam becomes reachable or goes away.
  const source = computed(() => {
    const finished = operations().filter((item) => item.appId === props.game.appId && item.state !== "running").length;
    const moved = gameStates()?.get(props.game.appId)?.lastChange;
    return `${props.game.appId}:${finished}:${moved?.time}:${moved?.outcome}:${steam()?.online ?? "unknown"}`;
  });
  const loaded = resource(source, () => Library.files(props.game.appId));
  const statesKnown = computed(() => gameStates() !== null);
  effect(() => {
    const files = loaded();
    if (statesKnown() && files?.appId === props.game.appId) untracked(() => noteFiles(files));
  });
  const hasTree = computed(() => loaded()?.appId === props.game.appId && hasFolders(loaded()!.files));
  const query = linkedSignal<string>(() => {
    void props.game.appId;
    return "";
  });
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12 flex-row items-center border-b border-border">
        <View class="flex-1 flex-row items-center gap-3 px-4">
          <Text role="header" class="shrink truncate text-base font-semibold text-foreground">{gameTitle(props.game)}</Text>
          <Text class="min-w-0 flex-1 truncate select-text text-xs text-muted-foreground" tooltip={aboutGame(props.game).join("\n")}>
            {aboutGame(props.game).join(" · ")}
          </Text>
          {preferences().cloudChanges ? (
            <IconButton icon="upload" label={t("action.uploadFiles")} onPress={() => void pickAndUpload(props.game)} />
          ) : null}
          <IconButton icon="folder-open" label={t("locations.title")} onPress={() => dialog.set({ kind: "locations", game: props.game })} />
          <IconButton icon="ellipsis" label={t("action.more")} onPress={() => popUp(gameMenu(props.game))} />
          <Button icon="archive" variant="primary" label={t("action.backupGame")} onPress={() => void backUp(props.game)} />
        </View>
      </TitleBar>
      <GameSummary game={props.game} files={loaded()?.appId === props.game.appId ? loaded()!.files : null} />
      <View class="flex-row items-center gap-2 px-4 pt-3">
        <Segments<GameSection>
          label={t("game.sections")}
          value={gameSection()}
          onChange={(next) => gameSection.set(next)}
          items={[
            { id: "files", label: t("section.files") },
            { id: "syncs", label: t("section.syncs") },
            { id: "backups", label: t("section.backups") },
          ]}
        />
        <View class="flex-1" />
        {gameSection() === "files" ? (
          <>
            <SearchField class="w-56" value={query()} onChange={(value) => query.set(value)} placeholder={t("files.search")} />
            {hasTree() ? <IconButton icon="list-tree" label={t("files.byFolder")} pressed={prefersTree()} onPress={() => prefersTree.set(!prefersTree())} /> : null}
            <IconButton icon="refresh-cw" label={t("files.refresh")} spin={loaded.loading()} onPress={() => void loaded.refetch()} />
          </>
        ) : null}
      </View>
      {task() ? <TaskHint task={task()!} /> : null}
      {gameSection() === "files" ? (
        <Files game={props.game} loaded={loaded} query={query()} />
      ) : gameSection() === "syncs" ? (
        <SyncHistory appId={props.game.appId} />
      ) : (
        <SnapshotList game={props.game} />
      )}
    </View>
  );
}

/** What Steam's library knows about the game. */
function aboutGame(game: Game): string[] {
  return [
    `App ${game.appId}`,
    t(game.installed ? "game.installed" : "game.notInstalled"),
    game.playTime ? t("game.played", { time: formatPlayTime(game.playTime) }) : null,
    game.lastPlayed ? t("game.lastPlayed", { time: formatDate(game.lastPlayed) }) : null,
    game.collections.length > 0 ? t("game.collections", { names: game.collections.join(t("list.comma")) }) : null,
  ].filter((part) => part !== null);
}

/** The next step of the task the game was opened for. */
function TaskHint(props: { task: Task }) {
  return (
    <View class="mx-4 mt-3 flex-row items-center gap-3 rounded-(--radius) bg-muted py-1 pl-3 pr-1">
      <Icon name={taskOf(props.task).icon} size={14} tone="muted-foreground" />
      <Text class="flex-1 text-sm text-foreground">{t(`task.${props.task}.hint`)}</Text>
      <IconButton icon="x" label={t("action.close")} onPress={() => task.set(null)} />
    </View>
  );
}

// Stays as the user left it from game to game.
const prefersTree = signal(true);

function Files(props: { game: Game; loaded: LoadedFiles; query: string }) {
  const loaded = props.loaded;
  // While another game loads, `loaded` still holds the previous game's files.
  const current = computed(() => (loaded()?.appId === props.game.appId ? loaded()! : null));
  const forGame = <T,>(value: () => T) =>
    linkedSignal<T>(() => {
      void props.game.appId;
      return value();
    });
  const shownStatus = forGame<SyncStatus | null>(() => null);
  const checked = forGame<ReadonlySet<string>>(() => new Set());
  const inspectedName = forGame<string | null>(() => null);
  const found = computed(() => {
    const matches = matcher(props.query);
    return (current()?.files ?? []).filter((file) => matches(file.name));
  });
  const visible = computed(() => found().filter((file) => !shownStatus() || file.status === shownStatus()));
  const canShowTree = computed(() => hasFolders(current()?.files ?? []));
  const showsTree = computed(() => canShowTree() && prefersTree());
  const isRecorded = computed(() => current()?.live === false);
  const isMixed = computed(() => shownStatus() !== null || new Set(current()?.files.map((file) => file.status)).size > 1);
  const inspected = computed(() => visible().find((file) => file.cloudName === inspectedName()) ?? null);
  // A search hides files; hidden files are never acted on.
  const picked = computed(() => visible().filter((file) => checked().has(file.cloudName)));

  const check = (names: string[], on: boolean) => {
    const next = new Set(checked());
    for (const name of names) {
      if (on) next.add(name);
      else next.delete(name);
    }
    checked.set(next);
  };
  // Each change takes the files it makes sense for.
  const suited = (kind: SelectionKind, files: CloudFile[]) => files.filter((file) => applies(kind, file));
  const ask = (kind: SelectionKind, files: CloudFile[]) => review(props.game, { kind, files: suited(kind, files) });
  const changeItem = (icon: IconName, kind: SelectionKind, files: CloudFile[]) => {
    const taken = suited(kind, files);
    if (taken.length === 0) return null;
    return item(icon, labelFor(wording(kind, taken), taken.length, files.length), () => ask(kind, files));
  };
  const menuItems = (files: CloudFile[]) => {
    const [only] = files.length === 1 ? files : [];
    const names = files.map((file) => file.cloudName);
    const experiment = preferences().cloudChanges;
    const beside = only ? visible().filter((file) => file.root === only.root && folderOf(file.name) === folderOf(only.name)) : [];
    return grouped(
      [
        item("archive", labelFor("backup", names.length, names.length), () => backUp(props.game, names)),
        item("download", labelFor("saveCopies", names.length, names.length), () => saveCopies(props.game, names)),
      ],
      [changeItem("arrow-down", "download", files), experiment ? changeItem("arrow-up", "upload", files) : null],
      [
        only?.local && only.localPath ? item("folder-open", t("action.reveal"), () => revealPath(only.localPath!)) : null,
        copyItem(
          only
            ? [
                [t("file.name"), baseName(only.name)],
                [t("inspector.cloudName"), only.cloudName],
                [t("inspector.path"), only.localPath],
                [t("menu.cloudSha1"), only.cloud?.sha1],
                [t("menu.localSha1"), only.local?.sha1],
              ]
            : [
                [t("inspector.cloudName"), names.join("\n")],
                [t("inspector.path"), files.map((file) => file.localPath).filter(Boolean).join("\n")],
              ],
        ),
        beside.length > 1 ? item("check", t("menu.checkFolder", { count: beside.length }), () => check(beside.map((file) => file.cloudName), true)) : null,
        only && inspected() !== only ? item("file", t("action.details"), () => inspectedName.set(only.cloudName)) : null,
      ],
      experiment
        ? [changeItem("cloud-off", "forget", files), changeItem("trash-2", "cloudDelete", files), changeItem("trash-2", "localDelete", files)]
        : [changeItem("trash-2", "localDelete", files), item("flask-conical", t("menu.turnOnChanges"), () => dialog.set({ kind: "settings", section: "experiments" }))],
    );
  };
  const invertItem = () => {
    const unchecked = visible().map((file) => file.cloudName).filter((name) => !checked().has(name));
    return item("equal", t("menu.invert"), () => checked.set(new Set(unchecked)));
  };
  const listItems = () => {
    const names = visible().map((file) => file.cloudName);
    const unchecked = names.filter((name) => !checked().has(name));
    return grouped(
      [
        item("check", t("menu.checkAll"), () => check(names, true), unchecked.length === 0),
        invertItem(),
        checked().size > 0 ? item("x", t("action.uncheck"), () => checked.set(new Set())) : null,
      ],
      [canShowTree() ? { label: t("files.byFolder"), checked: showsTree(), onSelect: () => prefersTree.set(!prefersTree()) } : null],
      [
        preferences().cloudChanges ? item("upload", t("action.uploadFiles"), () => pickAndUpload(props.game)) : null,
        item("refresh-cw", t("files.refresh"), () => loaded.refetch()),
      ],
    );
  };
  const openMenu = (files: CloudFile[], at: { x: number; y: number }) => {
    if (files.length === 0) return popUp(listItems(), at);
    popUp(menuItems(files.every((file) => checked().has(file.cloudName)) ? picked() : files), at);
  };
  const dropping = signal(false);
  const drop = async (uris: string[]) => {
    dropping.set(false);
    const paths = uris.filter((uri) => uri.startsWith("file:")).map(pathOfUri);
    const files = await Dialogs.filesAt(paths);
    if (files.length > 0) review(props.game, { kind: "upload", picked: files });
  };

  // Files that are only on this computer are deleted here; as soon as one is in the cloud, it is about the cloud.
  const deletion = (): SelectionKind | null => {
    if (preferences().cloudChanges && suited("cloudDelete", picked()).length > 0) return "cloudDelete";
    return picked().length > 0 && suited("localDelete", picked()).length === picked().length ? "localDelete" : null;
  };
  const deletePicked = () => {
    const kind = deletion();
    if (kind) ask(kind, picked());
  };
  // An open dialog has the keys to itself, Escape first of all.
  const shortcuts = () => [
    keymap.bind("mod+a", () => check(visible().map((file) => file.cloudName), true), { when: "notEditing", overFocused: true }),
    keymap.bind("escape", () => (checked().size > 0 ? checked.set(new Set()) : inspectedName.set(null)), { when: "notEditing" }),
    keymap.bind({ backspace: deletePicked, delete: deletePicked, "mod+r": () => void loaded.refetch() }, { when: "notEditing" }),
  ];
  const showsDialog = computed(() => dialog() !== null);
  effect(() => {
    if (showsDialog()) return;
    const unbind = shortcuts();
    return () => unbind.forEach((remove) => remove());
  });

  return (
    <View
      class="flex-1 pt-3"
      onFileDragEnter={() => dropping.set(preferences().cloudChanges)}
      onFileDragLeave={() => dropping.set(false)}
      onFileDrop={(event) => {
        if (preferences().cloudChanges) void drop(event.uris);
      }}
    >
      {isRecorded() || isMixed() ? (
        <View class="min-h-7 flex-row items-center gap-3 px-4 pb-3">
          {isMixed() ? <StatusFilter files={found()} value={shownStatus()} onChange={(status) => shownStatus.set(status)} /> : <View class="flex-1" />}
          {isRecorded() ? <Recorded error={current()?.liveError ?? null} /> : null}
        </View>
      ) : null}
      <View class="h-px bg-border" />
      {loaded.error() ? (
        <Empty icon="circle-alert" title={t("files.failed")} text={errorText(loaded.error())}>
          <Button label={t("action.retry")} onPress={() => void loaded.refetch()} />
        </Empty>
      ) : !current() ? (
        <Loading text={t("files.loading")} />
      ) : visible().length === 0 ? (
        <Empty icon="file" title={t(current()!.files.length === 0 ? "files.empty" : "files.noMatch")} />
      ) : (
        <ResizablePanelGroup class="flex-1" handleClass="bg-transparent hover:bg-ring" handleAccessibilityLabel={t("inspector.resize")}>
          <ResizablePanel minSize={360}>
            <FileTable
              files={visible()}
              checked={checked()}
              current={inspected()}
              compact={inspected() !== null}
              tree={showsTree()}
              onCheck={check}
              onCurrent={(file) => inspectedName.set(file?.cloudName ?? null)}
              onMenu={openMenu}
            />
          </ResizablePanel>
          <ResizablePanel fixed size={320} minSize={260} maxSize={480} visible={inspected() !== null}>
            {inspected() ? (
              <Inspector game={props.game} file={inspected()!} live={current()!.live} onClose={() => inspectedName.set(null)} />
            ) : null}
          </ResizablePanel>
        </ResizablePanelGroup>
      )}
      {picked().length > 0 ? (
        <View class="flex-row items-center gap-2 border-t border-border px-4 py-2">
          <Text class="flex-1 text-sm text-foreground">
            {counted("files.selected", picked().length, {
              size: formatSize(picked().reduce((sum, file) => sum + ((file.cloud ?? file.local)?.size ?? 0), 0)),
            })}
          </Text>
          <Button variant="ghost" label={t("action.uncheck")} onPress={() => checked.set(new Set())} />
          <Button icon="archive" label={t("action.backup")} onPress={() => void backUp(props.game, picked().map((file) => file.cloudName))} />
          <IconButton icon="ellipsis" label={t("action.more")} onPress={() => popUp(grouped(menuItems(picked()), [invertItem()]))} />
          {preferences().cloudChanges || deletion() ? (
            <>
              <View class="mx-1 h-5 w-px bg-border" />
              <Button
                variant="danger"
                icon="trash-2"
                label={t(deletion() === "localDelete" ? "action.localDelete" : "action.cloudDelete")}
                disabled={steam()?.online === true && deletion() === null}
                onPress={() => ask(deletion() ?? "cloudDelete", picked())}
              />
            </>
          ) : null}
        </View>
      ) : null}
      {dropping() ? (
        <View class="absolute inset-2 items-center justify-center gap-2 rounded-xl border-2 border-dashed border-ring bg-background/90">
          <Icon name="upload" size={28} />
          <Text class="text-sm font-medium text-foreground">{t("files.drop")}</Text>
        </View>
      ) : null}
    </View>
  );
}

// `file:///C:/saves/1.sav` is `C:/saves/1.sav`; elsewhere a path starts with the slash.
function pathOfUri(uri: string): string {
  return decodeURIComponent(new URL(uri).pathname).replace(/^\/(?=[A-Za-z]:)/, "");
}

/** Finds names that hold what was typed; `*` stands for anything, and then the pattern is for the whole file name, as in `*.sav`. */
function matcher(typed: string): (name: string) => boolean {
  const words = typed.trim().toLowerCase();
  if (!words.includes("*")) return (name) => name.toLowerCase().includes(words);
  const pattern = new RegExp(`^${words.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`);
  return (name) => pattern.test(name.toLowerCase()) || pattern.test(baseName(name).toLowerCase());
}

type LoadedFiles = Resource<GameFiles>;

type Counted = "backup" | "saveCopies" | ReturnType<typeof wording>;

/** Names an action with the number of files it takes, unless it is the one file the menu is for. */
function labelFor(action: Counted, taken: number, asked: number): string {
  return asked === 1 ? t(`action.${action}`) : counted(`actionMany.${action}`, taken);
}

/** How many files are in each state; pressing one lists only those. */
function StatusFilter(props: { files: CloudFile[]; value: SyncStatus | null; onChange: (status: SyncStatus | null) => void }) {
  const counts = computed(() =>
    statuses.map((status) => ({ status, count: props.files.filter((file) => file.status === status).length })).filter(({ status, count }) => count > 0 || status === props.value),
  );
  return (
    <View class="-ml-1.5 flex-1 flex-row flex-wrap items-center gap-y-1">
      <Choice chosen={props.value === null} onPress={() => props.onChange(null)}>
        <Text class="text-sm text-foreground">{t("menu.allGames")}</Text>
        <Text class="text-sm tabular-nums text-muted-foreground">{String(props.files.length)}</Text>
      </Choice>
      {counts().map(({ status, count }) => (
        <Choice chosen={props.value === status} onPress={() => props.onChange(props.value === status ? null : status)}>
          <Icon size={14} {...statusIcons[status]} />
          <Text class="text-sm text-foreground">{t(`status.${status}`)}</Text>
          <Text class="text-sm tabular-nums text-muted-foreground">{String(count)}</Text>
        </Choice>
      ))}
    </View>
  );
}

function Choice(props: { chosen: boolean; onPress: () => void; children: JSX.Element }) {
  return (
    <BaseButton
      onPress={props.onPress}
      accessibilityState={{ selected: props.chosen }}
      class={`h-7 flex-row items-center gap-1.5 rounded-md px-1.5 transition-colors focus-visible:ring-2 focus-visible:ring-ring ${props.chosen ? "bg-accent" : "hover:bg-accent/60"}`}
    >
      {props.children}
    </BaseButton>
  );
}

/** Says that the cloud side is Steam's record of its last sync, and how to get the live one. */
function Recorded(props: { error: string | null }) {
  return (
    <View class="shrink flex-row items-center gap-2">
      <Icon size={14} name="clock" tone="muted-foreground" />
      <Text class="shrink text-sm text-muted-foreground">{t(steam()?.reachable && !steam()?.online ? "source.offline" : "source.recorded")}</Text>
      <Button
        variant="ghost"
        label={t(steam()?.reachable ? "action.details" : "source.connect")}
        hint={props.error ?? undefined}
        onPress={() => page.set("connection")}
      />
    </View>
  );
}
