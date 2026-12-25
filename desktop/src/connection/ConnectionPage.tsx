import { Clipboard, Scroll, Text, View, computed, effect, platform, resource, signal } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Collapsible, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { Steam, type LinkEvent, type Outage } from "engine-bridge";
import { Accounts } from "../settings/Accounts";
import { refreshSteam, running, steam } from "../state";
import { Disclosure, DisclosureRow } from "../ui/Disclosure";
import { Icon, type IconName, type Tone } from "../ui/Icon";
import { Button, IconButton } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatClock, formatSpan, formatTime } from "../ui/format";
import { Lifecycle, useRestart } from "./Lifecycle";
import { NetworkCheckButton, NetworkCheckResult, useNetworkCheck } from "./NetworkCheck";

/** How often the log is read again while Steam looks for its servers. */
const FOLLOW = 2000;

/** The connection to Steam from the first check to the servers, and every time it was lost. */
export function ConnectionPage() {
  const tick = signal(0);
  const history = resource(
    () => `${steam()?.online ?? "unknown"}:${tick()}`,
    () => Steam.linkHistory(),
  );
  const lost = computed(() => steam()?.reachable === true && !steam()!.online);
  effect(() => {
    if (!lost()) return;
    let ticks = 0;
    const timer = setInterval(() => tick.set(++ticks), FOLLOW);
    return () => clearInterval(timer);
  });
  const now = () => history()?.outages.find((outage) => outage.endedAt == null) ?? null;
  const past = () => (history()?.outages ?? []).filter((outage) => outage.endedAt != null);
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12 flex-row items-center border-b border-border">
        <Text role="header" class="flex-1 px-4 text-base font-semibold text-foreground">{t("setup.title")}</Text>
        <View class="pr-4">
          <IconButton icon="refresh-cw" label={t("connection.check")} onPress={() => void refreshSteam()} />
        </View>
      </TitleBar>
      <Scroll class="flex-1">
        <View class="mx-auto w-full max-w-[760px] gap-7 px-8 py-7">
          <Summary outage={now()} since={history()?.onlineSince ?? null} server={history()?.server ?? null} />
          <Section title={t("connection.stages")}>
            <Lifecycle detailed />
          </Section>
          {now() ? (
            <Section title={t("connection.reconnecting")}>
              <Steps outage={now()!} />
            </Section>
          ) : null}
          {history() ? (
            <Section title={t("connection.outages")}>
              {past().length === 0 ? (
                <Text class="text-sm text-muted-foreground">{t("connection.noOutages")}</Text>
              ) : (
                <View class="-mx-3">
                  {usualProxy(past()) ? (
                    <Text class="px-3 pb-2 text-sm text-foreground">
                      {t("connection.usualProxy", { count: past().length, proxy: usualProxy(past())! })}
                    </Text>
                  ) : null}
                  {past().map((outage) => (
                    <PastOutage outage={outage} />
                  ))}
                </View>
              )}
            </Section>
          ) : null}
          <Manual />
          <Accounts />
        </View>
      </Scroll>
    </View>
  );
}

function Section(props: { title: string; children: JSX.Element }) {
  return (
    <View class="gap-3">
      <Text role="header" class="text-sm font-medium text-muted-foreground">{props.title}</Text>
      {props.children}
    </View>
  );
}

function causeText(outage: Outage): string {
  if (outage.cause === "closed" && outage.proxy) return t("outage.proxy", { proxy: outage.proxy });
  return t(`outage.${outage.cause}`);
}

/** The proxy most of these connections went through before they were closed, when there were several. */
function usualProxy(outages: Outage[]): string | null {
  const proxy = outages[0]?.proxy;
  const same = outages.filter((outage) => outage.cause === "closed" && outage.proxy === proxy).length;
  return proxy && outages.length > 2 && same > outages.length / 2 ? proxy : null;
}

function Summary(props: { outage: Outage | null; since: number | null; server: string | null }) {
  const check = useNetworkCheck();
  const { busy, error, restart } = useRestart();
  const online = () => steam()?.online === true;
  const lost = () => steam()?.reachable === true && !online();
  const alone = () => props.outage?.cause === "signedOut" || props.outage?.cause === "elsewhere";
  const title = () => {
    if (online()) return t("connection.online");
    if (steam()?.waitsForSignIn) return t("steam.signIn");
    if (lost()) return t(alone() ? "connection.signedOut" : "connection.lost");
    return t("connection.notReady");
  };
  const text = () => {
    if (online()) {
      return props.since == null
        ? t("connection.onlineText")
        : t("connection.onlineSince", { time: formatTime(props.since), server: props.server ?? "Steam" });
    }
    if (lost()) return props.outage ? causeText(props.outage) : t("stageHelp.offline");
    return t("connection.notReadyText");
  };
  return (
    <View class="gap-3 rounded-xl border border-border bg-card p-4">
      <View class="flex-row gap-3">
        <View class="h-6 justify-center">
          <Icon name={online() ? "cloud" : "cloud-off"} size={20} tone={online() ? "synced" : "local"} />
        </View>
        <View class="flex-1 gap-1">
          <Text role="header" class="text-base font-semibold text-foreground">{title()}</Text>
          <Text class="select-text text-sm text-muted-foreground">{text()}</Text>
        </View>
      </View>
      {lost() ? (
        <View class="flex-row items-center gap-2 pl-8">
          <NetworkCheckButton primary check={check} />
          <Button busy={busy()} disabled={running().length > 0} label={t("setup.restart")} hint={t("setup.restartEffect")} onPress={() => void restart()} />
          <Text class="flex-1 text-xs text-muted-foreground">{t("setup.restartEffect")}</Text>
        </View>
      ) : null}
      {error() ? <Text class="select-text pl-8 text-sm text-destructive">{error()!}</Text> : null}
      {check.probes() ? (
        <View class="pl-8">
          <NetworkCheckResult check={check} />
        </View>
      ) : null}
    </View>
  );
}

