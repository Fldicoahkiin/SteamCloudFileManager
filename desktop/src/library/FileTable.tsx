import { Text, View, computed, effect, signal } from "nsh";
import { DataTable, type DataTableCell, type DataTableColumn, type DataTableRef, type DataTableSort } from "nsh/base";
import { t } from "nsh/i18n";
import type { CloudFile, SyncStatus } from "engine-bridge";
import { dialog } from "../state";
import { Icon } from "../ui/Icon";
import { Checkbox } from "../ui/controls";
import { baseName, folderOf, formatShortTime, formatSize, formatTime } from "../ui/format";
import { shownVersion, statusIcons, statuses } from "./status";
import { treeRows, type FolderRow, type Row } from "./tree";

const INDENT = 18;

const SIDE_SIZE = 108;
const SIDE_TIME = 168;

/** The table with a column of its own for the size and time of each side. */
const bothSides = (showsFolder: boolean): DataTableColumn[] => [
  { key: "check", title: "", width: 40, selectable: false, resizable: false, align: "center" },
  { key: "name", title: t("file.name"), width: 170, grow: 3, resizable: true, sortable: true },
  { key: "status", title: t("file.status"), width: 112, sortable: true },
  { key: "folder", title: t("file.folder"), width: 104, grow: 2, resizable: true, sortable: true, hidden: !showsFolder },
  { key: "cloudSize", title: t("file.cloudSize"), width: SIDE_SIZE, align: "end", sortable: true },
  { key: "cloudTime", title: t("file.cloudTime"), width: SIDE_TIME, sortable: true },
  { key: "localSize", title: t("file.localSize"), width: SIDE_SIZE, align: "end", sortable: true },
  { key: "localTime", title: t("file.localTime"), width: SIDE_TIME, sortable: true },
];

const widthOf = (all: DataTableColumn[]) => all.reduce((sum, column) => sum + (column.hidden ? 0 : (column.width as number)), 0);

const columns = (compact: boolean, showsFolder: boolean): DataTableColumn[] => [
  { key: "check", title: "", width: 40, selectable: false, resizable: false, align: "center" },
  { key: "name", title: t("file.name"), width: compact ? 130 : 180, grow: 3, resizable: true, sortable: true },
  { key: "status", title: t("file.status"), width: compact ? 104 : 112, sortable: true },
  { key: "folder", title: t("file.folder"), width: 104, grow: 2, resizable: true, sortable: true, hidden: compact || !showsFolder },
  { key: "size", title: t("file.size"), width: compact ? 88 : 96, align: "end", sortable: true },
  { key: "time", title: t("file.modified"), width: 192, sortable: true, hidden: compact },
];

const sizeOf = (file: CloudFile) => shownVersion(file)?.size ?? 0;
const timeOf = (file: CloudFile) => shownVersion(file)?.time ?? 0;
const totalSize = (files: CloudFile[]) => files.reduce((sum, file) => sum + sizeOf(file), 0);
const latestTime = (files: CloudFile[]) => Math.max(...files.map(timeOf));
type SideName = "cloud" | "local";
const sideSize = (files: CloudFile[], side: SideName) => {
  const known = files.map((file) => file[side]?.size).filter((size) => size != null);
  return known.length > 0 ? known.reduce((sum, size) => sum + size, 0) : null;
};
const sideTime = (files: CloudFile[], side: SideName) => {
  const known = files.map((file) => file[side]?.time).filter((time) => time != null);
  return known.length > 0 ? Math.max(...known) : null;
};
const urgency = (status: SyncStatus) => statuses.indexOf(status);
/** The state that most needs a look. */
const foremost = (files: CloudFile[]) => files.map((file) => file.status).sort((a, b) => urgency(a) - urgency(b))[0];

// What a side does not have comes before everything it has.
const bySize = (a: CloudFile[], b: CloudFile[], side: SideName) => (sideSize(a, side) ?? -1) - (sideSize(b, side) ?? -1);
const byTime = (a: CloudFile[], b: CloudFile[], side: SideName) => (sideTime(a, side) ?? -1) - (sideTime(b, side) ?? -1);

const compareFiles: Record<string, (a: CloudFile, b: CloudFile) => number> = {
  name: (a, b) => baseName(a.name).localeCompare(baseName(b.name), undefined, { numeric: true }),
  folder: (a, b) => folderOf(a.name).localeCompare(folderOf(b.name), undefined, { numeric: true }),
  status: (a, b) => urgency(a.status) - urgency(b.status),
  size: (a, b) => sizeOf(a) - sizeOf(b),
  time: (a, b) => timeOf(a) - timeOf(b),
  cloudSize: (a, b) => bySize([a], [b], "cloud"),
  cloudTime: (a, b) => byTime([a], [b], "cloud"),
  localSize: (a, b) => bySize([a], [b], "local"),
  localTime: (a, b) => byTime([a], [b], "local"),
};

