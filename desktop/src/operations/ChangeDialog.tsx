import { Scroll, Text, View, computed, resource, signal } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Collapsible, Dialog, Input } from "nsh/base";
import { t } from "nsh/i18n";
import { Library, Operations, Settings, type CloudFile, type Game, type LocalFile, type Snapshot, type SnapshotFile } from "engine-bridge";
import { dialog, gameTitle, operations, preferences, type ChangeRequest } from "../state";
import { Disclosure } from "../ui/Disclosure";
import { Icon, type IconName } from "../ui/Icon";
import { Button, Checkbox, ExperimentTag, Loading, Segments } from "../ui/controls";
import { counted } from "../ui/counted";
import { errorText, formatExactTime, formatSize } from "../ui/format";
import { trashName } from "../ui/platform";
import { FileProgress } from "./FileProgress";
import { OperationActions, outcomeText } from "./OperationResult";
import { OperationTimeline } from "./OperationTimeline";
import { cloudFolder, compare, planRestore, planSelection, planUpload, requestsOf, wording, type PlannedFile, type Relation, type SelectionKind, type Target } from "./plan";

/** Changing files in the cloud or on this computer, from the preview to the result, in one place. */
export function ChangeDialog(props: { game: Game; request: ChangeRequest }) {
  const id = signal<number | null>(null);
  const startError = signal<string | null>(null);
  const operation = computed(() => operations().find((item) => item.id === id()) ?? null);
  // The operation is a new object at every bit of progress; the view stays.
  const isStarted = computed(() => operation() !== null);
  const close = () => dialog.set(null);
  const start = async (files: PlannedFile[]) => {
    startError.set(null);
    try {
      id.set(
        await Operations.change(props.request.kind, props.game.appId, gameTitle(props.game), files.map((file) => file.change)),
      );
    } catch (error) {
      startError.set(errorText(error));
    }
  };
  const retry = async () => {
    const next = await Operations.retry(id()!);
    id.set(next);
  };
  const added = () => ("picked" in props.request ? props.request : null);
  const snapshot = () => ("snapshot" in props.request ? props.request.snapshot : null);
  const selection = () => ("files" in props.request ? props.request : null);
  const title = () => {
    const chosen = selection();
    return t(`change.${chosen ? wording(chosen.kind, chosen.files) : props.request.kind}.name`);
  };
  const shared = { error: startError, onCancel: close, onConfirm: start };
  return (
    <Dialog
      open
      animation="fade"
      role="alertdialog"
      accessibilityLabel={title()}
      closeOnBackdropPress={false}
      onOpenChange={close}
      backdropClass="bg-backdrop"
      class="m-auto w-[600px] rounded-xl border border-border bg-popover shadow-xl"
    >
      <View class="gap-1 px-5 pt-5">
        <View class="flex-row items-center gap-2">
          <Text role="header" class="flex-1 text-base font-semibold text-foreground">{title()}</Text>
          {props.request.kind === "download" || !preferences().cloudChanges ? null : <ExperimentTag />}
        </View>
        <Text class="text-sm text-muted-foreground">{`${gameTitle(props.game)} · App ${props.game.appId}`}</Text>
      </View>
      {isStarted() ? (
        <View class="gap-4 px-5 py-4">
          <Text class="text-sm text-foreground" accessibilityLiveRegion="polite">{outcomeText(operation()!)}</Text>
          <Scroll class="max-h-[400px]">
            <OperationTimeline operation={operation()!} />
            <FileProgress operation={operation()!} />
          </Scroll>
          <View class="flex-row items-center justify-between">
            <OperationActions operation={operation()!} onRetry={retry} />
            <Button
              variant={operation()!.state === "running" ? "secondary" : "primary"}
              label={t(operation()!.state === "running" ? "action.background" : "action.done")}
              onPress={close}
            />
          </View>
        </View>
      ) : added() ? (
        <UploadPreview game={props.game} picked={added()!.picked} folder={added()!.folder ?? null} {...shared} />
      ) : snapshot() ? (
        <RestorePreview game={props.game} snapshot={snapshot()!} {...shared} />
      ) : selection() ? (
        <SelectionPreview kind={selection()!.kind} files={selection()!.files} {...shared} />
      ) : null}
    </Dialog>
  );
}

interface PreviewProps {
  error: () => string | null;
  onCancel: () => void;
  onConfirm: (files: PlannedFile[]) => Promise<void>;
}

