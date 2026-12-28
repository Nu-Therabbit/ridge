import { isNative } from "../platform/native";
import { backupFiles, type LatestBackup } from "../platform/services";
import { watchBackups, type BackupState } from "./backupReminder";
import { createStore } from "./store";
import { askNotch } from "./tauriTransport";
import { isNotchWindow } from "./windowKind";

/** The latest backup and whether a new one is due. The notch looks it up; the settings window gets it over the bridge. */
export const backupState = createStore<BackupState<LatestBackup>>({ due: null });

const watch = watchBackups(backupFiles.latest, (state) => backupState.set(state));

/** Looks again now, after a save or for a file gone since. */
export function checkBackup() {
  // The browser demo has no backups, which is no reason to remind.
  if (!isNative) return;
  if (!isNotchWindow) return askNotch({ kind: "checkBackup" });
  void watch.look();
}

/** Notch side: looks at the start and every hour. */
export function startBackupReminder() {
  if (isNative) watch.start();
}
