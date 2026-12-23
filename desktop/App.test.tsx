import { expect, open, test } from "nsh/test";
import type { CloudFile, Game, GameFiles, Operation, OperationList, Preferences, SteamStatus } from "engine-bridge";

const game: Game = { appId: 480, name: "Spacewar", fileCount: 2, totalSize: 50, installed: true };

function cloudFile(name: string): CloudFile {
  const version = { size: 25, time: 1_700_000_000_000, sha1: `sha-${name}` };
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
  };
}

interface Setup {
  steam?: Partial<SteamStatus>;
  preferences?: Partial<Preferences>;
  files?: Partial<GameFiles>;
  /** The operation a deletion turns into. */
  result?: Partial<Operation>;
}

async function openApp(setup: Setup = {}) {
  const deletions: unknown[][] = [];
  let list: OperationList = { revision: 0, operations: [] };
  const app = await open("./App.tsx", {
    platform: "macos",
    width: 1200,
    height: 800,
    clock: {},
    modules: {
      "engine-bridge": {
        "Library.games": async () => [game],
        "Library.files": async () => ({
          appId: 480,
          live: true,
          files: [cloudFile("a.sav"), cloudFile("b.sav")],
          ...setup.files,
        }),
        "Steam.status": async () => ({ path: "/steam", userName: "Ada", running: true, reachable: true, ...setup.steam }),
        "Settings.read": async () => ({ theme: "system", language: "en", cloudDelete: true, ...setup.preferences }),
        "Settings.folders": async () => ({ backups: "/backups", logs: "/logs", config: "/config" }),
        "History.syncs": async () => [],
        "History.snapshots": async () => [],
        "Operations.watch": async (revision: number | null) => {
          // A test waits for every answer, so this one cannot stay open until something changes: the app asks again later.
          if (revision === list.revision) throw new Error("no change");
          return list;
        },
        "Operations.deleteFromCloud": async (...args: unknown[]) => {
          deletions.push(args);
          const operation: Operation = {
            id: 1,
            kind: "cloudDelete",
            appId: 480,
            appName: "Spacewar",
            state: "done",
            steps: [],
            files: [{ cloudName: "b.sav", size: 25, state: "done" }],
            ...setup.result,
          };
          list = { revision: 1, operations: [operation] };
          return 1;
        },
      },
    },
  });
  await app.press("Spacewar");
  return { app, deletions };
}

test("deleting from the cloud is not offered while the experiment is off", async () => {
  const { app } = await openApp({ preferences: { cloudDelete: false } });
  await app.press("label:Select b.sav");
  expect(app.shows("Back Up")).toBe(true);
  expect(app.shows("Delete from Cloud…")).toBe(false);
});

test("only the confirmed file is deleted, and the result says so", async () => {
  const { app, deletions } = await openApp();
  await app.press("label:Select b.sav");
  await app.press("Delete from Cloud…");
  expect(app.shows("Delete 1 file from Steam Cloud")).toBe(true);
  expect(deletions).toEqual([]);

  await app.press("Back Up and Delete");

  expect(deletions).toEqual([
    [480, "Spacewar", [{ cloudName: "b.sav", sha1: "sha-b.sav", time: 1_700_000_000_000, size: 25 }]],
  ]);
  await app.clock!.runFor(4000);
  await app.waitFor("text:Deleted 1 file from Steam Cloud. The cloud was checked again.");
});

test("a failed backup is reported as nothing deleted", async () => {
  const { app } = await openApp({
    result: {
      state: "failed",
      files: [{ cloudName: "b.sav", size: 25, state: "pending" }],
      steps: [
        { kind: "check", state: "done", done: 0, total: 0, calls: [], facts: [] },
        { kind: "backup", state: "failed", done: 0, total: 1, calls: [], facts: [], error: "disk full" },
        { kind: "delete", state: "skipped", done: 0, total: 0, calls: [], facts: [] },
      ],
    },
  });
  await app.press("label:Select b.sav");
  await app.press("Delete from Cloud…");
  await app.press("Back Up and Delete");
  await app.clock!.runFor(4000);
  await app.waitFor("text:The backup did not succeed, so nothing was deleted.");
  expect(app.shows("disk full")).toBe(true);
});

test("without debug mode the list says where it comes from and leads to the guide", async () => {
  const { app } = await openApp({ steam: { reachable: false }, files: { live: false, liveError: "refused" } });
  expect(app.shows("Showing Steam's record of its last sync")).toBe(true);
  await app.press("Get live data");
  expect(app.shows("Steam runs in debug mode")).toBe(true);
  expect(app.shows("Restart Steam")).toBe(true);
});

test("files hidden by a search are not acted on", async () => {
  const { app, deletions } = await openApp();
  await app.press("label:Select a.sav");
  await app.press("label:Select b.sav");
  await app.type("label:Search files or folders", "b.sav");
  await app.press("Delete from Cloud…");
  await app.press("Back Up and Delete");
  expect((deletions[0][2] as { cloudName: string }[]).map((file) => file.cloudName)).toEqual(["b.sav"]);
});
