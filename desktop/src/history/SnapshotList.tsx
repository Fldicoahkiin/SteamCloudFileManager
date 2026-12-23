import { List, Text, View, computed, resource, signal } from "nsh";
import { Collapsible } from "nsh/base";
import { revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { History, type Snapshot } from "engine-bridge";
import { operations } from "../state";
import { DisclosureRow } from "../ui/Disclosure";
import { Icon } from "../ui/Icon";
import { Button, Empty, Loading } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatSize, formatTime } from "../ui/format";

export function SnapshotList(props: { appId: number }) {
  const source = computed(() => {
    const finished = operations().filter((item) => item.appId === props.appId && item.state !== "running").length;
    return `${props.appId}:${finished}`;
  });
  const snapshots = resource(source, () => History.snapshots(props.appId));
  return (
    <View class="mt-3 flex-1 border-t border-border">
      {snapshots.error() ? (
        <Empty icon="circle-alert" title={t("backups.failed")} text={String(snapshots.error())} />
      ) : !snapshots() ? (
        <Loading text={t("backups.loading")} />
      ) : snapshots()!.length === 0 ? (
        <Empty icon="archive" title={t("backups.empty")} text={t("backups.emptyText")} />
      ) : (
        <List each={snapshots()!} keyExtractor={(snapshot) => snapshot.path} estimatedItemSize={60} class="flex-1">
          {(snapshot) => <SnapshotRow snapshot={snapshot()} />}
        </List>
      )}
    </View>
  );
}

function SnapshotRow(props: { snapshot: Snapshot }) {
  const open = signal(false);
  const size = () => props.snapshot.files.reduce((sum, file) => sum + file.size, 0);
  return (
    <View class="border-b border-border p-1">
      <Collapsible
        open={open()}
        reveal
        content={
          <View class="gap-1 pb-3 pl-10 pr-3 pt-2">
            {props.snapshot.files.map((file) => (
              <View class="flex-row gap-3">
                <Text class="flex-1 select-text truncate font-mono text-xs text-foreground">{file.cloudName}</Text>
                <Text class="select-text font-mono text-xs text-muted-foreground">{file.sha1.slice(0, 12)}</Text>
                <Text class="w-20 text-right text-xs text-muted-foreground">{formatSize(file.size)}</Text>
              </View>
            ))}
          </View>
        }
      >
        <DisclosureRow open={open()} onChange={(next) => open.set(next)} class="gap-3 px-3 py-2">
          <Icon name="archive" tone="muted-foreground" />
          <View class="flex-1 gap-0.5">
            <Text class="text-sm text-foreground">{formatTime(props.snapshot.createdAt)}</Text>
            <Text class="text-xs text-muted-foreground">
              {`${t(`backupReason.${props.snapshot.reason}`)} · ${counted("files.checked", props.snapshot.files.length, { size: formatSize(size()) })}`}
            </Text>
          </View>
          <Button variant="ghost" icon="folder-open" label={t("action.reveal")} onPress={() => void revealPath(props.snapshot.path)} />
        </DisclosureRow>
      </Collapsible>
    </View>
  );
}
