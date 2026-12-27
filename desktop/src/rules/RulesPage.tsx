import { Scroll, Text, View, effect, resource, signal, untracked, type Signal } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Input, Select, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { Locations, type Game, type OwnOverride, type OwnRule } from "engine-bridge";
import { useRestart } from "../connection/Lifecycle";
import { gameTitle, page, preferences, running, savePreferences } from "../state";
import { Icon } from "../ui/Icon";
import { Button, Checkbox, ExperimentTag, IconButton, Loading, Switch } from "../ui/controls";
import { errorText } from "../ui/format";

const systems = ["windows", "macos", "linux"] as const;
type System = (typeof systems)[number];
const systemName: Record<System, string> = { windows: "Windows", macos: "macOS", linux: "Linux" };

/** The roots Steamworks offers, with the system each belongs to. */
const roots: { name: string; system?: System }[] = [
  { name: "App Install Directory" },
  { name: "SteamCloudDocuments" },
  { name: "WinMyDocuments", system: "windows" },
  { name: "WinAppDataLocal", system: "windows" },
  { name: "WinAppDataLocalLow", system: "windows" },
  { name: "WinAppDataRoaming", system: "windows" },
  { name: "WinSavedGames", system: "windows" },
  { name: "WindowsHome", system: "windows" },
  { name: "MacHome", system: "macos" },
  { name: "MacAppSupport", system: "macos" },
  { name: "MacDocuments", system: "macos" },
  { name: "LinuxHome", system: "linux" },
  { name: "LinuxXdgDataHome", system: "linux" },
  { name: "LinuxXdgConfigHome", system: "linux" },
];

const newRule: OwnRule = { root: "App Install Directory", path: "", pattern: "*", recursive: true, platforms: [] };
const newOverride: OwnOverride = { root: "WinMyDocuments", system: "macos", newRoot: "MacAppSupport", addPath: "", find: "", replace: "" };

/** Where Steam looks for a game's saves: the developer's rules, and the ones the user adds after them. */
export function RulesPage(props: { game: Game }) {
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12 flex-row items-center gap-2 border-b border-border px-4">
        <IconButton icon="chevron-left" label={t("rules.back")} onPress={() => page.set("games")} />
        <Text role="header" class="truncate text-base font-semibold text-foreground">{t("rules.title")}</Text>
        <Text class="flex-1 truncate text-sm text-muted-foreground">{`${gameTitle(props.game)} · App ${props.game.appId}`}</Text>
        <ExperimentTag />
      </TitleBar>
      <Scroll class="flex-1">
        <View class="mx-auto w-full max-w-[760px] gap-7 px-8 py-7">
          <Developers appId={props.game.appId} />
          {preferences().ownRules ? <Mine appId={props.game.appId} /> : <TurnOn />}
        </View>
      </Scroll>
    </View>
  );
}

function Section(props: { title: string; text?: string; children: JSX.Element }) {
  return (
    <View class="gap-3">
      <View class="gap-1">
        <Text role="header" class="text-sm font-medium text-muted-foreground">{props.title}</Text>
        {props.text ? <Text class="text-sm text-muted-foreground">{props.text}</Text> : null}
      </View>
      {props.children}
    </View>
  );
}

function Developers(props: { appId: number }) {
  const found = resource(() => Locations.read(props.appId));
  return (
    <Section title={t("rules.developers")}>
      {found.error() ? (
        <Text class="select-text text-sm text-destructive">{errorText(found.error())}</Text>
      ) : !found() ? (
        <Loading text={t("locations.loading")} />
      ) : found()!.rules.length === 0 ? (
        <Text class="text-sm text-muted-foreground">{t("rules.noDevelopers")}</Text>
      ) : (
        <View class="overflow-hidden rounded-xl border border-border bg-card">
          {found()!.rules.map((rule, index) => (
            <View class={`gap-0.5 px-4 py-2.5 ${index > 0 ? "border-t border-border" : ""}`}>
              <Text class="select-text font-mono text-xs text-foreground">{`${rule.root} / ${rule.path || "."} / ${rule.pattern || "*"}`}</Text>
              <Text class="select-text text-xs text-muted-foreground">
                {[rule.platforms.length > 0 ? rule.platforms.join(", ") : t("rules.everySystem"), rule.applies ? rule.folder : null].filter(Boolean).join(" · ")}
              </Text>
            </View>
          ))}
        </View>
      )}
    </Section>
  );
}

