import { Notifications, Storage, computed, locale, setColorScheme, signal } from "nsh";
import { Application, Window, windowState } from "nsh/desktop";
import { setLocale, t } from "nsh/i18n";
import {
  Dialogs,
  History,
  Library,
  Operations,
  Settings,
  Steam,
  Support,
  type CloudFile,
  type Game,
  type GameFiles,
  type GameState,
  type LocalFile,
  type Operation,
  type Preferences,
  type Release,
  type Snapshot,
  type SteamStatus,
  type SyncState,
} from "engine-bridge";
import { syncByFiles } from "./library/syncState";
import { outcomeText } from "./operations/OperationResult";
import type { SelectionKind } from "./operations/plan";
import { errorText } from "./ui/format";
import { forgetUpdate } from "./updates";

/** A change the user asked for, before they saw what it does. */
export type ChangeRequest =
  | { kind: SelectionKind; files: CloudFile[] }
  /** `folder` is where in the cloud the files go; the usual place without it. */
  | { kind: "upload"; picked: LocalFile[]; folder?: string }
  | { kind: "restore"; snapshot: Snapshot };

export type SettingsSection = "general" | "steam" | "backups" | "experiments" | "about";

/** What the user set out to do on the home page. */
export type Task = "delete" | "restore" | "upload" | "sync";

export type GameSection = "files" | "syncs" | "backups";

export type Dialog =
  | { kind: "commands" }
  | { kind: "settings"; section?: SettingsSection }
  /** `then` opens once Steam is connected. */
  | { kind: "setup"; then?: Dialog }
  | { kind: "welcome" }
  /** Which game the task is about. */
  | { kind: "task"; task: Task }
  | { kind: "locations"; game: Game }
  | { kind: "change"; game: Game; request: ChangeRequest };

export const games = signal<Game[] | null>(null);
export const gamesError = signal<string | null>(null);
/** Those among them that Steam never synced on this computer: their files are only in the cloud. */
export const unsyncedGames = signal<Game[]>([]);
export const gamesLoading = signal(false);
/** How each game is doing, by App ID; `null` until it was read once. */
export const gameStates = signal<ReadonlyMap<number, GameState> | null>(null);
/** The list shows only games in this state. */
export const shownSync = signal<SyncState | null>(null);
export const steam = signal<SteamStatus | null>(null);
export const preferences = signal<Preferences>({
  theme: "system",
  language: "auto",
  cloudChanges: false,
  ownRules: false,
  notifications: false,
  welcomed: true,
  startSteam: false,
  logFiles: true,
  backUpAfterPlaying: false,
  backUpDaily: false,
  keepRunning: false,
});
export const REPOSITORY = "https://github.com/Fldicoahkiin/SteamCloudFileManager";

/** The settings decide whether the app starts with its window. */
export const windowOpen = signal(false);
export const operations = signal<Operation[]>([]);
export const selectedGame = signal<Game | null>(null);
export const gameSection = signal<GameSection>("files");
/** The task the open game was opened for. */
export const task = signal<Task | null>(null);
export type Page = "games" | "activity" | "connection" | "rules";
/** What the main area shows; `games` is the open game, or the overview without one, and `rules` the open game's save rules. */
export const page = signal<Page>("games");
export const dialog = signal<Dialog | null>(null);
/** The operation shown in the corner. */
export const followedOperation = signal<number | null>(null);
/** A release newer than this copy. */
export const release = signal<Release | null>(null);

export function showWindow() {
  windowOpen.set(true);
  Window.get("main")?.focus();
}

export const running = computed(() => operations().filter((operation) => operation.state === "running"));

export function gameTitle(game: Game): string {
  return game.name ?? `App ${game.appId}`;
}

let gamesAsked = 0;

const byLastPlayed = (a: Game, b: Game) => (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0);

function showGames(found: Game[]) {
  const here = new Set(found.map((game) => game.appId));
  unsyncedGames.set(unsyncedGames().filter((game) => !here.has(game.appId)));
  games.set([...found, ...unsyncedGames()].sort(byLastPlayed));
  void loadGameStates();
}

