import { callable, definePlugin, toaster } from "@decky/api";
import { ButtonItem, ConfirmModal, Field, PanelSection, PanelSectionRow, Router, ToggleField, showModal, staticClasses } from "@decky/ui";
import { useEffect, useState } from "react";
import { FaCloudUploadAlt } from "react-icons/fa";
import { languageOf, texts } from "./texts";

interface CloudFile {
  cloud_name: string;
  status: string;
}

interface Status {
  live: boolean;
  files: CloudFile[];
}

interface Snapshot {
  name: string;
  created_at: string;
  reason: string;
  files: unknown[];
}

const getStatus = callable<[appId: number], Status>("status");
const getSnapshots = callable<[appId: number], Snapshot[]>("snapshots");
const makeSnapshot = callable<[appId: number, automatic: boolean], string | null>("snapshot");
const restoreSnapshot = callable<[appId: number, name: string], string | null>("restore");
const isAutomatic = callable<[], boolean>("is_automatic");
const setAutomatic = callable<[automatic: boolean], void>("set_automatic");

const t = texts[languageOf(navigator.language)];

interface Game {
  appId: number;
  name: string;
  running: boolean;
}

// The game that closed last: its saves can only be replaced once it is closed.
let closed: Omit<Game, "running"> | null = null;

function currentGame(): Game | null {
  const app = Router.MainRunningApp;
  if (app) return { appId: Number(app.appid), name: app.display_name, running: true };
  return closed && { ...closed, running: false };
}

function Content() {
  const game = currentGame();
  const [automatic, changeAutomatic] = useState(true);
  useEffect(() => {
    void isAutomatic().then(changeAutomatic);
  }, []);
  return (
    <>
      <PanelSection>
        <PanelSectionRow>
          <ToggleField
            label={t.automatic}
            description={t.automaticText}
            checked={automatic}
            onChange={(on) => {
              changeAutomatic(on);
              void setAutomatic(on);
            }}
          />
        </PanelSectionRow>
      </PanelSection>
      {game ? <GamePanel {...game} /> : <PanelSection title={t.noGame}>{t.noGameText}</PanelSection>}
    </>
  );
}

function GamePanel({ appId, name, running }: Game) {
  const [status, setStatus] = useState<Status | null>(null);
  const [snapshots, setSnapshots] = useState<Snapshot[]>([]);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const load = async () => {
    try {
      const [files, backups] = await Promise.all([getStatus(appId), getSnapshots(appId)]);
      setStatus(files);
      setSnapshots(backups);
    } catch (error) {
      setProblem(String(error));
    }
  };
  useEffect(() => {
    void load();
  }, [appId]);
  const run = async (work: () => Promise<string | null>, done: string) => {
    setBusy(true);
    setProblem(null);
    try {
      const reason = await work();
      if (reason) setProblem(reason);
      else toaster.toast({ title: name, body: done });
      await load();
    } catch (error) {
      setProblem(String(error));
    }
    setBusy(false);
  };
  const askToRestore = (snapshot: Snapshot) =>
    showModal(
      <ConfirmModal
        strTitle={t.restoreTitle(new Date(snapshot.created_at).toLocaleString())}
        strDescription={t.restoreText}
        strOKButtonText={t.restore}
        onOK={() => void run(() => restoreSnapshot(appId, snapshot.name), t.restored)}
      />,
    );
  const waiting = status?.files.filter((file) => file.status !== "synced").length ?? 0;
  return (
    <>
      <PanelSection title={name}>
        {status ? (
          <PanelSectionRow>
            <Field label={waiting === 0 ? t.allSynced(status.files.length) : t.notSynced(waiting)} description={status.live ? t.live : t.recorded} />
          </PanelSectionRow>
        ) : null}
        <PanelSectionRow>
          <ButtonItem layout="below" disabled={busy} onClick={() => void run(() => makeSnapshot(appId, false), t.backedUp)}>
            {t.backUp}
          </ButtonItem>
        </PanelSectionRow>
        {problem ? (
          <PanelSectionRow>
            <Field label={t.problem} description={problem} />
          </PanelSectionRow>
        ) : null}
      </PanelSection>
      <PanelSection title={t.backups}>
        {running && snapshots.length > 0 ? <PanelSectionRow>{t.closeFirst}</PanelSectionRow> : null}
        {snapshots.length === 0 ? <PanelSectionRow>{t.noBackups}</PanelSectionRow> : null}
        {snapshots.slice(0, 8).map((snapshot) => (
          <PanelSectionRow key={snapshot.name}>
            <ButtonItem layout="below" disabled={busy || running} description={t.files(snapshot.files.length)} onClick={() => askToRestore(snapshot)}>
              {new Date(snapshot.created_at).toLocaleString()}
            </ButtonItem>
          </PanelSectionRow>
        ))}
      </PanelSection>
    </>
  );
}

interface AppLifetime {
  unAppID: number;
  bRunning: boolean;
}

declare const appStore: {
  GetAppOverviewByAppID(appId: number): { display_name: string } | null;
};

declare const SteamClient: {
  GameSessions: {
    RegisterForAppLifetimeNotifications(callback: (change: AppLifetime) => void): { unregister(): void };
  };
};

export default definePlugin(() => {
  // Before a game writes its save, and once it closed.
  const games = SteamClient.GameSessions.RegisterForAppLifetimeNotifications(({ unAppID, bRunning }) => {
    if (!bRunning) closed = { appId: unAppID, name: appStore.GetAppOverviewByAppID(unAppID)?.display_name ?? `App ${unAppID}` };
    void isAutomatic().then((on) => (on ? makeSnapshot(unAppID, true) : null));
  });
  return {
    name: "Steam Cloud Saves",
    titleView: <div className={staticClasses.Title}>Steam Cloud Saves</div>,
    content: <Content />,
    icon: <FaCloudUploadAlt />,
    onDismount() {
      games.unregister();
    },
  };
});
