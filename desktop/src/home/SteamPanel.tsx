import { Text, View, resource } from "nsh";
import { t } from "nsh/i18n";
import { Steam, type StageStatus } from "engine-bridge";
import { Remedy, stageLook } from "../connection/Lifecycle";
import { steamStateText } from "../library/Sidebar";
import { page, steam } from "../state";
import { Icon } from "../ui/Icon";
import { Button } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatHour } from "../ui/format";
import { Group } from "./Group";

/** The connection to Steam at a glance: who, since when, and all five stages with what they found. */
export function SteamPanel() {
  const history = resource(
    () => String(steam()?.online ?? "unknown"),
    () => Steam.linkHistory(),
  );
  const online = () => steam()?.online === true;
  const lostToday = () => {
    const midnight = new Date().setHours(0, 0, 0, 0);
    return (history()?.outages ?? []).filter((outage) => outage.startedAt >= midnight).length;
  };
  const facts = () =>
    [
      steam()?.userName,
      online() && history()?.onlineSince != null ? t("home.signedInAt", { time: formatHour(history()!.onlineSince!) }) : null,
      lostToday() > 0 ? counted("home.lostToday", lostToday()) : null,
    ]
      .filter(Boolean)
      .join(" · ");
  const blocked = () => steam()?.stages.find((status) => status.state !== "ready") ?? null;
  return (
    <Group title={t("home.steam")}>
      <View class="flex-row items-center gap-3 px-4 py-3">
        <Icon name={online() ? "cloud" : "cloud-off"} size={20} tone={online() ? "synced" : "local"} />
        <View class="flex-1 gap-0.5">
          <Text class="text-base font-semibold text-foreground">{online() ? t("connection.online") : steamStateText()}</Text>
          <Text class="text-xs text-muted-foreground">{facts()}</Text>
        </View>
        <Button label={t("home.connection")} onPress={() => page.set("connection")} />
      </View>
      <View class="flex-row border-t border-border px-4 py-3">
        {(steam()?.stages ?? []).map((status, index) => (
          <StageCell status={status} last={index === steam()!.stages.length - 1} server={history()?.server ?? null} />
        ))}
      </View>
      {blocked() ? (
        <View class="border-t border-border px-4 py-3">
          <Remedy status={blocked()!} />
        </View>
      ) : null}
    </Group>
  );
}

function StageCell(props: { status: StageStatus; last: boolean; server: string | null }) {
  const ready = () => props.status.state === "ready";
  const fact = () => {
    if (props.status.state === "pending") return t("stageShort.pending");
    if (!ready()) return t("stageShort.blocked");
    if (props.status.stage === "debugPort") return `:${steam()?.port} · ${Math.max(1, Math.round(props.status.checkedInMs))} ms`;
    if (props.status.stage === "servers" && props.server) return props.server.split(".")[0];
    return t("stageShort.ready");
  };
  return (
    <View class={props.last ? "shrink-0" : "flex-1"} accessibilityLabel={`${t(`stageShort.${props.status.stage}`)}: ${fact()}`}>
      <View class="h-4 flex-row items-center">
        <Icon {...stageLook(props.status.state)} size={14} />
        {props.last ? null : <View class={`mx-2 h-px flex-1 ${ready() ? "bg-synced/40" : "bg-border"}`} />}
      </View>
      <Text class="pt-1.5 text-xs font-medium text-foreground">{t(`stageShort.${props.status.stage}`)}</Text>
      <Text class={`font-mono text-xs ${ready() || props.status.state === "pending" ? "text-muted-foreground" : "text-local"}`}>{fact()}</Text>
    </View>
  );
}
