import { Text, View, computed, effect, keymap, linkedSignal, resource, signal } from "nsh";
import { ResizablePanel, ResizablePanelGroup, TitleBar } from "nsh/base";
import { Menu, revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Dialogs, Library, type CloudFile, type Game } from "engine-bridge";
import { SnapshotList } from "../history/SnapshotList";
import { SyncHistory } from "../history/SyncHistory";
import { taskOf } from "../home/tasks";
import { applies, wording, type SelectionKind } from "../operations/plan";
import { backUp, dialog, gameSection, gameStates, gameTitle, operations, pickAndUpload, preferences, page, review, saveCopies, steam, task, type GameSection, type Task } from "../state";
import { Icon } from "../ui/Icon";
import { Button, Empty, IconButton, Loading, SearchField, Segments } from "../ui/controls";
import { counted } from "../ui/counted";
import { errorText, formatSize } from "../ui/format";
import { FileTable } from "./FileTable";
import { Inspector } from "./Inspector";

export function GameView(props: { game: Game }) {
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12 flex-row items-center border-b border-border">
        <View class="flex-1 flex-row items-center gap-3 px-4">
          <Text role="header" class="truncate text-base font-semibold text-foreground">{gameTitle(props.game)}</Text>
          <Text class="flex-1 truncate text-xs text-muted-foreground">
            {[`App ${props.game.appId}`, t(props.game.installed ? "game.installed" : "game.notInstalled"), t(`syncState.${gameStates()?.get(props.game.appId)?.sync ?? "unknown"}`)].join(" · ")}
          </Text>
          <IconButton icon="search" label={t("commands.open", { key: keymap.label("mod+k") })} onPress={() => dialog.set({ kind: "commands" })} />
          <IconButton icon="folder-open" label={t("locations.title")} onPress={() => dialog.set({ kind: "locations", game: props.game })} />
          <Button icon="archive" variant="primary" label={t("action.backupAll")} onPress={() => void backUp(props.game)} />
        </View>
      </TitleBar>
      <View class="px-4 pt-3">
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
      </View>
      {task() ? <TaskHint task={task()!} /> : null}
      {gameSection() === "files" ? (
        <Files game={props.game} />
      ) : gameSection() === "syncs" ? (
        <SyncHistory appId={props.game.appId} />
      ) : (
        <SnapshotList game={props.game} />
      )}
    </View>
  );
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

function Files(props: { game: Game }) {
  // Read again when an operation on this game ends, and when Steam becomes reachable or goes away.
  const source = computed(() => {
    const finished = operations().filter((item) => item.appId === props.game.appId && item.state !== "running").length;
    return `${props.game.appId}:${finished}:${steam()?.online ?? "unknown"}`;
  });
  const loaded = resource(source, () => Library.files(props.game.appId));
  // While another game loads, `loaded` still holds the previous game's files.
  const current = computed(() => (loaded()?.appId === props.game.appId ? loaded()! : null));
  const forGame = <T,>(value: () => T) =>
    linkedSignal<T>(() => {
      void props.game.appId;
      return value();
    });
  const query = forGame(() => "");
  const checked = forGame<ReadonlySet<string>>(() => new Set());
  const inspectedName = forGame<string | null>(() => null);
  const visible = computed(() => {
    const words = query().trim().toLowerCase();
    return (current()?.files ?? []).filter((file) => file.name.toLowerCase().includes(words));
  });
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
  const changeItem = (kind: SelectionKind, files: CloudFile[]) => ({
    label: t(`action.${wording(kind, suited(kind, files))}`),
    disabled: suited(kind, files).length === 0,
    onSelect: () => ask(kind, files),
  });
  const menuItems = (files: CloudFile[]) => {
    const [only] = files.length === 1 ? files : [];
    const names = files.map((file) => file.cloudName);
    const experiment = preferences().cloudChanges;
    return [
      { label: t("action.backup"), onSelect: () => void backUp(props.game, names) },
      { label: t("action.saveCopies"), onSelect: () => void saveCopies(props.game, names) },
      only?.local && only.localPath ? { label: t("action.reveal"), onSelect: () => void revealPath(only.localPath!) } : null,
      { type: "separator" as const },
      changeItem("download", files),
      experiment ? changeItem("upload", files) : null,
      experiment ? { type: "separator" as const } : null,
      experiment ? changeItem("forget", files) : null,
      experiment ? changeItem("cloudDelete", files) : null,
    ];
  };
  const openMenu = (file: CloudFile, at: { x: number; y: number }) => {
    void Menu.popup(menuItems(checked().has(file.cloudName) ? picked() : [file]), at);
  };
  const dropping = signal(false);
  const drop = async (uris: string[]) => {
    dropping.set(false);
    const paths = uris.filter((uri) => uri.startsWith("file:")).map((uri) => decodeURIComponent(new URL(uri).pathname));
    const files = await Dialogs.filesAt(paths);
    if (files.length > 0) review(props.game, { kind: "upload", picked: files });
  };

  const deletePicked = () => {
    if (preferences().cloudChanges && suited("cloudDelete", picked()).length > 0) ask("cloudDelete", picked());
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
      <View class="flex-row items-center gap-3 border-b border-border px-4 pb-3">
        <Source live={current()?.live ?? null} error={current()?.liveError ?? null} />
        <SearchField class="w-56" value={query()} onChange={(value) => query.set(value)} placeholder={t("files.search")} />
        {preferences().cloudChanges ? (
          <IconButton icon="upload" label={t("action.uploadFiles")} onPress={() => void pickAndUpload(props.game)} />
        ) : null}
        <IconButton icon="refresh-cw" label={t("files.refresh")} spin={loaded.loading()} onPress={() => void loaded.refetch()} />
      </View>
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
          <IconButton icon="ellipsis" label={t("action.more")} onPress={() => void Menu.popup(menuItems(picked()))} />
          {preferences().cloudChanges ? (
            <>
              <View class="mx-1 h-5 w-px bg-border" />
              <Button
                variant="danger"
                icon="trash-2"
                label={t("action.cloudDelete")}
                disabled={steam()?.online === true && suited("cloudDelete", picked()).length === 0}
                onPress={() => ask("cloudDelete", picked())}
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

/** Where the cloud side of the list comes from. */
function Source(props: { live: boolean | null; error: string | null }) {
  return (
    <View class="flex-1 flex-row items-center gap-2">
      {props.live === null ? null : (
        <>
          <Icon size={14} name={props.live ? "cloud" : "clock"} tone={props.live ? "synced" : "muted-foreground"} />
          <Text class="shrink text-sm text-muted-foreground">
            {t(props.live ? "source.live" : steam()?.reachable && !steam()?.online ? "source.offline" : "source.recorded")}
          </Text>
          {props.live ? null : (
            <Button
              variant="ghost"
              label={t(steam()?.reachable ? "action.details" : "source.connect")}
              hint={props.error ?? undefined}
              onPress={() => page.set("connection")}
            />
          )}
        </>
      )}
    </View>
  );
}
