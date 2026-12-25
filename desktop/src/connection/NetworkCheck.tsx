import { Text, View, signal } from "nsh";
import { t } from "nsh/i18n";
import { Support, type Probe } from "engine-bridge";
import { Button } from "../ui/controls";
import { formatDuration } from "../ui/format";

/** Asks the servers of Steam Cloud for an answer; `probes` holds what came back. */
export function useNetworkCheck() {
  const probes = signal<Probe[] | null>(null);
  const busy = signal(false);
  const run = async () => {
    busy.set(true);
    probes.set(await Support.probe());
    busy.set(false);
  };
  return { probes, busy, run };
}

type NetworkCheck = ReturnType<typeof useNetworkCheck>;

export function NetworkCheckButton(props: { check: NetworkCheck; primary?: boolean }) {
  return (
    <Button
      variant={props.primary ? "primary" : "secondary"}
      busy={props.check.busy()}
      label={t("health.probe")}
      onPress={() => void props.check.run()}
    />
  );
}

function verdict(probes: Probe[]): string {
  const failed = probes.filter((probe) => probe.error).length;
  if (failed === probes.length) return t("health.unreachable");
  return t(failed > 0 ? "health.partly" : "health.reachable");
}

/** Whether Steam Cloud can be reached, and how each server answered. */
export function NetworkCheckResult(props: { check: NetworkCheck }) {
  const probes = props.check.probes;
  return (
    <>
      {probes() ? (
        <View class="gap-1 rounded-(--radius) bg-muted px-3 py-2">
          <Text class="pb-1 text-xs text-foreground">{verdict(probes()!)}</Text>
          {probes()!.map((probe) => (
            <View class="flex-row gap-3">
              <Text class="flex-1 select-text truncate font-mono text-xs text-foreground">{probe.host}</Text>
              <Text class={`font-mono text-xs ${probe.error ? "text-destructive" : "text-muted-foreground"}`}>
                {probe.error ?? formatDuration(probe.elapsedMs)}
              </Text>
            </View>
          ))}
        </View>
      ) : null}
    </>
  );
}
