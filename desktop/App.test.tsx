import { expect, open, test } from "nsh/test";
import type {
  CloudFile,
  FolderLink,
  Game,
  GameFiles,
  GameState,
  LinkHistory,
  LocalFile,
  Operation,
  OperationFile,
  OwnRule,
  OperationKind,
  OperationList,
  Place,
  PlannedChange,
  Preferences,
  Snapshot,
  StageStatus,
  SteamAccount,
  SteamStage,
  SteamStatus,
  SyncSession,
} from "engine-bridge";

const game: Game = { appId: 480, name: "Spacewar", fileCount: 2, totalSize: 50, installed: true, collections: [] };
const TIME = 1_700_000_000_000;

function cloudFile(name: string, change: Partial<CloudFile> = {}): CloudFile {
  const version = { size: 25, time: TIME, sha1: `sha-${name}` };
  return {
    cloudName: name,
    name,
    root: 0,
    rootName: "Default(API)",
    status: "synced",
    cloud: version,
    local: version,
    localPath: `/saves/${name}`,
    syncState: 1,
    persistState: 0,
    ...change,
  };
}

const snapshot: Snapshot = {
  path: "/backups/480/1",
  createdAt: TIME,
  reason: "manual",
  missing: [],
  files: [{ cloudName: "a.sav", path: "/backups/480/1/files/Default/a.sav", wasLocal: false, size: 20, sha1: "old", time: TIME }],
};

/** Every stage ready, or everything up to the one that is `state`. */
function stages(blocked?: Pick<StageStatus, "stage" | "state">): StageStatus[] {
  const all: SteamStage[] = ["installed", "running", "debugPort", "interface", "servers"];
  const at = blocked ? all.indexOf(blocked.stage) : all.length;
  return all.map((stage, index) => ({
    stage,
    state: index < at ? "ready" : index === at ? blocked!.state : "pending",
    checkedInMs: 2,
  }));
}

function operationFile(name: string, change: Partial<OperationFile> = {}): OperationFile {
  return { cloudName: name, size: 25, received: 0, state: "pending", bothSides: false, parts: 0, partsEnded: 0, ...change };
}

interface Setup {
  platform?: "macos" | "windows" | "linux";
  running?: boolean;
  blocked?: Pick<StageStatus, "stage" | "state">;
  link?: LinkHistory;
  steam?: Partial<SteamStatus>;
  gamesError?: string;
  preferences?: Partial<Preferences>;
  /** Why rules cannot be written for this Steam. */
  rulesProblem?: string;
  /** Why Steam does not take a change of a game's cloud switch. */
  cloudProblem?: string;
  /** Rules the user added earlier; Steam has them. */
  ownRules?: OwnRule[];
  files?: Partial<GameFiles>;
  game?: Partial<Game>;
  /** Games that only Steam's servers know. */
  unsynced?: Game[];
  /** How many times Steam has no store page to read them from. */
  unsyncedFails?: number;
  /** The version the update source has for this copy. */
  newer?: string;
  syncs?: SyncSession[];
  state?: Partial<GameState>;
  places?: Place[];
  picked?: LocalFile[];
  pickedFolder?: string;
  accounts?: SteamAccount[];
  links?: FolderLink[];
  folder?: LocalFile[];
  /** The operation a change turns into. */
  result?: Partial<Operation>;
  /** The backup of every game, as it is when the user asks for it. */
  accountBackup?: Partial<Operation>;
  /** The files of each game in it, by App ID. */
  parts?: Record<string, OperationFile[]>;
}

interface Asked {
  kind: OperationKind;
  changes: PlannedChange[];
}