function TurnOn() {
  return (
    <Section title={t("rules.mine")}>
      <View class="flex-row items-center gap-4 rounded-xl border border-border bg-card p-4">
        <Text class="flex-1 text-sm text-foreground">{t("settings.ownRulesText")}</Text>
        <Button label={t("rules.turnOn")} onPress={() => void savePreferences({ ownRules: true })} />
      </View>
    </Section>
  );
}

function Mine(props: { appId: number }) {
  const saved = resource(() => Locations.ownRules(props.appId));
  const developers = resource(() => Locations.read(props.appId));
  // Every rule is a signal of its own, so that typing in one keeps its card and the focus in it.
  const rules = signal<Signal<OwnRule>[]>([]);
  const overrides = signal<Signal<OwnOverride>[]>([]);
  const error = signal<string | null>(null);
  const { busy, error: restartError, restart } = useRestart();
  effect(() => {
    const mine = saved();
    if (!mine) return;
    untracked(() => {
      rules.set(mine.rules.map((rule) => signal(rule)));
      overrides.set(mine.overrides.map((rule) => signal(rule)));
    });
  });
  const typed = () => [rules().map((rule) => rule()), overrides().map((rule) => rule())] as const;
  // The path a replacement most likely means: the one the files of that root have now.
  const pathOf = (root: string) => [...rules().map((rule) => rule()), ...(developers()?.rules ?? [])].find((rule) => rule.root === root)?.path ?? "";
  // Without the path to replace, Steam would have nothing to put the new one in place of.
  const isIncomplete = () => overrides().some((rule) => rule().replace !== "" && rule().find === "");
  const changed = () => JSON.stringify(typed()) !== JSON.stringify([saved()?.rules, saved()?.overrides]);
  const save = async () => {
    error.set(null);
    try {
      await Locations.saveOwnRules(props.appId, ...typed());
      await saved.refetch();
    } catch (failure) {
      error.set(errorText(failure));
    }
  };
  const write = async () => {
    await restart();
    await saved.refetch();
  };
  if (saved.error()) return <Text class="select-text text-sm text-destructive">{errorText(saved.error())}</Text>;
  return (
    <>
      {saved()?.problem ? <Text class="select-text text-sm text-local">{saved()!.problem!}</Text> : null}
      <Section title={t("rules.mine")} text={t("rules.mineText")}>
        {rules().map((rule) => (
          <RuleCard
            appId={props.appId}
            rule={rule()}
            onChange={(change) => rule.set({ ...rule(), ...change })}
            onRemove={() => rules.set(rules().filter((other) => other !== rule))}
          />
        ))}
        <View class="flex-row">
          <Button label={t("rules.add")} onPress={() => rules.set([...rules(), signal(newRule)])} />
        </View>
      </Section>
      <Section title={t("rules.overrides")} text={t("rules.overridesText")}>
        {overrides().map((rule) => (
          <OverrideCard
            rule={rule()}
            pathOf={pathOf}
            onChange={(change) => rule.set({ ...rule(), ...change })}
            onRemove={() => overrides.set(overrides().filter((other) => other !== rule))}
          />
        ))}
        <View class="flex-row">
          <Button label={t("rules.addOverride")} onPress={() => overrides.set([...overrides(), signal(newOverride)])} />
        </View>
      </Section>
      <View class="flex-row items-center gap-3 border-t border-border pt-5">
        <Text class="flex-1 text-sm text-muted-foreground">
          {isIncomplete() ? t("rules.noFind") : changed() ? t("rules.unsaved") : saved()?.pending ? t("rules.pending") : rules().length + overrides().length > 0 ? t("rules.written") : ""}
        </Text>
        {changed() ? (
          <>
            <Button variant="ghost" label={t("rules.discard")} onPress={() => void saved.refetch()} />
            <Button variant="primary" label={t("rules.save")} disabled={saved()?.problem != null || isIncomplete()} onPress={() => void save()} />
          </>
        ) : saved()?.pending ? (
          <Button variant="primary" busy={busy()} disabled={running().length > 0} label={t("setup.restart")} hint={t("setup.restartEffect")} onPress={() => void write()} />
        ) : null}
      </View>
      {error() ?? restartError() ? <Text class="select-text text-sm text-destructive">{(error() ?? restartError())!}</Text> : null}
    </>
  );
}