function PastOutage(props: { outage: Outage }) {
  const open = signal(false);
  return (
    <Collapsible
      open={open()}
      reveal
      content={
        <View class="pb-3 pl-10 pr-3 pt-2">
          <Steps outage={props.outage} />
        </View>
      }
    >
      <DisclosureRow open={open()} onChange={(next) => open.set(next)} class="gap-3 px-3 py-2.5">
        <Icon name="cloud-off" tone="muted-foreground" />
        <View class="flex-1 gap-0.5">
          <Text class="text-sm text-foreground">
            {t("connection.outage", { time: formatTime(props.outage.startedAt), span: formatSpan(props.outage.endedAt! - props.outage.startedAt) })}
          </Text>
          <Text class="text-xs text-muted-foreground">
            {props.outage.cause === "closed" && props.outage.proxy ? t("outage.proxyShort", { proxy: props.outage.proxy }) : causeText(props.outage)}
          </Text>
        </View>
      </DisclosureRow>
    </Collapsible>
  );
}

function stepText(event: LinkEvent): string {
  const values = { text: event.text ?? "", count: String(event.count ?? 0), of: String(event.of ?? 0) };
  if (event.step === "serverList" && event.count === 0) return t("link.noServerList");
  return t(`link.${event.step}`, values);
}

function stepLook(event: LinkEvent): { name: IconName; tone: Tone } {
  switch (event.step) {
    case "loggedOn":
      return { name: "circle-check", tone: "synced" };
    case "disconnected":
    case "staysOffline":
    case "networkLost":
    case "connectFailed":
    case "refused":
      return { name: "circle-x", tone: "destructive" };
    case "waiting":
      return { name: "clock", tone: "muted-foreground" };
    default:
      return { name: "check", tone: "muted-foreground" };
  }
}

/** Each step with the time it took to get there, and Steam's own lines under it. */
function Steps(props: { outage: Outage }) {
  const raw = signal(false);
  const start = () => props.outage.events[0]?.time ?? props.outage.startedAt;
  return (
    <View class="gap-1.5">
      {props.outage.events.map((event) => (
        <View class="flex-row items-center gap-3">
          <Icon {...stepLook(event)} size={14} />
          <Text class="flex-1 select-text text-sm text-foreground">{stepText(event)}</Text>
          <Text class="font-mono text-xs text-muted-foreground">{`+${formatSpan(event.time - start())}`}</Text>
          <Text class="font-mono text-xs text-muted-foreground">{formatClock(event.time).slice(0, 8)}</Text>
        </View>
      ))}
      <Collapsible
        open={raw()}
        reveal
        content={
          <View class="mt-2 gap-0.5 rounded-(--radius) bg-muted p-3">
            {props.outage.lines.map((line) => (
              <Text class="select-text font-mono text-xs text-muted-foreground">{`${formatClock(line.time).slice(0, 8)}  ${line.text}`}</Text>
            ))}
          </View>
        }
      >
        <Disclosure open={raw()} onChange={(next) => raw.set(next)} label={counted("connection.lines", props.outage.lines.length)} />
      </Collapsible>
    </View>
  );
}

/** How to put Steam in debug mode without this app. */
function Manual() {
  const open = signal(false);
  const command = resource(
    () => steam()?.port ?? 0,
    () => Steam.debugCommand(),
  );
  const copied = signal(false);
  return (
    <Collapsible
      open={open()}
      reveal
      content={
        <View class="gap-2 pt-3">
          <Text class="text-sm text-foreground">{t(platform.os === "macos" ? "manual.quitMac" : "manual.quit")}</Text>
          <Text class="text-sm text-foreground">{t(platform.os === "windows" ? "manual.runWindows" : "manual.run")}</Text>
          <View class="flex-row items-center gap-2 rounded-(--radius) bg-muted py-1 pl-3 pr-1">
            <Text class="flex-1 select-text font-mono text-xs text-foreground">{command() ?? ""}</Text>
            <IconButton
              icon={copied() ? "check" : "copy"}
              label={t("action.copy")}
              disabled={!command()}
              onPress={async () => {
                await Clipboard.writeText(command()!);
                copied.set(true);
              }}
            />
          </View>
          <Text class="text-sm text-foreground">{t("manual.wait")}</Text>
        </View>
      }
    >
      <Disclosure open={open()} onChange={(next) => open.set(next)} label={t("manual.title")} />
    </Collapsible>
  );
}