async function openApp(setup: Setup = {}) {
  const asked: Asked[] = [];
  const retried: number[] = [];
  const saved: Preferences[] = [];
  const switched: string[] = [];
  const imported: string[] = [];
  const linked: string[] = [];
  const kept: unknown[][] = [];
  const unlinked: [string, boolean][] = [];
  const syncedAgain: number[] = [];
  const installed: string[] = [];
  const cancelled: number[] = [];
  let userId = "1";
  let cloudOn = true;
  let unsyncedFails = setup.unsyncedFails ?? 0;
  let ownRules: OwnRule[] = setup.ownRules ?? [];
  let list: OperationList = {
    revision: 0,
    operations: setup.running ? [{ id: 9, kind: "backup", automatic: false, appId: 480, appName: "Spacewar", state: "running", steps: [], files: [] }] : [],
  };
  const steamStatus = (): SteamStatus => ({
    path: "/steam",
    userId,
    userName: "Ada",
    running: true,
    reachable: true,
    online: true,
    waitsForSignIn: false,
    port: 8080,
    stages: stages(setup.blocked),
    cloudEnabled: true,
    syncedAt: TIME,
    ...setup.steam,
  });
  const app = await open("./App.tsx", {
    platform: setup.platform ?? "macos",
    width: 1200,
    height: 800,
    clock: {},
    modules: {
      "nsh/updater": {
        checkForUpdate: async () => (setup.newer ? { version: setup.newer, url: "https://example.com/release", canInstall: true } : null),
        downloadUpdate: async () => {},
        installAndRestart: async () => void installed.push("now"),
        installOnQuit: async () => void installed.push("onQuit"),
      },
      "engine-bridge": {
        "Library.games": async () => {
          if (setup.gamesError) throw new Error(setup.gamesError);
          return [{ ...game, ...setup.game }];
        },
        "Library.files": async (appId: number) => ({
          appId,
          live: true,
          files: [cloudFile("a.sav"), cloudFile("b.sav")],
          ...setup.files,
        }),
        "Library.unsynced": async () => {
          if (unsyncedFails-- > 0) throw new Error("no store page");
          return setup.unsynced ?? [];
        },
        "Library.find": async (appId: number) => ({ appId, name: "Unlisted", fileCount: 0, totalSize: 0, installed: false, collections: [] }),
        "Library.places": async () => setup.places ?? [],
        "Steam.check": async () => steamStatus(),
        "Steam.setSeen": () => {},
        "Steam.watch": async (revision: number | null) => {
          const status = steamStatus();
          if (revision === status.syncedAt) throw new Error("no change");
          return { revision: status.syncedAt, status };
        },
        "Steam.linkHistory": async () => setup.link ?? { onlineSince: TIME, server: "cmp1.steamserver.net:443", transport: "WebSocket", outages: [] },
        "Steam.gameCloud": async () => ({ available: true, enabled: cloudOn }),
        "Steam.setGameCloud": async (_app: number, enabled: boolean) => {
          if (setup.cloudProblem) throw new Error(setup.cloudProblem);
          cloudOn = enabled;
        },
        "Steam.syncAgain": async (appId: number) => void syncedAgain.push(appId),
        "Steam.debugCommand": async () => "steam -cef-enable-debugging",
        "Steam.accounts": async () => (setup.accounts ?? []).map((account) => ({ ...account, current: account.userId === userId })),
        "Steam.switchAccount": async (next: string) => {
          switched.push(next);
          userId = next;
        },
        "Settings.read": async () => ({
          theme: "system",
          language: "en",
          cloudChanges: true,
          ownRules: false,
          notifications: false,
          welcomed: true,
          startSteam: false,
          logFiles: true,
          backUpAfterPlaying: false,
          backUpDaily: false,
          keepRunning: false,
          ...setup.preferences,
        }),
        "Settings.write": async (preferences: Preferences) => void saved.push(preferences),
        "Settings.useEnglish": async () => {},
        "Settings.folders": async () => ({ backups: "/backups", customBackups: false, logs: "/logs", config: "/config" }),
        "Support.about": async () => ({ version: "1.0.0", managed: false }),
        "Support.newerRelease": async () => (setup.newer ? { version: setup.newer, url: "https://example.com/release" } : null),
        "Support.uptime": async () => 86400,
        "Locations.read": async () => ({
          remoteFolder: "/steam/480/remote",
          remoteExists: true,
          rules: [
            { root: "MacHome", path: "Saves", pattern: "*.sav", recursive: false, platforms: ["macos"], applies: true, folder: "/Users/ada/Saves", exists: true },
            { root: "WinMyDocuments", path: "Saves", pattern: "*", recursive: true, platforms: ["windows"], applies: false, exists: false },
          ],
          quota: 1024 * 1024,
          maxFiles: 10,
          raw: '"ufs" {}',
        }),
        "Locations.ownRules": async () => ({ rules: ownRules, overrides: [], pending: ownRules !== setup.ownRules && ownRules.length > 0, problem: setup.rulesProblem }),
        "Locations.saveOwnRules": async (_app: number, rules: OwnRule[]) => void (ownRules = rules),
        "Locations.preview": async (_app: number, rule: OwnRule) => ({
          folder: `/games/spacewar/${rule.path}`,
          exists: true,
          cloudFolder: `%GameInstall%${rule.path}/`,
          files: ["1.sav", "2.sav", "notes.txt"]
            .filter((name) => rule.pattern === "*" || name.endsWith(rule.pattern.slice(1)))
            .map((name) => ({ cloudName: `%GameInstall%${rule.path}/${name}`, size: 10, time: TIME })),
        }),
        "Locations.ruleAt": async (_app: number, folder: string) =>
          folder.startsWith("/games/spacewar/") ? { root: "App Install Directory", path: folder.slice(16), pattern: "*", recursive: true, platforms: [] } : null,
        "Dialogs.pickFolder": async () => setup.pickedFolder ?? null,
        "Locations.gamesWithOwnRules": async () => [],
        "Locations.links": async () => setup.links ?? [],
        "Locations.files": async () => setup.folder ?? [],
        "Locations.link": async (...link: unknown[]) => void kept.push(link),
        "Locations.linkCommands": async () => ({ make: "ln -s '/a' '/b'", remove: "rm '/b'" }),
        "Locations.unlink": async (_app: number, id: string, forget: boolean) => void unlinked.push([id, forget]),
        "Locations.relink": async (_app: number, id: string) => void linked.push(id),
        "Locations.importRules": async (_app: number, path: string) => {
          imported.push(path);
          return 1;
        },
        "Dialogs.pickFiles": async () => setup.picked ?? [],
        "History.syncs": async () => setup.syncs ?? [],
        "History.overview": async (ids: number[]) => ids.map((appId) => ({ appId, sync: cloudOn ? ("synchronized" as const) : ("disabled" as const), lastBackup: TIME, ...setup.state })),
        "History.snapshots": async () => [snapshot],
        "Operations.watch": async (revision: number | null) => {
          // A test waits for every answer, so this one cannot stay open until something changes: the app asks again later.
          if (revision === list.revision) throw new Error("no change");
          return list;
        },
        "Operations.change": async (kind: OperationKind, _app: number, _name: string, changes: PlannedChange[]) => {
          asked.push({ kind, changes });
          const operation: Operation = {
            id: 1,
            kind,
            appId: 480,
            appName: "Spacewar",
            state: "done",
            automatic: false,
            steps: [],
            files: changes.map((change) => operationFile(change.cloudName, { state: "done" })),
            ...setup.result,
          };
          list = { revision: 1, operations: [operation] };
          return 1;
        },
        "Operations.backupAccount": async () => {
          const operation: Operation = { id: 2, kind: "accountBackup", appId: 0, appName: "", state: "running", automatic: false, steps: [], files: [], ...setup.accountBackup };
          list = { revision: 2, operations: [operation] };
          return 2;
        },
        "Operations.parts": async (_id: number, name: string) => setup.parts?.[name] ?? [],
        "Operations.cancel": async (id: number) => void cancelled.push(id),
        "Operations.retry": async (id: number) => {
          retried.push(id);
          return id;
        },
      },
    },
  });
  /** Moves the operation on, as the engine does while it works. */
  const advance = (change: Partial<Operation>) => {
    list = { revision: list.revision + 1, operations: list.operations.map((operation) => ({ ...operation, ...change })) };
  };
  return { app, asked, retried, saved, switched, imported, linked, kept, unlinked, syncedAgain, installed, cancelled, advance, ruled: () => ownRules };
}

async function openGame(setup: Setup = {}) {
  const opened = await openApp(setup);
  await opened.app.press("Spacewar");
  return opened;
}

test("a Steam that waits for a sign-in is not said to reconnect by itself", async () => {
  const { app } = await openApp({ steam: { online: false, waitsForSignIn: true }, blocked: { stage: "servers", state: "signInNeeded" } });
  await app.press("label:/^Steam: /");
  expect(app.shows("Steam waits for you to sign in")).toBe(true);
  expect(app.shows("Steam usually reconnects by itself within a few minutes.")).toBe(false);
  expect(app.shows("Check Network")).toBe(false);
});

test("the games are read once someone signs in to a Steam that had no account", async () => {
  const setup: Setup = { gamesError: "No signed-in Steam account was found", steam: { userId: undefined, userName: undefined, online: false } };
  const { app } = await openApp(setup);
  expect(app.shows("No signed-in Steam account was found")).toBe(true);
  expect(app.shows("Reading backups…")).toBe(false);
  setup.gamesError = undefined;
  setup.steam = { syncedAt: TIME + 1 };
  await app.clock!.runFor(4000);
  expect(app.shows("Spacewar")).toBe(true);
});

