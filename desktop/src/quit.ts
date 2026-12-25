import { computed, effect, signal, untracked } from "nsh";
import { AlertDialog } from "nsh/base";
import { Application, Window, type WindowProgress } from "nsh/desktop";
import { t } from "nsh/i18n";
import { running } from "./state";

/** How far the running operation is, for the taskbar button or the Dock icon. */
export const operationProgress = computed((): WindowProgress | null => {
  const [operation] = running();
  if (!operation) return null;
  const step = operation.steps.find((item) => item.state === "running" && item.total > 0);
  return step ? { value: step.done / step.total } : { state: "indeterminate" };
});

const quitsWhenDone = signal(false);
let asking = false;

/** Quits, but not in the middle of an operation without the user's word. */
export async function quitSafely() {
  if (running().length === 0) return Application.quit();
  if (asking) return;
  asking = true;
  const answer = await AlertDialog.show({
    title: t("quit.title"),
    description: t("quit.text"),
    actions: [
      { id: "cancel", label: t("action.cancel"), role: "cancel" },
      { id: "now", label: t("quit.now"), role: "destructive" },
      { id: "later", label: t("quit.later") },
    ],
  });
  asking = false;
  if (answer.action === "now") Application.quit();
  else {
    quitsWhenDone.set(answer.action === "later");
    Application.cancelQuitRequest();
  }
}

/** Asks before quitting, and shows this window when the app is started a second time. */
export function followLifetime() {
  Application.on("quitRequest", () => void quitSafely());
  Application.on("secondInstance", () => Window.get("main")?.focus());
  effect(() => {
    if (quitsWhenDone() && running().length === 0) untracked(() => Application.quit());
  });
}
