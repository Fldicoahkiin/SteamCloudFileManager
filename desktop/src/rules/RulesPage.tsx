import { Clipboard, Scroll, Text, View, computed, effect, platform, resource, signal, untracked, type Signal } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Collapsible, Input, Select, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { Dialogs, History, Library, Locations, type CloudFile, type Game, type OwnOverride, type OwnRule, type RulePreview, type SaveRule } from "engine-bridge";
import { useRestart } from "../connection/Lifecycle";
import { gameTitle, page, preferences, running, savePreferences } from "../state";
import { Icon, type IconName, type Tone } from "../ui/Icon";
import { Disclosure } from "../ui/Disclosure";
import { counted } from "../ui/counted";
import { Button, Checkbox, ExperimentTag, IconButton, Loading, Segments, Switch } from "../ui/controls";
import { errorText } from "../ui/format";
import { RuleFlow } from "./RuleFlow";
import { patternsOf, rowsOf, systemName, systems, takes, type System } from "./matching";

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

type Look = "map" | "text";

/** Where Steam looks for a game's saves: the developer's rules, and the ones the user adds after them. */
export function RulesPage(props: { game: Game }) {
  const look = signal<Look>("map");
  const listed = resource(
    () => props.game.appId,
    (appId) => Library.files(appId),
  );
  const files = () => listed()?.files ?? null;
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12 flex-row items-center gap-2 border-b border-border px-4">
        <IconButton icon="chevron-left" label={t("rules.back")} onPress={() => page.set("games")} />
        <Text role="header" class="truncate text-base font-semibold text-foreground">{t("rules.title")}</Text>
        <Text class="flex-1 truncate text-sm text-muted-foreground">{`${gameTitle(props.game)} · App ${props.game.appId}`}</Text>
        <View>
          <Segments<Look>
            label={t("rules.look")}
            value={look()}
            onChange={(next) => look.set(next)}
            items={[
              { id: "map", label: t("rules.map") },
              { id: "text", label: "VDF" },
            ]}
          />
        </View>
      </TitleBar>
      <Scroll class="flex-1">
        <View class="mx-auto w-full max-w-[860px] gap-8 px-8 py-7">
          <Developers appId={props.game.appId} files={files()} look={look()} />
          {preferences().ownRules ? <Mine appId={props.game.appId} files={files()} look={look()} /> : <TurnOn appId={props.game.appId} files={files()} />}
        </View>
      </Scroll>
    </View>
  );
}

function Section(props: { title: string; text?: string; tag?: JSX.Element; children: JSX.Element }) {
  return (
    <View class="gap-3">
      <View class="gap-1">
        <View class="flex-row items-center gap-2">
          <Text role="header" class="text-sm font-medium text-muted-foreground">{props.title}</Text>
          {props.tag}
        </View>
        {props.text ? <Text class="text-sm text-muted-foreground">{props.text}</Text> : null}
      </View>
      {props.children}
    </View>
  );
}

function Panel(props: { children: JSX.Element }) {
  return <View class="gap-3 rounded-xl border border-border bg-card p-3">{props.children}</View>;
}

const asOwn = ({ root, path, pattern, recursive, platforms }: SaveRule): OwnRule => ({ root, path, pattern, recursive, platforms });

