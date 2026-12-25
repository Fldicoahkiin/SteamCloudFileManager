import { mount, platform } from "nsh";
import { Window } from "nsh/desktop";
import { Shell } from "./src/Shell";
import { operationProgress, quitSafely } from "./src/quit";
import { running } from "./src/state";

// Closing the last window quits on Windows and Linux; on macOS the app stays in the Dock and goes on.
const staysOpen = () => platform.os !== "macos" && running().length > 0;

mount(() => (
  <Window
    id="main"
    progress={operationProgress()}
    closeOnPress={!staysOpen()}
    onClosePress={() => {
      if (staysOpen()) void quitSafely();
    }}
  >
    <Shell />
  </Window>
));
