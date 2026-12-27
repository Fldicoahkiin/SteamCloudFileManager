import { Image, List, Text, View, computed, keymap, platform, signal } from "nsh";
import { Button, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import type { Game, SyncState } from "engine-bridge";
import { dialog, gameStates, gameTitle, games, gamesError, gamesLoading, goHome, openApp, openGame, release, refreshGames, running, selectedGame, page, shownSync, steam } from "../state";
import { popUpMenus } from "../menu";
import { Icon } from "../ui/Icon";
import app from "../ui/icons/app.png";
import { Button as ActionButton, Empty, IconButton, Loading, SearchField } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatSize } from "../ui/format";
import { popUp } from "../ui/popup";
import { updateText } from "../settings/UpdateRow";
import { gameMenu } from "./gameMenu";
import { needsUser, syncLooks } from "./syncState";

function gameSummary(game: Game): string {
  // Steam records no size for files it never synced on this computer.
  return game.totalSize > 0
    ? counted("game.summary", game.fileCount, { size: formatSize(game.totalSize) })
    : counted("game.count", game.fileCount);
}

function syncOf(game: Game): SyncState {
  return gameStates()?.get(game.appId)?.sync ?? "unknown";
}

export function Sidebar() {
  const query = signal("");
  const visible = computed(() => {
    const words = query().trim().toLowerCase();
    const shown = (game: Game) => !shownSync() || syncOf(game) === shownSync();
    const names = (game: Game) => [gameTitle(game), String(game.appId), ...game.collections];
    return (games() ?? []).filter(shown).filter((game) => names(game).some((name) => name.toLowerCase().includes(words)));
  });
  // A number that no listed game has can still be an app with files in the cloud.
  const otherApp = computed(() => {
    const typed = query().trim();
    const appId = /^\d{1,10}$/.test(typed) ? Number(typed) : 0;
    return appId > 0 && appId <= 0xffffffff && !games()?.some((game) => game.appId === appId) ? appId : null;
  });
  return (
    <View class={`flex-1 ${platform.os === "linux" ? "bg-sidebar" : "bg-sidebar/70"}`}>
      <TitleBar class="h-12 flex-row items-center justify-end pr-2">
        {platform.os === "macos" ? null : (
          <View class="flex-1 flex-row items-center gap-2 pl-2">
            <IconButton icon="menu" label={t("menu.open")} onPress={() => popUpMenus({ x: 8, y: 44 })} />
            <Image src={app} style={{ width: 16, height: 16 }} />
            <Text class="flex-1 truncate text-xs text-sidebar-foreground">{t("app.name")}</Text>
          </View>
        )}
        <IconButton icon="search" label={t("commands.open", { key: keymap.label("mod+k") })} onPress={() => dialog.set({ kind: "commands" })} />
        <IconButton
          icon="refresh-cw"
          label={t("games.refresh")}
          spin={gamesLoading()}
          onPress={() => void refreshGames()}
        />
      </TitleBar>
      <View class="px-2 pb-2">
        <HomeRow />
      </View>
      <View class="px-3 pb-2">
        <SearchField value={query()} onChange={(value) => query.set(value)} placeholder={t("search.placeholder")} />
      </View>
      {shownSync() ? (
        <View class="mx-3 mb-2 h-7 flex-row items-center gap-2 rounded-md bg-accent pl-2">
          <Icon name={syncLooks[shownSync()!].icon} tone={syncLooks[shownSync()!].tone} size={14} />
          <Text class="flex-1 truncate text-xs text-sidebar-foreground">{t("games.only", { state: t(`syncState.${shownSync()!}`) })}</Text>
          <IconButton icon="x" label={t("games.showAll")} onPress={() => shownSync.set(null)} />
        </View>
      ) : null}
      {steam() && steam()!.path == null ? (
        <Empty icon="circle-alert" title={t("steam.notFound")} text={t("stageHelp.notFound")}>
          <ActionButton label={t("setup.title")} onPress={() => dialog.set({ kind: "setup" })} />
        </Empty>
      ) : gamesError() ? (
        <Empty icon="circle-alert" title={t("games.failed")} text={gamesError()!}>
          <ActionButton label={t("setup.title")} onPress={() => dialog.set({ kind: "setup" })} />
        </Empty>
      ) : !games() ? (
        <Loading text={t("games.loading")} />
      ) : visible().length === 0 && otherApp() ? (
        <Empty icon="search" title={t("games.notListed", { appId: otherApp()! })} text={t("games.notListedText")}>
          <ActionButton label={t("games.openApp", { appId: otherApp()! })} onPress={() => void openApp(otherApp()!)} />
        </Empty>
      ) : visible().length === 0 ? (
        <Empty
          icon="search"
          title={t(games()!.length === 0 ? "games.empty" : "games.noMatch")}
          text={games()!.length === 0 ? t("games.emptyText") : undefined}
        />
      ) : (
        <List each={visible()} keyExtractor={(game) => String(game.appId)} estimatedItemSize={50} class="flex-1">
          {(game) => <GameRow game={game()} />}
        </List>
      )}
      <View class="gap-0.5 border-t border-border p-2">
        <Button
          onPress={() => page.set("activity")}
          accessibilityState={{ selected: page() === "activity" }}
          class={`h-8 flex-row items-center gap-2 rounded-(--radius) px-2 transition-colors ${page() === "activity" ? "bg-accent" : "hover:bg-accent/60"}`}
        >
          <Icon name={running().length > 0 ? "loader-circle" : "activity"} tone="muted-foreground" spin={running().length > 0} />
          <Text class="flex-1 text-sm text-sidebar-foreground">{t("activity.title")}</Text>
          {running().length > 0 ? <Text class="text-xs text-muted-foreground">{String(running().length)}</Text> : null}
        </Button>
        {release() ? (
          <Button
            onPress={() => dialog.set({ kind: "settings", section: "about" })}
            class="h-8 flex-row items-center gap-2 rounded-(--radius) px-2 transition-colors hover:bg-accent/60"
          >
            <Icon name="download" tone="muted-foreground" />
            <Text class="flex-1 truncate text-sm text-sidebar-foreground">{updateText()}</Text>
          </Button>
        ) : null}
        <View class="flex-row items-center gap-1">
          <SteamRow />
          <IconButton icon="settings" label={t("settings.title")} onPress={() => dialog.set({ kind: "settings" })} />
        </View>
      </View>
    </View>
  );
}