test("changing the cloud is not offered while the experiment is off", async () => {
  const { app } = await openGame({ preferences: { cloudChanges: false } });
  await app.press("label:Select b.sav");
  expect(app.shows("Back Up")).toBe(true);
  expect(app.shows("Delete from Cloud…")).toBe(false);
  expect(app.shows("label:Upload Files…")).toBe(false);
});

test("only the confirmed file is deleted, and the result says so", async () => {
  const { app, asked } = await openGame();
  await app.press("label:Select b.sav");
  await app.press("Delete from Cloud…");
  expect(app.shows("Deletes 1 file (25 B). No computer can download it afterwards.")).toBe(true);
  expect(asked).toEqual([]);

  await app.press("Back Up and Delete");

  expect(asked[0].kind).toBe("cloudDelete");
  expect(asked[0].changes).toMatchObject([{ cloudName: "b.sav", cloudSeen: "sha-b.sav", cloud: "delete", local: null }]);
  await app.clock!.runFor(4000);
  await app.waitFor("text:Deleted 1 file from Steam Cloud. The cloud was checked again.");
});

test("the local copy goes to the trash only when asked", async () => {
  const { app, asked } = await openGame();
  await app.press("label:Select b.sav");
  await app.press("Delete from Cloud…");
  await app.press("label:Also move the files on this computer to the Trash");
  await app.press("Back Up and Delete");
  expect(asked[0].changes[0].local).toBe("trash");
  expect(asked[0].changes[0].localSeen).toEqual({ size: 25, time: TIME });
});

test("a failed backup is reported as nothing changed and can be tried again", async () => {
  const { app, retried } = await openGame({
    result: {
      state: "failed",
      files: [operationFile("b.sav")],
      steps: [
        { kind: "check", state: "done", done: 0, total: 0, calls: 0, facts: [] },
        { kind: "backup", state: "failed", done: 0, total: 1, calls: 0, facts: [], error: "disk full" },
        { kind: "delete", state: "skipped", done: 0, total: 0, calls: 0, facts: [] },
      ],
    },
  });
  await app.press("label:Select b.sav");
  await app.press("Delete from Cloud…");
  await app.press("Back Up and Delete");
  await app.clock!.runFor(4000);
  await app.waitFor("text:The backup did not succeed, so nothing was changed.");
  expect(app.shows("disk full")).toBe(true);
  await app.press("Try the Rest Again");
  expect(retried).toEqual([1]);
});

test("without debug mode a change asks for the connection first, then goes on", async () => {
  const { app } = await openGame({ steam: { reachable: false, online: false }, blocked: { stage: "debugPort", state: "noDebugMode" }, files: { live: false, liveError: "refused" } });
  expect(app.shows("Showing Steam's record of its last sync")).toBe(true);
  await app.press("label:Select b.sav");
  await app.press("Delete from Cloud…");
  expect(app.shows("Steam is not in debug mode")).toBe(true);
  expect(app.shows("Restart Steam")).toBe(true);
  expect(app.shows("Continue")).toBe(true);
});

test("while Steam waits for a sign-in, a change says so and offers no restart", async () => {
  const { app } = await openGame({ steam: { online: false, waitsForSignIn: true }, blocked: { stage: "servers", state: "signInNeeded" }, files: { live: false, liveError: "offline" } });
  await app.press("label:Select b.sav");
  await app.press("Delete from Cloud…");
  expect(app.shows("Type your password in Steam's window, or scan the code.")).toBe(true);
  expect(app.shows("Restart Steam")).toBe(false);
});

test("link rules from a file are listed for the user to check", async () => {
  const { app, imported } = await openGame({ picked: [{ path: "/rules/links-480.json", name: "links-480.json", size: 10 }] });
  await app.press("label:Save Locations");
  await app.press("Import Rules…");
  expect(imported).toEqual(["/rules/links-480.json"]);
  expect(app.shows("1 link added. Check its folder, then link it.")).toBe(true);
});

test("a listed link is made only after saying what becomes a link", async () => {
  const { app, linked } = await openGame({
    links: [{ id: "1", localFolder: "/Users/ada/mods", cloudFolder: "mods", filesInSteam: true, state: "missing" }],
  });
  await app.press("label:Save Locations");
  await app.press("Link…");
  expect(app.shows("/Users/ada/mods becomes a link to “mods” in Steam's cloud folder, and what is saved there goes into Steam's folder. This only works while it is empty or does not exist.")).toBe(true);
  expect(linked).toEqual([]);
  await app.press("Link");
  expect(linked).toEqual(["1"]);
});

test("without Steam the list says what to do instead of the engine's error", async () => {
  const { app } = await openApp({
    steam: { path: undefined, running: false, reachable: false, online: false },
    gamesError: "no Steam folder",
  });
  expect(app.shows("Steam not found")).toBe(true);
  expect(app.shows("Install Steam and sign in once. If it is in an unusual place, choose its folder.")).toBe(true);
  expect(app.shows("no Steam folder")).toBe(false);
});

test("an open dialog has the keys to itself", async () => {
  const { app } = await openGame();
  await app.press("a.sav");
  await app.press("label:Select b.sav");
  await app.keyboard.press("mod+,");
  await app.keyboard.press("delete");
  expect(app.shows("Appearance")).toBe(true);
  await app.keyboard.press("escape");
  await app.clock!.runFor(500);
  expect(app.shows("Appearance")).toBe(false);
  expect(app.shows("1 file selected · 25 B")).toBe(true);
  await app.keyboard.press("escape");
  expect(app.shows("1 file selected · 25 B")).toBe(false);
});

test("a file that is only on this computer is added to the cloud, not put over anything", async () => {
  const { app, asked } = await openGame({ files: { files: [cloudFile("a.sav", { status: "localOnly", cloud: undefined })] } });
  await app.press("a.sav");
  await app.press("Upload to the Cloud…");
  expect(app.shows("Adds 1 file (25 B).")).toBe(true);
  await app.press("Upload");
  expect(asked[0].changes).toMatchObject([{ cloudName: "a.sav", cloudSeen: null, cloud: "upload" }]);
});

test("a file that is only on this computer is deleted here, without the experiment and without a word to the cloud", async () => {
  const { app, asked } = await openGame({
    preferences: { cloudChanges: false },
    files: { files: [cloudFile("a.sav"), cloudFile("old.sav", { status: "localOnly", cloud: undefined })] },
  });
  await app.press("label:Select old.sav");
  await app.press("Delete from This Computer…");
  expect(app.shows("Moves 1 file (25 B) to the Trash.")).toBe(true);
  await app.press("Back Up and Delete");
  expect(asked[0].kind).toBe("localDelete");
  expect(asked[0].changes).toMatchObject([{ cloudName: "old.sav", cloudSeen: null, cloud: null, local: "trash" }]);
});

