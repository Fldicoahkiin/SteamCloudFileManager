import { List, Text, View, computed, resource, signal } from "nsh";
import { Button as BaseButton, Dialog } from "nsh/base";
import { t } from "nsh/i18n";
import { History, type Game } from "engine-bridge";
import { syncText, troubled } from "../history/SyncHistory";
import { CloudChangesSwitch, Row } from "../settings/SettingsDialog";
import { backUpAccount, dialog, gameTitle, games, openGame, preferences, task as openTask, type Task } from "../state";
import { Button, Empty, IconButton, Loading, SearchField } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatTime } from "../ui/format";
import { taskOf } from "./tasks";

/** Asks which game a task is about, and for the setting it needs. */
export function TaskDialog(props: { task: Task }) {
  const close = () => dialog.set(null);
  const task = () => taskOf(props.task);
  const query = signal("");
  const states = resource(() => History.overview((games() ?? []).map((game) => game.appId)));
  const byId = computed(() => new Map((states() ?? []).map((state) => [state.appId, state])));
  const suited = computed(() => {
    const all = games() ?? [];
    if (props.task === "restore") return all.filter((game) => byId().get(game.appId)?.lastBackup != null);
    if (props.task !== "sync") return all;
    const ailing = (game: Game) => troubled(byId().get(game.appId)?.lastSync);
    return [...all.filter(ailing), ...all.filter((game) => !ailing(game))];
  });
  /** What helps to pick the game for this task. */
  const note = (game: Game) => {
    const state = byId().get(game.appId);
    if (props.task === "restore") return formatTime(state?.lastBackup);
    if (props.task !== "sync") return counted("game.count", game.fileCount);
    if (!state?.lastSync) return t("task.noSync");
    return troubled(state.lastSync) ? syncText(state.lastSync) : formatTime(state.lastSync.time);
  };
  const visible = computed(() => {
    const words = query().trim().toLowerCase();
    return suited().filter((game) => gameTitle(game).toLowerCase().includes(words) || String(game.appId).includes(words));
  });
  const blocked = () => task().changesCloud && !preferences().cloudChanges;
  const pick = (game: Game) => {
    // Closing the dialog takes its props away.
    const chosen = task();
    close();
    openGame(game, chosen.section);
    openTask.set(chosen.id);
  };
  return (
    <Dialog
      open
      animation="fade"
      accessibilityLabel={t(`task.${props.task}`)}
      onOpenChange={close}
      backdropClass="bg-backdrop"
      class="m-auto w-[540px] gap-4 rounded-xl border border-border bg-popover p-5 shadow-xl"
    >
      <View class="flex-row items-start">
        <View class="flex-1 gap-1">
          <Text role="header" class="text-base font-semibold text-foreground">{t(`task.${props.task}`)}</Text>
          <Text class="text-sm text-muted-foreground">{t(`task.${props.task}.text`)}</Text>
        </View>
        <IconButton icon="x" label={t("action.close")} onPress={close} />
      </View>
      {blocked() ? (
        <View class="rounded-(--radius) bg-muted p-3">
          <Row title={t("settings.cloudChanges")} text={t("task.needsSwitch")}>
            <CloudChangesSwitch />
          </Row>
        </View>
      ) : !states() && props.task === "restore" ? (
        <Loading text={t("backups.loading")} />
      ) : suited().length === 0 ? (
        <View class="h-56">
          <Empty icon="archive" title={t("backups.empty")} text={t("home.backupText")}>
            <Button
              icon="archive"
              variant="primary"
              label={t("action.backupAccount")}
              onPress={() => {
                close();
                void backUpAccount();
              }}
            />
          </Empty>
        </View>
      ) : (
        <>
          <SearchField value={query()} onChange={(value) => query.set(value)} placeholder={t("task.pickGame")} />
          <List each={visible()} keyExtractor={(game) => String(game.appId)} estimatedItemSize={44} class="h-72">
            {(game) => (
              <BaseButton
                onPress={() => pick(game())}
                class="h-11 flex-row items-center gap-3 rounded-(--radius) px-3 transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
              >
                <Text class="flex-1 truncate text-sm text-foreground">{gameTitle(game())}</Text>
                <Text class="text-xs text-muted-foreground">
                  {note(game())}
                </Text>
              </BaseButton>
            )}
          </List>
        </>
      )}
    </Dialog>
  );
}
