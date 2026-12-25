import { List, Text, View, computed, platform, signal } from "nsh";
import { Button, TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import type { Game } from "engine-bridge";
import { dialog, gameTitle, games, gamesError, gamesLoading, loadGames, openGame, release, running, selectedGame, showsActivity, steam } from "../state";
import { Icon } from "../ui/Icon";
import { Button as ActionButton, Empty, IconButton, Loading, SearchField } from "../ui/controls";
import { counted } from "../ui/counted";
import { formatSize } from "../ui/format";

function gameSummary(game: Game): string {
  // Steam records no size for files it never synced on this computer.
  return game.totalSize > 0
    ? counted("game.summary", game.fileCount, { size: formatSize(game.totalSize) })
    : counted("game.count", game.fileCount);
}

export function Sidebar() {
  const query = signal("");
  const visible = computed(() => {
    const words = query().trim().toLowerCase();
    return (games() ?? []).filter((game) => gameTitle(game).toLowerCase().includes(words) || String(game.appId).includes(words));
  });
  return (
    <View class={`flex-1 ${platform.os === "linux" ? "bg-sidebar" : "bg-sidebar/70"}`}>
      <TitleBar class="h-12 flex-row items-center justify-end pr-2">
        <IconButton
          icon="refresh-cw"
          label={t("games.refresh")}
          spin={gamesLoading()}
          onPress={() => void loadGames()}
        />
      </TitleBar>
      <View class="px-3 pb-2">
        <SearchField value={query()} onChange={(value) => query.set(value)} placeholder={t("search.placeholder")} />
      </View>
      {steam() && steam()!.path == null ? (
        <Empty icon="circle-alert" title={t("steam.notFound")} text={t("setup.foundHelp")}>
          <ActionButton label={t("setup.title")} onPress={() => dialog.set({ kind: "setup" })} />
        </Empty>
      ) : gamesError() ? (
        <Empty icon="circle-alert" title={t("games.failed")} text={gamesError()!}>
          <ActionButton label={t("setup.title")} onPress={() => dialog.set({ kind: "setup" })} />
        </Empty>
      ) : !games() ? (
        <Loading text={t("games.loading")} />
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
          onPress={() => showsActivity.set(true)}
          accessibilityState={{ selected: showsActivity() }}
          class={`h-8 flex-row items-center gap-2 rounded-(--radius) px-2 transition-colors ${showsActivity() ? "bg-accent" : "hover:bg-accent/60"}`}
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
            <Text class="flex-1 truncate text-sm text-sidebar-foreground">{t("settings.newVersion", { version: release()!.version })}</Text>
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

function GameRow(props: { game: Game }) {
  const selected = () => !showsActivity() && selectedGame()?.appId === props.game.appId;
  return (
    <View class="px-2">
      <Button
        onPress={() => openGame(props.game)}
        accessibilityState={{ selected: selected() }}
        class={`gap-0.5 rounded-(--radius) px-2 py-1.5 transition-colors ${selected() ? "bg-accent" : "hover:bg-accent/60"}`}
      >
        <Text class="truncate text-sm text-sidebar-foreground">{gameTitle(props.game)}</Text>
        <Text class="text-xs text-muted-foreground">{gameSummary(props.game)}</Text>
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
      onPress={() => dialog.set({ kind: "setup" })}
      accessibilityLabel={`Steam: ${steamStateText()}`}
      class="h-10 flex-1 flex-row items-center gap-2 rounded-(--radius) px-2 transition-colors hover:bg-accent/60"
    >
      <Icon name={steam()?.online ? "cloud" : "cloud-off"} tone={steam()?.online ? "synced" : "muted-foreground"} />
      <View class="flex-1">
        <Text class="truncate text-sm text-sidebar-foreground">{steam()?.userName ?? "Steam"}</Text>
        <Text class="truncate text-xs text-muted-foreground">{steamStateText()}</Text>
      </View>
    </Button>
  );
}
