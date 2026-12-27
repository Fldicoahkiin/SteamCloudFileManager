import { Clipboard, Scroll, Text, View, resource, signal } from "nsh";
import { Collapsible } from "nsh/base";
import { revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import type { JSX } from "nsh/jsx-runtime";
import { History, type CloudFile, type Game, type OperationKind, type SyncAction, type Version } from "engine-bridge";
import { applies, wording } from "../operations/plan";
import { operations, preferences, review } from "../state";
import { Disclosure } from "../ui/Disclosure";
import { Icon, type IconName, type Tone } from "../ui/Icon";
import { Button, IconButton } from "../ui/controls";
import { baseName, folderOf, formatExactTime, formatSize, formatTime } from "../ui/format";
import { statusIcons } from "./status";

/** Everything known about one file: what its state means, both versions, the path it maps to and what happened to it. */
export function Inspector(props: {
  game: Game;
  file: CloudFile;
  /** The cloud side is what Steam's servers say now. */
  live: boolean;
  onClose: () => void;
}) {
  return (
    <View class="flex-1 border-l border-border bg-background">
      <View class="flex-row items-start gap-2 px-4 pt-3">
        <View class="flex-1 gap-0.5 pt-1">
          <Text role="header" class="select-text text-sm font-semibold text-foreground">{baseName(props.file.name)}</Text>
          {folderOf(props.file.name) ? (
            <Text class="select-text text-xs text-muted-foreground">{folderOf(props.file.name)}</Text>
          ) : null}
        </View>
        <IconButton icon="x" label={t("action.close")} onPress={props.onClose} />
      </View>
      <Scroll class="flex-1">
        <View class="gap-5 px-4 pb-6 pt-3">
          <View class="gap-1">
            <View class="flex-row items-center gap-1.5">
              <Icon size={14} {...statusIcons[props.file.status]} />
              <Text class="text-sm font-medium text-foreground">{t(`status.${props.file.status}`)}</Text>
            </View>
            <Text class="text-sm text-muted-foreground">{t(props.file.status === "recordOnly" && props.live ? "statusMeaning.recordLeft" : `statusMeaning.${props.file.status}`)}</Text>
          </View>
          <NextSteps game={props.game} file={props.file} />
          <VersionBlock icon="cloud" title={t("side.cloud")} version={props.file.cloud ?? null} missing={t("inspector.notInCloud")} />
          <VersionBlock icon="hard-drive" title={t("side.local")} version={props.file.local ?? null} missing={t("inspector.notOnDisk")}>
            {props.file.local && props.file.localPath ? (
              <IconButton icon="folder-open" label={t("action.reveal")} onPress={() => void revealPath(props.file.localPath!)} />
            ) : null}
          </VersionBlock>
          <FileHistory appId={props.game.appId} file={props.file} />
          <Technical file={props.file} />
        </View>
      </Scroll>
    </View>
  );
}

/** What brings the two sides together again when they differ. */
function NextSteps(props: { game: Game; file: CloudFile }) {
  const upload = () => preferences().cloudChanges && applies("upload", props.file);
  const download = () => applies("download", props.file);
  const isOnlyHere = () => applies("localDelete", props.file);
  return (
    <>
      {upload() || download() || isOnlyHere() ? (
        <View class="gap-2">
          {download() ? (
            <Button icon="arrow-down" label={t(`action.${wording("download", [props.file])}`)} onPress={() => review(props.game, { kind: "download", files: [props.file] })} />
          ) : null}
          {upload() ? (
            <Button icon="arrow-up" label={t(`action.${wording("upload", [props.file])}`)} onPress={() => review(props.game, { kind: "upload", files: [props.file] })} />
          ) : null}
          {isOnlyHere() ? (
            <Button variant="danger" icon="trash-2" label={t("action.localDelete")} onPress={() => review(props.game, { kind: "localDelete", files: [props.file] })} />
          ) : null}
        </View>
      ) : null}
    </>
  );
}

function VersionBlock(props: { icon: IconName; title: string; version: Version | null; missing: string; children?: JSX.Element }) {
  return (
    <View class="flex-row items-center gap-2">
      <View class="flex-1 gap-1">
        <View class="flex-row items-center gap-1.5">
          <Icon name={props.icon} size={14} tone="muted-foreground" />
          <Text class="text-xs font-medium text-muted-foreground">{props.title}</Text>
        </View>
        {props.version ? (
          <Text class="text-sm tabular-nums text-foreground">{`${formatSize(props.version.size)} · ${props.version.time == null ? "–" : formatExactTime(props.version.time)}`}</Text>
        ) : (
          <Text class="text-sm text-muted-foreground">{props.missing}</Text>
        )}
      </View>
      {props.children}
    </View>
  );
}

const actionIcons: Record<SyncAction, { name: IconName; tone: Tone }> = {
  uploaded: { name: "arrow-up", tone: "local" },
  downloaded: { name: "arrow-down", tone: "cloud" },
  deletedInCloud: { name: "trash-2", tone: "destructive" },
  deletedLocally: { name: "trash-2", tone: "destructive" },
  forgotten: { name: "cloud-off", tone: "muted-foreground" },
  refused: { name: "circle-x", tone: "destructive" },
};

const operationMoments: Record<OperationKind, { name: IconName; tone: Tone }> = {
  backup: { name: "archive", tone: "synced" },
  accountBackup: { name: "archive", tone: "synced" },
  export: { name: "download", tone: "muted-foreground" },
  cloudDelete: { name: "trash-2", tone: "destructive" },
  localDelete: { name: "trash-2", tone: "destructive" },
  forget: { name: "cloud-off", tone: "muted-foreground" },
  restore: { name: "rotate-ccw", tone: "synced" },
  upload: { name: "arrow-up", tone: "local" },
  download: { name: "arrow-down", tone: "cloud" },
  sendBackups: { name: "archive", tone: "muted-foreground" },
  fetchBackups: { name: "archive", tone: "muted-foreground" },
};

interface Moment {
  time: number;
  text: string;
  icon: { name: IconName; tone: Tone };
}

// How many moments show before the user asks for all.
const RECENT = 6;

function FileHistory(props: { appId: number; file: CloudFile }) {
  const syncs = resource(
    () => props.appId,
    (appId) => History.syncs(appId),
  );
  const showsAll = signal(false);
  const moments = (): Moment[] => {
    const fromSteam = (syncs() ?? [])
      .flatMap((session) => session.events)
      .filter((event) => event.file === props.file.name || event.file === props.file.cloudName)
      .map((event) => ({ time: event.time, text: t(`syncAction.${event.action}`), icon: actionIcons[event.action] }));
    const fromApp = operations()
      .filter((operation) => operation.appId === props.appId)
      .filter((operation) => operation.files.some((file) => file.cloudName === props.file.cloudName && file.state === "done"))
      .map((operation) => ({
        time: operation.id,
        text: t(`fileMoment.${operation.kind}`),
        icon: operationMoments[operation.kind],
      }));
    return [...fromSteam, ...fromApp].sort((a, b) => b.time - a.time);
  };
  return (
    <View class="gap-2">
      <Text role="header" class="text-xs font-medium text-muted-foreground">{t("inspector.history")}</Text>
      {moments().length === 0 ? <Text class="text-sm text-muted-foreground">{t("inspector.noHistory")}</Text> : null}
      {moments().slice(0, showsAll() ? undefined : RECENT).map((moment) => (
        <View class="flex-row items-center gap-2">
          <Icon size={14} {...moment.icon} />
          <Text class="flex-1 text-sm text-foreground">{moment.text}</Text>
          <Text class="text-xs text-muted-foreground">{formatTime(moment.time)}</Text>
        </View>
      ))}
      {moments().length > RECENT ? (
        <Disclosure
          open={showsAll()}
          onChange={(open) => showsAll.set(open)}
          label={showsAll() ? t("inspector.recent") : t("inspector.all", { count: moments().length })}
        />
      ) : null}
    </View>
  );
}

// Stays as the user left it from file to file.
const showsTechnical = signal(true);

function Technical(props: { file: CloudFile }) {
  const fields = (): [string, string][] => [
    [t("inspector.cloudName"), props.file.cloudName],
    ["Root", `${props.file.root} · ${props.file.rootName}`],
    [t("inspector.path"), props.file.localPath ?? t("file.noLocalPath")],
    ...(props.file.cloud?.sha1 ? [[t("menu.cloudSha1"), props.file.cloud.sha1] as [string, string]] : []),
    ...(props.file.local?.sha1 ? [[t("menu.localSha1"), props.file.local.sha1] as [string, string]] : []),
    ["syncstate", props.file.syncState == null ? "–" : String(props.file.syncState)],
    ["persiststate", props.file.persistState == null ? "–" : String(props.file.persistState)],
  ];
  return (
    <Collapsible
      open={showsTechnical()}
      reveal
      content={
        <View class="mt-2 gap-2">
          {fields().map(([label, value]) => (
            <View class="gap-0.5">
              <Text class="text-xs text-muted-foreground">{label}</Text>
              <Text class="select-text font-mono text-[11px] text-foreground">{value}</Text>
            </View>
          ))}
          <View class="flex-row">
            <Button
              variant="ghost"
              icon="copy"
              label={t("action.copy")}
              onPress={() => void Clipboard.writeText(fields().map(([label, value]) => `${label}: ${value}`).join("\n"))}
            />
          </View>
        </View>
      }
    >
      <Disclosure open={showsTechnical()} onChange={(next) => showsTechnical.set(next)} label={t("inspector.technical")} />
    </Collapsible>
  );
}
