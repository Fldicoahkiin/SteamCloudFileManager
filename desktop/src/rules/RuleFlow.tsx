import { List, Text, View, computed, signal } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Collapsible } from "nsh/base";
import { openPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import type { OwnRule, RulePreview } from "engine-bridge";
import { statusIcons, statuses } from "../library/status";
import { Disclosure } from "../ui/Disclosure";
import { Icon, type IconName } from "../ui/Icon";
import { counted } from "../ui/counted";
import { IconButton } from "../ui/controls";
import { formatSize } from "../ui/format";
import { shortPath, systemNames, type RuleRow } from "./matching";

const ROW = 26;
const MOST = 8.5 * ROW;

/** A rule as what it does: a folder here, the files it takes from there, and where they are in the cloud. */
export function RuleFlow(props: {
  rule: OwnRule;
  preview: RulePreview | null;
  rows: RuleRow[];
  /** It is for the system of this computer. */
  applies: boolean;
  /** Steam's servers did not take its files. */
  refused?: boolean;
}) {
  const works = computed(() => props.applies && props.preview?.exists === true);
  const size = () => props.preview?.files.reduce((sum, file) => sum + file.size, 0) ?? 0;
  const here = () => {
    if (!props.applies) return t("rules.notHere");
    if (!props.preview) return "";
    if (!props.preview.folder) return t("locations.noPlace");
    if (!props.preview.exists) return t("rules.noFolder");
    return props.preview.files.length > 0 ? counted("files.checked", props.preview.files.length, { size: formatSize(size()) }) : t("rules.noFiles");
  };
  // Both ends name the root and the folder below it, so that it shows what becomes what.
  const local = () => split(props.applies && props.preview?.folder ? shortPath(props.preview.folder) : null, props.rule);
  const cloud = () => {
    const [, root = "", folder = ""] = /^(%[^%]+%)?(.*)$/.exec(props.preview?.cloudFolder ?? "") ?? [];
    return { root: root || t("rules.noRoot"), folder: folder.replace(/\/$/, "") || "/" };
  };
  const inCloud = () => props.rows.filter((row) => row.status !== null && row.status !== "localOnly").length;
  const line = () => (props.refused ? "border-destructive" : works() ? "border-synced" : "border-muted-foreground/50");
  return (
    <View class="gap-2">
      <View class="flex-row items-stretch">
        <End icon="hard-drive" title={props.applies ? t("rules.here") : t("rules.onSystem", { system: systemNames(props.rule.platforms).join(t("listSeparator")) || t("rules.everySystem") })} {...local()} text={here()}>
          {works() ? <IconButton icon="folder-open" label={t("action.open")} onPress={() => void openPath(props.preview!.folder!)} /> : null}
        </End>
        <View class="w-40 items-center justify-center gap-1.5 px-2">
          <Text class="max-w-full truncate font-mono text-xs font-medium text-foreground" tooltip={props.rule.pattern || "*"}>{props.rule.pattern || "*"}</Text>
          <View class="w-full flex-row items-center">
            <View class={`flex-1 border-t ${works() ? "" : "border-dashed"} ${line()}`} />
            <View class="-ml-1">
              <Icon name={props.refused ? "circle-x" : "chevron-right"} size={14} tone={props.refused ? "destructive" : works() ? "synced" : "muted-foreground"} />
            </View>
          </View>
          <Text class="text-xs text-muted-foreground">{t(props.rule.recursive ? "rules.withFolders" : "rules.thisFolder")}</Text>
        </View>
        <End
          icon="cloud"
          title={t("side.cloud")}
          {...cloud()}
          text={props.refused ? t("rules.refusedHere") : inCloud() > 0 ? counted("game.count", inCloud()) : t("rules.noneInCloud")}
          isProblem={props.refused}
        />
      </View>
      {props.rows.length > 0 ? <Files rows={props.rows} /> : null}
    </View>
  );
}

/** The root's folder here and what is below it; the root's name where it has no folder. */
function split(folder: string | null, rule: OwnRule): { root: string; folder: string } {
  const path = rule.path.replaceAll("\\", "/").replace(/^\.?\/+|\/+$/g, "");
  if (!folder) return { root: rule.root, folder: path || "/" };
  const depth = path === "" || path === "." ? 0 : path.split("/").length;
  const parts = folder.split(/[\\/]/);
  return { root: parts.slice(0, parts.length - depth).join("/") || "/", folder: depth > 0 ? parts.slice(-depth).join("/") : "/" };
}

function End(props: { icon: IconName; title: string; root: string; folder: string; text: string; isProblem?: boolean; children?: JSX.Element }) {
  return (
    <View class="min-w-0 flex-1 flex-row items-center gap-1 rounded-(--radius) bg-background py-2.5 pl-3 pr-1.5">
      <View class="min-w-0 flex-1 gap-1">
        <View class="flex-row items-center gap-1.5">
          <Icon name={props.icon} size={14} tone="muted-foreground" />
          <Text class="text-xs text-muted-foreground">{props.title}</Text>
        </View>
        <View class="gap-0.5">
          <Text class="select-text truncate font-mono text-xs text-muted-foreground" tooltip={props.root}>{props.root}</Text>
          <Text class="select-text truncate font-mono text-sm font-medium text-foreground" style={{ textOverflow: "ellipsis-start" }} tooltip={props.folder}>{props.folder}</Text>
        </View>
        <Text class={`text-xs tabular-nums ${props.isProblem ? "text-destructive" : "text-muted-foreground"}`}>{props.text}</Text>
      </View>
      {props.children}
    </View>
  );
}

/** The files behind a rule, how many are in each state, and their names one level down. */
function Files(props: { rows: RuleRow[] }) {
  const open = signal(false);
  const counts = () => statuses.map((status) => ({ status, count: props.rows.filter((row) => row.status === status).length })).filter(({ count }) => count > 0);
  return (
    <Collapsible
      open={open()}
      reveal
      content={
        <List each={props.rows} keyExtractor={(row) => row.cloudName} estimatedItemSize={ROW} class="mt-1" style={{ height: Math.min(props.rows.length * ROW, MOST) }}>
          {(row) => (
            <View class="flex-row items-center gap-2 px-1" style={{ height: ROW }}>
              {row().status ? <Icon size={14} {...statusIcons[row().status!]} /> : null}
              <Text class="flex-1 select-text truncate font-mono text-xs text-foreground" style={{ textOverflow: "ellipsis-start" }}>{row().cloudName}</Text>
              <Text class="text-xs tabular-nums text-muted-foreground">{formatSize(row().size)}</Text>
            </View>
          )}
        </List>
      }
    >
      <View class="flex-row items-center gap-4">
        <Disclosure open={open()} onChange={(next) => open.set(next)} label={t("rules.list")} />
        {counts().map(({ status, count }) => (
          <View class="flex-row items-center gap-1.5">
            <Icon size={12} {...statusIcons[status]} />
            <Text class="text-xs tabular-nums text-muted-foreground">{`${t(`status.${status}`)} ${count}`}</Text>
          </View>
        ))}
      </View>
    </Collapsible>
  );
}
