import { Scroll, Text, View, computed, resource, signal } from "nsh";
import { Collapsible, Dialog } from "nsh/base";
import { t } from "nsh/i18n";
import { Operations, Settings, type CloudFile, type Game } from "engine-bridge";
import { dialog, gameTitle, operations } from "../state";
import { Disclosure } from "../ui/Disclosure";
import { Icon, type IconName } from "../ui/Icon";
import { Button } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatSize } from "../ui/format";
import { FailedFiles, OperationActions, outcomeText } from "./OperationResult";
import { OperationTimeline } from "./OperationTimeline";

const requests = [
  "Cloud.EnumerateUserFiles#1",
  "HTTPS GET + SHA-1",
  "Cloud.BeginAppUploadBatch#1",
  "Cloud.ClientDeleteFile#1",
  "Cloud.CompleteAppUploadBatchBlocking#1",
  "Cloud.EnumerateUserFiles#1",
];

/** Deleting from Steam Cloud, from the preview to the result, in one place. */
export function DeleteDialog(props: { game: Game; files: CloudFile[] }) {
  const id = signal<number | null>(null);
  const startError = signal<string | null>(null);
  const operation = computed(() => operations().find((item) => item.id === id()) ?? null);
  const close = () => dialog.set(null);
  const start = async () => {
    startError.set(null);
    try {
      id.set(
        await Operations.deleteFromCloud(
          props.game.appId,
          gameTitle(props.game),
          props.files.map((file) => ({
            cloudName: file.cloudName,
            sha1: file.cloud!.sha1!,
            time: file.cloud!.time ?? 0,
            size: file.cloud!.size,
          })),
        ),
      );
    } catch (error) {
      startError.set(String(error));
    }
  };
  return (
    <Dialog
      open
      animation="fade"
      role="alertdialog"
      accessibilityLabel={counted("delete.title", props.files.length)}
      closeOnBackdropPress={false}
      onOpenChange={close}
      backdropClass="bg-backdrop"
      class="m-auto w-[560px] rounded-xl border border-border bg-popover shadow-xl"
    >
      <View class="gap-1 px-5 pt-5">
        <View class="flex-row items-center gap-2">
          <Text role="header" class="flex-1 text-base font-semibold text-foreground">
            {counted("delete.title", props.files.length)}
          </Text>
          <View class="flex-row items-center gap-1 rounded-md bg-muted px-2 py-0.5">
            <Icon name="flask-conical" size={12} tone="muted-foreground" />
            <Text class="text-xs text-muted-foreground">{t("experimental")}</Text>
          </View>
        </View>
        <Text class="text-sm text-muted-foreground">
          {`${gameTitle(props.game)} · App ${props.game.appId}`}
        </Text>
      </View>
      {operation() ? (
        <View class="gap-4 px-5 py-4">
          <Text class="text-sm text-foreground">{outcomeText(operation()!)}</Text>
          <Scroll class="max-h-[400px]">
            <OperationTimeline operation={operation()!} />
            <FailedFiles operation={operation()!} />
          </Scroll>
          <View class="flex-row items-center justify-between">
            <OperationActions operation={operation()!} />
            <Button
              variant={operation()!.state === "running" ? "secondary" : "primary"}
              label={t(operation()!.state === "running" ? "action.background" : "action.done")}
              onPress={close}
            />
          </View>
        </View>
      ) : (
        <Preview files={props.files} error={startError()} onCancel={close} onConfirm={start} />
      )}
    </Dialog>
  );
}

function Preview(props: { files: CloudFile[]; error: string | null; onCancel: () => void; onConfirm: () => Promise<void> }) {
  const folders = resource(() => Settings.folders());
  const showsRequests = signal(false);
  const busy = signal(false);
  const size = () => formatSize(props.files.reduce((sum, file) => sum + (file.cloud?.size ?? 0), 0));
  return (
    <View class="gap-4 px-5 py-4">
      <View class="gap-3">
        <Effect icon="cloud" title={t("side.cloud")} text={counted("delete.cloudEffect", props.files.length, { size: size() })} />
        <Effect icon="hard-drive" title={t("side.local")} text={t("delete.localEffect")} />
        <Effect icon="archive" title={t("side.backup")} text={t("delete.backupEffect", { path: folders()?.backups ?? "…" })} />
      </View>
      <Scroll class="max-h-40 rounded-(--radius) border border-border">
        <View class="gap-1 px-3 py-2">
          {props.files.map((file) => (
            <View class="flex-row gap-3">
              <Text class="flex-1 select-text truncate font-mono text-xs text-foreground">{file.cloudName}</Text>
              <Text class="text-xs text-muted-foreground">{formatSize(file.cloud?.size ?? 0)}</Text>
            </View>
          ))}
        </View>
      </Scroll>
      <Collapsible
        open={showsRequests()}
        reveal
        content={
          <View class="mt-2 gap-1 rounded-(--radius) bg-muted px-3 py-2">
            {requests.map((request, index) => (
              <Text class="select-text font-mono text-xs text-foreground">{`${index + 1}. ${request}`}</Text>
            ))}
            <Text class="mt-1 text-xs text-muted-foreground">{t("delete.howText")}</Text>
          </View>
        }
      >
        <Disclosure open={showsRequests()} onChange={(open) => showsRequests.set(open)} label={t("delete.how")} />
      </Collapsible>
      <Text class="text-xs text-muted-foreground">{t("delete.verified")}</Text>
      {props.error ? <Text class="select-text text-sm text-destructive">{props.error}</Text> : null}
      <View class="flex-row justify-end gap-2">
        <Button label={t("action.cancel")} onPress={props.onCancel} />
        <Button
          variant="danger"
          icon="trash-2"
          busy={busy()}
          label={t("delete.confirm")}
          onPress={async () => {
            busy.set(true);
            await props.onConfirm();
            busy.set(false);
          }}
        />
      </View>
    </View>
  );
}

function Effect(props: { icon: IconName; title: string; text: string }) {
  return (
    <View class="flex-row gap-3">
      <View class="h-5 justify-center">
        <Icon name={props.icon} tone="muted-foreground" />
      </View>
      <Text class="w-12 text-sm font-medium text-foreground">{props.title}</Text>
      <Text class="flex-1 select-text text-sm text-foreground">{props.text}</Text>
    </View>
  );
}
