import { Text, View, computed, resource, signal } from "nsh";
import { Collapsible } from "nsh/base";
import { t } from "nsh/i18n";
import { Operations, type Call, type Operation, type OperationFile, type OperationState, type Step, type StepState } from "engine-bridge";
import { trashName } from "../ui/platform";
import { Icon, type IconName, type Tone } from "../ui/Icon";
import { Disclosure } from "../ui/Disclosure";
import { Rows } from "../ui/Rows";
import { ProgressBar } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatClock, formatDuration } from "../ui/format";
import { percent } from "./progress";

const stepIcons: Record<StepState, { name: IconName; tone: Tone }> = {
  pending: { name: "circle-dashed", tone: "muted-foreground" },
  running: { name: "loader-circle", tone: "foreground" },
  done: { name: "circle-check", tone: "synced" },
  failed: { name: "circle-x", tone: "destructive" },
  skipped: { name: "circle-slash", tone: "muted-foreground" },
};

export const operationIcons: Record<OperationState, { name: IconName; tone: Tone }> = {
  running: { name: "loader-circle", tone: "foreground" },
  done: { name: "circle-check", tone: "synced" },
  partial: { name: "triangle-alert", tone: "local" },
  failed: { name: "circle-x", tone: "destructive" },
  cancelled: { name: "circle-slash", tone: "muted-foreground" },
  interrupted: { name: "triangle-alert", tone: "local" },
};

/** Each step of an operation, with the requests behind it one level down. */
export function OperationTimeline(props: { operation: Operation }) {
  return (
    <View>
      <Rows each={props.operation.steps}>
        {(step, index) => (
          <StepRow
            operation={props.operation}
            skippedText={t(props.operation.state === "done" ? "step.notNeeded" : "step.notDone")}
            step={step()}
            last={index === props.operation.steps.length - 1}
          />
        )}
      </Rows>
    </View>
  );
}

export function stepName(operation: Operation, step: Step): string {
  if (step.kind === "check" && operation.kind === "accountBackup") return t("step.list");
  return t(`step.${step.kind}`, { bin: trashName() });
}

function StepRow(props: { operation: Operation; step: Step; skippedText: string; last: boolean }) {
  const open = signal(false);
  const hasDetails = computed(() => props.step.calls > 0 || props.step.facts.length > 0);
  const isRunning = computed(() => props.step.state === "running" && props.step.total > 0);
  const elapsed = () =>
    props.step.startedAt != null && props.step.finishedAt != null
      ? formatDuration(props.step.finishedAt - props.step.startedAt)
      : props.step.state === "skipped"
        ? props.skippedText
        : "";
  return (
    <View class="flex-row gap-3">
      <View class="items-center">
        <View class="h-6 justify-center">
          <Icon
            name={stepIcons[props.step.state].name}
            tone={stepIcons[props.step.state].tone}
            spin={props.step.state === "running"}
          />
        </View>
        {props.last ? null : <View class="w-px flex-1 bg-border" />}
      </View>
      <View class="flex-1 pb-4">
        <Collapsible
          open={open()}
          reveal
          content={<StepDetails operation={props.operation} step={props.step} wanted={open()} />}
        >
          <View class="min-h-6 flex-row items-center gap-2">
            <Text class={`flex-1 text-sm ${props.step.state === "pending" || props.step.state === "skipped" ? "text-muted-foreground" : "text-foreground"}`}>
              {stepName(props.operation, props.step)}
            </Text>
            {props.step.total > 0 ? (
              <Text class="text-xs tabular-nums text-muted-foreground">{`${props.step.done} / ${props.step.total}`}</Text>
            ) : null}
            <Text class="min-w-16 text-right font-mono text-xs text-muted-foreground">{elapsed()}</Text>
          </View>
          {isRunning() ? (
            <ProgressBar value={percent(props.step)} label={stepName(props.operation, props.step)} class="mt-1" />
          ) : null}
          {props.step.error ? (
            <Text class="mt-1 select-text text-xs text-destructive">{props.step.error}</Text>
          ) : null}
          {hasDetails() ? (
            <Disclosure
              open={open()}
              onChange={(next) => open.set(next)}
              label={props.step.calls > 0 ? counted("step.requests", props.step.calls) : t("action.details")}
            />
          ) : null}
        </Collapsible>
      </View>
    </View>
  );
}

function StepDetails(props: { operation: Operation; step: Step; wanted: boolean }) {
  const calls = resource(
    () => props.wanted && `${props.operation.id} ${props.step.kind} ${props.step.calls}`,
    () => Operations.calls(props.operation.id, props.step.kind),
  );
  // A backup of every game sends more than a thousand; the latest are enough to look at, and the report has them all.
  const shown = () => (calls() ?? []).slice(-CALLS_SHOWN);
  return (
    <View class="mt-2 gap-1 rounded-(--radius) bg-muted px-3 py-2">
      {props.step.facts.map((fact) => (
        <Text class="select-text font-mono text-xs text-foreground">{`${fact.name} = ${fact.value}`}</Text>
      ))}
      {shown().length < props.step.calls && calls() ? <Text class="text-xs text-muted-foreground">{t("step.latestRequests", { count: shown().length })}</Text> : null}
      {shown().map((call) => (
        <CallRow call={call} />
      ))}
    </View>
  );
}

const CALLS_SHOWN = 50;

function CallRow(props: { call: Call }) {
  return (
    <View>
      <View class="flex-row gap-3">
        <Text class="font-mono text-xs text-muted-foreground">{formatClock(props.call.startedAt)}</Text>
        <Text class="flex-1 select-text truncate font-mono text-xs text-foreground">{props.call.method}</Text>
        <Text class={`font-mono text-xs ${props.call.error ? "text-destructive" : "text-synced"}`}>
          {props.call.error ? t("call.failed") : "OK"}
        </Text>
        <Text class="w-14 text-right font-mono text-xs text-muted-foreground">{formatDuration(props.call.elapsedMs)}</Text>
      </View>
      {props.call.error ? <Text class="select-text text-xs text-destructive">{props.call.error}</Text> : null}
    </View>
  );
}

function fileLine(mark: string, file: OperationFile): string {
  return `${mark} ${file.state}: ${file.cloudName}${file.origin ? ` (${file.origin})` : ""}${file.error ? ` · ${file.error}` : ""}`;
}

/** The whole record as text, for a bug report. */
export async function operationReport(operation: Operation): Promise<string> {
  const lines = [
    `${operation.kind} · App ${operation.appId} · ${operation.state} · ${new Date(operation.id).toISOString()}`,
  ];
  for (const step of operation.steps) {
    const elapsed = step.startedAt != null && step.finishedAt != null ? ` ${step.finishedAt - step.startedAt}ms` : "";
    lines.push(`- ${step.kind}: ${step.state}${elapsed}${step.error ? ` · ${step.error}` : ""}`);
    for (const fact of step.facts) lines.push(`    ${fact.name} = ${fact.value}`);
    for (const call of step.calls > 0 ? await Operations.calls(operation.id, step.kind) : []) {
      lines.push(`    ${formatClock(call.startedAt)} ${call.method} ${call.error ?? "OK"} ${call.elapsedMs}ms`);
    }
  }
  for (const file of operation.files) {
    lines.push(fileLine("*", file));
    // Of a game that went well, the files say nothing new.
    if (file.state !== "failed" || file.parts === 0) continue;
    for (const part of await Operations.parts(operation.id, file.cloudName)) lines.push(fileLine("  -", part));
  }
  return lines.join("\n");
}