function Developers(props: { appId: number; files: CloudFile[] | null; look: Look }) {
  const found = resource(() => Locations.read(props.appId));
  const here = () => (found()?.rules ?? []).filter((rule) => rule.applies);
  const elsewhere = () => (found()?.rules ?? []).filter((rule) => !rule.applies);
  const showsOthers = signal(false);
  const isText = computed(() => props.look === "text");
  return (
    <Section title={t("rules.developers")}>
      {found.error() ? (
        <Text class="select-text text-sm text-destructive">{errorText(found.error())}</Text>
      ) : !found() ? (
        <Loading text={t("locations.loading")} />
      ) : isText() ? (
        <View class="gap-2">
          <Text class="select-text rounded-xl border border-border bg-card p-4 font-mono text-xs text-foreground">{found()!.raw}</Text>
          <View class="flex-row">
            <Button icon="copy" label={t("action.copy")} onPress={() => void Clipboard.writeText(found()!.raw)} />
          </View>
        </View>
      ) : found()!.rules.length === 0 ? (
        <Text class="text-sm text-muted-foreground">{t("rules.noDevelopers")}</Text>
      ) : (
        <View class="gap-3">
          {here().map((rule) => (
            <Panel>
              <Flow appId={props.appId} rule={asOwn(rule)} applies files={props.files} />
            </Panel>
          ))}
          {elsewhere().length > 0 ? (
            <Collapsible
              open={showsOthers()}
              reveal
              content={
                <View class="gap-3 pt-3">
                  {elsewhere().map((rule) => (
                    <Panel>
                      <Flow appId={props.appId} rule={asOwn(rule)} applies={false} files={props.files} />
                    </Panel>
                  ))}
                </View>
              }
            >
              <Disclosure open={showsOthers()} onChange={(open) => showsOthers.set(open)} label={counted("rules.others", elsewhere().length)} />
            </Collapsible>
          ) : null}
        </View>
      )}
    </Section>
  );
}

function usePreview(appId: () => number, rule: () => OwnRule) {
  return resource(
    () => JSON.stringify([appId(), rule()]),
    () => Locations.preview(untracked(appId), untracked(rule)),
  );
}

function Flow(props: { appId: number; rule: OwnRule; applies: boolean; files: CloudFile[] | null; refused?: boolean }) {
  const preview = usePreview(
    () => props.appId,
    () => props.rule,
  );
  // On another system's rule, what this computer has says nothing.
  const seen = (): RulePreview | null => {
    const found = preview() ?? null;
    return found && !props.applies ? { ...found, files: [] } : found;
  };
  return <RuleFlow rule={props.rule} preview={seen()} rows={seen() ? rowsOf(props.rule, seen()!, props.files) : []} applies={props.applies} refused={props.refused} />;
}

function TurnOn(props: { appId: number; files: CloudFile[] | null }) {
  const saved = resource(() => Locations.ownRules(props.appId));
  return (
    <Section title={t("rules.mine")} tag={<ExperimentTag />}>
      <View class="flex-row items-center gap-4 rounded-xl border border-border bg-card p-4">
        <Text class="flex-1 text-sm text-foreground">{t("settings.ownRulesText")}</Text>
        <Button label={t("rules.turnOn")} onPress={() => void savePreferences({ ownRules: true })} />
      </View>
      {saved()?.rules.length ? <Text class="text-sm text-muted-foreground">{counted("rules.waiting", saved()!.rules.length)}</Text> : null}
      {(saved()?.rules ?? []).map((rule) => (
        <Panel>
          <Flow appId={props.appId} rule={rule} applies={false} files={props.files} />
        </Panel>
      ))}
    </Section>
  );
}

