import { Text, View, signal } from "nsh";
import { Collapsible, Progress } from "nsh/base";
import { t } from "nsh/i18n";
import type { Call, Operation, OperationState, Step, StepState } from "engine-bridge";
import { trashName } from "../ui/platform";
import { Icon, type IconName, type Tone } from "../ui/Icon";
import { Disclosure } from "../ui/Disclosure";
import { counted } from "../ui/counted";
import { formatClock, formatDuration } from "../ui/format";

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
      {props.operation.steps.map((step, index) => (
        <StepRow
          skippedText={t(props.operation.state === "done" ? "step.notNeeded" : "step.notDone")}
          step={step}
          last={index === props.operation.steps.length - 1}
        />
      ))}
    </View>
  );
}

function StepRow(props: { step: Step; skippedText: string; last: boolean }) {
  const open = signal(false);
  const hasDetails = () => props.step.calls.length > 0 || props.step.facts.length > 0;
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
          content={<StepDetails step={props.step} />}
        >
          <View class="min-h-6 flex-row items-center gap-2">
            <Text class={`flex-1 text-sm ${props.step.state === "pending" || props.step.state === "skipped" ? "text-muted-foreground" : "text-foreground"}`}>
              {t(`step.${props.step.kind}`, { bin: trashName() })}
            </Text>
            {props.step.total > 0 ? (
              <Text class="text-xs text-muted-foreground">{`${props.step.done} / ${props.step.total}`}</Text>
            ) : null}
            <Text class="min-w-16 text-right font-mono text-xs text-muted-foreground">{elapsed()}</Text>
          </View>
          {props.step.state === "running" && props.step.total > 0 ? (
            <Progress
              value={(props.step.done / props.step.total) * 100}
              accessibilityLabel={t(`step.${props.step.kind}`, { bin: trashName() })}
              class="mt-1"
              trackClass="h-1 overflow-hidden rounded-full bg-muted"
              indicatorClass="h-1 rounded-full bg-primary transition-all"
            />
          ) : null}
          {props.step.error ? (
            <Text class="mt-1 select-text text-xs text-destructive">{props.step.error}</Text>
          ) : null}
          {hasDetails() ? (
            <Disclosure
              open={open()}
              onChange={(next) => open.set(next)}
              label={props.step.calls.length > 0 ? counted("step.requests", props.step.calls.length) : t("action.details")}
            />
          ) : null}
        </Collapsible>
      </View>
    </View>
  );
}

function StepDetails(props: { step: Step }) {
  return (
    <View class="mt-2 gap-1 rounded-(--radius) bg-muted px-3 py-2">
      {props.step.facts.map((fact) => (
        <Text class="select-text font-mono text-xs text-foreground">{`${fact.name} = ${fact.value}`}</Text>
      ))}
      {props.step.calls.map((call) => (
        <CallRow call={call} />
      ))}
    </View>
  );
}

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

/** The whole record as text, for a bug report. */
export function operationReport(operation: Operation): string {
  const lines = [
    `${operation.kind} · App ${operation.appId} · ${operation.state} · ${new Date(operation.id).toISOString()}`,
  ];
  for (const step of operation.steps) {
    const elapsed = step.startedAt != null && step.finishedAt != null ? ` ${step.finishedAt - step.startedAt}ms` : "";
    lines.push(`- ${step.kind}: ${step.state}${elapsed}${step.error ? ` · ${step.error}` : ""}`);
    for (const fact of step.facts) lines.push(`    ${fact.name} = ${fact.value}`);
    for (const call of step.calls) {
      lines.push(`    ${formatClock(call.startedAt)} ${call.method} ${call.error ?? "OK"} ${call.elapsedMs}ms`);
    }
  }
  for (const file of operation.files) {
    lines.push(`* ${file.state}: ${file.cloudName}${file.error ? ` · ${file.error}` : ""}`);
  }
  return lines.join("\n");
}
