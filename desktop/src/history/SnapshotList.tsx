import { List, Text, View, computed, resource, signal } from "nsh";
import { AlertDialog, Collapsible } from "nsh/base";
import { revealPath, type MenuItem } from "nsh/desktop";
import { t } from "nsh/i18n";
import { History, type Game, type Snapshot, type SnapshotFile } from "engine-bridge";
import { backUp, operations, review, running } from "../state";
import { DisclosureRow } from "../ui/Disclosure";
import { Icon } from "../ui/Icon";
import { Button, Empty, IconButton, Loading } from "../ui/controls";
import { counted } from "../ui/counted";
import { errorText, formatExactTime, formatSize } from "../ui/format";
import { trashName } from "../ui/platform";
import { copyItem, grouped, item, popUp } from "../ui/popup";

export function SnapshotList(props: { game: Game }) {
  const source = computed(() => {
    const finished = operations().filter((item) => (item.appId === props.game.appId || item.kind === "accountBackup") && item.state !== "running").length;
    return `${props.game.appId}:${finished}`;
  });
  const isBackingUp = computed(() => running().some((item) => item.appId === props.game.appId && item.kind === "backup"));
  const snapshots = resource(source, () => History.snapshots(props.game.appId));
  return (
    <View class="mt-3 flex-1 border-t border-border">
      {snapshots.error() ? (
        <Empty icon="circle-alert" title={t("backups.failed")} text={errorText(snapshots.error())} />
      ) : !snapshots() ? (
        <Loading text={t("backups.loading")} />
      ) : snapshots()!.length === 0 && isBackingUp() ? (
        <Loading text={t("outcome.backup.running")} />
      ) : snapshots()!.length === 0 ? (
        <Empty icon="archive" title={t("backups.empty")} text={t("backups.emptyText")}>
          <Button icon="archive" label={t("action.backupGame")} onPress={() => void backUp(props.game)} />
        </Empty>
      ) : (
        <List each={snapshots()!} keyExtractor={(snapshot) => snapshot.path} estimatedItemSize={60} class="flex-1">
          {(snapshot, index) => (
            <SnapshotRow
              game={props.game}
              snapshot={snapshot()}
              earlier={snapshots()![index() + 1] ?? null}
              onTrashed={() => void snapshots.refetch()}
            />
          )}
        </List>
      )}
    </View>
  );
}

interface Difference {
  added: number;
  changed: number;
  removed: number;
}

/** What is different from the backup before. */
function difference(snapshot: Snapshot, earlier: Snapshot): Difference {
  const before = new Map(earlier.files.map((file) => [file.cloudName, file.sha1]));
  const now = new Map(snapshot.files.map((file) => [file.cloudName, file.sha1]));
  return {
    added: [...now.keys()].filter((name) => !before.has(name)).length,
    changed: [...now].filter(([name, sha1]) => before.has(name) && before.get(name) !== sha1).length,
    removed: [...before.keys()].filter((name) => !now.has(name) && !snapshot.missing.includes(name)).length,
  };
}

function differenceText(snapshot: Snapshot, earlier: Snapshot | null): string | null {
  // Automatic backups hold only the files a change touched, so a comparison would mislead.
  if (!earlier || snapshot.reason !== "manual" || earlier.reason !== "manual") return null;
  const { added, changed, removed } = difference(snapshot, earlier);
  const parts = [
    changed > 0 ? t("backups.changed", { count: changed }) : null,
    added > 0 ? t("backups.added", { count: added }) : null,
    removed > 0 ? t("backups.removed", { count: removed }) : null,
  ].filter((part) => part !== null);
  return parts.length > 0 ? parts.join(t("listSeparator")) : t("backups.same");
}

