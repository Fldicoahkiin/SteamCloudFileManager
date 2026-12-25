import { Text, View } from "nsh";
import { Command, Dialog, type CommandItem } from "nsh/base";
import { t } from "nsh/i18n";
import { backUp, backUpAccount, dialog, gameTitle, games, openGame, pickAndUpload, preferences, saveCopies, saveReport, selectedGame, page } from "./state";
import { Icon } from "./ui/Icon";

export function CommandPalette() {
  const close = () => dialog.set(null);
  const group = t("commands.actions");
  const items = (): CommandItem[] => [
    ...(selectedGame()
      ? [
          { id: "backup", label: t("commands.backup", { name: gameTitle(selectedGame()!) }), group },
          { id: "locations", label: t("commands.locations", { name: gameTitle(selectedGame()!) }), group },
          { id: "saveCopies", label: t("commands.saveCopies", { name: gameTitle(selectedGame()!) }), group },
          ...(preferences().cloudChanges
            ? [{ id: "upload", label: t("commands.upload", { name: gameTitle(selectedGame()!) }), group }]
            : []),
        ]
      : []),
    { id: "backupAccount", label: t("action.backupAccount"), group },
    { id: "report", label: t("settings.report"), group },
    { id: "activity", label: t("activity.title"), group: t("commands.actions") },
    { id: "setup", label: t("setup.title"), group: t("commands.actions") },
    { id: "settings", label: t("settings.title"), group: t("commands.actions"), shortcut: "mod+," },
    ...(games() ?? []).map((game) => ({
      id: `game:${game.appId}`,
      label: gameTitle(game),
      keywords: [String(game.appId)],
      group: t("commands.games"),
    })),
  ];
  const run = (id: string) => {
    close();
    const game = games()?.find((item) => `game:${item.appId}` === id);
    if (game) openGame(game);
    else if (id === "backup") void backUp(selectedGame()!);
    else if (id === "locations") dialog.set({ kind: "locations", game: selectedGame()! });
    else if (id === "saveCopies") void saveCopies(selectedGame()!);
    else if (id === "upload") void pickAndUpload(selectedGame()!);
    else if (id === "backupAccount") void backUpAccount();
    else if (id === "report") void saveReport();
    else if (id === "activity") page.set("activity");
    else if (id === "setup") page.set("connection");
    else if (id === "settings") dialog.set({ kind: "settings" });
  };
  return (
    <Dialog
      open
      animation="fade"
      accessibilityLabel={t("commands.title")}
      onOpenChange={close}
      backdropClass="bg-backdrop"
      class="mx-auto mt-24 w-[560px]"
    >
      <Command
        items={items()}
        autoFocus
        placeholder={t("commands.placeholder")}
        accessibilityLabel={t("commands.title")}
        searchAccessibilityLabel={t("commands.placeholder")}
        onSelect={({ id }) => run(id)}
        onCancel={close}
        class="overflow-hidden rounded-xl border border-border bg-popover shadow-xl"
        searchPrefix={<Icon name="search" tone="muted-foreground" />}
        searchBarClass="flex-row items-center gap-2 border-b border-border px-4"
        searchClass="h-12 flex-1 text-base text-foreground placeholder:text-muted-foreground"
        listClass="max-h-96 p-1.5"
        groupClass="px-2 py-1.5 text-xs font-medium text-muted-foreground"
        itemClass="h-9 flex-row items-center rounded-(--radius) px-2 focus:bg-accent"
        empty={<Text class="py-8 text-center text-sm text-muted-foreground">{t("commands.empty")}</Text>}
        renderItem={(entry) => (
          <View class="flex-1 flex-row items-center gap-2">
            <Text class="flex-1 truncate text-sm text-foreground">{entry.label}</Text>
            <Text class="text-xs text-muted-foreground">{entry.shortcutLabel ?? ""}</Text>
          </View>
        )}
      />
    </Dialog>
  );
}