function Mine(props: { appId: number; files: CloudFile[] | null; look: Look }) {
  const saved = resource(() => Locations.ownRules(props.appId));
  const developers = resource(() => Locations.read(props.appId));
  const syncs = resource(() => History.syncs(props.appId));
  // Every rule is a signal of its own, so that typing in one keeps its card and the focus in it.
  const rules = signal<Signal<OwnRule>[]>([]);
  const overrides = signal<Signal<OwnOverride>[]>([]);
  const added = signal<Signal<OwnRule> | null>(null);
  const error = signal<string | null>(null);
  const { busy, error: restartError, restart } = useRestart();
  const fill = (mine: { rules: OwnRule[]; overrides: OwnOverride[] }) => {
    rules.set(mine.rules.map((rule) => signal(rule)));
    overrides.set(mine.overrides.map((rule) => signal(rule)));
  };
  effect(() => {
    const mine = saved();
    if (mine) untracked(() => fill(mine));
  });
  // The path a replacement most likely means: the one the files of that root have now.
  const pathOf = (root: string) => [...rules().map((rule) => rule()), ...(developers()?.rules ?? [])].find((rule) => rule.root === root)?.path ?? "";
  // Without the path to replace, Steam would have nothing to put the new one in place of.
  const isIncomplete = () => overrides().some((rule) => rule().replace !== "" && rule().find === "");
  const typed = () => [rules().map((rule) => rule()), overrides().map((rule) => rule())] as const;
  const count = () => rules().length + overrides().length;
  const changed = () => saved() !== undefined && JSON.stringify(typed()) !== JSON.stringify([saved()?.rules, saved()?.overrides]);
  const add = (rule: OwnRule) => {
    const next = signal(rule);
    added.set(next);
    rules.set([...rules(), next]);
  };
  const addFolder = async () => {
    error.set(null);
    const folder = await Dialogs.pickFolder(t("rules.pick"));
    if (!folder) return;
    const rule = await Locations.ruleAt(props.appId, folder);
    if (rule) add(rule);
    else error.set(t("rules.outOfReach"));
  };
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
  /** What the servers last did with the files of these rules. */
  const answer = resource(
    () => `${JSON.stringify(saved()?.rules ?? [])}:${syncs()?.length ?? -1}`,
    async () => {
      const mine = saved()?.rules ?? [];
      const folders = await Promise.all(mine.map((rule) => Locations.preview(props.appId, rule).then((preview) => preview.cloudFolder ?? null)));
      const isMine = (name: string) => mine.some((rule, index) => folders[index] && takes(rule, folders[index]!, name));
      for (const session of syncs() ?? []) {
        const events = session.events.filter((event) => isMine(event.file));
        const refused = events.filter((event) => event.action === "refused");
        if (refused.length > 0) return { refused: refused.map((event) => event.file), uploaded: 0 };
        const uploaded = events.filter((event) => event.action === "uploaded").length;
        if (uploaded > 0) return { refused: [], uploaded };
      }
      return null;
    },
  );
  const isText = computed(() => props.look === "text");
  if (saved.error()) return <Text class="select-text text-sm text-destructive">{errorText(saved.error())}</Text>;
  return (
    <>
      <Section title={t("rules.mine")} tag={<ExperimentTag />} text={t("rules.mineText")}>
        {saved()?.problem ? <Text class="select-text text-sm text-local">{saved()!.problem!}</Text> : null}
        {count() > 0 ? <Path changed={changed()} pending={saved()?.pending === true} answer={answer() ?? null} /> : null}
        {isText() ? (
          <RulesText rules={typed()[0]} overrides={typed()[1]} onChange={fill} />
        ) : (
          <>
            {rules().map((rule) => (
              <RuleCard
                appId={props.appId}
                rule={rule()}
                files={props.files}
                refused={(answer()?.refused.length ?? 0) > 0 && !changed()}
                startsOpen={untracked(added) === rule}
                onChange={(change) => rule.set({ ...rule(), ...change })}
                onRemove={() => rules.set(rules().filter((other) => other !== rule))}
              />
            ))}
            <View class="flex-row gap-2">
              <Button icon="folder-open" label={t("rules.addFolder")} onPress={() => void addFolder()} />
              <Button variant="ghost" label={t("rules.addByHand")} onPress={() => add(newRule)} />
            </View>
          </>
        )}
      </Section>
      {isText() ? null : (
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
      )}
      {error() ?? restartError() ? <Text class="select-text text-sm text-destructive">{(error() ?? restartError())!}</Text> : null}
      {count() > 0 || changed() ? (
        <View class="flex-row items-center gap-2 border-t border-border pt-5">
          <Text class="flex-1 text-sm text-muted-foreground">
            {isIncomplete() ? t("rules.noFind") : changed() ? t("rules.unsaved") : saved()?.pending ? t("rules.pending") : t("rules.written")}
          </Text>
          {count() > 0 ? <Button variant="ghost" label={t("rules.clear")} onPress={() => fill({ rules: [], overrides: [] })} /> : null}
          {changed() ? (
            <>
              <Button variant="ghost" label={t("rules.discard")} onPress={() => void saved.refetch()} />
              <Button variant="primary" label={t("rules.save")} disabled={saved()?.problem != null || isIncomplete()} onPress={() => void save()} />
            </>
          ) : saved()?.pending ? (
            <Button variant="primary" busy={busy()} disabled={running().length > 0} label={t("setup.restart")} hint={t("setup.restartEffect")} onPress={() => void write()} />
          ) : null}
        </View>
      ) : null}
    </>
  );
}

