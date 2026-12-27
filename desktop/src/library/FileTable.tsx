import { Text, View, computed, effect, signal } from "nsh";
import { DataTable, type DataTableCell, type DataTableColumn, type DataTableRef, type DataTableSort } from "nsh/base";
import { t } from "nsh/i18n";
import type { CloudFile } from "engine-bridge";
import { dialog } from "../state";
import { Icon } from "../ui/Icon";
import { Checkbox } from "../ui/controls";
import { baseName, folderOf, formatSize, formatTime } from "../ui/format";
import { shownVersion, statusIcons } from "./status";

const columns = (compact: boolean): DataTableColumn[] => [
  { key: "check", title: "", width: 40, selectable: false, resizable: false, align: "center" },
  { key: "name", title: t("file.name"), width: compact ? 130 : 180, grow: 3, resizable: true, sortable: true },
  { key: "status", title: t("file.status"), width: compact ? 124 : 112, sortable: true },
  { key: "folder", title: t("file.folder"), width: 104, grow: 2, resizable: true, sortable: true, hidden: compact },
  { key: "size", title: t("file.size"), width: 80, align: "end", sortable: true },
  { key: "time", title: t("file.modified"), width: 192, sortable: true, hidden: compact },
];

const compare: Record<string, (a: CloudFile, b: CloudFile) => number> = {
  name: (a, b) => baseName(a.name).localeCompare(baseName(b.name)),
  folder: (a, b) => folderOf(a.name).localeCompare(folderOf(b.name)),
  status: (a, b) => a.status.localeCompare(b.status),
  size: (a, b) => (shownVersion(a)?.size ?? 0) - (shownVersion(b)?.size ?? 0),
  time: (a, b) => (shownVersion(a)?.time ?? 0) - (shownVersion(b)?.time ?? 0),
};

function row(file: CloudFile) {
  const version = shownVersion(file);
  return {
    check: "",
    name: baseName(file.name),
    status: t(`status.${file.status}`),
    folder: folderOf(file.name),
    size: formatSize(version?.size),
    time: formatTime(version?.time),
  };
}

export function FileTable(props: {
  files: CloudFile[];
  checked: ReadonlySet<string>;
  current: CloudFile | null;
  /** Leaves out what the details beside the table show. */
  compact: boolean;
  onCheck: (names: string[], checked: boolean) => void;
  onCurrent: (file: CloudFile | null) => void;
  /** `null` for the empty part of the list. */
  onMenu: (file: CloudFile | null, at: { x: number; y: number }) => void;
}) {
  const sort = signal<DataTableSort>({ key: "name", direction: "ascending" });
  const sorted = computed(() => {
    const { key, direction } = sort();
    const sign = direction === "descending" ? -1 : 1;
    return [...props.files].sort((a, b) => sign * compare[key](a, b));
  });
  const currentRow = computed(() => sorted().findIndex((file) => file.cloudName === props.current?.cloudName));
  const checkedCount = computed(() => props.files.filter((file) => props.checked.has(file.cloudName)).length);
  let anchor = 0;
  let table: DataTableRef | undefined;
  // A pressed table keeps the keyboard, and would take the Escape that closes a dialog.
  effect(() => {
    if (dialog() !== null) table?.blur();
  });
  const toggle = (index: number, range: boolean) => {
    const files = sorted();
    const checked = !props.checked.has(files[index].cloudName);
    const [from, to] = range ? [Math.min(anchor, index), Math.max(anchor, index)] : [index, index];
    anchor = index;
    props.onCheck(files.slice(from, to + 1).map((file) => file.cloudName), checked);
  };
  return (
    <DataTable
      ref={(ref) => (table = ref)}
      columns={columns(props.compact)}
      data={sorted().map(row)}
      rowHeight={34}
      sort={sort()}
      onSortChange={({ sort: next }) => sort.set(next ?? { key: "name", direction: "ascending" })}
      columnSelectable={false}
      selectOnModifierPress={false}
      accessibilityLabel={t("files.table")}
      selection={currentRow() < 0 ? null : { row: currentRow() }}
      onSelectionChange={({ selection }) => props.onCurrent(sorted()[selection?.row ?? -1] ?? null)}
      onRowPress={(event) => {
        if (event.shift || event.platform || event.control) toggle(event.row, event.shift);
      }}
      onRowActivate={({ row: index }) => toggle(index, false)}
      onContextMenu={(event) => {
        props.onMenu(event.row == null ? null : (sorted()[event.row] ?? null), event);
      }}
      renderHeaderCell={(cell) =>
        cell.key === "check" ? (
          <View class="flex-1 items-center justify-center">
            <Checkbox
              focusable={false}
              label={t("files.checkAll")}
              checked={checkedCount() > 0 && checkedCount() === props.files.length}
              indeterminate={checkedCount() > 0 && checkedCount() < props.files.length}
              onChange={() =>
                props.onCheck(props.files.map((file) => file.cloudName), checkedCount() < props.files.length)
              }
            />
          </View>
        ) : (
          <Text class="truncate text-xs text-muted-foreground">{cell.title}</Text>
        )
      }
      renderCell={(cell) => <Cell cell={cell} file={sorted()[cell.row]} checked={props.checked} onToggle={toggle} />}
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

function Cell(props: {
  cell: DataTableCell;
  file: CloudFile | undefined;
  checked: ReadonlySet<string>;
  onToggle: (index: number, range: boolean) => void;
}) {
  if (props.cell.key === "check") {
    return (
      <View class="flex-1 items-center justify-center">
        <Checkbox
          focusable={false}
          label={t("files.check", { name: props.file?.name ?? "" })}
          checked={props.file ? props.checked.has(props.file.cloudName) : false}
          onChange={() => props.onToggle(props.cell.row, false)}
        />
      </View>
    );
  }
  if (props.cell.key === "status") {
    return (
      <View class="flex-1 flex-row items-center gap-1.5">
        {props.file ? <Icon size={14} {...statusIcons[props.file.status]} /> : null}
        <Text class="flex-1 truncate text-sm text-foreground">{props.cell.text}</Text>
      </View>
    );
  }
  const quiet = props.cell.key !== "name";
  return (
    <Text class={`truncate text-sm ${quiet ? "text-muted-foreground" : "text-foreground"} ${props.cell.key === "size" ? "text-right" : ""}`}>
      {props.cell.text}
    </Text>
  );
}