function RuleCard(props: { appId: number; rule: OwnRule; onChange: (change: Partial<OwnRule>) => void; onRemove: () => void }) {
  const folder = resource(
    () => `${props.rule.root}\n${props.rule.path}`,
    () => Locations.folderOf(props.appId, props.rule.root, props.rule.path),
  );
  const toggle = (system: System, on: boolean) => {
    // An empty list means every system.
    const now = props.rule.platforms.length > 0 ? props.rule.platforms : [...systems];
    const next = systems.filter((one) => (one === system ? on : now.includes(one)));
    if (next.length > 0) props.onChange({ platforms: next.length === systems.length ? [] : next });
  };
  return (
    <Card label={t("rules.remove")} onRemove={props.onRemove}>
      <Row label={t("rules.root")}>
        <RootSelect label={t("rules.root")} value={props.rule.root} onChange={(root) => props.onChange({ root })} />
      </Row>
      <Row label={t("rules.path")}>
        <TextInput label={t("rules.path")} value={props.rule.path} placeholder="MyGame/Saves" onChange={(path) => props.onChange({ path })} />
      </Row>
      <Row label={t("rules.pattern")}>
        <TextInput label={t("rules.pattern")} value={props.rule.pattern} placeholder="*.sav" onChange={(pattern) => props.onChange({ pattern })} />
      </Row>
      <Row label={t("rules.recursive")}>
        <Switch label={t("rules.recursive")} checked={props.rule.recursive} onChange={(recursive) => props.onChange({ recursive })} />
      </Row>
      <Row label={t("rules.systems")}>
        <View class="flex-row gap-5">
          {systems.map((system) => (
            <View class="flex-row items-center gap-2">
              <Checkbox
                label={systemName[system]}
                checked={props.rule.platforms.length === 0 || props.rule.platforms.includes(system)}
                onChange={(on) => toggle(system, on)}
              />
              <Text class="text-sm text-foreground">{systemName[system]}</Text>
            </View>
          ))}
        </View>
      </Row>
      <Row label={t("rules.here")}>
        <Text class="select-text font-mono text-xs text-muted-foreground">{folder() ?? t("locations.noPlace")}</Text>
      </Row>
    </Card>
  );
}