const totalSize = (files: PlannedFile[]) => formatSize(files.reduce((sum, file) => sum + file.size, 0));

function SelectionPreview(props: PreviewProps & { kind: SelectionKind; files: CloudFile[] }) {
  const trashLocal = signal(false);
  const plan = computed(() => planSelection(props.kind, props.files, trashLocal()));
  const hasLocal = () => props.kind === "cloudDelete" && props.files.some((file) => file.local);
  const words = wording(props.kind, props.files);
  const added = props.kind === "upload" ? props.files.filter((file) => !file.cloud).length : 0;
  const cloudText = () =>
    added > 0 && added < props.files.length
      ? t("change.upload.adds", { added, replaced: props.files.length - added, size: totalSize(plan()) })
      : counted(`change.${words}.cloud`, plan().length, { size: totalSize(plan()) });
  const localText = () => (props.kind === "cloudDelete" && trashLocal() ? t("change.cloudDelete.trash", { bin: trashName() }) : t(`change.${words}.local`));
  return (
    <Preview
      {...props}
      plan={plan()}
      danger={props.kind === "cloudDelete"}
      icon={props.kind === "cloudDelete" ? "trash-2" : props.kind === "forget" ? "cloud-off" : props.kind === "upload" ? "arrow-up" : "arrow-down"}
      confirm={t(`change.${words}.confirm`)}
      cloud={cloudText()}
      local={localText()}
      list={<FileNames files={plan()} />}
    >
      {hasLocal() ? (
        <LabeledCheckbox label={t("change.cloudDelete.alsoTrash", { bin: trashName() })} checked={trashLocal()} onChange={(on) => trashLocal.set(on)} />
      ) : null}
    </Preview>
  );
}

function UploadPreview(props: PreviewProps & { game: Game; picked: LocalFile[]; folder: string | null }) {
  const now = resource(() => Library.files(props.game.appId));
  const folders = computed(() => {
    const counts = new Map<string, number>();
    for (const file of now()?.files ?? []) {
      const folder = cloudFolder(file.cloudName);
      counts.set(folder, (counts.get(folder) ?? 0) + 1);
    }
    return [...counts.entries()].sort((a, b) => b[1] - a[1]).map(([folder]) => folder);
  });
  const typed = signal<string | null>(props.folder);
  const folder = () => typed() ?? folders()[0] ?? "";
  const plan = computed(() => planUpload(props.picked, folder(), now()?.files ?? []));
  const replaced = () => plan().filter((file) => file.replaces).length;
  return (
    <>
      {!now() ? (
        <Loading text={t("files.loading")} />
      ) : (
        <Preview
          {...props}
          plan={plan()}
          icon="upload"
          confirm={t("change.upload.confirmAdd")}
          cloud={t("change.upload.adds", { added: plan().length - replaced(), replaced: replaced(), size: totalSize(plan()) })}
          local={t("change.upload.addsLocal")}
          list={<FileNames files={plan()} />}
        >
          <View class="gap-2">
            <Text class="text-sm font-medium text-foreground">{t("change.upload.folder")}</Text>
            <Input
              value={folder()}
              onChange={({ value }) => typed.set(value)}
              placeholder={t("change.upload.folderRoot")}
              accessibilityLabel={t("change.upload.folder")}
              class="h-8 rounded-(--radius) border border-input bg-background px-2 font-mono text-xs text-foreground placeholder:text-muted-foreground focus:border-ring"
            />
            {folders().length > 1 ? (
              <View class="flex-row flex-wrap gap-1.5">
                {folders().slice(0, 5).map((item) => (
                  <Button variant="secondary" label={item || t("change.upload.folderRoot")} onPress={() => typed.set(item)} />
                ))}
              </View>
            ) : null}
          </View>
        </Preview>
      )}
    </>
  );
}

