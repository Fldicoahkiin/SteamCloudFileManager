import { t } from "nsh/i18n";
import type { Operation, OperationFile, Step } from "engine-bridge";
import { counted } from "../ui/counted";
import { formatSize, formatSpan } from "../ui/format";

/** The step that is under way and knows how much there is to do. */
export function currentStep(operation: Operation): Step | null {
  return operation.steps.find((step) => step.state === "running" && step.total > 0) ?? null;
}

export function percent(step: Step): number {
  return (step.done / step.total) * 100;
}

export function isBackup(operation: Operation): boolean {
  return operation.kind === "backup" || operation.kind === "accountBackup";
}

const isBackingUp = (operation: Operation) => operation.steps.some((step) => step.kind === "backup" && step.state === "running");

// A file costs a request of its own, however small it is: about as long as this many bytes take.
const COST_OF_A_FILE = 200_000;
const ENOUGH_TO_TELL = 5000;
const MINUTE = 60_000;

/** How long the rest takes at the pace so far; `null` while that would be a guess. */
export function timeLeft(operation: Operation, now: number): number | null {
  const step = currentStep(operation);
  if (!step?.startedAt || !isBackingUp(operation)) return null;
  const elapsed = now - step.startedAt;
  const { size, received } = amounts(operation);
  const all = step.total * COST_OF_A_FILE + size;
  const done = step.done * COST_OF_A_FILE + received;
  if (elapsed < ENOUGH_TO_TELL || done < all / 50) return null;
  return (elapsed / done) * (all - done);
}

function amounts(operation: Operation): { size: number; received: number } {
  return {
    size: operation.files.reduce((sum, file) => sum + file.size, 0),
    received: operation.files.reduce((sum, file) => sum + file.received, 0),
  };
}

/** Files, bytes and the time left, such as `312 / 1199 files · 41.2 / 117.0 MB · about 3 min left`. */
export function progressText(operation: Operation, now: number): string {
  const step = currentStep(operation);
  if (!step) return "";
  if (step.kind === "upload") return uploadText(operation, now);
  if (!isBackingUp(operation)) return t(operation.kind === "accountBackup" ? "progress.games" : "progress.files", { done: step.done, total: step.total });
  const { size, received } = amounts(operation);
  const left = timeLeft(operation, now);
  return [
    t("progress.files", { done: step.done, total: step.total }),
    size > 0 ? t("progress.size", { done: formatSize(received), total: formatSize(size) }) : null,
    left === null ? null : left < MINUTE ? t("progress.lastMinute") : t("progress.left", { time: formatSpan(Math.ceil(left / MINUTE) * MINUTE) }),
  ]
    .filter((part) => part !== null)
    .join(" · ");
}

/** How much was sent to the cloud and how fast on average, such as `3 / 12 files · 4.1 / 20.0 MB · 1.3 MB/s`; empty while nothing was. */
export function uploadText(operation: Operation, now: number): string {
  const step = operation.steps.find((item) => item.kind === "upload");
  if (!step?.startedAt || step.total === 0) return "";
  const { size, received } = amounts(operation);
  const elapsed = (step.finishedAt ?? now) - step.startedAt;
  return [
    t("progress.files", { done: step.done, total: step.total }),
    size > 0 ? t("progress.size", { done: formatSize(received), total: formatSize(size) }) : null,
    received > 0 && elapsed > 0 ? t("progress.speed", { size: formatSize(Math.round((received / elapsed) * 1000)) }) : null,
  ]
    .filter((part) => part !== null)
    .join(" · ");
}

/** What a finished backup holds and how long it took, such as `1202 files · 1.2 GB · 37 s`. */
export function resultText(operation: Operation): string {
  if (operation.finishedAt != null && uploadText(operation, operation.finishedAt)) return uploadText(operation, operation.finishedAt);
  if (!isBackup(operation) || operation.finishedAt == null) return "";
  const files = operation.kind === "accountBackup" ? operation.files.reduce((sum, game) => sum + game.parts, 0) : operation.files.length;
  return [
    operation.state === "done" && files > 0 ? counted("files.checked", files, { size: formatSize(amounts(operation).size) }) : null,
    formatSpan(operation.finishedAt - operation.id),
  ]
    .filter((part) => part !== null)
    .join(" · ");
}

/** What the operation is busy with: a file, after its game while every game is backed up. */
export function currentName(operation: Operation): string {
  const file = operation.files.find((item) => item.state === "running");
  if (!file?.appName) return file ? endOf(file.cloudName) : "";
  return file.currentPart ? `${file.appName} · ${endOf(file.currentPart)}` : file.appName;
}

// Saves are often told apart by their folder: `ManualSave-3/sav.dat`.
function endOf(cloudName: string): string {
  return cloudName.split(/[\\/]|%/).filter(Boolean).slice(-2).join("/");
}

/** Where a file or a game stands, in a few words. */
export function fileText(operation: Operation, file: OperationFile): string {
  const isGame = file.appName != null;
  switch (file.state) {
    case "pending":
      if (operation.state !== "running") return t("fileState.left");
      return isGame && file.parts > 0 ? counted("files.checked", file.parts, { size: formatSize(file.size) }) : t("fileState.waiting");
    case "running":
      if (isGame) return isBackingUp(operation) ? t("progress.files", { done: file.partsEnded, total: file.parts }) : t("fileState.listing");
      if (file.received > 0) return t("progress.size", { done: formatSize(file.received), total: formatSize(file.size) });
      return t("fileState.running");
    case "failed":
      return t("fileState.failed");
    case "done":
      if (isGame) return file.parts > 0 ? counted("files.checked", file.parts, { size: formatSize(file.size) }) : t("fileState.empty");
      return [file.origin ? t(`origin.${file.origin}`) : null, file.bothSides ? t("origin.bothSides") : null, formatSize(file.size)]
        .filter((part) => part !== null)
        .join(" · ");
  }
}