function OverrideCard(props: { rule: OwnOverride; pathOf: (root: string) => string; onChange: (change: Partial<OwnOverride>) => void; onRemove: () => void }) {
  const replaces = signal(props.rule.find !== "");
  return (
    <Card label={t("rules.remove")} onRemove={props.onRemove}>
      <Row label={t("rules.original")}>
        <RootSelect label={t("rules.original")} value={props.rule.root} onChange={(root) => props.onChange({ root })} />
      </Row>
      <Row label={t("rules.system")}>
        <Picker
          label={t("rules.system")}
          value={props.rule.system}
          items={systems.map((system) => ({ value: system, title: systemName[system] }))}
          onChange={(system) => props.onChange({ system })}
        />
      </Row>
      <Row label={t("rules.newRoot")}>
        <RootSelect label={t("rules.newRoot")} value={props.rule.newRoot} onChange={(newRoot) => props.onChange({ newRoot })} />
      </Row>
      <Row label={t("rules.replaces")}>
        <Switch
          label={t("rules.replaces")}
          checked={replaces()}
          onChange={(on) => {
            replaces.set(on);
            props.onChange(on ? { addPath: "", find: props.pathOf(props.rule.root) } : { find: "", replace: "" });
          }}
        />
      </Row>
      {replaces() ? (
        <>
          <Row label={t("rules.find")}>
            <TextInput label={t("rules.find")} value={props.rule.find} placeholder="Studio/Game" onChange={(find) => props.onChange({ find })} />
          </Row>
          <Row label={t("rules.replace")}>
            <TextInput label={t("rules.replace")} value={props.rule.replace} placeholder="com.studio.game" onChange={(replace) => props.onChange({ replace })} />
          </Row>
        </>
      ) : (
        <Row label={t("rules.addPath")}>
          <TextInput label={t("rules.addPath")} value={props.rule.addPath} placeholder=".config/unity3d" onChange={(addPath) => props.onChange({ addPath })} />
        </Row>
      )}
    </Card>
  );
}

function Card(props: { label: string; onRemove: () => void; children: JSX.Element }) {
  return (
    <View class="flex-row gap-2 rounded-xl border border-border bg-card p-4">
      <View class="flex-1 gap-3">{props.children}</View>
      <IconButton icon="trash-2" label={props.label} onPress={props.onRemove} />
    </View>
  );
}

function Row(props: { label: string; children: JSX.Element }) {
  return (
    <View class="min-h-8 flex-row items-center gap-4">
      <Text class="w-28 shrink-0 text-sm text-muted-foreground">{props.label}</Text>
      <View class="flex-1 items-start justify-center">{props.children}</View>
    </View>
  );
}

function TextInput(props: { label: string; value: string; placeholder: string; onChange: (value: string) => void }) {
  return (
    <Input
      value={props.value}
      onChange={({ value }) => props.onChange(value)}
      placeholder={props.placeholder}
      accessibilityLabel={props.label}
      class="h-8 w-full rounded-(--radius) border border-input bg-background px-2 font-mono text-xs text-foreground placeholder:text-muted-foreground focus:border-ring"
    />
  );
}

function RootSelect(props: { label: string; value: string; onChange: (value: string) => void }) {
  const items = () => {
    const known = roots.map((root) => ({ value: root.name, title: root.name, group: root.system ? systemName[root.system] : t("rules.everySystem") }));
    return known.some((item) => item.value === props.value) ? known : [{ value: props.value, title: props.value, group: "Steam" }, ...known];
  };
  return <Picker label={props.label} value={props.value} items={items()} onChange={props.onChange} />;
}

function Picker(props: { label: string; value: string; items: { value: string; title: string; group?: string }[]; onChange: (value: string) => void }) {
  const title = () => props.items.find((item) => item.value === props.value)?.title ?? props.value;
  return (
    <Select
      items={props.items}
      value={props.value}
      accessibilityLabel={props.label}
      onChange={({ value }) => value && props.onChange(value)}
      popupClass="max-h-72 min-w-56 rounded-lg border border-border bg-popover p-1 shadow-lg"
      itemClass="h-8 justify-center rounded-md px-2 text-sm text-popover-foreground hover:bg-accent focus:bg-accent"
      groupClass="px-2 pb-1 pt-2 text-xs text-muted-foreground"
      trigger={
        <View class="h-8 min-w-56 flex-row items-center gap-2 rounded-(--radius) border border-input bg-background px-2 hover:bg-accent">
          <Text class="flex-1 text-sm text-foreground">{title()}</Text>
          <Icon name="chevron-down" size={14} tone="muted-foreground" />
        </View>
      }
    />
  );
}
