/** A backup this old is due for a new one: 30 times 24 hours. */
const OLD_MS = 30 * 24 * 60 * 60 * 1000;

/** Why a new backup is due: the latest is old, or there is none; null when no reminder is needed. */
export type BackupDue = "old" | "none" | null;

/**
 * Whether to remind of a backup, from `backupFiles.latest()`: null there means the folder holds none, undefined that it is not
 * read yet or unreadable, which is no reason to remind. `made` is a local time; one in the future is not old.
 */
export function backupDue(latest: { made: string } | null | undefined, now: Date): BackupDue {
  if (latest === undefined) return null;
  if (latest === null) return "none";
  return now.getTime() - new Date(latest.made).getTime() >= OLD_MS ? "old" : null;
}

/** The latest backup as last looked up (undefined while unknown or unreadable), and whether a new one is due. */
export interface BackupState<L> {
  latest?: L | null;
  due: BackupDue;
}

/** A backup turns old, or its file is deleted, while Ridge runs. Each look only lists the folder. */
const EVERY = 60 * 60 * 1000;

/** Looks up the latest backup with `find` and tells `show`: at the start, every hour and whenever `look` is called. */
export function watchBackups<L extends { made: string }>(find: () => Promise<L | null>, show: (state: BackupState<L>) => void) {
  let lookup = 0;
  const look = async () => {
    const id = ++lookup;
    const latest = await find().catch(() => undefined);
    // A slow look from before a save must not bring the older backup back.
    if (id === lookup) show({ latest, due: backupDue(latest, new Date()) });
  };
  const start = () => {
    void look();
    setInterval(() => void look(), EVERY);
  };
  return { look, start };
}

/** The settings section the dot on the notch's settings button leads to, null without a dot. `news`: an update or unseen changes, which go first. */
export function settingsDot(news: boolean, due: BackupDue): "updates" | "backup" | null {
  if (news) return "updates";
  return due ? "backup" : null;
}

/** The latest backup's line in Settings, asking for a new one while it is due; null while unknown. `date` is the backup's, as shown. */
export function latestLine(t: (id: string, vars?: Record<string, string>) => string, { latest, due }: BackupState<unknown>, date: string | null): string | null {
  if (latest === null) return due ? t("No backup yet. Time to make one") : t("No backup yet");
  if (!date) return null;
  return due ? t("Latest backup: {date}. Time for a new one", { date }) : t("Latest backup: {date}", { date });
}
