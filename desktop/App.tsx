import { mount } from "nsh";
import { Window } from "nsh/desktop";
import { Shell } from "./src/Shell";

mount(() => (
  <Window id="main">
    <Shell />
  </Window>
));
