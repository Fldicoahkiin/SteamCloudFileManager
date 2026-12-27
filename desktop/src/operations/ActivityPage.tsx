import { Clipboard, List, Text, View, signal } from "nsh";
import { Collapsible, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import type { Operation } from "engine-bridge";
import { backUpAccount, games, openGame, operations } from "../state";
import { DisclosureRow } from "../ui/Disclosure";
import { Icon } from "../ui/Icon";
import { Button, Empty } from "../ui/controls";
import { formatTime } from "../ui/format";
import { grouped, item, popUp } from "../ui/popup";
import { FileProgress } from "./FileProgress";
import { OperationActions, outcomeText } from "./OperationResult";
import { OperationTimeline, operationIcons, operationReport } from "./OperationTimeline";
import { progressText, resultText } from "./progress";

/** Everything the app did for the user, the latest first. */
export function ActivityPage() {
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12 flex-row items-center border-b border-border">
        <View class="flex-1 flex-row items-center px-4">
          <Text role="header" class="flex-1 text-base font-semibold text-foreground">{t("activity.title")}</Text>
          <Button icon="archive" label={t("action.backupAccount")} disabled={!games()?.length} onPress={() => void backUpAccount()} />
        </View>
      </TitleBar>
      {operations().length === 0 ? (
        <Empty icon="activity" title={t("activity.empty")} text={t("activity.emptyText")} />
      ) : (
        <List each={operations()} keyExtractor={(operation) => String(operation.id)} estimatedItemSize={72} class="flex-1">
          {(operation) => <OperationCard operation={operation()} />}
        </List>
      )}
    </View>
  );
}

function OperationCard(props: { operation: Operation }) {
  const opened = signal<boolean | null>(null);
  const open = () => opened() ?? props.operation.id === operations()[0]?.id;
  const game = () => games()?.find((game) => game.appId === props.operation.appId);
  const menu = () =>
    grouped([
      game() ? item("file", t("action.showGame"), () => openGame(game()!)) : null,
      item("copy", t("action.copyReport"), async () => Clipboard.writeText(await operationReport(props.operation))),
    ]);
  return (
    <View class="border-b border-border p-1" onContextMenu={(event) => popUp(menu(), event.pagePosition)}>
      <Collapsible
        open={open()}
        reveal
        content={
          <View class="gap-3 pb-4 pl-10 pr-3 pt-2">
            <OperationActions operation={props.operation} />
            <OperationTimeline operation={props.operation} />
            <View class="-ml-2">
              <FileProgress operation={props.operation} />
            </View>
          </View>
        }
      >
        <DisclosureRow open={open()} onChange={(next) => opened.set(next)} class="gap-3 px-3 py-2.5">
          <Icon
            name={operationIcons[props.operation.state].name}
            tone={operationIcons[props.operation.state].tone}
            spin={props.operation.state === "running"}
          />
          <View class="flex-1 gap-0.5">
            <Text class="text-sm text-foreground">{outcomeText(props.operation)}</Text>
            <Text class="text-xs tabular-nums text-muted-foreground">
              {[props.operation.appName, formatTime(props.operation.id), progressText(props.operation, Date.now()), resultText(props.operation)].filter(Boolean).join(" · ")}
            </Text>
          </View>
        </DisclosureRow>
      </Collapsible>
    </View>
  );
}
