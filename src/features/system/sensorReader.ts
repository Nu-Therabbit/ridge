import type { SensorReader } from "../../platform/services";

/** What the row waits for or was last told. */
export type ReaderStep = "idle" | "busy" | "cancelled" | "failed";

/** The line under the switch, as a t() key: what is under way first, then what keeps the readings away, then what it does. */
export function readerHint(r: SensorReader, step: ReaderStep): string {
  if (step === "busy") return "Bitte die Windows-Abfrage bestätigen …";
  if (!r.administrator && !r.on) return "Braucht ein Windows-Konto mit Administratorrechten";
  if (!r.driver) return "Braucht den Treiber PawnIO; nach dem Installieren hier einschalten";
  if (step === "cancelled") return "Abgebrochen, nichts geändert";
  if (step === "failed") return "Hat nicht geklappt, bitte noch einmal versuchen";
  if (r.outdated) return "Von einer anderen Ridge-Version; Windows fragt dafür einmal nach Administratorrechten";
  if (r.problem === "rights") return "Läuft ohne Administratorrechte: aus- und wieder einschalten";
  if (r.problem === "silent") return "Antwortet nicht: aus- und wieder einschalten";
  if (r.problem === "empty") return "Läuft, findet aber keinen Sensor, den es lesen kann";
  return r.on ? "Liest ohne weiteres Programm, solange Ridge die Werte zeigt" : "Ohne HWiNFO oder ein anderes Programm; Windows fragt einmal nach Administratorrechten";
}
