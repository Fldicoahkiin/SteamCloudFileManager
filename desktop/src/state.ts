import { computed, setColorScheme, signal } from "nsh";
import { setLocale } from "nsh/i18n";
import { Library, Operations, Settings, Steam, type CloudFile, type Game, type Operation, type Preferences, type SteamStatus } from "engine-bridge";

export type Dialog =
  | { kind: "commands" }
  | { kind: "settings" }
  | { kind: "setup" }
  | { kind: "delete"; game: Game; files: CloudFile[] };

export const games = signal<Game[] | null>(null);
export const gamesError = signal<string | null>(null);
export const gamesLoading = signal(false);
export const steam = signal<SteamStatus | null>(null);
export const preferences = signal<Preferences>({ theme: "system", language: "auto", cloudDelete: false });
export const operations = signal<Operation[]>([]);
export const selectedGame = signal<Game | null>(null);
export const showsActivity = signal(false);
export const dialog = signal<Dialog | null>(null);

export const running = computed(() => operations().filter((operation) => operation.state === "running"));

export function gameTitle(game: Game): string {
  return game.name ?? `App ${game.appId}`;
}

export async function loadGames() {
  gamesLoading.set(true);
  gamesError.set(null);
  try {
    games.set(await Library.games());
  } catch (error) {
    gamesError.set(String(error));
  }
  gamesLoading.set(false);
}

export function openGame(game: Game) {
  selectedGame.set(game);
  showsActivity.set(false);
}

export async function savePreferences(change: Partial<Preferences>) {
  const next = { ...preferences(), ...change };
  applyPreferences(next);
  await Settings.write(next);
}

function applyPreferences(next: Preferences) {
  preferences.set(next);
  setColorScheme(next.theme === "light" || next.theme === "dark" ? next.theme : "system");
  setLocale(next.language === "auto" ? null : next.language);
}

export async function refreshSteam() {
  steam.set(await Steam.status());
}

const wait = (milliseconds: number) => new Promise<void>((done) => setTimeout(done, milliseconds));

async function followSteam() {
  for (;;) {
    await refreshSteam().catch((error) => console.warn("Steam status:", error));
    await wait(4000);
  }
}

async function followOperations() {
  let revision: number | undefined;
  for (;;) {
    try {
      const list = await Operations.watch(revision);
      revision = list.revision;
      const before = running().length;
      operations.set(list.operations);
      if (running().length < before) void loadGames();
    } catch (error) {
      console.warn("Operations:", error);
      await wait(4000);
    }
  }
}

let started = false;

/** Loads the library and settings, then keeps following Steam and the running operations. */
export function start() {
  if (started) return;
  started = true;
  void loadGames();
  Settings.read().then(applyPreferences, (error) => console.warn("Settings:", error));
  void followSteam();
  void followOperations();
}
