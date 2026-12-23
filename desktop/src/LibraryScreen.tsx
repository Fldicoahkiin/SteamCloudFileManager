import { List, Text, View, computed, linkedSignal, resource, signal } from "nsh";
import { Button, DataTable, Input, type DataTableColumn, type DataTableSort } from "nsh/base";
import { t } from "nsh/i18n";
import { Library, type CloudFileEntry, type Game } from "engine-bridge";
import { baseName, folderOf, formatSize, formatTime } from "./format";

const fileColumns = (): DataTableColumn[] => [
  { key: "name", title: t("file.name"), width: 280, grow: 2, resizable: true, sortable: true },
  { key: "folder", title: t("file.folder"), width: 170, grow: 1, resizable: true, sortable: true },
  { key: "root", title: t("file.root"), width: 86, sortable: true },
  { key: "size", title: t("file.size"), width: 90, align: "end", sortable: true },
  { key: "modified", title: t("file.modified"), width: 160, sortable: true },
  { key: "local", title: t("file.local"), width: 60, align: "center" },
  { key: "cloud", title: t("file.cloud"), width: 60, align: "center" },
];

const compareFiles: Record<string, (a: CloudFileEntry, b: CloudFileEntry) => number> = {
  name: (a, b) => baseName(a.name).localeCompare(baseName(b.name)),
  folder: (a, b) => folderOf(a.name).localeCompare(folderOf(b.name)),
  root: (a, b) => a.root - b.root,
  size: (a, b) => a.size - b.size,
  modified: (a, b) => (a.modified ?? 0) - (b.modified ?? 0),
};

function gameTitle(game: Game): string {
  return game.name ?? `App ${game.appId}`;
}

function gameSummary(game: Game): string {
  const size = formatSize(game.totalSize);
  return game.fileCount === 1 ? t("game.summaryOne", { size }) : t("game.summary", { count: game.fileCount, size });
}

function fileRow(file: CloudFileEntry) {
  return {
    name: baseName(file.name),
    folder: folderOf(file.name),
    root: String(file.root),
    size: formatSize(file.size),
    modified: file.modified == null ? "–" : formatTime(file.modified),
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
  const query = linkedSignal(() => {
    void props.game.appId;
    return "";
  });
  const sort = signal<DataTableSort>({ key: "name", direction: "ascending" });
  const visible = computed(() => {
    const words = query().trim().toLowerCase();
    const { key, direction } = sort();
    const sign = direction === "descending" ? -1 : 1;
    return (files() ?? [])
      .filter((file) => file.name.toLowerCase().includes(words))
      .sort((a, b) => sign * compareFiles[key](a, b));
  });
  const selectedFile = linkedSignal<CloudFileEntry | null>(() => {
    files();
    return null;
  });
  const selectedRow = computed(() => {
    const row = visible().indexOf(selectedFile()!);
    return row < 0 ? null : row;
  });
  const filesNotice = computed(() => {
    if (loaded.error()) return String(loaded.error());
    if (!files()) return t("files.loading");
    if (files()!.length === 0) return t("files.empty");
    return visible().length === 0 ? t("files.noMatch") : null;
  });
  return (
    <View class="flex-1">
      <View class="flex-row items-center gap-4 border-b border-border px-4 py-3">
        <View class="flex-1 gap-1">
          <Text class="text-lg font-semibold text-foreground truncate">{gameTitle(props.game)}</Text>
          <Text class="text-xs text-muted-foreground">
            {`App ID ${props.game.appId} · ${t(props.game.installed ? "game.installed" : "game.notInstalled")}`}
          </Text>
        </View>
        <Input
          value={query()}
          onChange={({ value }) => query.set(value)}
          placeholder={t("files.search")}
          class="h-8 w-56 rounded-md border border-input px-2 text-sm text-foreground"
        />
      </View>
      {filesNotice() ? (
        <Notice text={filesNotice()!} />
      ) : (
        <DataTable
          columns={fileColumns()}
          data={visible().map(fileRow)}
          sort={sort()}
          onSortChange={({ sort: next }) => sort.set(next ?? { key: "name", direction: "ascending" })}
          columnSelectable={false}
          selection={{ row: selectedRow() }}
          onSelectionChange={({ selection }) => selectedFile.set(visible()[selection?.row ?? -1] ?? null)}
          class="flex-1"
          classes={{
            headerCell: "px-3 text-xs text-muted-foreground bg-muted",
            headerCellSorted: "text-foreground",
            sortAscending: "text-muted-foreground/40 selected:text-foreground",
            sortDescending: "text-muted-foreground/40 selected:text-foreground",
            cell: "px-3 text-sm text-foreground",
            rowSelected: "bg-accent",
          }}
        />
      )}
      {selectedRow() !== null ? <FileDetail file={selectedFile()!} /> : null}
    </View>
  );
}

function FileDetail(props: { file: CloudFileEntry }) {
  return (
    <View class="gap-1 border-t border-border px-4 py-3">
      <Text class="select-text text-sm text-foreground">{props.file.name}</Text>
      <Text class="select-text text-xs text-muted-foreground">
        {`Root ${props.file.root} · ${props.file.rootName} · ${props.file.localPath ?? t("file.noLocalPath")}`}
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
