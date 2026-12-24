const en = {
  automatic: "Back up around every game",
  automaticText: "When a game starts and when it closes. A backup that changed nothing is not kept.",
  noGame: "No game yet",
  noGameText: "The game you play, or closed last, shows up here with its saves and backups.",
  closeFirst: "Close the game to restore a backup.",
  allSynced: (count: number) => `${count} files, all synced`,
  notSynced: (count: number) => `${count} files not synced`,
  live: "Read from Steam's servers just now",
  recorded: "Steam's record of its last sync",
  backUp: "Back Up Now",
  backedUp: "Saves backed up",
  backups: "Backups",
  noBackups: "None yet",
  files: (count: number) => (count === 1 ? "1 file" : `${count} files`),
  restore: "Restore",
  restored: "Saves restored",
  restoreTitle: (time: string) => `Go back to ${time}?`,
  restoreText:
    "The saves on this device are backed up, then replaced. Steam uploads the restored saves after the next time you play.",
  problem: "That did not work",
};

export const texts: Record<"en" | "zh", typeof en> = {
  en,
  zh: {
    automatic: "每次玩游戏前后自动备份",
    automaticText: "游戏启动和关闭时各备份一次，内容没变就不保留。",
    noGame: "还没有游戏",
    noGameText: "正在玩或刚关闭的游戏会显示在这里，能看到它的存档和备份。",
    closeFirst: "关闭游戏后才能恢复备份。",
    allSynced: (count) => `${count} 个文件，全部已同步`,
    notSynced: (count) => `${count} 个文件没有同步`,
    live: "刚从 Steam 服务器读取",
    recorded: "Steam 上次同步时的记录",
    backUp: "立即备份",
    backedUp: "存档已备份",
    backups: "备份",
    noBackups: "还没有",
    files: (count) => `${count} 个文件`,
    restore: "恢复",
    restored: "存档已恢复",
    restoreTitle: (time) => `恢复到 ${time}？`,
    restoreText: "会先备份这台设备上的存档，再换成当时的版本；下次玩过之后，Steam 会上传恢复后的存档。",
    problem: "没有成功",
  },
};

export function languageOf(tag: string): keyof typeof texts {
  return tag.toLowerCase().startsWith("zh") ? "zh" : "en";
}