test("the list has the size of each side, and one size while the details are open", async () => {
  const { app } = await openGame({
    files: { files: [cloudFile("a.sav", { status: "different", cloud: { size: 70, time: TIME, sha1: "new" }, local: { size: 30, time: TIME, sha1: "old" } })] },
  });
  expect(app.shows("Cloud size")).toBe(true);
  expect(app.shows("70 B")).toBe(true);
  expect(app.shows("30 B")).toBe(true);
  await app.press("a.sav");
  expect(app.shows("Cloud size")).toBe(false);
});

test("a game says how long it was played, and is found by its collection", async () => {
  const { app } = await openGame({ game: { playTime: 75_600_000, collections: ["Space games"] } });
  expect(app.shows("App 480 · Installed · Played 21 h · Collections: Space games")).toBe(true);
  await app.type("label:Search games or App ID", "space g");
  expect(app.shows("No matching games")).toBe(false);
});

test("games with files only in the cloud are listed, and say so", async () => {
  const { app } = await openApp({ unsynced: [{ appId: 105600, name: "Terraria", fileCount: 1, totalSize: 9000, installed: false, collections: [] }] });
  await app.press("Terraria");
  expect(app.shows("Steam never synced this game on this computer. Its files are only in the cloud.")).toBe(true);
});

test("games only in the cloud appear once Steam has its store page open", async () => {
  const { app } = await openApp({ unsyncedFails: 1, unsynced: [{ appId: 105600, name: "Terraria", fileCount: 1, totalSize: 9000, installed: false, collections: [] }] });
  expect(app.shows("Terraria")).toBe(false);
  await app.clock!.runFor(5000);
  expect(app.shows("Terraria")).toBe(true);
});

test("a game whose sync failed can be synced again", async () => {
  const { app, syncedAgain } = await openGame({ state: { sync: "failed" } });
  await app.press("Sync Again");
  expect(syncedAgain).toEqual([480]);
});

test("a link to a typed folder can be saved without making it", async () => {
  const { app, kept } = await openGame();
  await app.press("label:Save Locations");
  await app.press("Link a Folder…");
  await app.type("label:Folder on this computer", "/Users/ada/mods");
  await app.press("Save for Later");
  expect(kept).toEqual([[480, "/Users/ada/mods", "mods", false, false]]);
});

test("a link is taken away and stays in the list, and its command can be copied", async () => {
  const { app, unlinked } = await openGame({ links: [{ id: "1", localFolder: "/mods", cloudFolder: "mods", filesInSteam: false, state: "linked" }] });
  await app.press("label:Save Locations");
  await app.press("label:More for /mods");
  await app.chooseMenuItem("Copy Command > Make the Link");
  expect(app.clipboard()).toBe("ln -s '/a' '/b'");
  await app.press("label:More for /mods");
  await app.chooseMenuItem("Remove the Link, Keep It in the List");
  expect(unlinked).toEqual([["1", false]]);
});

test("an upload warns about a large file and about more than the game's space", async () => {
  const { app } = await openGame({ picked: [{ path: "/new/big.sav", name: "big.sav", size: 101 * 1024 * 1024 }] });
  await app.press("label:Upload Files…");
  expect(app.shows("Larger than 100 MB: big.sav. Steam lets a game write at most 100 MB at once and may not take it.")).toBe(true);
  expect(app.shows("With these files the game would use 101.0 MB of its 1.0 MB in the cloud. Steam may refuse them.")).toBe(true);
});

test("an upload tells how fast it went", async () => {
  const { app } = await openGame({
    files: { files: [cloudFile("a.sav", { status: "localNewer" })] },
    result: {
      files: [operationFile("a.sav", { size: 4096, received: 4096, state: "done" })],
      steps: [{ kind: "upload", state: "done", startedAt: TIME, finishedAt: TIME + 2000, done: 1, total: 1, calls: 0, facts: [] }],
    },
  });
  await app.press("a.sav");
  await app.press("Use the Local Version…");
  await app.press("Back Up and Upload");
  await app.clock!.runFor(4000);
  expect(app.shows("1 of 1 files · 4.0 KB of 4.0 KB · 2.0 KB/s on average")).toBe(true);
});

test("a newer version is downloaded, then installed when the user says so", async () => {
  const { app, installed } = await openApp({ newer: "9.0.0" });
  await app.press("Version 9.0.0 is available");
  expect(app.shows("Version 9.0.0 is available.")).toBe(true);
  await app.press("Download Update");
  expect(app.shows("Version 9.0.0 is downloaded and checked.")).toBe(true);
  expect(installed).toEqual([]);
  await app.press("Restart and Install");
  expect(installed).toEqual(["now"]);
});

test("an update does not restart the app in the middle of an operation", async () => {
  const { app, installed } = await openApp({ newer: "9.0.0", running: true });
  await app.press("Version 9.0.0 is available");
  await app.press("Download Update");
  await app.press("Install on Quit");
  expect(installed).toEqual(["onQuit"]);
  expect(app.shows("Version 9.0.0 is installed when you quit the app.")).toBe(true);
});

test("a right click on one of the selected files offers what fits them, with how many", async () => {
  const { app, asked } = await openGame({
    files: { files: [cloudFile("a.sav"), cloudFile("b.sav", { status: "cloudOnly", local: undefined }), cloudFile("c.sav", { status: "localOnly", cloud: undefined })] },
  });
  await app.press("label:Select a.sav");
  await app.press("label:Select b.sav");
  await app.press("label:Select c.sav");
  await app.rightClick("text:a.sav");
  const labels = app.menu()!.map((entry) => entry.label);
  expect(labels).toContain("Back Up 3 Files");
  expect(labels).toContain("Download 1 File to This Computer…");
  expect(labels).toContain("Upload 1 File to the Cloud…");
  await app.chooseMenuItem("Delete 2 Files from Cloud…");
  await app.press("Back Up and Delete");
  expect(asked[0].changes.map((change) => change.cloudName)).toEqual(["a.sav", "b.sav"]);
});

test("a right click on a file that is not selected is about that file alone", async () => {
  const { app } = await openGame({ preferences: { cloudChanges: false } });
  await app.press("label:Select a.sav");
  await app.rightClick("text:b.sav");
  const labels = app.menu()!.map((entry) => entry.label);
  expect(labels).toContain("Back Up");
  expect(labels).toContain("Copy > Cloud name");
  expect(labels.some((label) => label.startsWith("Delete"))).toBe(false);
  await app.chooseMenuItem("Turn On Uploading and Deleting…");
  expect(app.shows("Allow changes to Steam Cloud")).toBe(true);
});