function RestorePreview(props: PreviewProps & { game: Game; snapshot: Snapshot }) {
  const now = resource(async () => {
    const names = [...new Set(props.snapshot.files.map((file) => file.cloudName))];
    const [files, places] = await Promise.all([
      Library.files(props.game.appId).catch(() => null),
      Library.places(props.game.appId, names),
    ]);
    return { live: files?.live === true, files: files?.files ?? [], places };
  });
  const reachesCloud = () => preferences().cloudChanges && now()?.live === true;
  const chosenTarget = signal<Target | null>(null);
  const target = (): Target => (reachesCloud() ? (chosenTarget() ?? "both") : "local");
  // A backup can hold the cloud's and this computer's version of one file; only one of them is restored.
  const excluded = signal<ReadonlySet<string>>(new Set(
    props.snapshot.files
      .filter((file) => file.wasLocal && props.snapshot.files.some((other) => other !== file && other.cloudName === file.cloudName))
      .map((file) => file.path),
  ));
  const picked = computed(() => props.snapshot.files.filter((file) => !excluded().has(file.path)));
  const plan = computed(() => planRestore(picked(), target(), now()?.files ?? [], now()?.places ?? []));
  const noPlace = () => target() !== "cloud" && picked().some((file) => !now()?.places.find((place) => place.cloudName === file.cloudName)?.path);
  const foreign = () => now()?.places.some((place) => !place.isSave) === true;
  const toggle = (file: SnapshotFile, on: boolean) => {
    const next = new Set(excluded());
    if (on) {
      next.delete(file.path);
      for (const other of props.snapshot.files) {
        if (other !== file && other.cloudName === file.cloudName) next.add(other.path);
      }
    } else next.add(file.path);
    excluded.set(next);
  };
  const cloudVersion = (file: SnapshotFile) => now()?.files.find((item) => item.cloudName === file.cloudName)?.cloud;
  const localVersion = (file: SnapshotFile) => now()?.places.find((item) => item.cloudName === file.cloudName)?.file;
  return (
    <>
      {!now() ? (
        <Loading text={t("files.loading")} />
      ) : (
        <Preview
          {...props}
          plan={plan()}
          icon="rotate-ccw"
          confirm={t("change.restore.confirm")}
          cloud={target() === "local" ? t("change.untouched") : counted("change.restore.cloud", plan().filter((file) => file.change.cloud).length)}
          local={target() === "cloud" ? t("change.untouched") : counted("change.restore.local", plan().filter((file) => file.change.local).length)}
          list={
            <View class="gap-0.5 p-1.5">
              <View class="flex-row items-center gap-2 px-1.5 pb-1">
                <Text class="flex-1 text-xs text-muted-foreground">{t("change.restore.from", { time: formatExactTime(props.snapshot.createdAt) })}</Text>
                <Text class="w-20 text-xs text-muted-foreground">{t("side.cloud")}</Text>
                <Text class="w-20 text-xs text-muted-foreground">{t("side.local")}</Text>
              </View>
              {props.snapshot.files.map((file) => (
                <View class="min-h-7 flex-row items-center gap-2 rounded-md px-1.5 hover:bg-muted">
                  <Checkbox label={file.cloudName} checked={!excluded().has(file.path)} onChange={(on) => toggle(file, on)} />
                  <Text class="flex-1 select-text truncate font-mono text-xs text-foreground">
                    {file.wasLocal ? t("change.restore.localVersion", { name: file.cloudName }) : file.cloudName}
                  </Text>
                  <RelationText relation={now()!.live ? compare(file, cloudVersion(file)) : "unread"} />
                  <RelationText relation={compare(file, localVersion(file))} />
                </View>
              ))}
            </View>
          }
        >
          <View class="gap-2">
            <View class="flex-row items-center gap-3">
              <Text class="flex-1 text-sm font-medium text-foreground">{t("change.restore.target")}</Text>
              {reachesCloud() ? (
                <Segments<Target>
                  label={t("change.restore.target")}
                  value={target()}
                  onChange={(next) => chosenTarget.set(next)}
                  items={[
                    { id: "both", label: t("change.restore.both") },
                    { id: "local", label: t("change.restore.onlyLocal") },
                    { id: "cloud", label: t("change.restore.onlyCloud") },
                  ]}
                />
              ) : (
                <Text class="text-sm text-foreground">{t("change.restore.onlyLocal")}</Text>
              )}
            </View>
            {reachesCloud() ? null : (
              <View class="flex-row items-center gap-3">
                <Text class="flex-1 text-xs text-muted-foreground">
                  {t(preferences().cloudChanges ? "change.restore.needsSteam" : "change.restore.needsExperiment")}
                </Text>
                <Button
                  variant="ghost"
                  label={t(preferences().cloudChanges ? "source.connect" : "settings.title")}
                  onPress={() =>
                    dialog.set(
                      preferences().cloudChanges
                        ? { kind: "setup", then: { kind: "change", game: props.game, request: { kind: "restore", snapshot: props.snapshot } } }
                        : { kind: "settings", section: "experiments" },
                    )
                  }
                />
              </View>
            )}
            {foreign() ? <Text class="text-xs text-local">{t("change.restore.notSaves")}</Text> : null}
        {noPlace() ? <Text class="text-xs text-local">{t("change.restore.noPlace")}</Text> : null}
          </View>
        </Preview>
      )}
    </>
  );
}