/** How far the rules have come: kept here, in Steam's data, and what the servers said to the files. */
function Path(props: { changed: boolean; pending: boolean; answer: { refused: string[]; uploaded: number } | null }) {
  const isWritten = () => !props.changed && !props.pending;
  const servers = (): { icon: IconName; tone: Tone; text: string } => {
    if (!isWritten() || !props.answer) return { icon: "circle-dashed", tone: "muted-foreground", text: t("rules.stepServersNone") };
    return props.answer.refused.length > 0
      ? { icon: "circle-x", tone: "destructive", text: counted("syncCount.refused", props.answer.refused.length) }
      : { icon: "circle-check", tone: "synced", text: counted("syncCount.uploaded", props.answer.uploaded) };
  };
  return (
    <View class="flex-row items-center gap-3 rounded-xl border border-border bg-card px-4 py-3">
      <Stage icon={props.changed ? "circle-dashed" : "circle-check"} tone={props.changed ? "muted-foreground" : "synced"} title={t("rules.stepSaved")} text={t(props.changed ? "rules.stepSavedNot" : "rules.stepSavedYes")} />
      <Icon name="chevron-right" size={14} tone="muted-foreground" />
      <Stage icon={isWritten() ? "circle-check" : "circle-dashed"} tone={isWritten() ? "synced" : "muted-foreground"} title={t("rules.stepSteam")} text={t(isWritten() ? "rules.stepSteamYes" : "rules.stepSteamNot")} />
      <Icon name="chevron-right" size={14} tone="muted-foreground" />
      <Stage icon={servers().icon} tone={servers().tone} title={t("rules.stepServers")} text={servers().text} />
    </View>
  );
}

function Stage(props: { icon: IconName; tone: Tone; title: string; text: string }) {
  return (
    <View class="min-w-0 flex-1 flex-row gap-2">
      <View class="h-5 justify-center">
        <Icon name={props.icon} tone={props.tone} size={14} />
      </View>
      <View class="min-w-0 flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{props.title}</Text>
        <Text class="text-xs text-muted-foreground">{props.text}</Text>
      </View>
    </View>
  );
}

/** The user's rules in the words of Steam's data, to read, copy or change. */
function RulesText(props: { rules: OwnRule[]; overrides: OwnOverride[]; onChange: (rules: { rules: OwnRule[]; overrides: OwnOverride[] }) => void }) {
  const written = resource(
    () => JSON.stringify([props.rules, props.overrides]),
    () => Locations.rulesAsText(untracked(() => props.rules), untracked(() => props.overrides)),
  );
  const typed = signal<string | null>(null);
  const text = () => typed() ?? written() ?? "";
  const take = async () => {
    props.onChange(await Locations.rulesFromText(text()));
    typed.set(null);
  };
  return (
    <View class="gap-2">
      <Input
        multiline
        value={text()}
        onChange={({ value }) => typed.set(value)}
        accessibilityLabel={t("rules.text")}
        class="min-h-64 rounded-xl border border-input bg-card p-4 font-mono text-xs text-foreground focus:border-ring"
      />
      <View class="flex-row gap-2">
        <Button label={t("rules.takeText")} disabled={typed() === null || typed() === written()} onPress={() => void take()} />
        {typed() !== null && typed() !== written() ? <Button variant="ghost" label={t("rules.discard")} onPress={() => typed.set(null)} /> : null}
      </View>
    </View>
  );
}

const thisSystem = (rule: OwnRule) => rule.platforms.length === 0 || rule.platforms.includes(platform.os);