export function isUnsynced(game: Game): boolean {
  return unsyncedGames().some((item) => item.appId === game.appId);
}

// Steam opens its store page some time after it is online.
const STORE_PAGE_WAITS = [5000, 30_000, 120_000];
let unsyncedAsked = 0;

/** Adds the games that only Steam's servers know. */
async function loadUnsynced(waits = STORE_PAGE_WAITS) {
  const mine = ++unsyncedAsked;
  const asked = gamesAsked;
  const userId = steam()?.userId;
  try {
    const found = await Library.unsynced();
    // By now the list may be another account's, or about to be read again.
    if (userId !== steam()?.userId) return;
    const known = new Set(unsyncedGames().map((game) => game.appId));
    unsyncedGames.set(found);
    if (asked === gamesAsked && games()) showGames(games()!.filter((game) => !known.has(game.appId)));
  } catch (error) {
    console.debug("Games only in the cloud:", error);
    const [next, ...later] = waits;
    if (next === undefined) return;
    await wait(next);
    if (mine === unsyncedAsked && steam()?.online) await loadUnsynced(later);
  }
}

/** Reads the list again, and asks Steam's servers for the games it lacks. */
export async function refreshGames() {
  await loadGames();
  if (steam()?.online) await loadUnsynced();
}

export async function loadGames() {
  const asked = ++gamesAsked;
  gamesLoading.set(true);
  gamesError.set(null);
  try {
    const found = await Library.games();
    // A later request, perhaps for another account, has the answer that counts.
    if (asked === gamesAsked) {
      showGames(found);
    }
  } catch (error) {
    if (asked === gamesAsked) gamesError.set(errorText(error));
  }
  if (asked === gamesAsked) gamesLoading.set(false);
}

// What a look at a game's files told, until Steam records something newer.
const looked = new Map<number, { files: CloudFile[]; at: number; record: SyncState }>();

function withFiles(state: GameState): GameState {
  const look = looked.get(state.appId);
  if (!look) return state;
  if (state.sync !== look.record || (state.lastSync?.time ?? 0) > look.at) {
    looked.delete(state.appId);
    return state;
  }
  return { ...state, sync: syncByFiles(state.sync, look.files) };
}

/** Takes in the files of a game as its page has just read them. Without the cloud they only stand in for a state Steam did not record. */
export function noteFiles({ appId, files, live }: GameFiles) {
  const states = gameStates();
  const state = states?.get(appId);
  if (!states || !state) return;
  const record = looked.get(appId)?.record ?? state.sync;
  if (!live && record !== "unknown") return;
  looked.set(appId, { files, at: Date.now(), record });
  gameStates.set(new Map(states).set(appId, withFiles({ ...state, sync: record })));
  if (!live) return;
  const inCloud = files.filter((file) => file.cloud);
  const totalSize = inCloud.reduce((sum, file) => sum + (file.cloud?.size ?? 0), 0);
  games.set((games() ?? []).map((game) => (game.appId === appId ? { ...game, fileCount: inCloud.length, totalSize } : game)));
}

const SYNC_CHECK = 5000;
let syncTimer: ReturnType<typeof setTimeout> | undefined;

/** Reads how every game is doing; again after a while when one is syncing. */
async function loadGameStates() {
  const ids = (games() ?? []).map((game) => game.appId);
  try {
    const states = await History.overview(ids);
    gameStates.set(new Map(states.map((state) => [state.appId, withFiles(state)])));
    clearTimeout(syncTimer);
    if (states.some((state) => state.sync === "inProgress")) syncTimer = setTimeout(() => void loadGameStates(), SYNC_CHECK);
  } catch (error) {
    console.warn("Game states:", error);
  }
}

export function openGame(game: Game, section?: GameSection) {
  selectedGame.set(game);
  page.set("games");
  task.set(null);
  if (section) gameSection.set(section);
}

/** Opens an app that Steam's local data does not list with cloud files. */
export async function openApp(appId: number) {
  openGame(await Library.find(appId), "files");
}

