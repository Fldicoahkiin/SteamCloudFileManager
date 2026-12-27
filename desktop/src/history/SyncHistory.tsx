import { List, Text, View, computed, resource, signal } from "nsh";
import { Collapsible } from "nsh/base";
import { t } from "nsh/i18n";
import { History, type SyncAction, type SyncGlance, type SyncSession } from "engine-bridge";
import { NetworkCheckButton, NetworkCheckResult, useNetworkCheck } from "../connection/NetworkCheck";
import { Disclosure, DisclosureRow } from "../ui/Disclosure";
import { Icon, type IconName, type Tone } from "../ui/Icon";
import { Empty, Loading, Switch } from "../ui/controls";
import { counted } from "../ui/counted";
import { errorText, formatClock, formatDuration, formatTime } from "../ui/format";
import { copyItem, grouped, popUp } from "../ui/popup";

const actions: SyncAction[] = ["uploaded", "downloaded", "deletedInCloud", "deletedLocally", "forgotten", "refused"];

/** Nothing was moved, and nothing went wrong. */
export function isRoutine(session: SyncGlance | SyncSession): boolean {
  return session.events.length === 0 && (session.outcome === "synced" || session.outcome === "checked");
}

/** A sync in a few words: what went wrong, or what it moved. */
export function syncText(session: SyncGlance | SyncSession): string {
  if (session.conflict) return t("sync.conflict");
  if (session.outcome === "failed") return t("sync.failed");
  const parts = actions
    .map((action) => ({ action, count: session.events.filter((event) => event.action === action).length }))
    .filter(({ count }) => count > 0)
    .map(({ action, count }) => counted(`syncCount.${action}`, count));
  if (parts.length > 0) return parts.join(t("listSeparator"));
  return t(`sync.${session.outcome}`);
}

function look(session: SyncSession): { name: IconName; tone: Tone } {
  if (session.outcome === "failed") return { name: "circle-x", tone: "destructive" };
  if (session.events.some((event) => event.action === "refused")) return { name: "circle-x", tone: "destructive" };
  if (session.events.some((event) => event.action === "deletedLocally" || event.action === "deletedInCloud")) {
    return { name: "trash-2", tone: "destructive" };
  }
  if (session.events.some((event) => event.action === "uploaded")) return { name: "arrow-up", tone: "local" };
  if (session.events.some((event) => event.action === "downloaded")) return { name: "arrow-down", tone: "cloud" };
  if (session.outcome === "off") return { name: "cloud-off", tone: "muted-foreground" };
  if (session.outcome === "unfinished") return { name: "circle-dashed", tone: "muted-foreground" };
  return { name: "check", tone: "muted-foreground" };
}

/** What Steam itself did with this game's files, read from its log. */
export function SyncHistory(props: { appId: number }) {
  const sessions = resource(
    () => props.appId,
    (appId) => History.syncs(appId),
  );
  const asked = signal(false);
  const check = useNetworkCheck();
  const last = computed(() => sessions()?.find((session) => session.outcome !== "unfinished") ?? null);
  const routine = computed(() => (sessions() ?? []).filter(isRoutine).length);
  // Syncs without changes stand back for the others, not for an empty page.
  const isAllRoutine = computed(() => routine() === (sessions()?.length ?? 0));
  const visible = computed(() => (sessions() ?? []).filter((session) => asked() || isAllRoutine() || !isRoutine(session)));
  return (
    <View class="flex-1 pt-3">
      <View class="flex-row items-center gap-3 border-b border-border px-4 pb-3">
        <Text class="flex-1 text-sm text-muted-foreground">{t("sync.source")}</Text>
        {routine() > 0 && !isAllRoutine() ? (
          <>
            <Text class="text-sm text-foreground">{t("sync.showRoutine", { count: routine() })}</Text>
            <Switch checked={asked()} label={t("sync.showRoutine", { count: routine() })} onChange={(on) => asked.set(on)} />
          </>
        ) : null}
      </View>
      {last() ? <Health session={last()!} /> : null}
      {sessions.error() ? (
        <Empty icon="circle-alert" title={t("sync.unreadable")} text={errorText(sessions.error())} />
      ) : !sessions() ? (
        <Loading text={t("sync.loading")} />
      ) : visible().length === 0 ? (
        <Empty
          icon="clock"
          title={t("sync.empty")}
          text={t("sync.emptyText")}
        >
          {last() ? null : (
            <View class="w-96 items-center gap-3">
              <NetworkCheckButton check={check} />
              <NetworkCheckResult check={check} />
            </View>
          )}
        </Empty>
      ) : (
        <List each={visible()} estimatedItemSize={60} class="flex-1">
          {(session) => <SessionRow session={session()} />}
        </List>
      )}
    </View>
  );
}