function SnapshotRow(props: { game: Game; snapshot: Snapshot; earlier: Snapshot | null; onTrashed: () => void }) {
  const trash = async () => {
    const answer = await AlertDialog.show({
      title: t("backups.trashTitle", { bin: trashName() }),
      description: t("backups.trashText"),
      actions: [
        { id: "cancel", label: t("action.cancel"), role: "cancel" },
        { id: "trash", label: t("backups.trash", { bin: trashName() }), role: "destructive" },
      ],
    });
    if (answer.action !== "trash") return;
    await History.trashSnapshot(props.snapshot.path);
    props.onTrashed();
  };
  const restore = (files: SnapshotFile[]) => review(props.game, { kind: "restore", snapshot: { ...props.snapshot, files } });
  const menu = (): MenuItem[] =>
    grouped(
      [
        item("rotate-ccw", t("action.restore"), () => restore(props.snapshot.files)),
        item("folder-open", t("action.reveal"), () => revealPath(props.snapshot.path)),
        copyItem([[t("inspector.path"), props.snapshot.path]]),
      ],
      [item("trash-2", t("backups.trash", { bin: trashName() }), trash)],
    );
  const fileMenu = (file: SnapshotFile): MenuItem[] =>
    grouped(
      [
        item("rotate-ccw", t("backups.restoreOne"), () => restore([file])),
        item("folder-open", t("action.reveal"), () => revealPath(file.path)),
      ],
      [
        copyItem([
          [t("inspector.cloudName"), file.cloudName],
          [t("inspector.path"), file.path],
          ["SHA-1", file.sha1],
        ]),
      ],
    );
  const open = signal(false);
  const size = () => props.snapshot.files.reduce((sum, file) => sum + file.size, 0);
  return (
    <View class="border-b border-border p-1" onContextMenu={(event) => popUp(menu(), event.pagePosition)}>
      <Collapsible
        open={open()}
        reveal
        content={
          <View class="gap-1 pb-3 pl-10 pr-3 pt-2">
            {props.snapshot.files.map((file) => (
              <View class="-mx-2 min-h-6 flex-row items-center gap-3 rounded-md px-2 hover:bg-muted" onContextMenu={(event) => popUp(fileMenu(file), event.pagePosition)}>
                <Text class="flex-1 select-text truncate font-mono text-xs text-foreground">{file.cloudName}</Text>
                {file.wasLocal ? <Text class="text-xs text-muted-foreground">{t("side.local")}</Text> : null}
                <Text class="select-text font-mono text-xs text-muted-foreground">{file.sha1?.slice(0, 12) ?? "–"}</Text>
                <Text class="w-20 text-right text-xs text-muted-foreground">{formatSize(file.size)}</Text>
              </View>
            ))}
            {props.snapshot.missing.map((name) => (
              <View class="flex-row gap-3">
                <Text class="flex-1 select-text truncate font-mono text-xs text-muted-foreground">{name}</Text>
                <Text class="text-xs text-local">{t("backups.notRead")}</Text>
              </View>
            ))}
          </View>
        }
      >
        <DisclosureRow open={open()} onChange={(next) => open.set(next)} class="gap-3 px-3 py-2">
          <Icon name="archive" tone="muted-foreground" />
          <View class="flex-1 gap-0.5">
            <Text class="text-sm text-foreground">{formatExactTime(props.snapshot.createdAt)}</Text>
            <Text class="text-xs text-muted-foreground">
              {[
                t(`backupReason.${props.snapshot.reason}`),
                counted("files.checked", props.snapshot.files.length, { size: formatSize(size()) }),
                props.snapshot.missing.length > 0 ? counted("backups.missing", props.snapshot.missing.length) : null,
                differenceText(props.snapshot, props.earlier),
              ]
                .filter(Boolean)
                .join(" · ")}
            </Text>
          </View>
          <Button icon="rotate-ccw" label={t("action.restore")} onPress={() => restore(props.snapshot.files)} />
          <IconButton icon="folder-open" label={t("action.reveal")} onPress={() => void revealPath(props.snapshot.path)} />
          <IconButton icon="trash-2" label={t("backups.trash", { bin: trashName() })} onPress={() => void trash()} />
        </DisclosureRow>
      </Collapsible>
    </View>
  );
}
