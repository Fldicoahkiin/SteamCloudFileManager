import { Scroll, Text, View, computed, createMotion, effect, signal, untracked } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Collapsible } from "nsh/base";
import { t } from "nsh/i18n";
import type { Operation } from "engine-bridge";
import { followedOperation, operations, page } from "../state";
import { DisclosureRow } from "../ui/Disclosure";
import { Icon } from "../ui/Icon";
import { Button, IconButton, ProgressBar } from "../ui/controls";
import { FileProgress } from "./FileProgress";
import { OperationActions, outcomeText } from "./OperationResult";
import { operationIcons, stepName } from "./OperationTimeline";
import { currentName, currentStep, percent, progressText } from "./progress";

const SHOWN_AFTER_SUCCESS = 6000;

/** The operation the user just started, in the corner while they go on working: a few lines, or every file. */
export function OperationToast() {
  const followed = computed(() => operations().find((item) => item.id === followedOperation()) ?? null);
  // While the panel goes away it still reads the operation it showed.
  let last: Operation | null = null;
  const operation = () => (last = followed() ?? last)!;
  const step = computed(() => (followed() ? currentStep(followed()!) : null));
  // The operation is a new object at every bit of progress; what is on screen is only made anew when these change.
  // The activity page has the same, and more.
  const isShown = computed(() => followed() !== null && page() !== "activity");
  const isRunning = computed(() => followed()?.state === "running");
  const open = signal(false);
  const hovered = signal(false);
  const close = () => {
    followedOperation.set(null);
    open.set(false);
  };
  // A success leaves by itself; anything else stays until the user has seen it.
  effect(() => {
    if (followed()?.state !== "done" || hovered() || open()) return;
    const timer = setTimeout(() => untracked(close), SHOWN_AFTER_SUCCESS);
    return () => clearTimeout(timer);
  });
  return (
    <>
      {isShown() ? (
        <Corner onHover={(over) => hovered.set(over)}>
          <Collapsible
            open={open()}
            reveal
            content={
              <View class="gap-2 px-1 pb-1.5">
                <Scroll class="max-h-[320px]">
                  <FileProgress operation={operation()} shown={open()} />
                </Scroll>
                <View class="flex-row items-center gap-2 px-1">
                  <View class="flex-1">
                    <OperationActions operation={operation()} />
                  </View>
                  <Button
                    variant="ghost"
                    label={t("activity.title")}
                    onPress={() => {
                      page.set("activity");
                      close();
                    }}
                  />
                </View>
              </View>
            }
          >
            <View class="flex-row items-center gap-1">
              <DisclosureRow open={open()} onChange={(next) => open.set(next)} class="flex-1 gap-3 py-2 pl-3 pr-2">
                <Icon {...operationIcons[operation().state]} spin={isRunning()} />
                <View class="flex-1 gap-0.5">
                  <Text role="alert" accessibilityLiveRegion="polite" class="text-sm font-medium text-foreground">
                    {outcomeText(operation())}
                  </Text>
                  <Text class="truncate text-xs text-muted-foreground">{(isRunning() && currentName(operation())) || operation().appName}</Text>
                </View>
              </DisclosureRow>
              <IconButton icon="x" label={t("action.close")} onPress={close} />
            </View>
            {isRunning() ? (
              <View class="gap-1.5 px-3 pb-2.5 pt-1">
                <ProgressBar value={step() ? percent(step()!) : 0} label={step() ? stepName(operation(), step()!) : outcomeText(operation())} />
                <Text class="min-h-4 text-xs tabular-nums text-muted-foreground">{progressText(operation(), Date.now())}</Text>
              </View>
            ) : null}
          </Collapsible>
        </Corner>
      ) : null}
    </>
  );
}

function Corner(props: { onHover: (over: boolean) => void; children: JSX.Element }) {
  const motion = createMotion({ enter: { keyframes: { opacity: [0, 1], translateY: [12, 0] }, duration: 200, easing: "easeOut" } });
  return (
    <View
      onMouseEnter={() => props.onHover(true)}
      onMouseLeave={() => props.onHover(false)}
      class="absolute bottom-4 right-4 w-[420px] rounded-xl border border-border bg-popover p-1.5 shadow-xl"
      style={motion.style}
    >
      {props.children}
    </View>
  );
}