/** Turns the cloud sync of a game on or off, as its properties in Steam do. */
export async function switchCloud(game: Game, enabled: boolean) {
  await Steam.setGameCloud(game.appId, enabled);
  await loadGameStates();
}

const SYNC_STARTS = 1500;

/** Has Steam sync the game now. What comes of it shows as soon as Steam writes it to its log. */
export async function syncAgain(game: Game) {
  await Steam.syncAgain(game.appId);
  await wait(SYNC_STARTS);
  await loadGameStates();
}

export function openRules(game: Game) {
  selectedGame.set(game);
  dialog.set(null);
  page.set("rules");
}

export function goHome() {
  selectedGame.set(null);
  page.set("games");
  task.set(null);
}

export async function backUp(game: Game, names: string[] = []) {
  followedOperation.set(await Operations.backup(game.appId, gameTitle(game), names));
}

export async function backUpAccount() {
  // Without Steam's servers there is nothing to save of a game whose files are only there.
  const all = (games() ?? []).filter((game) => steam()?.online || !isUnsynced(game)).map((game) => ({ appId: game.appId, name: gameTitle(game) }));
  followedOperation.set(await Operations.backupAccount(all));
}

/** The operation the user asked to stop; it still ends the request it is waiting for. */
export const stopping = signal<number | null>(null);

export async function stop(operation: Operation) {
  stopping.set(operation.id);
  await Operations.cancel(operation.id);
}

export async function copyBackups(fetch: boolean) {
  followedOperation.set(await Operations.copyBackups(fetch));
}

