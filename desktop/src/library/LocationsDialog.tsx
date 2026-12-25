import { Clipboard, Scroll, Text, View, resource, signal } from "nsh";
import { Collapsible, Dialog, Input } from "nsh/base";
import { openPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Dialogs, Locations, type FolderLink, type Game, type SaveRule } from "engine-bridge";
import { dialog, gameTitle, openRules, preferences, review } from "../state";
import { Disclosure } from "../ui/Disclosure";
import { Icon } from "../ui/Icon";
import { Button, ExperimentTag, Field, IconButton, Loading, Segments } from "../ui/controls";
import { counted } from "../ui/counted";
import { errorText, formatSize } from "../ui/format";

/** Where Steam looks for a game's saves, and folders linked into its cloud folder. */
export function LocationsDialog(props: { game: Game }) {
  const close = () => dialog.set(null);
  return (
    <Dialog
      open
      animation="fade"
      accessibilityLabel={t("locations.title")}
      onOpenChange={close}
      backdropClass="bg-backdrop"
      class="m-auto w-[640px] gap-4 rounded-xl border border-border bg-popover p-5 shadow-xl"
    >
      <View class="flex-row items-start">
        <View class="flex-1 gap-1">
          <Text role="header" class="text-base font-semibold text-foreground">{t("locations.title")}</Text>
          <Text class="text-sm text-muted-foreground">{`${gameTitle(props.game)} · App ${props.game.appId}`}</Text>
        </View>
        <IconButton icon="x" label={t("action.close")} onPress={close} />
      </View>
      <Scroll class="max-h-[480px]">
        <View class="gap-6 pr-1">
          <Rules appId={props.game.appId} onEdit={() => openRules(props.game)} />
          <Links game={props.game} />
        </View>
      </Scroll>
    </Dialog>
  );
}

function Rules(props: { appId: number; onEdit: () => void }) {
  const found = resource(() => Locations.read(props.appId));
  const technical = signal(false);
  const here = () => found()!.rules.filter((rule) => rule.applies);
  const elsewhere = () => found()!.rules.length - here().length;
  const limits = () => {
    const { quota, maxFiles } = found()!;
    if (quota == null) return null;
    return maxFiles == null
      ? t("locations.quota", { size: formatSize(quota) })
      : t("locations.quotaFiles", { size: formatSize(quota), count: maxFiles });
  };
  return (
    <>
      {found.error() ? (
        <Text class="select-text text-sm text-destructive">{errorText(found.error())}</Text>
      ) : !found() ? (
        <Loading text={t("locations.loading")} />
      ) : (
        <View class="gap-3">
          <Place text={t("locations.remote")} folder={found()!.remoteFolder} exists={found()!.remoteExists} />
          {here().map((rule) => (
            <Place text={ruleText(rule)} folder={rule.folder ?? null} exists={rule.exists} />
          ))}
          {limits() ? <Text class="text-xs text-muted-foreground">{limits()!}</Text> : null}
          <Collapsible
            open={technical()}
            content={
              <View class="mt-2 gap-2">
                {elsewhere() > 0 ? <Text class="text-xs text-muted-foreground">{t("locations.otherSystems", { count: elsewhere() })}</Text> : null}
                {found()!.rules.map((rule) => (
                  <Field label={rule.root} value={`${rule.path || "."} / ${rule.pattern}${rule.platforms.length > 0 ? ` (${rule.platforms.join(", ")})` : ""}`} mono />
                ))}
                <Text class="select-text rounded-(--radius) bg-muted p-3 font-mono text-xs text-foreground">{found()!.raw}</Text>
                <View class="flex-row">
                  <Button variant="ghost" icon="copy" label={t("action.copy")} onPress={() => void Clipboard.writeText(found()!.raw)} />
                </View>
              </View>
            }
          >
            <Disclosure open={technical()} onChange={(next) => technical.set(next)} label={t("inspector.technical")} />
          </Collapsible>
          <View class="flex-row">
            <Button label={t("rules.open")} onPress={props.onEdit} />
          </View>
        </View>
      )}
    </>
  );
}

function ruleText(rule: SaveRule): string {
  const all = rule.pattern === "" || rule.pattern === "*";
  if (all) return t(rule.recursive ? "locations.allBelow" : "locations.all");
  return t(rule.recursive ? "locations.patternBelow" : "locations.pattern", { pattern: rule.pattern });
}

function Place(props: { text: string; folder: string | null; exists: boolean }) {
  return (
    <View class="flex-row items-center gap-3">
      <View class="flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{props.text}</Text>
        <Text class="select-text text-xs text-muted-foreground">
          {props.folder === null ? t("locations.noPlace") : props.exists ? props.folder : t("locations.notYet", { folder: props.folder })}
        </Text>
      </View>
      <IconButton icon="folder-open" label={t("action.open")} disabled={!props.exists} onPress={() => void openPath(props.folder!)} />
    </View>
  );
}