const compareLabels = (a: FolderRow, b: FolderRow) => a.label.localeCompare(b.label, undefined, { numeric: true });
const compareFolders: Record<string, (a: FolderRow, b: FolderRow) => number> = {
  name: compareLabels,
  folder: compareLabels,
  status: (a, b) => urgency(foremost(a.files)) - urgency(foremost(b.files)),
  size: (a, b) => totalSize(a.files) - totalSize(b.files),
  time: (a, b) => latestTime(a.files) - latestTime(b.files),
  cloudSize: (a, b) => bySize(a.files, b.files, "cloud"),
  cloudTime: (a, b) => byTime(a.files, b.files, "cloud"),
  localSize: (a, b) => bySize(a.files, b.files, "local"),
  localTime: (a, b) => byTime(a.files, b.files, "local"),
};

const sideTexts = (files: CloudFile[]) => ({
  cloudSize: formatSize(sideSize(files, "cloud")),
  cloudTime: formatShortTime(sideTime(files, "cloud")),
  localSize: formatSize(sideSize(files, "local")),
  localTime: formatShortTime(sideTime(files, "local")),
});

function texts(row: Row) {
  if (row.kind === "folder") {
    return { ...sideTexts(row.files), check: "", name: row.label, status: t(`status.${foremost(row.files)}`), folder: "", size: formatSize(totalSize(row.files)), time: formatTime(latestTime(row.files) || null) };
  }
  const version = shownVersion(row.file);
  return {
    ...sideTexts([row.file]),
    check: "",
    name: baseName(row.file.name),
    status: t(`status.${row.file.status}`),
    folder: folderOf(row.file.name),
    size: formatSize(version?.size),
    time: formatTime(version?.time),
  };
}

const filesOf = (row: Row) => (row.kind === "folder" ? row.files : [row.file]);

export function FileTable(props: {
  files: CloudFile[];
  checked: ReadonlySet<string>;
  current: CloudFile | null;
  /** Leaves out what the details beside the table show. */
  compact: boolean;
  /** Shows the files under their folders. */
  tree: boolean;
  onCheck: (names: string[], checked: boolean) => void;
  onCurrent: (file: CloudFile | null) => void;
  /** For a file, or the files of a folder; none for the empty part of the list. */
  onMenu: (files: CloudFile[], at: { x: number; y: number }) => void;
}) {
  const sort = signal<DataTableSort>({ key: "name", direction: "ascending" });
  const closed = signal<ReadonlySet<string>>(new Set());
  const rows = computed<Row[]>(() => {
    const { key, direction } = sort();
    const sign = direction === "descending" ? -1 : 1;
    const files = (a: CloudFile, b: CloudFile) => sign * compareFiles[key](a, b);
    if (!props.tree) return [...props.files].sort(files).map((file) => ({ kind: "file" as const, file, depth: 0 }));
    return treeRows(props.files, closed(), files, (a, b) => sign * compareFolders[key](a, b));
  });
  const width = signal(0);
  // A flat list tells the folder in a column, when there is one.
  const showsFolder = computed(() => !props.tree && props.files.some((file) => folderOf(file.name) !== ""));
  const showsSides = computed(() => !props.compact && width() >= widthOf(bothSides(showsFolder())));
  const currentRow = computed(() => rows().findIndex((row) => row.kind === "file" && row.file.cloudName === props.current?.cloudName));
  let anchor = 0;
  let table: DataTableRef | undefined;
  // A pressed table keeps the keyboard, and would take the Escape that closes a dialog.
  effect(() => {
    if (dialog() !== null) table?.blur();
  });
  const isChecked = (files: CloudFile[]) => files.length > 0 && files.every((file) => props.checked.has(file.cloudName));
  const toggle = (index: number, range: boolean) => {
    const checked = !isChecked(filesOf(rows()[index]));
    const [from, to] = range ? [Math.min(anchor, index), Math.max(anchor, index)] : [index, index];
    anchor = index;
    props.onCheck(rows().slice(from, to + 1).flatMap(filesOf).map((file) => file.cloudName), checked);
  };
  const fold = (row: FolderRow) => {
    const next = new Set(closed());
    if (row.open) next.add(row.key);
    else next.delete(row.key);
    closed.set(next);
  };
  return (
    <DataTable
      ref={(ref) => (table = ref)}
      onLayout={({ bounds }) => width.set(bounds.size.width)}
      columns={showsSides() ? bothSides(showsFolder()) : columns(props.compact, showsFolder())}
      data={rows().map(texts)}
      rowHeight={34}
      sort={sort()}
      onSortChange={({ sort: next }) => sort.set(next ?? { key: "name", direction: "ascending" })}
      columnSelectable={false}
      selectOnModifierPress={false}
      accessibilityLabel={t("files.table")}
      selection={currentRow() < 0 ? null : { row: currentRow() }}
      onSelectionChange={({ selection }) => {
        const row = rows()[selection?.row ?? -1];
        // The details stay on their file while folders are opened and closed.
        if (row?.kind !== "folder") props.onCurrent(row?.file ?? null);
      }}
      onRowPress={(event) => {
        const row = rows()[event.row];
        if (event.shift || event.platform || event.control) toggle(event.row, event.shift);
        else if (row?.kind === "folder") fold(row);
      }}
      onRowActivate={({ row: index }) => {
        const row = rows()[index];
        if (row?.kind === "file") toggle(index, false);
      }}
      onContextMenu={(event) => {
        const row = event.row == null ? undefined : rows()[event.row];
        props.onMenu(row ? filesOf(row) : [], event);
      }}
      renderHeaderCell={(cell) =>
        cell.key === "check" ? (
          <View class="flex-1 items-center justify-center">
            <CheckAll files={props.files} checked={props.checked} label={t("files.checkAll")} onCheck={props.onCheck} />
          </View>
        ) : (
          <Text class="truncate text-xs text-muted-foreground">{cell.title}</Text>
        )
      }
      renderCell={(cell) => <Cell cell={cell} row={rows()[cell.row]} checked={props.checked} onCheck={props.onCheck} onToggle={toggle} />}
      class="flex-1"
      classes={{
        headerCell: "px-3 bg-background border-b border-border",
        headerCellSorted: "text-foreground",
        sortAscending: "text-muted-foreground/40 selected:text-foreground",
        sortDescending: "text-muted-foreground/40 selected:text-foreground",
        cell: "px-3 text-sm text-foreground",
        rowHover: "bg-muted",
        rowSelected: "bg-accent",
        rowActive: "bg-muted",
      }}
    />
  );
}

