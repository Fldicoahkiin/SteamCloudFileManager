import { Clipboard, Text, View } from "nsh";
import { revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Operations, type Operation } from "engine-bridge";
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
      return counted(`outcome.${operation.kind}.done`, done);
    case "partial":
      return t(`outcome.${operation.kind}.partial`, { count: done, total });
    case "cancelled":
      return done > 0 ? t(`outcome.${operation.kind}.partial`, { count: done, total }) : t(`outcome.${operation.kind}.cancelled`);
    case "interrupted":
      return t(`outcome.${operation.kind}.interrupted`);
    case "failed":
      return failureText(operation);
  }
}

// The step that failed tells whether anything was changed.
function failureText(operation: Operation): string {
  const failed = operation.steps.find((step) => step.state === "failed")?.kind;
  if (operation.kind === "backup") return t("outcome.backup.failed");
  switch (failed) {
    case "check":
    case "backup":
    case "beginBatch":
      return t(`outcome.cloudDelete.failedAt.${failed}`);
    case "verify":
      return t("outcome.cloudDelete.failedAt.verify");
    default:
      return t("outcome.cloudDelete.failed");
  }
}

export function OperationActions(props: { operation: Operation }) {
  return (
    <View class="flex-row gap-2">
      {props.operation.state === "running" ? (
        <Button label={t("action.stop")} onPress={() => void Operations.cancel(props.operation.id)} />
      ) : (
        <Button
          icon="copy"
          variant="ghost"
          label={t("action.copyReport")}
          onPress={() => void Clipboard.writeText(operationReport(props.operation))}
        />
      )}
      {props.operation.snapshot ? (
        <Button
          icon="folder-open"
          variant="ghost"
          label={t("action.showBackup")}
          onPress={() => void revealPath(props.operation.snapshot!)}
        />
      ) : null}
    </View>
  );
}

export function FailedFiles(props: { operation: Operation }) {
  const failed = () => props.operation.files.filter((file) => file.state === "failed");
  return failed().length > 0 ? (
    <View class="gap-1">
      {failed().map((file) => (
        <View>
          <Text class="select-text text-sm text-foreground">{file.cloudName}</Text>
          <Text class="select-text text-xs text-destructive">{file.error ?? ""}</Text>
        </View>
      ))}
    </View>
  ) : null;
}
