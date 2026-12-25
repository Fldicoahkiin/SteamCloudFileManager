import { computed, effect, signal, untracked } from "nsh";
import { AlertDialog } from "nsh/base";
import { Application, type WindowProgress } from "nsh/desktop";
import { t } from "nsh/i18n";
import { running, showWindow } from "./state";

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
  // A backup the app started by itself is made again next time.
  if (running().every((operation) => operation.automatic)) return Application.quit();
  if (asking) return;
  asking = true;
  showWindow();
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

/** Asks before quitting, and shows the window when the app is opened again. */
export function followLifetime() {
  Application.on("quitRequest", () => void quitSafely());
  Application.on("secondInstance", showWindow);
  Application.on("reopen", showWindow);
  effect(() => {
    if (quitsWhenDone() && running().length === 0) untracked(() => Application.quit());
  });
}