function RuleCard(props: {
  appId: number;
  rule: OwnRule;
  files: CloudFile[] | null;
  refused: boolean;
  startsOpen: boolean;
  onChange: (change: Partial<OwnRule>) => void;
  onRemove: () => void;
}) {
  const open = signal(props.startsOpen);
  const problem = signal<string | null>(null);
  // Everything in the folder, to choose from.
  const all = usePreview(
    () => props.appId,
    () => ({ ...props.rule, pattern: "*", recursive: true }),
  );
  const patterns = () => patternsOf((all()?.files ?? []).map((file) => file.cloudName)).slice(0, 5);
  const choose = async () => {
    problem.set(null);
    const folder = await Dialogs.pickFolder(t("rules.pick"));
    if (!folder) return;
    const found = await Locations.ruleAt(props.appId, folder);
    if (found) props.onChange({ root: found.root, path: found.path });
    else problem.set(t("rules.outOfReach"));
  };
  const toggle = (system: System, on: boolean) => {
    // An empty list means every system.
    const now = props.rule.platforms.length > 0 ? props.rule.platforms : [...systems];
    const next = systems.filter((one) => (one === system ? on : now.includes(one)));
    if (next.length > 0) props.onChange({ platforms: next.length === systems.length ? [] : next });
  };
  return (
    <Panel>
      <Flow appId={props.appId} rule={props.rule} applies={thisSystem(props.rule)} files={props.files} refused={props.refused} />
      <Collapsible
        open={open()}
        reveal
        content={
          <View class="gap-3 pt-3">
            <Row label={t("rules.folder")}>
              <View class="w-full flex-row items-center gap-2">
                <RootSelect label={t("rules.root")} value={props.rule.root} onChange={(root) => props.onChange({ root })} />
                <View class="flex-1">
                  <TextInput label={t("rules.path")} value={props.rule.path} placeholder="MyGame/Saves" onChange={(path) => props.onChange({ path })} />
                </View>
                <Button icon="folder-open" label={t("action.choose")} onPress={() => void choose()} />
              </View>
            </Row>
            {problem() ? <Text class="text-sm text-destructive">{problem()!}</Text> : null}
            <Row label={t("rules.pattern")}>
              <View class="w-full flex-row flex-wrap items-center gap-2">
                <View class="w-40">
                  <TextInput label={t("rules.pattern")} value={props.rule.pattern} placeholder="*.sav" onChange={(pattern) => props.onChange({ pattern })} />
                </View>
                <Button variant="ghost" label={t("rules.everything", { count: all()?.files.length ?? 0 })} onPress={() => props.onChange({ pattern: "*" })} />
                {patterns().map(({ pattern, count }) => (
                  <Button variant="ghost" label={`${pattern} · ${count}`} onPress={() => props.onChange({ pattern })} />
                ))}
              </View>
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
          </View>
        }
      >
        <View class="flex-row items-center justify-between">
          <Disclosure open={open()} onChange={(next) => open.set(next)} label={t("rules.edit")} />
          <IconButton icon="trash-2" label={t("rules.remove")} onPress={props.onRemove} />
        </View>
      </Collapsible>
    </Panel>
  );
}

function OverrideCard(props: { rule: OwnOverride; pathOf: (root: string) => string; onChange: (change: Partial<OwnOverride>) => void; onRemove: () => void }) {
  const replaces = signal(props.rule.find !== "");
  return (
    <Card label={t("rules.remove")} onRemove={props.onRemove}>
      <View class="flex-row flex-wrap items-center gap-2">
        <Text class="text-sm text-muted-foreground">{t("rules.onSystem", { system: systemName[props.rule.system as System] ?? props.rule.system })}</Text>
        <Text class="rounded-md bg-muted px-2 py-1 font-mono text-xs text-foreground">{`${props.rule.root}/${replaces() ? props.rule.find : ""}…`}</Text>
        <Icon name="chevron-right" size={14} tone="muted-foreground" />
        <Text class="rounded-md bg-muted px-2 py-1 font-mono text-xs text-foreground">
          {`${[props.rule.newRoot, replaces() ? props.rule.replace : props.rule.addPath].filter(Boolean).join("/")}/…`}
        </Text>
      </View>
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