const relationTones: Record<Relation, string> = {
  same: "text-muted-foreground",
  unknown: "text-muted-foreground",
  differs: "text-local",
  missing: "text-cloud",
  unread: "text-muted-foreground",
};

function RelationText(props: { relation: Relation }) {
  return <Text class={`w-20 text-xs ${relationTones[props.relation]}`}>{t(`relation.${props.relation}`)}</Text>;
}

function FileNames(props: { files: PlannedFile[] }) {
  return (
    <View class="gap-1 px-3 py-2">
      {props.files.map((file) => (
        <View class="flex-row gap-3">
          <Text class="flex-1 select-text truncate font-mono text-xs text-foreground">{file.cloudName}</Text>
          {file.replaces ? <Text class="text-xs text-local">{t("change.replaces")}</Text> : null}
          <Text class="text-xs text-muted-foreground">{formatSize(file.size)}</Text>
        </View>
      ))}
    </View>
  );
}

/** What changes on each side, the files, and the requests one level down. */
function Preview(
  props: PreviewProps & {
    plan: PlannedFile[];
    cloud: string;
    local: string;
    confirm: string;
    icon: IconName;
    danger?: boolean;
    list: JSX.Element;
    children?: JSX.Element;
  },
) {
  const folders = resource(() => Settings.folders());
  const showsRequests = signal(false);
  const busy = signal(false);
  const requests = () => requestsOf(props.plan.map((file) => file.change));
  const changesLocal = () => props.plan.some((file) => file.change.local);
  return (
    <View class="gap-4 px-5 py-4">
      <View class="gap-3">
        <Effect icon="cloud" title={t("side.cloud")} text={props.cloud} />
        <Effect icon="hard-drive" title={t("side.local")} text={props.local} />
        <Effect icon="archive" title={t("side.backup")} text={t("change.backup", { path: folders()?.backups ?? "…" })} />
      </View>
      {props.children}
      <Scroll class="max-h-44 rounded-(--radius) border border-border">{props.list}</Scroll>
      {changesLocal() ? <Text class="text-xs text-muted-foreground">{t("change.quitGame")}</Text> : null}
      {requests().length > 0 ? (
        <Collapsible
          open={showsRequests()}
          reveal
          content={
            <View class="mt-2 gap-1 rounded-(--radius) bg-muted px-3 py-2">
              {requests().map((request, index) => (
                <Text class="select-text font-mono text-xs text-foreground">{`${index + 1}. ${request}`}</Text>
              ))}
              <Text class="mt-1 text-xs text-muted-foreground">{t("change.howText")}</Text>
              {props.plan.some((file) => file.change.cloud) ? (
                <Text class="text-xs text-muted-foreground">{t("change.verified")}</Text>
              ) : null}
            </View>
          }
        >
          <Disclosure open={showsRequests()} onChange={(open) => showsRequests.set(open)} label={t("change.how")} />
        </Collapsible>
      ) : null}
      {props.error() ? <Text class="select-text text-sm text-destructive">{props.error()!}</Text> : null}
      <View class="flex-row justify-end gap-2">
        <Button label={t("action.cancel")} onPress={props.onCancel} />
        <Button
          variant={props.danger ? "danger" : "primary"}
          icon={props.icon}
          busy={busy()}
          disabled={props.plan.length === 0}
          label={props.confirm}
          onPress={async () => {
            busy.set(true);
            await props.onConfirm(props.plan);
            busy.set(false);
          }}
        />
      </View>
    </View>
  );
}

function LabeledCheckbox(props: { label: string; checked: boolean; onChange: (checked: boolean) => void }) {
  return (
    <View class="flex-row items-center gap-2">
      <Checkbox label={props.label} checked={props.checked} onChange={props.onChange} />
      <Text class="flex-1 text-sm text-foreground">{props.label}</Text>
    </View>
  );
}

function Effect(props: { icon: IconName; title: string; text: string }) {
  return (
    <View class="flex-row gap-3">
      <View class="h-5 justify-center">
        <Icon name={props.icon} tone="muted-foreground" />
      </View>
      <Text class="w-16 text-sm font-medium text-foreground">{props.title}</Text>
      <Text class="flex-1 select-text text-sm text-foreground">{props.text}</Text>
    </View>
  );
}
