import { Text, View, computed, effect, signal, untracked } from "nsh";
import { Progress } from "nsh/base";
import { t } from "nsh/i18n";
import { followedOperation, operations, page } from "../state";
import { Icon } from "../ui/Icon";
import { trashName } from "../ui/platform";
import { Button, IconButton } from "../ui/controls";
import { outcomeText } from "./OperationResult";
import { operationIcons } from "./OperationTimeline";

const SHOWN_AFTER_SUCCESS = 6000;

/** The operation the user just started, in the corner while they go on working. */
export function OperationToast() {
  const operation = computed(() => operations().find((item) => item.id === followedOperation()) ?? null);
  const progress = computed(() => operation()?.steps.find((step) => step.state === "running" && step.total > 0) ?? null);
  const hovered = signal(false);
  const close = () => followedOperation.set(null);
  // A success leaves by itself; anything else stays until the user has seen it.
  effect(() => {
    if (operation()?.state !== "done" || hovered()) return;
    const timer = setTimeout(() => untracked(close), SHOWN_AFTER_SUCCESS);
    return () => clearTimeout(timer);
  });
  return (
    <>
      {operation() ? (
        <View
          role="alert"
          accessibilityLiveRegion="polite"
          onMouseEnter={() => hovered.set(true)}
          onMouseLeave={() => hovered.set(false)}
          class="absolute bottom-4 right-4 w-[360px] gap-2 rounded-xl border border-border bg-popover p-3 shadow-xl"
        >
          <View class="flex-row items-center gap-2.5">
            <Icon {...operationIcons[operation()!.state]} spin={operation()!.state === "running"} />
            <View class="flex-1">
              <Text class="text-sm text-foreground">{outcomeText(operation()!)}</Text>
              {operation()!.appName ? <Text class="truncate text-xs text-muted-foreground">{operation()!.appName}</Text> : null}
            </View>
            <Button
              variant="ghost"
              label={t("action.details")}
              onPress={() => {
                page.set("activity");
                close();
              }}
            />
            <IconButton icon="x" label={t("action.close")} onPress={close} />
          </View>
          {progress() ? (
            <Progress
              value={(progress()!.done / progress()!.total) * 100}
              accessibilityLabel={t(`step.${progress()!.kind}`, { bin: trashName() })}
              trackClass="h-1 overflow-hidden rounded-full bg-muted"
              indicatorClass="h-1 rounded-full bg-primary transition-all"
            />
          ) : null}
        </View>
      ) : null}
    </>
  );
}
