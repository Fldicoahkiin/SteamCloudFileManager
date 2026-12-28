import { Scroll, Text, View, computed, resource, signal } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Collapsible, Dialog, Input } from "nsh/base";
import { t } from "nsh/i18n";
import { Dialogs, Library, Locations, Operations, Settings, type CloudFile, type Game, type LocalFile, type Snapshot, type SnapshotFile } from "engine-bridge";
import { dialog, gameTitle, operations, preferences, type ChangeRequest } from "../state";
import { Disclosure } from "../ui/Disclosure";
import { Icon, type IconName } from "../ui/Icon";
import { Button, Checkbox, ExperimentTag, IconButton, Loading, Segments } from "../ui/controls";
import { counted } from "../ui/counted";
import { baseName, errorText, formatExactTime, formatSize } from "../ui/format";
import { trashName } from "../ui/platform";
import { Rows } from "../ui/Rows";
import { FileProgress } from "./FileProgress";
import { OperationActions, outcomeText } from "./OperationResult";
import { OperationTimeline } from "./OperationTimeline";
import { uploadText } from "./progress";
import { cloudFolder, comesBack, compare, planRestore, planSelection, planUpload, requestsOf, wording, type PlannedFile, type Relation, type SelectionKind, type Target } from "./plan";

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
  const changesCloud = () => preferences().cloudChanges && props.request.kind !== "download" && props.request.kind !== "localDelete";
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
          {changesCloud() ? <ExperimentTag /> : null}
        </View>
        <Text class="text-sm text-muted-foreground">{`${gameTitle(props.game)} · App ${props.game.appId}`}</Text>
      </View>
      {isStarted() ? (
        <View class="gap-4 px-5 py-4">
          <Text class="text-sm text-foreground" accessibilityLiveRegion="polite">{outcomeText(operation()!)}</Text>
          {uploadText(operation()!, Date.now()) ? <Text class="-mt-3 text-xs tabular-nums text-muted-foreground">{uploadText(operation()!, Date.now())}</Text> : null}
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
  const isDelete = props.kind === "cloudDelete" || props.kind === "localDelete";
  const trashLocal = signal(false);
  const plan = computed(() => planSelection(props.kind, props.files, trashLocal()));
  const hasLocal = () => props.kind === "cloudDelete" && props.files.some((file) => file.local);
  const returning = () => (props.kind === "forget" || (props.kind === "cloudDelete" && !trashLocal()) ? props.files.filter(comesBack).length : 0);
  const words = wording(props.kind, props.files);
  const added = props.kind === "upload" ? props.files.filter((file) => !file.cloud).length : 0;
  const cloudText = () =>
    added > 0 && added < props.files.length
      ? t("change.upload.adds", { added, replaced: props.files.length - added, size: totalSize(plan()) })
      : words === "localDelete"
        ? t("change.localDelete.cloud")
        : counted(`change.${words}.cloud`, plan().length, { size: totalSize(plan()) });
  const localText = () => {
    if (words === "localDelete") return counted("change.localDelete.local", plan().length, { size: totalSize(plan()), bin: trashName() });
    return words === "cloudDelete" && trashLocal() ? t("change.cloudDelete.trash", { bin: trashName() }) : t(`change.${words}.local`);
  };
  return (
    <Preview
      {...props}
      plan={plan()}
      danger={isDelete}
      icon={isDelete ? "trash-2" : props.kind === "forget" ? "cloud-off" : props.kind === "upload" ? "arrow-up" : "arrow-down"}
      confirm={t(`change.${words}.confirm`)}
      cloud={cloudText()}
      local={localText()}
      list={<FileNames files={plan()} />}
    >
      {hasLocal() ? (
        <LabeledCheckbox label={t("change.cloudDelete.alsoTrash", { bin: trashName() })} checked={trashLocal()} onChange={(on) => trashLocal.set(on)} />
      ) : null}
      {returning() > 0 ? <Text class="text-xs text-local">{counted(props.kind === "forget" ? "change.forget.comesBack" : "change.comesBack", returning())}</Text> : null}
    </Preview>
  );
}

function UploadPreview(props: PreviewProps & { game: Game; picked: LocalFile[]; folder: string | null }) {
  const now = resource(async () => {
    const [files, locations] = await Promise.all([Library.files(props.game.appId), Locations.read(props.game.appId).catch(() => null)]);
    return { files: files.files, quota: locations?.quota ?? null, roots: new Set(locations?.rules.filter((rule) => rule.applies).map((rule) => rule.root)) };
  });
  // Where this system's saves are comes first, then where most files are.
  const folders = computed(() => {
    const found = new Map<string, { count: number; isHere: boolean }>();
    for (const file of now()?.files ?? []) {
      const folder = cloudFolder(file.cloudName);
      const count = (found.get(folder)?.count ?? 0) + 1;
      found.set(folder, { count, isHere: now()!.roots.has(file.rootName) });
    }
    return [...found].sort(([, a], [, b]) => Number(b.isHere) - Number(a.isHere) || b.count - a.count).map(([folder]) => folder);
  });
  const typed = signal<string | null>(props.folder);
  const folder = () => typed() ?? folders()[0] ?? "";
  const picked = signal<LocalFile[]>(props.picked);
  const renamed = signal<ReadonlyMap<string, string>>(new Map());
  const editing = signal<string | null>(null);
  const plan = computed(() => planUpload(picked(), folder(), now()?.files ?? [], renamed()));
  const problem = () => {
    const names = plan().map((file) => file.cloudName);
    if (names.some((name) => name.trim() === "" || /[\\/]$/.test(name))) return t("change.upload.noName");
    return new Set(names).size < names.length ? t("change.upload.sameName") : null;
  };
  const add = (more: LocalFile[]) => {
    const known = new Set(picked().map((file) => file.path));
    picked.set([...picked(), ...more.filter((file) => !known.has(file.path))]);
  };
  const addFolder = async () => {
    const chosen = await Dialogs.pickFolder(t("action.addFolder"));
    if (chosen) add(await Dialogs.filesAt([chosen]));
  };
  // Steam's documentation: 100 MB in one write.
  const large = () => plan().filter((file) => file.size > LARGE);
  const overQuota = () => {
    const quota = now()?.quota;
    if (!quota) return null;
    const names = new Set(plan().map((file) => file.cloudName));
    const kept = now()!.files.filter((file) => !names.has(file.cloudName)).reduce((sum, file) => sum + (file.cloud?.size ?? 0), 0);
    const size = kept + plan().reduce((sum, file) => sum + file.size, 0);
    return size > quota ? t("change.upload.overQuota", { size: formatSize(size), quota: formatSize(quota) }) : null;
  };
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
          cloud={
            replaced() > 0
              ? t("change.upload.adds", { added: plan().length - replaced(), replaced: replaced(), size: totalSize(plan()) })
              : counted("change.uploadNew.cloud", plan().length, { size: totalSize(plan()) })
          }
          local={t("change.upload.addsLocal")}
          problem={problem()}
          list={
            <View class="gap-0.5 p-1.5">
              <Rows each={plan()}>
                {(file, index) => (
                  <UploadRow
                    file={file()}
                    path={file().change.source ?? ""}
                    editing={editing() === file().change.source}
                    onEdit={(on) => editing.set(on ? (file().change.source ?? null) : null)}
                    onRename={(name) => renamed.set(new Map(renamed()).set(file().change.source ?? "", name))}
                    onRemove={() => picked.set(picked().filter((_, at) => at !== index))}
                  />
                )}
              </Rows>
            </View>
          }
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
            {folders().some((item) => item !== folder()) ? (
              <View class="flex-row flex-wrap gap-1.5">
                {folders()
                  .filter((item) => item !== folder())
                  .slice(0, 4)
                  .map((item) => (
                    <Button variant="secondary" label={item || t("change.upload.folderRoot")} onPress={() => typed.set(item)} />
                  ))}
              </View>
            ) : null}
          </View>
          <View class="flex-row gap-2">
            <Button icon="file" label={t("action.addFiles")} onPress={async () => add(await Dialogs.pickFiles(t("action.addFiles")))} />
            <Button icon="folder-open" label={t("action.addFolder")} onPress={() => void addFolder()} />
          </View>
          {large().length > 0 ? <Warning text={t("change.upload.large", { names: large().map((file) => baseName(file.cloudName)).join(t("list.comma")) })} /> : null}
          {overQuota() ? <Warning text={overQuota()!} /> : null}
        </Preview>
      )}
    </>
  );
}

