import { t } from "nsh/i18n";
import type { Translations } from "nsh/i18n";

type Counted = { [K in keyof Translations]: `${K}.one` extends keyof Translations ? K : never }[keyof Translations];

/** The text of `key` for `count` things: `key.one` when there is one, for languages with a singular. */
export function counted(key: Counted, count: number, values: Record<string, string | number> = {}): string {
  const translate = t as (key: string, values: Record<string, string | number>) => string;
  return translate(count === 1 ? `${key}.one` : key, { count, ...values });
}
