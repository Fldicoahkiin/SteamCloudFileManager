import { Text, View, computed, keymap, linkedSignal, resource, signal } from "nsh";
import { ResizablePanel, ResizablePanelGroup, TitleBar } from "nsh/base";
import { Menu, revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Library, Operations, type CloudFile, type Game } from "engine-bridge";
import { SnapshotList } from "../history/SnapshotList";
import { SyncHistory } from "../history/SyncHistory";
import { dialog, gameTitle, operations, preferences, showsActivity, steam } from "../state";
import { Icon } from "../ui/Icon";
import { Button, Empty, IconButton, Loading, SearchField, Segments } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatSize } from "../ui/format";
import { FileTable } from "./FileTable";
import { Inspector } from "./Inspector";
import { canDeleteFromCloud } from "./status";

type Section = "files" | "syncs" | "backups";

export function GameView(props: { game: Game }) {
  const section = signal<Section>("files");
  const backUp = (names: string[]) => {
    void Operations.backup(props.game.appId, gameTitle(props.game), names);
    showsActivity.set(true);
  };
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12 flex-row items-center border-b border-border">
        <View class="flex-1 flex-row items-center gap-3 px-4">
          <Text role="header" class="truncate text-base font-semibold text-foreground">{gameTitle(props.game)}</Text>
          <Text class="flex-1 truncate text-xs text-muted-foreground">
            {`App ${props.game.appId} · ${t(props.game.installed ? "game.installed" : "game.notInstalled")}`}
          </Text>
          <IconButton icon="search" label={t("commands.open", { key: keymap.label("mod+k") })} onPress={() => dialog.set({ kind: "commands" })} />
          <Button icon="archive" variant="primary" label={t("action.backupAll")} onPress={() => backUp([])} />
        </View>
      </TitleBar>
      <View class="px-4 pt-3">
        <Segments<Section>
          label={t("game.sections")}
          value={section()}
          onChange={(next) => section.set(next)}
          items={[
            { id: "files", label: t("section.files") },
            { id: "syncs", label: t("section.syncs") },
            { id: "backups", label: t("section.backups") },
          ]}
        />
      </View>
      {section() === "files" ? (
        <Files game={props.game} onBackup={backUp} />
      ) : section() === "syncs" ? (
        <SyncHistory appId={props.game.appId} />
      ) : (
        <SnapshotList appId={props.game.appId} />
      )}
    </View>
  );
}

function Files(props: { game: Game; onBackup: (names: string[]) => void }) {
  // Read again when an operation on this game ends, and when Steam becomes reachable or goes away.
  const source = computed(() => {
    const finished = operations().filter((item) => item.appId === props.game.appId && item.state !== "running").length;
    return `${props.game.appId}:${finished}:${steam()?.reachable ?? "unknown"}`;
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
  const askToDelete = (files: CloudFile[]) => {
    if (!steam()?.reachable) dialog.set({ kind: "setup" });
    else dialog.set({ kind: "delete", game: props.game, files });
  };
  const deletable = (files: CloudFile[]) => files.length > 0 && files.every(canDeleteFromCloud);
  const openMenu = (file: CloudFile, at: { x: number; y: number }) => {
    const files = checked().has(file.cloudName) ? picked() : [file];
    Menu.popup(
      [
        { label: t("action.backup"), onSelect: () => props.onBackup(files.map((item) => item.cloudName)) },
        file.local && file.localPath
          ? { label: t("action.reveal"), onSelect: () => void revealPath(file.localPath!) }
          : null,
        { type: "separator" },
        preferences().cloudDelete
          ? { label: t("action.deleteFromCloud"), disabled: !deletable(files), onSelect: () => askToDelete(files) }
          : null,
      ],
      at,
    );
  };

  keymap.bind("mod+a", () => check(visible().map((file) => file.cloudName), true), { when: "notEditing", overFocused: true });
  keymap.bind("escape", () => checked.set(new Set()), { when: "notEditing" });
  keymap.bind(["backspace", "delete"].reduce<Record<string, () => void>>((keys, key) => {
    keys[key] = () => {
      if (preferences().cloudDelete && deletable(picked())) askToDelete(picked());
    };
    return keys;
  }, {}), { when: "notEditing" });

  return (
    <View class="flex-1 pt-3">
      <View class="flex-row items-center gap-3 border-b border-border px-4 pb-3">
        <Source live={current()?.live ?? null} error={current()?.liveError ?? null} />
        <SearchField class="w-56" value={query()} onChange={(value) => query.set(value)} placeholder={t("files.search")} />
        <IconButton icon="refresh-cw" label={t("files.refresh")} spin={loaded.loading()} onPress={() => void loaded.refetch()} />
      </View>
      {loaded.error() ? (
        <Empty icon="circle-alert" title={t("files.failed")} text={String(loaded.error())}>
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
              <Inspector appId={props.game.appId} file={inspected()!} onClose={() => inspectedName.set(null)} />
            ) : null}
          </ResizablePanel>
        </ResizablePanelGroup>
      )}
      {picked().length > 0 ? (
        <View class="flex-row items-center gap-2 border-t border-border px-4 py-2">
          <Text class="flex-1 text-sm text-foreground">
            {counted("files.selected", picked().length, {
              size: formatSize(picked().reduce((sum, file) => sum + (file.cloud ?? file.local)!.size, 0)),
            })}
          </Text>
          <Button variant="ghost" label={t("action.uncheck")} onPress={() => checked.set(new Set())} />
          <Button icon="archive" label={t("action.backup")} onPress={() => props.onBackup(picked().map((file) => file.cloudName))} />
          {preferences().cloudDelete ? (
            <>
              <View class="mx-1 h-5 w-px bg-border" />
              <Button
                variant="danger"
                icon="trash-2"
                label={t("action.deleteFromCloud")}
                disabled={steam()?.reachable === true && !deletable(picked())}
                onPress={() => askToDelete(picked())}
              />
            </>
          ) : null}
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
          <Text class="shrink text-sm text-muted-foreground">{t(props.live ? "source.live" : "source.recorded")}</Text>
          {props.live ? null : (
            <Button variant="ghost" label={t("source.connect")} hint={props.error ?? undefined} onPress={() => dialog.set({ kind: "setup" })} />
          )}
        </>
      )}
    </View>
  );
}