/** Copies files into a folder the user picks, under the game's name. */
export async function saveCopies(game: Game, names: string[] = []) {
  const folder = await Dialogs.pickFolder(t("action.saveCopies"));
  if (!folder) return;
  const safe = gameTitle(game).replace(/[\\/:*?"<>|]/g, "_");
  followedOperation.set(await Operations.export(game.appId, gameTitle(game), names, `${folder}/${safe}`));
}

/** Shows what the change would do; asks for the Steam connection first when it needs one. */
export function review(game: Game, request: ChangeRequest) {
  const change: Dialog = { kind: "change", game, request };
  const needsSteam = request.kind !== "restore";
  dialog.set(needsSteam && !steam()?.online ? { kind: "setup", then: change } : change);
}

export async function pickAndUpload(game: Game) {
  const picked = await Dialogs.pickFiles(t("action.uploadFiles"));
  if (picked.length > 0) review(game, { kind: "upload", picked });
}

export async function saveReport() {
  const folder = await Dialogs.pickFolder(t("settings.reportWhere"));
  if (!folder) return null;
  const path = `${folder}/steam-cloud-file-manager-report.txt`;
  const game = selectedGame();
  await Support.saveReport(path, game ? [game.appId] : []);
  return path;
}

export async function savePreferences(change: Partial<Preferences>) {
  const next = { ...preferences(), ...change };
  await applyPreferences(next);
  await Settings.write(next);
}

export async function resetPreferences() {
  await Settings.reset();
  await applyPreferences(await Settings.read());
}

function applyPreferences(next: Preferences): Promise<void> {
  preferences.set(next);
  setColorScheme(next.theme === "light" || next.theme === "dark" ? next.theme : "system");
  setLocale(next.language === "auto" ? null : next.language);
  return Settings.useEnglish(!locale().startsWith("zh"));
}

/** Checks the connection right now instead of waiting for the engine to notice. */
export async function refreshSteam() {
  showSteam(await Steam.check());
}

function showSteam(status: SteamStatus) {
  const before = steam()?.userId;
  const synced = steam()?.syncedAt;
  const wasOnline = steam()?.online;
  steam.set(status);
  if (synced !== undefined && synced !== status.syncedAt && games()) void loadGameStates();
  if (before && status.userId && before !== status.userId) leaveAccount();
  else if (!before && status.userId && gamesError()) void loadGames();
  if (status.online && !wasOnline) void loadUnsynced();
}

// Games, files and a change waiting for confirmation all belong to the account that was signed in.
function leaveAccount() {
  goHome();
  games.set(null);
  unsyncedGames.set([]);
  gameStates.set(null);
  shownSync.set(null);
  const open = dialog();
  if (open?.kind === "change" || open?.kind === "locations" || open?.kind === "task" || (open?.kind === "setup" && open.then)) dialog.set(null);
  void loadGames();
}

const wait = (milliseconds: number) => new Promise<void>((done) => setTimeout(done, milliseconds));

let askedToStart = false;

// Once per launch: a Steam the user quit later stays closed.
async function startSteam() {
  askedToStart = true;
  await Steam.restartInDebugMode().catch((error) => console.warn("Starting Steam:", error));
}

async function followSteam() {
  let revision: number | undefined;
  for (;;) {
    try {
      const seen = await Steam.watch(revision);
      revision = seen.revision;
      showSteam(seen.status);
      if (!askedToStart && preferences().startSteam && windowOpen() && seen.status.path && !seen.status.running) void startSteam();
    } catch (error) {
      console.warn("Steam status:", error);
      await wait(4000);
    }
  }
}

async function followOperations() {
  let revision: number | undefined;
  for (;;) {
    try {
      const list = await Operations.watch(revision);
      revision = list.revision;
      const before = running().map((operation) => operation.id);
      operations.set(list.operations);
      const ended = list.operations.filter((operation) => before.includes(operation.id) && operation.state !== "running");
      if (ended.length > 0) void loadGames();
      if (preferences().remote && ended.some((operation) => madeBackup(operation, list.operations))) void Operations.copyBackups(false);
      for (const operation of ended) if (!operation.automatic) notify(operation);
    } catch (error) {
      console.warn("Operations:", error);
      await wait(4000);
    }
  }
}

// Only a new backup is worth sending: copying backups is none, and an automatic one that found nothing new names the backup before it.
function madeBackup(operation: Operation, all: Operation[]): boolean {
  if (operation.output == null || operation.kind === "export") return false;
  const isKnown = all.some((other) => other.id !== operation.id && other.kind === "backup" && other.output === operation.output);
  return !(operation.automatic && isKnown);
}

function notify(operation: Operation) {
  if (!preferences().notifications || windowState()?.focused) return;
  Notifications.show({ id: `operation:${operation.id}`, title: operation.appName || t("activity.title"), body: outcomeText(operation) }).catch(
    (error) => console.warn("Notification:", error),
  );
}

const DAY = 24 * 60 * 60 * 1000;

// Asks GitHub at most once a day, also across launches.
async function followReleases() {
  for (;;) {
    const checked = JSON.parse((await Storage.getItem("release")) ?? "null") as { at: number; found: Release | null } | null;
    const age = Date.now() - (checked?.at ?? 0);
    if (checked && age < DAY) {
      const { version } = await Support.about();
      release.set(checked.found?.version === version ? null : checked.found);
      await wait(DAY - age);
    } else {
      await checkForRelease().catch((error) => console.warn("Updates:", error));
      await wait(DAY);
    }
  }
}

export async function checkForRelease() {
  const found = (await Support.newerRelease()) ?? null;
  release.set(found);
  if (!found) forgetUpdate();
  await Storage.setItem("release", JSON.stringify({ at: Date.now(), found }));
}

// Started this soon after the computer, the app was opened at login and not by the user.
const LOGIN_TAKES = 3 * 60;

async function startsInTray(): Promise<boolean> {
  if (!preferences().keepRunning || !(await Application.launchAtLogin())) return false;
  const uptime = await Support.uptime();
  return uptime != null && uptime < LOGIN_TAKES;
}

let started = false;

/** Loads the library and settings, then keeps following Steam, the running operations and new releases. */
export function start() {
  if (started) return;
  started = true;
  // The language comes first: the engine words its errors in it.
  void Settings.read()
    .then(async (saved) => {
      if (!saved.welcomed) dialog.set({ kind: "welcome" });
      await applyPreferences(saved);
    })
    .catch((error) => console.warn("Settings:", error))
    .then(startsInTray)
    .catch(() => false)
    .then((inTray) => {
      windowOpen.set(!inTray);
      void loadGames();
      void followSteam();
    });
  void followOperations();
  void followReleases();
}
