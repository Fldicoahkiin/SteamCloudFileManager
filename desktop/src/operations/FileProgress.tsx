import { List, Text, View, computed, effect, resource, signal, untracked, type ViewRef } from "nsh";
import { Collapsible } from "nsh/base";
import { Operations, type FileState, type Operation, type OperationFile } from "engine-bridge";
import { DisclosureRow } from "../ui/Disclosure";
import { Icon, type IconName, type Tone } from "../ui/Icon";
import { Rows } from "../ui/Rows";
import { fileText } from "./progress";

const looks: Record<FileState, { name: IconName; tone: Tone }> = {
  pending: { name: "circle-dashed", tone: "muted-foreground" },
  running: { name: "loader-circle", tone: "foreground" },
  done: { name: "circle-check", tone: "synced" },
  failed: { name: "circle-x", tone: "destructive" },
};

const ROW = 28;
const ERROR = 20;
const MOST = 9.5 * ROW;

/** Each file of an operation and where it stands; for a backup of every game, each game with its files one level down. */
export function FileProgress(props: {
  operation: Operation;
  /** Scrolls to the game being backed up each time this turns on. */
  shown?: boolean;
}) {
  const hasGames = computed(() => props.operation.kind === "accountBackup");
  return (
    <>
      {hasGames() ? (
        <View>
          <Rows each={props.operation.files}>{(file) => <GameRow operation={props.operation} file={file()} shown={props.shown ?? false} />}</Rows>
        </View>
      ) : (
        <FileList operation={props.operation} files={props.operation.files} />
      )}
    </>
  );
}

function GameRow(props: { operation: Operation; file: OperationFile; shown: boolean }) {
  const open = signal(false);
  let view: ViewRef | undefined;
  effect(() => {
    if (props.shown && untracked(() => props.file.state === "running")) view?.reveal({ vertical: "center", animated: false });
  });
  const isEmpty = computed(() => props.file.parts === 0);
  const row = () => (
    <>
      <StateIcon file={props.file} />
      <Text class={`flex-1 truncate text-sm ${props.file.state === "pending" ? "text-muted-foreground" : "text-foreground"}`}>{props.file.appName}</Text>
      <Text class="text-xs tabular-nums text-muted-foreground">{fileText(props.operation, props.file)}</Text>
    </>
  );
  return (
    <View ref={(node: ViewRef) => (view = node)}>
      {isEmpty() ? (
        <View class="min-h-8 flex-row items-center gap-2 pl-2 pr-7">{row()}</View>
      ) : (
        <Collapsible open={open()} reveal content={<Parts operation={props.operation} file={props.file} wanted={open()} />}>
          <DisclosureRow
            open={open()}
            onChange={(next) => {
              open.set(next);
              if (next) view?.reveal({ vertical: "start" });
            }}
            class="min-h-8 gap-2 px-2"
          >
            {row()}
          </DisclosureRow>
        </Collapsible>
      )}
      {props.file.error ? <Text class="select-text pb-1.5 pl-8 pr-2 text-xs text-destructive">{props.file.error}</Text> : null}
    </View>
  );
}

function Parts(props: { operation: Operation; file: OperationFile; wanted: boolean }) {
  const seen = () => props.wanted && `${props.operation.id} ${props.file.cloudName} ${props.file.partsEnded} ${props.file.received} ${props.file.state}`;
  const parts = resource(seen, () => Operations.parts(props.operation.id, props.file.cloudName));
  return (
    <View class="mb-1 ml-6" style={{ minHeight: Math.min(props.file.parts * ROW, MOST) }}>
      <FileList operation={props.operation} files={parts() ?? []} />
    </View>
  );
}

/** Half a row shows at the end of a long list, so that it looks like it goes on. */
function FileList(props: { operation: Operation; files: OperationFile[] }) {
  const height = () => props.files.reduce((sum, file) => sum + ROW + (file.error ? ERROR : 0), 0);
  return (
    <List each={props.files} keyExtractor={(file) => file.cloudName} estimatedItemSize={ROW} style={{ height: Math.min(height(), MOST) }}>
      {(file) => <FileRow operation={props.operation} file={file()} />}
    </List>
  );
}

function FileRow(props: { operation: Operation; file: OperationFile }) {
  return (
    <View>
      <View class="flex-row items-center gap-2 px-2" style={{ height: ROW }}>
        <StateIcon file={props.file} />
        <Text
          class={`flex-1 select-text truncate font-mono text-xs ${props.file.state === "pending" ? "text-muted-foreground" : "text-foreground"}`}
          style={{ textOverflow: "ellipsis-start" }}
        >
          {props.file.cloudName}
        </Text>
        <Text class="text-xs tabular-nums text-muted-foreground">{fileText(props.operation, props.file)}</Text>
      </View>
      {props.file.error ? (
        <Text class="select-text truncate pl-8 pr-2 text-xs text-destructive" style={{ height: ERROR }} tooltip={props.file.error}>
          {props.file.error}
        </Text>
      ) : null}
    </View>
  );
}

function StateIcon(props: { file: OperationFile }) {
  return <Icon name={looks[props.file.state].name} tone={looks[props.file.state].tone} size={14} spin={props.file.state === "running"} />;
}
