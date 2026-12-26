import { Text, View, computed, createMotion, resource, signal } from "nsh";
import { t } from "nsh/i18n";
import { Steam, type OperationKind, type StageState, type SteamStage } from "engine-bridge";
import { Remedy } from "../connection/Lifecycle";
import { steamStateText } from "../library/Sidebar";
import { page, running, steam } from "../state";
import { Icon, type IconName } from "../ui/Icon";
import { Button } from "../ui/controls";
import { Group } from "./Group";

/** Whether the way from this app over Steam to its servers works, and what to do when it does not. */
export function SteamPanel() {
  const online = () => steam()?.online === true;
  const blocked = () => steam()?.stages.find((status) => status.state !== "ready") ?? null;
  return (
    <Group title={t("home.steam")}>
      <View class="flex-row items-center gap-3 px-4 py-3">
        <Icon name={online() ? "cloud" : "cloud-off"} size={20} tone={online() ? "synced" : "local"} />
        <View class="flex-1 gap-0.5">
          <Text class="text-base font-semibold text-foreground">{online() ? t("connection.online") : steamStateText()}</Text>
          <Text class="text-xs text-muted-foreground">{steam()?.userName ?? ""}</Text>
        </View>
        <Button variant="ghost" label={t("home.connection")} onPress={() => page.set("connection")} />
      </View>
      {steam()?.stages.length ? <Route /> : null}
      {blocked() ? (
        <View class="border-t border-border px-4 py-3">
          <Remedy status={blocked()!} />
        </View>
      ) : null}
    </Group>
  );
}

const clientStages: SteamStage[] = ["installed", "running", "interface"];

/** This app, Steam and its servers with the two links between them, so that a break shows where it is. */
function Route() {
  const link = resource(
    () => String(steam()?.online ?? "unknown"),
    () => Steam.linkHistory(),
  );
  const state = (stage: SteamStage): StageState => steam()?.stages.find((status) => status.stage === stage)?.state ?? "pending";
  const clientProblem = () => clientStages.map(state).find((state) => state !== "ready" && state !== "pending") ?? null;
  const port = () => String(steam()?.port ?? "");
  const debugPort = () => {
    if (state("debugPort") === "portTaken") return t("route.portTaken");
    return state("debugPort") === "noDebugMode" ? t("route.portClosed") : "";
  };
  const servers = () => {
    if (state("servers") === "signInNeeded") return t("route.signIn");
    return state("servers") === "offline" ? t("route.offline") : "";
  };
  return (
    <View class="flex-row border-t border-border px-2 py-5">
      <Stop icon="mark" size={46} name={t("route.app")} />
      <Link state={state("debugPort")} name={t("route.debugging")} address={`127.0.0.1:${port()}`} problem={debugPort()} />
      <Stop
        icon="steam"
        size={34}
        name={clientProblem() ? t(`stageProblem.${clientProblem()!}`, { port: port() }) : t("route.client")}
        broken={clientProblem() !== null}
      />
      <Link
        state={state("servers")}
        name={t("route.session", { transport: link()?.transport ?? "WebSocket" })}
        address={link()?.server?.split(":")[0] ?? ""}
        problem={servers()}
      />
      <Stop icon="steam-server" size={38} name={t("route.servers")} broken={servers() !== ""} waits={state("servers") === "pending"} />
    </View>
  );
}

function Stop(props: { icon: IconName; size: number; name: string; broken?: boolean; waits?: boolean }) {
  return (
    <View class="w-24 shrink-0 items-center gap-2">
      <View class="h-12 justify-center">
        <Icon name={props.icon} size={props.size} tone={props.broken ? "local" : props.waits ? "muted-foreground" : "foreground"} />
      </View>
      <Text class={`text-center text-xs font-medium ${props.broken ? "text-local" : "text-foreground"}`}>{props.name}</Text>
    </View>
  );
}

function Link(props: { state: StageState; name: string; address: string; problem: string }) {
  const broken = () => props.problem !== "";
  const width = signal(0);
  const moving = computed(() => (props.state === "ready" && width() > 0 ? flow() : null));
  const line = () => (broken() ? "border-t border-dashed border-t-local" : `h-px ${props.state !== "ready" ? "bg-border" : moving() ? "bg-synced/40" : "bg-synced"}`);
  return (
    <View class="-mx-2 h-12 flex-1 justify-center gap-1" accessibilityLabel={[props.name, props.address, props.problem].filter(Boolean).join(", ")}>
      <Text class="h-4 truncate text-center text-xs text-muted-foreground">{props.name}</Text>
      <View class="h-3 flex-row items-center gap-1.5" onLayout={({ bounds }) => width.set(bounds.size.width)}>
        <View class={`flex-1 ${line()}`} />
        {moving() ? <Travelling along={width()} back={moving() === "in"} /> : null}
        {broken() ? <Icon name="x" size={12} tone="local" /> : null}
        {broken() ? <View class={`flex-1 ${line()}`} /> : null}
      </View>
      {broken() ? (
        <Text class="h-4 truncate text-center text-xs text-local">{props.problem}</Text>
      ) : (
        <Text class="h-4 select-text truncate text-center font-mono text-xs text-muted-foreground">{props.address}</Text>
      )}
    </View>
  );
}

const outgoing: OperationKind[] = ["upload", "cloudDelete", "forget", "restore"];
const throughSteam: OperationKind[] = ["backup", "accountBackup", "export", "download", ...outgoing];

/** Which way files go between this app and the cloud right now; `null` while nothing is under way. */
function flow(): "in" | "out" | null {
  const operation = running().find((item) => throughSteam.includes(item.kind));
  if (!operation) return null;
  return outgoing.includes(operation.kind) ? "out" : "in";
}

const LENGTH = 28;

/** A bright stretch that moves along a link while files go over it. */
function Travelling(props: { along: number; back: boolean }) {
  const ends = [0, props.along - LENGTH];
  const motion = createMotion({
    enter: { keyframes: { translateX: props.back ? ends.reverse() : ends, opacity: [0, 1, 1, 0] }, duration: 1600, easing: "easeInOut", iterations: "infinite" },
  });
  return <View class="absolute left-0 h-[3px] rounded-full bg-synced" style={{ width: LENGTH, ...motion.style }} />;
}