test("a game in the list has its actions in a right click, without opening it", async () => {
  const { app } = await openApp();
  await app.rightClick("text:Spacewar");
  await app.chooseMenuItem("Save Locations…");
  expect(app.shows("/Users/ada/Saves")).toBe(true);
});

test("the cloud sync of a game is switched off and on again from its page", async () => {
  const { app } = await openGame();
  await app.press("label:Cloud sync");
  expect(app.shows("Steam Cloud is off for this game, so its saves stay on this computer. What the cloud has already is kept.")).toBe(true);
  await app.press("label:Cloud sync");
  expect(app.shows("Cloud off")).toBe(false);
});

test("a cloud switch that Steam does not change says so", async () => {
  const { app } = await openGame({ cloudProblem: "Steam did not change the switch" });
  await app.press("label:Cloud sync");
  expect(app.shows("Steam did not change the switch")).toBe(true);
  expect(app.shows("Cloud off")).toBe(false);
});

test("the summary and the list follow the files in the cloud, not Steam's older record", async () => {
  const { app } = await openGame({ files: { files: [cloudFile("a.sav"), cloudFile("b.sav", { status: "cloudNewer", cloud: { size: 75, time: TIME, sha1: "new" } })] } });
  expect(app.shows("Newer in the cloud")).toBe(true);
  expect(app.shows("2 files · 100 B")).toBe(true);
});

test("without a state from Steam the files say how the game is doing, even offline", async () => {
  const { app } = await openGame({ state: { sync: "unknown" }, files: { live: false, liveError: "refused" } });
  expect(app.shows("No record")).toBe(false);
});

test("saves that belong to another system do not make a game look out of date", async () => {
  const { app } = await openGame({ files: { files: [cloudFile("a.sav"), cloudFile("b.sav", { status: "cloudOnly", local: undefined, localPath: undefined })] } });
  expect(app.shows("Newer in the cloud")).toBe(false);
});

test("a folder is selected with everything below it, and can be closed", async () => {
  const { app, asked } = await openGame({
    files: { files: [cloudFile("saves/one/a.sav"), cloudFile("saves/one/deep/b.sav"), cloudFile("saves/two/c.sav")] },
  });
  await app.press("label:Select everything in one");
  expect(app.shows("2 files selected · 50 B")).toBe(true);
  await app.press("text:two");
  expect(app.shows("c.sav")).toBe(false);
  await app.press("Delete from Cloud…");
  await app.press("Back Up and Delete");
  expect(asked[0].changes.map((change) => change.cloudName)).toEqual(["saves/one/a.sav", "saves/one/deep/b.sav"]);
});

test("a file can be left out of an upload, and another given its own path in the cloud", async () => {
  const picked = ["1.sav", "2.sav", "3.sav"].map((name) => ({ path: `/new/${name}`, name, size: 5, time: TIME }));
  const { app, asked } = await openGame({ picked });
  await app.press("label:Upload Files…");
  await app.press("label:Leave out 1.sav");
  await app.press("label:Change the path in the cloud >> nth=0");
  await app.clear("label:Path in the cloud");
  await app.type("label:Path in the cloud", "3.sav");
  expect(app.shows("Two files have the same path in the cloud. Change one of them.")).toBe(true);
  await app.clear("label:Path in the cloud");
  await app.type("label:Path in the cloud", "slot/new.sav");
  await app.press("Upload");
  expect(asked[0].changes).toMatchObject([
    { cloudName: "slot/new.sav", source: "/new/2.sav" },
    { cloudName: "3.sav", source: "/new/3.sav" },
  ]);
});

test("an upload goes where this system keeps its saves, not where most files are", async () => {
  const { app } = await openGame({
    picked: [{ path: "/new/1.sav", name: "1.sav", size: 5, time: TIME }],
    files: {
      files: [
        cloudFile("%WinMyDocuments%Saves/a.sav", { rootName: "WinMyDocuments" }),
        cloudFile("%WinMyDocuments%Saves/b.sav", { rootName: "WinMyDocuments" }),
        cloudFile("%MacHome%Saves/a.sav", { rootName: "MacHome" }),
      ],
    },
  });
  await app.press("label:Upload Files…");
  expect(app.shows("%MacHome%Saves/1.sav")).toBe(true);
});

test("an app that is not in the list is opened by its number", async () => {
  const { app } = await openApp();
  await app.type("label:Search games or App ID", "12345");
  await app.press("Open App 12345");
  expect(app.shows("Unlisted")).toBe(true);
  expect(app.shows("a.sav")).toBe(true);
});

test("pressing a state lists only the files in it", async () => {
  const { app } = await openGame({ files: { files: [cloudFile("a.sav"), cloudFile("b.sav", { status: "cloudNewer" })] } });
  await app.press("text:Cloud newer >> nth=0");
  expect(app.shows("a.sav")).toBe(false);
  expect(app.shows("b.sav")).toBe(true);
});

test("one file of a backup can be restored alone", async () => {
  const { app, asked } = await openGame({
    places: [{ cloudName: "a.sav", isSave: true, path: "/saves/a.sav" }],
  });
  await app.press("Backups");
  await app.press(`text:${new Date(TIME).toLocaleString("en", { dateStyle: "medium", timeStyle: "medium" })}`);
  await app.rightClick("text:a.sav");
  await app.chooseMenuItem("Restore Only This File…");
  await app.press("Restore");
  expect(asked[0].changes.map((change) => change.cloudName)).toEqual(["a.sav"]);
});

test("a search with a star is about the whole file name", async () => {
  const { app } = await openGame({ files: { files: [cloudFile("slot/a.sav"), cloudFile("slot/a.sav.bak"), cloudFile("notes.txt")] } });
  await app.type("label:Search files or folders", "*.sav");
  expect(app.shows("a.sav")).toBe(true);
  expect(app.shows("a.sav.bak")).toBe(false);
  expect(app.shows("notes.txt")).toBe(false);
});

test("deleting a file with unsynced changes says that Steam uploads it again, until the local one goes too", async () => {
  const { app } = await openGame({ files: { files: [cloudFile("a.sav", { status: "localNewer" }), cloudFile("b.sav")] } });
  await app.press("label:Select a.sav");
  await app.press("label:Select b.sav");
  await app.press("Delete from Cloud…");
  const warning = "text:/^1 file has changes on this computer/";
  expect(app.shows(warning)).toBe(true);
  await app.press("label:/^Also move the files on this computer/");
  expect(app.shows(warning)).toBe(false);
});