function HomeRow() {
  const selected = () => page() === "games" && !selectedGame();
  return (
    <Button
      onPress={goHome}
      accessibilityState={{ selected: selected() }}
      class={`h-8 flex-row items-center gap-2 rounded-(--radius) px-2 transition-colors ${selected() ? "bg-accent" : "hover:bg-accent/60"}`}
    >
      <Icon name="house" tone="muted-foreground" />
      <Text class="flex-1 truncate text-sm text-sidebar-foreground">{t("home.title")}</Text>
    </Button>
  );
}

function GameRow(props: { game: Game }) {
  const selected = () => page() === "games" && selectedGame()?.appId === props.game.appId;
  const sync = () => syncOf(props.game);
  // Games in order carry no mark, so that the others stand out.
  const marked = () => sync() !== "synchronized" && sync() !== "unknown";
  const summary = () => (needsUser(sync()) || sync() === "inProgress" ? `${t(`syncState.${sync()}`)} · ${gameSummary(props.game)}` : gameSummary(props.game));
  return (
    <View class="px-2">
      <Button
        onPress={() => openGame(props.game)}
        onContextMenu={(event) => popUp(gameMenu(props.game), event.pagePosition)}
        accessibilityState={{ selected: selected() }}
        class={`flex-row items-center gap-2 rounded-(--radius) px-2 py-1.5 transition-colors ${selected() ? "bg-accent" : "hover:bg-accent/60"}`}
      >
        <View class="flex-1 gap-0.5">
          <Text class="truncate text-sm text-sidebar-foreground">{gameTitle(props.game)}</Text>
          <Text class="truncate text-xs text-muted-foreground">{summary()}</Text>
        </View>
        {marked() ? <Icon name={syncLooks[sync()].icon} tone={syncLooks[sync()].tone} size={14} spin={sync() === "inProgress"} /> : null}
      </Button>
    </View>
  );
}

export function steamStateText(): string {
  const status = steam();
  if (!status) return t("steam.checking");
  if (!status.path) return t("steam.notFound");
  if (!status.running) return t("steam.notRunning");
  if (!status.reachable) return t("steam.recorded");
  if (status.waitsForSignIn) return t("steam.signIn");
  return t(status.online ? "steam.live" : "steam.offline");
}

function SteamRow() {
  return (
    <Button
      onPress={() => page.set("connection")}
      accessibilityState={{ selected: page() === "connection" }}
      accessibilityLabel={`Steam: ${steamStateText()}`}
      class={`h-10 flex-1 flex-row items-center gap-2 rounded-(--radius) px-2 transition-colors ${page() === "connection" ? "bg-accent" : "hover:bg-accent/60"}`}
    >
      <Icon name={steam()?.online ? "cloud" : "cloud-off"} tone={steam()?.online ? "synced" : "muted-foreground"} />
      <View class="flex-1">
        <Text class="truncate text-sm text-sidebar-foreground">{steam()?.userName ?? "Steam"}</Text>
        <Text class="truncate text-xs text-muted-foreground">{steamStateText()}</Text>
      </View>
    </Button>
  );
}