function healthLook(session: SyncSession): { name: IconName; tone: Tone } {
  if (session.conflict || session.outcome === "failed") return { name: "triangle-alert", tone: "local" };
  if (session.outcome === "off") return { name: "cloud-off", tone: "muted-foreground" };
  return { name: "shield-check", tone: "synced" };
}

function healthText(session: SyncSession): string {
  if (session.conflict) return t("health.conflict");
  if (session.outcome === "failed") return t(session.offline ? "health.offline" : "health.failed");
  if (session.outcome === "off") return t("sync.off");
  return t("health.good");
}

/** How Steam's last sync went and what to do about it, with a check of the network on demand. */
function Health(props: { session: SyncSession }) {
  const check = useNetworkCheck();
  return (
    <View class="gap-2 border-b border-border px-4 py-3">
      <View class="flex-row items-center gap-3">
        <Icon {...healthLook(props.session)} />
        <View class="flex-1 gap-0.5">
          <Text class="text-sm font-medium text-foreground">{healthText(props.session)}</Text>
          <Text class="text-xs text-muted-foreground">{t("health.when", { time: formatTime(props.session.finishedAt) })}</Text>
        </View>
        <NetworkCheckButton check={check} />
      </View>
      <NetworkCheckResult check={check} />
    </View>
  );
}

function SessionRow(props: { session: SyncSession }) {
  const open = signal(false);
  const menu = () =>
    grouped([
      copyItem([
        [t("sync.log"), props.session.lines.map((line) => `${formatClock(line.time)}  ${line.text}`).join("\n")],
        [t("inspector.cloudName"), props.session.events.map((event) => event.file).join("\n")],
      ]),
    ]);
  return (
    <View class="border-b border-border p-1" onContextMenu={(event) => popUp(menu(), event.pagePosition)}>
      <Collapsible open={open()} reveal content={<SessionDetails session={props.session} />}>
        <DisclosureRow open={open()} onChange={(next) => open.set(next)} class="gap-3 px-3 py-2">
          <Icon {...look(props.session)} />
          <View class="flex-1 gap-0.5">
            <Text class="text-sm text-foreground">{syncText(props.session)}</Text>
            <Text class="text-xs text-muted-foreground">{formatTime(props.session.startedAt)}</Text>
          </View>
          <Text class="font-mono text-xs text-muted-foreground">
            {formatDuration(props.session.finishedAt - props.session.startedAt)}
          </Text>
        </DisclosureRow>
      </Collapsible>
    </View>
  );
}

function SessionDetails(props: { session: SyncSession }) {
  const facts = () =>
    [
      `trigger = ${props.session.trigger}`,
      props.session.fromChange != null
        ? `change = ${props.session.fromChange} → ${props.session.toChange ?? "?"}${props.session.mode ? ` (${props.session.mode})` : ""}`
        : null,
      props.session.batchId ? `batch_id = ${props.session.batchId}` : null,
    ].filter((fact) => fact !== null);
  const showsLog = signal(false);
  return (
    <View class="gap-3 pb-3 pl-10 pr-3 pt-2">
      {props.session.events.map((event) => (
        <View class="flex-row gap-3">
          <Text class="w-28 text-xs text-muted-foreground">{t(`syncAction.${event.action}`)}</Text>
          <Text class="flex-1 select-text font-mono text-xs text-foreground">{event.file}</Text>
        </View>
      ))}
      <View class="gap-1 rounded-(--radius) bg-muted px-3 py-2">
        {facts().map((fact) => (
          <Text class="select-text font-mono text-xs text-foreground">{fact}</Text>
        ))}
      </View>
      <Collapsible
        open={showsLog()}
        reveal
        content={
          <View class="mt-2 gap-0.5 rounded-(--radius) bg-muted px-3 py-2">
            {props.session.lines.map((line) => (
              <Text class="select-text font-mono text-xs text-foreground">{`${formatClock(line.time)}  ${line.text}`}</Text>
            ))}
          </View>
        }
      >
        <Disclosure open={showsLog()} onChange={(next) => showsLog.set(next)} label={t("sync.log")} />
      </Collapsible>
    </View>
  );
}