test("files hidden by a search are not acted on", async () => {
  const { app, asked } = await openGame();
  await app.press("label:Select a.sav");
  await app.press("label:Select b.sav");
  await app.type("label:Search files or folders", "b.sav");
  await app.press("Delete from Cloud…");
  await app.press("Back Up and Delete");
  expect(asked[0].changes.map((change) => change.cloudName)).toEqual(["b.sav"]);
});

test("a backup of every game shows each game, and each file of a game one level down", async () => {
  const { app, cancelled, advance } = await openApp({
    accountBackup: {
      steps: [
        { kind: "check", state: "done", startedAt: TIME, finishedAt: TIME, done: 2, total: 2, calls: 0, facts: [] },
        { kind: "backup", state: "running", done: 1, total: 3, calls: 0, facts: [] },
      ],
      files: [
        operationFile("480", { appName: "Spacewar", size: 100, received: 60, state: "running", parts: 2, partsEnded: 1 }),
        operationFile("730", { appName: "Counter-Strike 2", size: 100, parts: 1 }),
      ],
    },
    parts: {
      "480": [
        operationFile("done.sav", { size: 50, received: 50, state: "done", origin: "kept" }),
        operationFile("large.sav", { size: 50, received: 10, state: "running" }),
      ],
    },
  });
  await app.press("Back Up All Games");
  await app.clock!.runFor(4000);
  await app.waitFor("text:Backing up all games…");
  expect(app.shows("1 of 3 files · 60 B of 200 B")).toBe(true);
  expect(app.shows("Counter-Strike 2")).toBe(false);

  await app.press("text:Backing up all games…");
  await app.waitFor("Counter-Strike 2");
  expect(app.shows("1 of 2 files")).toBe(true);
  await app.press("text:1 of 2 files");
  await app.waitFor("large.sav");
  expect(app.shows("Already backed up · 50 B")).toBe(true);
  expect(app.shows("10 B of 50 B")).toBe(true);

  // What the user opened stays open while the backup goes on.
  advance({
    files: [
      operationFile("480", { appName: "Spacewar", size: 100, received: 80, state: "running", parts: 2, partsEnded: 1 }),
      operationFile("730", { appName: "Counter-Strike 2", size: 100, parts: 1 }),
    ],
  });
  await app.clock!.runFor(5000);
  await app.waitFor("1 of 3 files · 80 B of 200 B");
  expect(app.shows("large.sav")).toBe(true);

  await app.press("Stop");
  expect(cancelled).toEqual([2]);
  expect(app.shows("Stopping…")).toBe(true);
});

test("the corner shows a running backup, except beside the activity page that has it already", async () => {
  const { app } = await openApp({ accountBackup: { files: [operationFile("480", { appName: "Spacewar", state: "running" })] } });
  await app.press("Back Up All Games");
  await app.clock!.runFor(4000);
  expect(app.shows("label:Close")).toBe(true);
  await app.press("Activity");
  expect(app.shows("label:Close")).toBe(false);
});

test("the record of a backup tells how much it holds and how long it took", async () => {
  const { app } = await openApp({
    accountBackup: {
      state: "done",
      finishedAt: 37_002,
      files: [operationFile("480", { appName: "Spacewar", size: 100, received: 100, state: "done", parts: 2, partsEnded: 2 })],
    },
  });
  await app.press("Back Up All Games");
  await app.press("Activity");
  const started = new Date(2).toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });
  await app.waitFor(`${started} · 2 files · 100 B · 37 s`);
});

test("a backup is restored to both sides as they were seen", async () => {
  const { app, asked } = await openGame({
    places: [{ cloudName: "a.sav", isSave: true, path: "/saves/a.sav", file: { size: 25, time: TIME, sha1: "sha-a.sav" } }],
  });
  await app.press("Backups");
  await app.press("Restore…");
  await app.press("Restore");
  expect(asked[0]).toEqual({
    kind: "restore",
    changes: [
      {
        cloudName: "a.sav",
        cloudSeen: "sha-a.sav",
        localSeen: { size: 25, time: TIME },
        cloud: "upload",
        local: "write",
        source: "/backups/480/1/files/Default/a.sav",
        sourceSha1: "old",
        sourceTime: null,
      },
    ],
  });
});

test("a side that already holds the version of a backup is left alone", async () => {
  const { app, asked } = await openGame({
    places: [{ cloudName: "a.sav", isSave: true, path: "/saves/a.sav", file: { size: 25, time: TIME, sha1: "old" } }],
  });
  await app.press("Backups");
  await app.press("Restore…");
  expect(app.shows("Not touched.")).toBe(true);
  await app.press("Restore");
  expect(asked[0].changes).toMatchObject([{ cloud: "upload", local: null }]);
});

test("the files are read again when Steam has moved some", async () => {
  const setup: Setup = { files: { files: [cloudFile("a.sav", { status: "cloudOnly" })] } };
  const { app } = await openGame(setup);
  expect(app.shows("Cloud only")).toBe(true);
  setup.files = { files: [cloudFile("a.sav")] };
  setup.state = { lastChange: { time: TIME + 1000, outcome: "synced", conflict: false, offline: false, events: [] } };
  setup.steam = { syncedAt: TIME + 1000 };
  await app.clock!.runFor(4000);
  expect(app.shows("Cloud only")).toBe(false);
});

test("while the experiment is off a backup is restored to this computer only", async () => {
  const { app, asked } = await openGame({
    preferences: { cloudChanges: false },
    places: [{ cloudName: "a.sav", isSave: true, path: "/saves/a.sav" }],
  });
  await app.press("Backups");
  await app.press("Restore…");
  await app.press("Restore");
  expect(asked[0].changes).toMatchObject([{ cloud: null, local: "write", localSeen: null }]);
});

test("a file that is no save of the game is not restored", async () => {
  const { app } = await openGame({ places: [{ cloudName: "a.sav", isSave: false, path: "/Users/ada/.zshrc" }] });
  await app.press("Backups");
  await app.press("Restore…");
  expect(app.shows("Some files are not saves of this game and are left out.")).toBe(true);
  expect(app.enabled("Restore")).toBe(false);
});

test("uploaded files go to the folder most files are in and say what they replace", async () => {
  const { app, asked } = await openGame({
    files: { files: [cloudFile("%GameInstall%Saves/1.sav"), cloudFile("%GameInstall%Saves/2.sav"), cloudFile("top.sav")] },
    picked: [
      { path: "/desktop/2.sav", name: "2.sav", size: 5, time: TIME },
      { path: "/desktop/3.sav", name: "3.sav", size: 5, time: TIME },
    ],
  });
  await app.press("label:Upload Files…");
  expect(app.shows("Adds 1 files and replaces 1 (10 B).")).toBe(true);
  await app.press("Upload");
  expect(asked[0].changes).toMatchObject([
    { cloudName: "%GameInstall%Saves/2.sav", cloudSeen: "sha-%GameInstall%Saves/2.sav", source: "/desktop/2.sav" },
    { cloudName: "%GameInstall%Saves/3.sav", cloudSeen: null, source: "/desktop/3.sav" },
  ]);
});

