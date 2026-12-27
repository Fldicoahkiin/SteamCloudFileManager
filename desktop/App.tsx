import { mount, platform } from "nsh";
import { Window, type WindowOptions } from "nsh/desktop";
import { t } from "nsh/i18n";
import config from "./nsh.json";
import { Shell } from "./src/Shell";
import { followMenu } from "./src/menu";
import { followLifetime, operationProgress, quitSafely } from "./src/quit";
import { preferences, running, start, windowOpen } from "./src/state";
import { followTray } from "./src/tray";

// Closing the last window quits on Windows and Linux, unless the app stays in the tray; on macOS it stays in the Dock.
const quitsWork = () => platform.os !== "macos" && !preferences().keepRunning && running().some((operation) => !operation.automatic);

// What goes on without a window.
function App() {
  setTimeout(start, 0);
  followMenu();
  followLifetime();
  followTray();
  return (
    // nsh gives the settings of `nsh.json` only to the first window of a run; one opened again needs them too.
    <Window
      {...(config.window as Partial<WindowOptions>)}
      id="main"
      title={t("app.name")}
      open={windowOpen()}
      onOpenChange={({ open }) => windowOpen.set(open)}
      progress={operationProgress()}
      closeOnPress={!quitsWork()}
      onClosePress={() => {
        if (quitsWork()) void quitSafely();
      }}
    >
      <Shell />
    </Window>
  );
}

mount(() => <App />);
