import { List, Text, View, computed, linkedSignal, resource, signal } from "nsh";
import { Button, DataTable, Input, type DataTableColumn } from "nsh/base";
import { t } from "nsh/i18n";
import { Library, type CloudFileEntry, type Game } from "engine-bridge";
import { formatSize } from "./format";

const fileColumns = (): DataTableColumn[] => [
  { key: "name", title: t("file.name"), width: 260, grow: 1, resizable: true },
  { key: "root", title: t("file.root"), width: 180, resizable: true },
  { key: "size", title: t("file.size"), width: 90, align: "end" },
  { key: "modified", title: t("file.modified"), width: 200 },
  { key: "local", title: t("file.local"), width: 70, align: "center" },
  { key: "cloud", title: t("file.cloud"), width: 70, align: "center" },
];

function gameTitle(game: Game): string {
  return game.name ?? `App ${game.appId}`;
}

function gameSummary(game: Game): string {
  const size = formatSize(game.totalSize);
  return game.fileCount === 1 ? t("game.summaryOne", { size }) : t("game.summary", { count: game.fileCount, size });
}

function fileRow(file: CloudFileEntry) {
  return {
    name: file.name,
    root: `${file.root} · ${file.rootName}`,
    size: formatSize(file.size),
    modified: new Date(file.modified).toLocaleString(),
    local: file.onDisk ? "✓" : "–",
    cloud: file.inCloud ? "✓" : "–",
  };
}

export function LibraryScreen() {
  const selected = signal<Game | null>(null);
  return (
    <View class="flex-1 flex-row bg-background">
      <GameList selected={selected()} onSelect={({ game }) => selected.set(game)} />
      {selected() ? <GameFiles game={selected()!} /> : <Notice text={t("games.select")} />}
    </View>
  );
}

function GameList(props: { selected: Game | null; onSelect: (event: { game: Game }) => void }) {
  const games = resource(() => Library.games());
  const query = signal("");
  const visible = computed(() => {
    const words = query().trim().toLowerCase();
    return (games() ?? []).filter(
      (game) => gameTitle(game).toLowerCase().includes(words) || String(game.appId).includes(words),
    );
  });
  const gamesNotice = computed(() => {
    if (games.error()) return String(games.error());
    if (!games()) return t("games.loading");
    if (games()!.length === 0) return t("games.empty");
    return visible().length === 0 ? t("games.noMatch") : null;
  });
  return (
    <View class="w-72 border-r border-border">
      <View class="p-3">
        <Input
          value={query()}
          onChange={({ value }) => query.set(value)}
          placeholder={t("search.placeholder")}
          class="h-8 rounded-md border border-input px-2 text-sm text-foreground"
        />
      </View>
      {gamesNotice() ? (
        <Notice text={gamesNotice()!} />
      ) : (
        <List each={visible()} estimatedItemSize={52} class="flex-1">
          {(game) => (
            <Button
              onPress={() => props.onSelect({ game: game() })}
              class={`px-3 py-2 ${props.selected?.appId === game().appId ? "bg-accent" : ""}`}
            >
              <Text class="text-sm text-foreground truncate">{gameTitle(game())}</Text>
              <Text class="text-xs text-muted-foreground">
                {gameSummary(game())}
              </Text>
            </Button>
          )}
        </List>
      )}
    </View>
  );
}

function GameFiles(props: { game: Game }) {
  const loaded = resource(
    () => props.game.appId,
    async (appId) => ({ appId, files: await Library.files(appId) }),
  );
  // While another game loads, `loaded` still holds the previous game's files.
  const files = computed(() => (loaded()?.appId === props.game.appId ? loaded()!.files : null));
  const selectedRow = linkedSignal<number | null>(() => {
    files();
    return null;
  });
  const selectedFile = computed(() => (files() ?? [])[selectedRow() ?? -1]);
  const filesNotice = computed(() => {
    if (loaded.error()) return String(loaded.error());
    if (!files()) return t("files.loading");
    return files()!.length === 0 ? t("files.empty") : null;
  });
  return (
    <View class="flex-1">
      <View class="gap-1 border-b border-border px-4 py-3">
        <Text class="text-lg font-semibold text-foreground">{gameTitle(props.game)}</Text>
        <Text class="text-xs text-muted-foreground">
          {`App ID ${props.game.appId} · ${t(props.game.installed ? "game.installed" : "game.notInstalled")}`}
        </Text>
      </View>
      {filesNotice() ? (
        <Notice text={filesNotice()!} />
      ) : (
        <DataTable
          columns={fileColumns()}
          data={(files() ?? []).map(fileRow)}
          columnSelectable={false}
          selection={{ row: selectedRow() }}
          onSelectionChange={({ selection }) => selectedRow.set(selection?.row ?? null)}
          class="flex-1"
          classes={{
            headerCell: "px-3 text-xs text-muted-foreground bg-muted",
            cell: "px-3 text-sm text-foreground",
            rowSelected: "bg-accent",
          }}
        />
      )}
      {selectedFile() ? <FileDetail file={selectedFile()!} /> : null}
    </View>
  );
}

function FileDetail(props: { file: CloudFileEntry }) {
  return (
    <View class="gap-1 border-t border-border px-4 py-3">
      <Text class="select-text text-sm text-foreground">{props.file.name}</Text>
      <Text class="select-text text-xs text-muted-foreground">
        {`${props.file.root} · ${props.file.rootName} · ${props.file.localPath ?? t("file.noLocalPath")}`}
      </Text>
    </View>
  );
}

function Notice(props: { text: string }) {
  return (
    <View class="flex-1 items-center justify-center p-6">
      <Text class="text-sm text-muted-foreground">{props.text}</Text>
    </View>
  );
}