test("the overview says which games have no backup and which sync failed, and opens that sync", async () => {
  const { app } = await openApp({
    state: { sync: "failed", lastBackup: undefined, lastSync: { time: TIME, outcome: "failed", conflict: false, offline: false, events: [] } },
  });
  expect(app.shows("1 game has no backup yet")).toBe(true);
  expect(app.shows("Spacewar: Sync failed")).toBe(true);
  await app.press("Why?");
  expect(app.shows("What Steam did, read from cloud_log.txt")).toBe(true);
});

test("a game with its cloud sync off says that nothing was synced", async () => {
  const { app } = await openGame({
    syncs: [{ startedAt: TIME, finishedAt: TIME, trigger: "AC Exit,Sync Disabled", outcome: "off", conflict: false, offline: false, events: [], lines: [] }],
  });
  await app.press("Sync history");
  expect(app.shows("Not synced: Steam Cloud was off for this game")).toBe(true);
  expect(app.shows("Steam's last sync went well")).toBe(false);
});

test("a sync state on the overview lists only the games in it", async () => {
  const { app } = await openApp({ state: { sync: "changesInCloud" } });
  await app.press("Newer in the cloud");
  expect(app.shows("Only: Newer in the cloud")).toBe(true);
  expect(app.shows("Spacewar")).toBe(true);
  await app.press("label:Show all games");
  expect(app.shows("Only: Newer in the cloud")).toBe(false);
});

test("without any sync record the overview does not claim that all is well", async () => {
  const { app } = await openApp({ state: { sync: "unknown" } });
  expect(app.shows("No sync recorded yet")).toBe(true);
  expect(app.shows("Nothing to do")).toBe(false);
});

test("Steam Cloud switched off for the account is said before anything about the games", async () => {
  const { app } = await openApp({ steam: { cloudEnabled: false } });
  expect(app.shows("Steam Cloud is off for this account")).toBe(true);
});

test("deleting a save from the overview asks for the switch and the game, then says what to do next", async () => {
  const { app, saved } = await openApp({ preferences: { cloudChanges: false } });
  await app.press("Delete a broken or unwanted save");
  expect(app.shows("label:Which game? Search by name or App ID")).toBe(false);
  await app.press("label:Allow changes to Steam Cloud");
  expect(saved[saved.length - 1].cloudChanges).toBe(true);
  await app.press("2 files");
  expect(app.shows("Tick the files, then press “Delete from Cloud” below. You see what changes on each side before anything happens.")).toBe(true);
});

test("a lost connection says why, what Steam does about it, and to check the network before restarting", async () => {
  const { app } = await openApp({
    steam: { online: false },
    blocked: { stage: "servers", state: "offline" },
    link: {
      outages: [
        {
          startedAt: TIME,
          cause: "closed",
          proxy: "127.0.0.1:7890",
          events: [
            { time: TIME, step: "disconnected", text: "Disconnected By Remote Host" },
            { time: TIME, step: "waiting", count: 16, of: 1 },
          ],
          lines: [{ time: TIME, text: "StartAutoReconnect()" }],
        },
      ],
    },
  });
  await app.press("label:Steam: Lost Steam's servers");
  expect(app.shows("Steam lost its servers and is reconnecting")).toBe(true);
  expect(app.shows("Attempt 1 in 16 s")).toBe(true);
  expect(app.shows("Check Network")).toBe(true);
});

test("a port that belongs to another program leads to the port setting", async () => {
  const { app, saved } = await openApp({
    steam: { reachable: false, online: false },
    blocked: { stage: "debugPort", state: "portTaken" },
  });
  await app.press("label:Steam: Last sync only");
  expect(app.shows("Another program uses port 8080")).toBe(true);
  await app.press("Change Port…");
  await app.type("label:Debugging port", "80");
  await app.keyboard.press("tab");
  expect(app.shows("Enter a whole number from 1024 to 65535.")).toBe(true);
  expect(saved).toEqual([]);
});

test("the overview shows on which part of the way to Steam's servers the connection broke", async () => {
  const { app } = await openApp({
    steam: { reachable: false, online: false },
    blocked: { stage: "debugPort", state: "noDebugMode" },
  });
  expect(app.shows("label:Debugging port · CDP, 127.0.0.1:8080, not open")).toBe(true);
  expect(app.shows("Restart Steam")).toBe(true);
});

test("a new debugging port says that it waits for a restart and offers one", async () => {
  const { app, saved } = await openApp();
  await app.keyboard.press("mod+,");
  await app.press("Steam");
  expect(app.shows("Restart Steam")).toBe(false);
  await app.type("label:Debugging port", "8090");
  await app.keyboard.press("tab");
  expect(saved[0].debugPort).toBe(8090);
  expect(app.shows("Steam still uses port 8080. It changes to 8090 after a restart.")).toBe(true);
  expect(app.shows("Restart Steam")).toBe(true);
});

test("automatic backups say that the app has to go on without its window", async () => {
  const { app, saved } = await openApp();
  await app.keyboard.press("mod+,");
  await app.press("Backups");
  expect(app.shows("Automatic backups need this app to be running")).toBe(false);
  await app.press("label:Back up after playing");
  expect(saved[0].backUpAfterPlaying).toBe(true);
  expect(app.shows("Automatic backups need this app to be running")).toBe(true);
  await app.press("Keep running after the window closes");
  expect(saved[1].keepRunning).toBe(true);
  expect(app.shows("Automatic backups need this app to be running")).toBe(false);
});

test("a rule the user adds to a game is kept and waits for Steam to be restarted", async () => {
  const { app } = await openGame({ preferences: { ownRules: true } });
  await app.press("label:Save Locations");
  await app.press("Rules and VDF…");
  expect(app.shows("*.sav")).toBe(true);
  await app.press("Fill In by Hand");
  await app.type("label:Folder below it", "Mods");
  expect(app.shows("Mods")).toBe(true);
  expect(app.shows("3 files · 30 B")).toBe(true);
  expect(app.shows("Restart Steam")).toBe(false);
  await app.press("Save");
  expect(app.shows("Saved. Steam takes them over when this app restarts it.")).toBe(true);
  expect(app.shows("Restart Steam")).toBe(true);
});

