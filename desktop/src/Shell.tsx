import { View, keymap, signal } from "nsh";
import { ResizablePanel, ResizablePanelGroup, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { CommandPalette } from "./CommandPalette";
import { GameView } from "./library/GameView";
import { Sidebar } from "./library/Sidebar";
import { ActivityPage } from "./operations/ActivityPage";
import { DeleteDialog } from "./operations/DeleteDialog";
import { SettingsDialog } from "./settings/SettingsDialog";
import { SetupDialog } from "./settings/SetupDialog";
import { dialog, selectedGame, showsActivity, start } from "./state";
import { Empty } from "./ui/controls";

export function Shell() {
  const sidebarWidth = signal(272);
  setTimeout(start, 0);
  keymap.bind({
    "mod+k": () => dialog.set({ kind: "commands" }),
    "mod+,": () => dialog.set({ kind: "settings" }),
  });
  return (
    <View class="flex-1">
      <ResizablePanelGroup class="flex-1" handleClass="bg-border hover:bg-ring" handleAccessibilityLabel={t("sidebar.resize")}>
        <ResizablePanel fixed size={sidebarWidth()} minSize={220} maxSize={420} onResize={({ size }) => sidebarWidth.set(size)}>
          <Sidebar />
        </ResizablePanel>
        <ResizablePanel minSize={480}>
          {showsActivity() ? (
            <ActivityPage />
          ) : selectedGame() ? (
            <GameView game={selectedGame()!} />
          ) : (
            <View class="flex-1 bg-background">
              <TitleBar class="h-12" />
              <Empty icon="cloud" title={t("games.select")} text={t("games.selectText", { key: keymap.label("mod+k") })} />
            </View>
          )}
        </ResizablePanel>
      </ResizablePanelGroup>
      <OpenDialog />
    </View>
  );
}

function OpenDialog() {
  const deletion = () => {
    const current = dialog();
    return current?.kind === "delete" ? current : null;
  };
  return (
    <>
      {dialog()?.kind === "commands" ? <CommandPalette /> : null}
      {dialog()?.kind === "settings" ? <SettingsDialog /> : null}
      {dialog()?.kind === "setup" ? <SetupDialog /> : null}
      {deletion() ? <DeleteDialog game={deletion()!.game} files={deletion()!.files} /> : null}
    </>
  );
}