function Links(props: { game: Game }) {
  const links = resource(() => Locations.links(props.game.appId));
  const adding = signal(false);
  const error = signal<string | null>(null);
  const note = signal<string | null>(null);
  const run = async (work: () => Promise<unknown>) => {
    error.set(null);
    note.set(null);
    try {
      await work();
    } catch (failure) {
      error.set(errorText(failure));
    }
    await links.refetch();
  };
  const upload = async (link: FolderLink) => {
    const files = await Locations.files(props.game.appId, link.id);
    if (files.length === 0) error.set(t("links.nothing"));
    else review(props.game, { kind: "upload", picked: files, folder: link.cloudFolder });
  };
  const importRules = async () => {
    const [file] = await Dialogs.pickFiles(t("links.import"));
    if (!file) return;
    const count = await Locations.importRules(props.game.appId, file.path);
    note.set(count === 0 ? t("links.nothingNew") : counted("links.imported", count));
  };
  const exportRules = async () => {
    const path = await Dialogs.saveFile(t("links.export"), `links-${props.game.appId}.json`);
    if (!path) return;
    await Locations.exportRules(props.game.appId, path);
    note.set(t("links.exported"));
  };
  return (
    <View class="gap-3 border-t border-border pt-4">
      <View class="flex-row items-center gap-2">
        <Text role="header" class="flex-1 text-sm font-semibold text-foreground">{t("links.title")}</Text>
        <ExperimentTag />
      </View>
      <Text class="text-sm text-muted-foreground">{t("links.text")}</Text>
      {(links() ?? []).map((link) => (
        <LinkRow
          link={link}
          onLink={() => void run(() => Locations.relink(props.game.appId, link.id))}
          onUpload={() => void run(() => upload(link))}
          onRemove={() => void run(() => Locations.unlink(props.game.appId, link.id))}
        />
      ))}
      {adding() ? (
        <NewLink
          appId={props.game.appId}
          onCancel={() => adding.set(false)}
          onAdd={async (work) => {
            await run(work);
            if (!error()) adding.set(false);
          }}
        />
      ) : (
        <View class="flex-row gap-2">
          <Button label={t("links.add")} onPress={() => adding.set(true)} />
          <Button variant="ghost" label={t("links.import")} onPress={() => void run(importRules)} />
          {(links() ?? []).length > 0 ? (
            <Button variant="ghost" label={t("links.export")} onPress={() => void run(exportRules)} />
          ) : null}
        </View>
      )}
      {note() ? <Text class="text-sm text-muted-foreground">{note()!}</Text> : null}
      {error() ? <Text class="select-text text-sm text-destructive">{error()!}</Text> : null}
    </View>
  );
}

function LinkRow(props: { link: FolderLink; onLink: () => void; onUpload: () => void; onRemove: () => void }) {
  const confirming = signal(false);
  const linked = () => props.link.state === "linked";
  return (
    <View class="gap-2">
      <View class="flex-row items-center gap-2">
        <Icon name={linked() ? "circle-check" : "triangle-alert"} tone={linked() ? "synced" : "muted-foreground"} />
        <View class="flex-1 gap-0.5">
          <Text class="select-text text-sm text-foreground">{props.link.localFolder}</Text>
          <Text class="text-xs text-muted-foreground">
            {`${t("links.cloudFolder", { folder: props.link.cloudFolder })} · ${t(`links.${props.link.state}`)}`}
          </Text>
        </View>
        {props.link.state === "missing" && !confirming() ? <Button label={t("links.make")} onPress={() => confirming.set(true)} /> : null}
        {linked() && preferences().cloudChanges ? <Button icon="upload" label={t("links.upload")} onPress={props.onUpload} /> : null}
        <IconButton icon="x" label={t("links.remove")} onPress={props.onRemove} />
      </View>
      {confirming() ? (
        <View class="gap-3 rounded-(--radius) bg-muted p-3">
          <Text class="text-sm text-foreground">
            {t(props.link.filesInSteam ? "links.effectSteam" : "links.effectHere", {
              folder: props.link.localFolder,
              cloud: props.link.cloudFolder,
            })}
          </Text>
          <View class="flex-row justify-end gap-2">
            <Button variant="ghost" label={t("action.cancel")} onPress={() => confirming.set(false)} />
            <Button variant="primary" label={t("links.confirm")} onPress={props.onLink} />
          </View>
        </View>
      ) : null}
    </View>
  );
}

function NewLink(props: { appId: number; onCancel: () => void; onAdd: (work: () => Promise<void>) => Promise<void> }) {
  const folder = signal<string | null>(null);
  const typed = signal<string | null>(null);
  const side = signal<"here" | "steam">("here");
  const cloudFolder = () => typed() ?? folder()?.split(/[\\/]/).filter(Boolean).at(-1) ?? "";
  return (
    <View class="gap-3 rounded-(--radius) bg-muted p-3">
      <View class="flex-row items-center gap-3">
        <Text class="flex-1 truncate text-sm text-foreground">{folder() ?? t("links.pick")}</Text>
        <Button
          icon="folder-open"
          label={t("action.choose")}
          onPress={async () => folder.set((await Dialogs.pickFolder(t("links.pick"))) ?? folder())}
        />
      </View>
      <View class="flex-row items-center gap-3">
        <Text class="flex-1 text-sm text-foreground">{t("links.name")}</Text>
        <Input
          value={cloudFolder()}
          onChange={({ value }) => typed.set(value)}
          placeholder="saves"
          accessibilityLabel={t("links.name")}
          class="h-8 w-56 rounded-(--radius) border border-input bg-background px-2 font-mono text-xs text-foreground placeholder:text-muted-foreground focus:border-ring"
        />
      </View>
      <View class="flex-row items-center gap-3">
        <Text class="flex-1 text-sm text-foreground">{t("links.where")}</Text>
        <Segments
          label={t("links.where")}
          value={side()}
          onChange={(next) => side.set(next)}
          items={[
            { id: "here", label: t("links.here") },
            { id: "steam", label: t("links.steam") },
          ]}
        />
      </View>
      {side() === "steam" ? <Text class="text-xs text-muted-foreground">{t("links.steamText")}</Text> : null}
      <View class="flex-row justify-end gap-2">
        <Button variant="ghost" label={t("action.cancel")} onPress={props.onCancel} />
        <Button
          variant="primary"
          label={t("links.confirm")}
          disabled={!folder() || !cloudFolder().trim()}
          onPress={() => void props.onAdd(() => Locations.link(props.appId, folder()!, cloudFolder().trim(), side() === "steam"))}
        />
      </View>
    </View>
  );
}
