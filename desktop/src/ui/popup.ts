import { Clipboard } from "nsh";
import { Menu, type MenuItem } from "nsh/desktop";
import { t } from "nsh/i18n";
import { iconImage, type IconName } from "./Icon";

type Entry = MenuItem | null;

export function item(icon: IconName, label: string, onSelect: () => unknown, disabled = false): MenuItem {
  return { icon: iconImage(icon), label, disabled, onSelect: () => void onSelect() };
}

/** What can be copied, by its name; what there is no value for is left out. */
export function copyItem(values: [label: string, value: string | null | undefined][]): MenuItem | null {
  const known = values.filter((entry): entry is [string, string] => !!entry[1]);
  if (known.length === 0) return null;
  return {
    icon: iconImage("copy"),
    label: t("action.copy"),
    submenu: known.map(([label, value]) => ({ label, onSelect: () => void Clipboard.writeText(value) })),
  };
}

/** The groups that have something in them, with a line between each two. */
export function grouped(...groups: Entry[][]): MenuItem[] {
  return groups
    .map((group) => group.filter((entry) => entry !== null))
    .filter((group) => group.length > 0)
    .flatMap((group, index) => (index === 0 ? group : [{ type: "separator" as const }, ...group]));
}

export function popUp(items: MenuItem[], at?: { x: number; y: number }) {
  if (items.length > 0) void Menu.popup(items, at);
}
