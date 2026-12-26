import { Clipboard, View, signal } from "nsh";
import { revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Operations, type Operation } from "engine-bridge";
import { stop, stopping } from "../state";
import { Button } from "../ui/controls";
import { counted } from "../ui/counted";
import { operationReport } from "./OperationTimeline";

/** One sentence on how the operation went, and what it means for the user's files. */
export function outcomeText(operation: Operation): string {
  const done = operation.files.filter((file) => file.state === "done").length;
  const total = operation.files.length;
  switch (operation.state) {
    case "running":
      return t(`outcome.${operation.kind}.running`);
    case "done":
      if (operation.automatic && operation.kind === "backup") return t("outcome.backup.automatic") + (cloudNotRead(operation) ? t("outcome.cloudNotRead") : "");
      if (operation.automatic) return t("outcome.accountBackup.automatic");
      return counted(`outcome.${operation.kind}.done`, done) + (cloudNotRead(operation) ? t("outcome.cloudNotRead") : "");
    case "partial":
      return t(`outcome.${operation.kind}.partial`, { count: done, total });
    case "cancelled":
      if (operation.kind === "backup") return t("outcome.backup.cancelled");
      return done > 0 ? t(`outcome.${operation.kind}.partial`, { count: done, total }) : t("outcome.cancelled");
    case "interrupted":
      return t("outcome.interrupted");
    case "failed":
      return failureText(operation);
  }
}

// A backup made offline holds this computer's files; the cloud may have newer ones.
function cloudNotRead(operation: Operation): boolean {
  return operation.steps.some((step) => step.facts.some((fact) => fact.name === "cloud_not_read"));
}

// The step that failed tells whether anything was changed.
function failureText(operation: Operation): string {
  const failed = operation.steps.find((step) => step.state === "failed")?.kind;
  switch (failed) {
    case "check":
    case "beginBatch":
    case "verify":
      return t(`outcome.failedAt.${failed}`);
    case "backup":
      return operation.kind === "backup" || operation.kind === "accountBackup"
        ? t(`outcome.${operation.kind}.failed`)
        : t("outcome.failedAt.backup");
    default:
      return t(`outcome.${operation.kind}.failed`);
  }
}

export function OperationActions(props: { operation: Operation; onRetry?: () => Promise<void> }) {
  const retrying = signal(false);
  const canRetry = () => ["partial", "failed", "cancelled", "interrupted"].includes(props.operation.state);
  const retry = async () => {
    retrying.set(true);
    await (props.onRetry ? props.onRetry() : Operations.retry(props.operation.id));
    retrying.set(false);
  };
  return (
    <View class="flex-row gap-2">
      {props.operation.state === "running" ? (
        <Button
          busy={stopping() === props.operation.id}
          label={t(stopping() === props.operation.id ? "action.stopping" : "action.stop")}
          onPress={() => void stop(props.operation)}
        />
      ) : null}
      {canRetry() ? (
        <Button icon="refresh-cw" busy={retrying()} label={t("action.retryRest")} onPress={() => void retry()} />
      ) : null}
      {props.operation.output ? (
        <Button
          icon="folder-open"
          variant="ghost"
          label={t(props.operation.kind === "export" ? "action.showFiles" : "action.showBackup")}
          onPress={() => void revealPath(props.operation.output!)}
        />
      ) : null}
      {props.operation.state === "running" ? null : (
        <Button
          icon="copy"
          variant="ghost"
          label={t("action.copyReport")}
          onPress={async () => Clipboard.writeText(await operationReport(props.operation))}
        />
      )}
    </View>
  );
}
