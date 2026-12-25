import { View, keymap, signal } from "nsh";
import { ResizablePanel, ResizablePanelGroup } from "nsh/base";
import { t } from "nsh/i18n";
import { CommandPalette } from "./CommandPalette";
import { ConnectionPage } from "./connection/ConnectionPage";
import { HomePage } from "./home/HomePage";
import { TaskDialog } from "./home/TaskDialog";
import { GameView } from "./library/GameView";
import { LocationsDialog } from "./library/LocationsDialog";
import { Sidebar } from "./library/Sidebar";
import { ActivityPage } from "./operations/ActivityPage";
import { ChangeDialog } from "./operations/ChangeDialog";
import { OperationToast } from "./operations/OperationToast";
import { RulesPage } from "./rules/RulesPage";
import { SettingsDialog } from "./settings/SettingsDialog";
import { SetupDialog } from "./settings/SetupDialog";
import { WelcomeDialog } from "./settings/WelcomeDialog";
import { dialog, preferences, savePreferences, selectedGame, page, type Dialog } from "./state";

const SIDEBAR_WIDTH = 272;
const SAVE_DELAY = 500;

export function Shell() {
  // While the user drags; the saved width otherwise.
  const dragged = signal<number | null>(null);
  let saving: ReturnType<typeof setTimeout> | undefined;
  const resize = (size: number) => {
    dragged.set(size);
    clearTimeout(saving);
    saving = setTimeout(() => void savePreferences({ sidebarWidth: size }), SAVE_DELAY);
  };
  keymap.bind({
    "mod+k": () => dialog.set({ kind: "commands" }),
    "mod+,": () => dialog.set({ kind: "settings" }),
  });
  return (
    <View class="flex-1">
      <ResizablePanelGroup class="flex-1" handleClass="bg-border hover:bg-ring" handleAccessibilityLabel={t("sidebar.resize")}>
        <ResizablePanel
          fixed
          size={dragged() ?? preferences().sidebarWidth ?? SIDEBAR_WIDTH}
          minSize={220}
          maxSize={420}
          onResize={({ size }) => resize(size)}
        >
          <Sidebar />
        </ResizablePanel>
        <ResizablePanel minSize={480}>
          {page() === "activity" ? (
            <ActivityPage />
          ) : page() === "connection" ? (
            <ConnectionPage />
          ) : page() === "rules" && selectedGame() ? (
            <RulesPage game={selectedGame()!} />
          ) : selectedGame() ? (
            <GameView game={selectedGame()!} />
          ) : (
            <HomePage />
          )}
        </ResizablePanel>
      </ResizablePanelGroup>
      <OperationToast />
      <OpenDialog />
    </View>
  );
}

function OpenDialog() {
  const opened = <K extends Dialog["kind"]>(kind: K) => {
    const current = dialog();
    return current?.kind === kind ? (current as Extract<Dialog, { kind: K }>) : null;
  };
  return (
    <>
      {opened("commands") ? <CommandPalette /> : null}
      {opened("settings") ? <SettingsDialog section={opened("settings")!.section ?? "general"} /> : null}
      {opened("setup") ? <SetupDialog then={opened("setup")!.then ?? null} /> : null}
      {opened("welcome") ? <WelcomeDialog /> : null}
      {opened("task") ? <TaskDialog task={opened("task")!.task} /> : null}
      {opened("locations") ? <LocationsDialog game={opened("locations")!.game} /> : null}
      {opened("change") ? <ChangeDialog game={opened("change")!.game} request={opened("change")!.request} /> : null}
    </>
  );
}