test("a rule can start from a folder, and names the endings found in it", async () => {
  const { app, ruled } = await openGame({ preferences: { ownRules: true }, pickedFolder: "/games/spacewar/Saves" });
  await app.press("label:Save Locations");
  await app.press("Rules and VDF…");
  await app.press("Choose a Folder to Sync…");
  await app.press("*.sav · 2");
  await app.press("Save");
  expect(ruled()).toEqual([{ root: "App Install Directory", path: "Saves", pattern: "*.sav", recursive: true, platforms: [] }]);
});

test("a folder that no root leads to is not made a rule", async () => {
  const { app } = await openGame({ preferences: { ownRules: true }, pickedFolder: "/elsewhere" });
  await app.press("label:Save Locations");
  await app.press("Rules and VDF…");
  await app.press("Choose a Folder to Sync…");
  expect(app.shows("Steam's rules cannot name this folder. It has to be inside the game's folder or your own user folder.")).toBe(true);
  expect(app.shows("Save")).toBe(false);
});

test("files of a rule that Steam's servers refused are told on the rules page", async () => {
  const { app } = await openGame({
    preferences: { ownRules: true },
    ownRules: [{ root: "App Install Directory", path: "Saves", pattern: "*", recursive: true, platforms: [] }],
    syncs: [
      {
        startedAt: TIME, finishedAt: TIME, trigger: "up,AC Exit", outcome: "unfinished", conflict: false, offline: false, lines: [],
        events: [{ time: TIME, action: "refused", file: "%GameInstall%Saves/1.sav" }],
      },
    ],
  });
  await app.press("label:Save Locations");
  await app.press("Rules and VDF…");
  expect(app.shows("Refused by Steam's servers")).toBe(true);
});

test("rules can be written as the text of Steam's data", async () => {
  const { app, ruled } = await openGame({ preferences: { ownRules: true } });
  await app.press("label:Save Locations");
  await app.press("Rules and VDF…");
  await app.press("VDF");
  await app.clear("label:Your rules as VDF");
  await app.paste("label:Your rules as VDF", {
    text: '"ufs"\n{\n\t"savefiles"\n\t{\n\t\t"0"\n\t\t{\n\t\t\t"root"\t\t"WinSavedGames"\n\t\t\t"path"\t\t"Mods"\n\t\t\t"pattern"\t\t"*.dat"\n\t\t}\n\t}\n}',
  });
  await app.press("Use This Text");
  await app.press("Save");
  expect(ruled()).toMatchObject([{ root: "WinSavedGames", path: "Mods", pattern: "*.dat" }]);
});

test("rules cannot be saved for a Steam whose data is not understood", async () => {
  const { app } = await openGame({ preferences: { ownRules: true }, rulesProblem: "Update Steam first" });
  await app.press("label:Save Locations");
  await app.press("Rules and VDF…");
  expect(app.shows("Update Steam first")).toBe(true);
  await app.press("Fill In by Hand");
  await expect(app.press("Save")).rejects.toMatchObject({ code: "ERR_NSH_TEST_DISABLED" });
});

test("About in the menu opens the page about this copy in the settings", async () => {
  const { app } = await openApp({ platform: "windows" });
  await app.press("label:Menu");
  await app.chooseMenuItem("Help > About Steam Cloud File Manager");
  expect(app.shows("Free software under the GPL-3.0")).toBe(true);
  await app.press("Check for Updates");
  expect(app.shows("This is the latest version.")).toBe(true);
});

test("the introduction shows once", async () => {
  const { app, saved } = await openApp({ preferences: { welcomed: false } });
  expect(app.shows("See what Steam keeps in the cloud")).toBe(true);
  await app.press("Next");
  await app.press("Next");
  await app.press("Get Started");
  expect(saved[saved.length - 1].welcomed).toBe(true);
  expect(app.shows("Get Started")).toBe(false);
});

test("another account is switched to only after saying that Steam restarts, and the open game is left", async () => {
  const { app, switched } = await openGame({
    accounts: [
      { userId: "1", name: "Ada", current: true, remembered: true },
      { userId: "2", name: "Grace", current: false, remembered: false },
    ],
  });
  await app.press("label:Steam: Live cloud data");
  await app.press("Switch…");
  expect(app.shows("Steam closes and starts again. Running games and downloads stop. Steam asks for Grace's password, because it was not saved.")).toBe(true);
  expect(switched).toEqual([]);

  await app.press("Restart and Switch");

  expect(switched).toEqual(["2"]);
  expect(app.shows("Files")).toBe(false);
  expect(app.shows("Spacewar")).toBe(true);
});

test("the save locations name this computer's folders and leave other systems' rules to the rules page", async () => {
  const { app } = await openGame();
  await app.press("label:Save Locations");
  expect(app.shows("/Users/ada/Saves")).toBe(true);
  expect(app.shows("Files named *.sav in a folder")).toBe(true);
  await app.press("Rules and VDF…");
  await app.press("1 rule for other systems");
  expect(app.shows("On Windows")).toBe(true);
});

test("the files of a linked folder are uploaded under its name in the cloud, after the preview", async () => {
  const { app, asked } = await openGame({
    links: [{ id: "1", localFolder: "/Users/ada/mods", cloudFolder: "mods", filesInSteam: false, state: "linked" }],
    folder: [{ path: "/Users/ada/mods/a/1.sav", name: "a/1.sav", size: 5, time: TIME }],
  });
  await app.press("label:Save Locations");
  await app.press("Upload…");
  expect(asked).toEqual([]);
  await app.press("Upload");
  expect(asked[0].changes).toMatchObject([{ cloudName: "mods/a/1.sav", cloudSeen: null, cloud: "upload", source: "/Users/ada/mods/a/1.sav" }]);
});

test("Windows has the menus behind a button, with its own words", async () => {
  const { app } = await openApp({ platform: "windows" });
  await app.press("label:Menu");
  const labels = app.menu()!.map((entry) => entry.label);
  expect(labels).toContain("File > Back Up All Games");
  expect(labels).toContain("Help > About Steam Cloud File Manager");
  await app.chooseMenuItem("Steam > Connection…");
  expect(app.shows("From start to servers")).toBe(true);
});

test("quitting in the middle of an operation asks first", async () => {
  const { app } = await openApp({ running: true });
  const asked: string[] = [];
  app.onDialog((alert) => {
    asked.push(alert.title ?? "");
    return asked.length === 1 ? "Cancel" : "Quit Now";
  });
  await app.quitRequest();
  expect(asked).toEqual(["An operation is still running"]);
  expect(app.quit()).toBe(false);
  await app.quitRequest();
  expect(app.quit()).toBe(true);
});

test("quitting while nothing runs just quits", async () => {
  const { app } = await openApp();
  await app.quitRequest();
  expect(app.quit()).toBe(true);
});
