import { mount } from "nsh";
import { Window } from "nsh/desktop";
import { LibraryScreen } from "./src/LibraryScreen";

mount(() => (
  <Window id="main">
    <LibraryScreen />
  </Window>
));