function CheckAll(props: { files: CloudFile[]; checked: ReadonlySet<string>; label: string; onCheck: (names: string[], checked: boolean) => void }) {
  const count = computed(() => props.files.filter((file) => props.checked.has(file.cloudName)).length);
  return (
    <Checkbox
      focusable={false}
      label={props.label}
      checked={count() > 0 && count() === props.files.length}
      indeterminate={count() > 0 && count() < props.files.length}
      onChange={() => props.onCheck(props.files.map((file) => file.cloudName), count() < props.files.length)}
    />
  );
}

function Cell(props: {
  cell: DataTableCell;
  row: Row | undefined;
  checked: ReadonlySet<string>;
  onCheck: (names: string[], checked: boolean) => void;
  onToggle: (index: number, range: boolean) => void;
}) {
  const row = props.row;
  if (!row) return null;
  if (props.cell.key === "check") {
    return (
      <View class="flex-1 items-center justify-center">
        {row.kind === "folder" ? (
          <CheckAll files={row.files} checked={props.checked} label={t("files.checkFolder", { name: row.label })} onCheck={props.onCheck} />
        ) : (
          <Checkbox
            focusable={false}
            label={t("files.check", { name: row.file.name })}
            checked={props.checked.has(row.file.cloudName)}
            onChange={() => props.onToggle(props.cell.row, false)}
          />
        )}
      </View>
    );
  }
  if (props.cell.key === "name") {
    return (
      <View class="flex-1 flex-row items-center gap-1.5" style={{ paddingLeft: row.depth * INDENT }}>
        {row.kind === "folder" ? (
          <>
            <View class={`transition-transform ${row.open ? "rotate-90" : ""}`}>
              <Icon name="chevron-right" size={14} tone="muted-foreground" />
            </View>
            <Text class="shrink truncate text-sm font-medium text-foreground" tooltip={row.label}>{row.label}</Text>
            <Text class="text-xs tabular-nums text-muted-foreground">{String(row.files.length)}</Text>
          </>
        ) : (
          <Text class="flex-1 truncate text-sm text-foreground">{props.cell.text}</Text>
        )}
      </View>
    );
  }
  if (props.cell.key === "status") {
    const status = row.kind === "folder" ? foremost(row.files) : row.file.status;
    // An open folder says nothing its files do not.
    if (row.kind === "folder" && row.open) return null;
    return (
      <View class="flex-1 flex-row items-center gap-1.5">
        <Icon size={14} {...statusIcons[status]} />
        <Text class="flex-1 truncate text-sm text-foreground">{props.cell.text}</Text>
      </View>
    );
  }
  const isSize = props.cell.key === "size" || props.cell.key.endsWith("Size");
  // Where the sides are not the same, what they have is worth reading.
  const differs = row.kind === "file" && row.file.status !== "synced" && /^(cloud|local)/.test(props.cell.key);
  return (
    <Text class={`truncate text-sm tabular-nums ${differs ? "text-foreground" : "text-muted-foreground"} ${isSize ? "text-right" : ""}`}>{props.cell.text}</Text>
  );
}