const LARGE = 100 * 1024 * 1024;

function Warning(props: { text: string }) {
  return (
    <View class="flex-row gap-2">
      <View class="h-5 justify-center">
        <Icon name="triangle-alert" size={14} tone="local" />
      </View>
      <Text class="flex-1 select-text text-sm text-foreground">{props.text}</Text>
    </View>
  );
}

/** One file to upload: where in the cloud it goes, which can be changed, and a way to leave it out. */
function UploadRow(props: { file: PlannedFile; path: string; editing: boolean; onEdit: (on: boolean) => void; onRename: (name: string) => void; onRemove: () => void }) {
  const isEditing = computed(() => props.editing);
  return (
    <View class="min-h-8 flex-row items-center gap-1.5 rounded-md pl-1.5 hover:bg-muted">
      {isEditing() ? (
        <Input
          autoFocus
          value={props.file.cloudName}
          onChange={({ value }) => props.onRename(value)}
          onSubmit={() => props.onEdit(false)}
          accessibilityLabel={t("change.upload.cloudPath")}
          class="h-7 flex-1 rounded-md border border-input bg-background px-1.5 font-mono text-xs text-foreground focus:border-ring"
        />
      ) : (
        <Text class="flex-1 select-text truncate font-mono text-xs text-foreground" style={{ textOverflow: "ellipsis-start" }} tooltip={props.path}>
          {props.file.cloudName}
        </Text>
      )}
      {props.file.replaces ? <Text class="text-xs text-local">{t("change.replaces")}</Text> : null}
      <Text class="text-xs tabular-nums text-muted-foreground">{formatSize(props.file.size)}</Text>
      <IconButton icon={props.editing ? "check" : "pencil"} label={t(props.editing ? "action.done" : "change.upload.rename")} onPress={() => props.onEdit(!props.editing)} />
      <IconButton icon="x" label={t("change.upload.leaveOut", { name: props.file.cloudName })} onPress={props.onRemove} />
    </View>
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
  const effect = (side: "cloud" | "local") => {
    const count = plan().filter((file) => file.change[side]).length;
    return count === 0 ? t("change.untouched") : counted(`change.restore.${side}`, count);
  };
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
          cloud={effect("cloud")}
          local={effect("local")}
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
    /** Why this cannot be done as it is. */
    problem?: string | null;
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
      {props.problem ?? props.error() ? <Text class="select-text text-sm text-destructive">{(props.problem ?? props.error())!}</Text> : null}
      <View class="flex-row justify-end gap-2">
        <Button label={t("action.cancel")} onPress={props.onCancel} />
        <Button
          variant={props.danger ? "danger" : "primary"}
          icon={props.icon}
          busy={busy()}
          disabled={props.plan.length === 0 || !!props.problem}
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
