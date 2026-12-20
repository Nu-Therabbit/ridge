// The rules of the quick panel's Wi-Fi and Bluetooth pages: what each page shows and what a click on a row does. Pure, so they
// can be tested without the app around them.

/** What a network asks to join: nothing, a password typed in the row, or Windows' settings (src-tauri taskbar/wifi.rs `Kind`). */
export type WifiKind = "open" | "personal" | "enterprise";

/** One row of the Wi-Fi page, as Rust sends it: one per name, the network in use first. `bars` is 0 to 4. */
export interface WifiNetwork {
  ssid: string;
  bars: number;
  kind: WifiKind;
  /** Windows has a profile of that name. */
  saved: boolean;
  connected: boolean;
}

/** The Wi-Fi page's read: "ask" until Windows' location consent is given, "denied" when refused, "none" without an adapter. */
export interface WifiList {
  state: "allowed" | "ask" | "denied" | "none";
  networks: WifiNetwork[];
}

/** What the Wi-Fi page shows in place of its rows, or "list" when it lists them. */
export type WifiView = "off" | "loading" | "failed" | "ask" | "denied" | "none" | "settings" | "empty" | "list";

/** The page's view from the radio, the last read (null before the first) and the last read's failure, a fixed word. */
export function wifiView(on: boolean, list: WifiList | null, failed: string | null): WifiView {
  if (!on) return "off";
  if (failed === "settings") return "settings";
  if (list === null) return failed ? "failed" : "loading";
  if (list.state !== "allowed") return list.state;
  return list.networks.length ? "list" : "empty";
}

/** What a click on a network's row does: a company network goes to Settings, a new secured one asks its password in the row. */
export function wifiAction(n: WifiNetwork): "disconnect" | "connect" | "password" | "settings" {
  if (n.connected) return "disconnect";
  if (n.kind === "enterprise") return "settings";
  return n.kind === "open" || n.saved ? "connect" : "password";
}

function connectNote(code: string): string {
  switch (code) {
    case "password":
      return "Falsches Passwort";
    case "settings":
      return "In den Windows-Einstellungen ändern";
    case "unavailable":
      return "Netzwerk nicht erreichbar";
    case "timeout":
      return "Zeitüberschreitung";
    case "denied":
      return "Vom System nicht erlaubt";
    // Cancelled from the row (#174).
    case "cancelled":
      return "";
    default:
      return "Das hat nicht geklappt";
  }
}

/** A failed connection's answer (a fixed word from Rust): the footer's note (a t() key), and whether the password row or Settings opens. */
export function afterConnect(code: string): { note: string; password: boolean; settings: boolean } {
  return { note: connectNote(code), password: code === "password", settings: code === "settings" };
}

/** The rows the page asks room for: one per network, two for a line with its button, one for a line. */
/** One paired Bluetooth device, as Rust sends it (src-tauri taskbar/bluetooth.rs `BtRow`): connected ones first, `battery` 0 to 100 or null. */
export interface BtDevice {
  id: string;
  name: string;
  /** Windows' device categories ("Audio.Headphone", "Input.Mouse"), for the icon. */
  categories: string[];
  connected: boolean;
  battery: number | null;
  charging?: boolean | null;
  timeLeftMins?: number | null;
  timeToFullMins?: number | null;
  parts?: { part: "left" | "right" | "case"; battery: number | null; charging: boolean }[];
}

/** Apple earbuds have a single Bluetooth identity with several independently reported batteries. With only the case heard, the
 * device keeps its own row and level beside it. */
export function btPartRows(list: readonly BtDevice[]): BtDevice[] {
  return list.flatMap((d) => {
    if (!d.parts?.length) return [d];
    const rows = d.parts.map((p) => ({
      ...d,
      id: `${d.id}:${p.part}`,
      name: `${d.name} · ${p.part === "left" ? "Left" : p.part === "right" ? "Right" : "Case"}`,
      battery: p.battery,
      charging: p.charging,
      timeLeftMins: null,
      timeToFullMins: null,
      parts: undefined,
    }));
    return d.parts.some((p) => p.part !== "case") ? rows : [{ ...d, parts: undefined }, ...rows];
  });
}

/** What the Bluetooth page shows in place of its rows, or "list" when it lists them. */
export type BtView = "off" | "loading" | "failed" | "empty" | "list";

/** The page's view from the radio (null until read: the page opened from the Device batteries widget), the last read (null before the first) and whether the latest read failed. */
export function btView(on: boolean | null, devices: BtDevice[] | null, failed: boolean): BtView {
  if (on === null) return "loading";
  if (!on) return devices?.some((d) => d.connected) ? "list" : "off";
  if (devices === null) return failed ? "failed" : "loading";
  return devices.length ? "list" : "empty";
}

export function formatBatteryTime(mins: number): string {
  const m = Math.max(1, Math.round(mins));
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  const remM = m % 60;
  if (h < 24) return remM > 0 ? `${h}h ${remM}m` : `${h}h`;
  const d = Math.floor(h / 24);
  const remH = h % 24;
  return remH > 0 ? `${d}d ${remH}h` : `${d}d`;
}

/** A device's caption as a t() key and its params: connected, with the battery and optional time estimate when available. */
export function btLine(d: BtDevice): [string, Record<string, string | number>?] | null {
  if (!d.connected) return null;
  if (d.battery === null) return ["Verbunden"];
  if (d.timeToFullMins != null && d.timeToFullMins > 0) {
    return ["Connected · {p}% · ~{time} to full", { p: d.battery, time: formatBatteryTime(d.timeToFullMins) }];
  }
  if (d.timeLeftMins != null && d.timeLeftMins > 0) {
    return ["Connected · {p}% · ~{time} left", { p: d.battery, time: formatBatteryTime(d.timeLeftMins) }];
  }
  return ["Verbunden · {p} %", { p: d.battery }];
}

/** The rows the page asks room for: one per device, one for a line. */
export function btRows(view: BtView, count: number): number {
  return view === "list" ? count : 1;
}

/** Device batteries: red at this or less. Ridge cannot tell a device charging, and earbuds at 20 % last under an hour. */
export const BT_LOW = 20;
/** The rings the `devices` version draws at most. */
export const BT_RINGS = 4;
export const btLow = (percent: number) => percent <= BT_LOW;

/** The devices a Device batteries version draws: connected ones that report a battery; `lowest` the lowest alone, `devices` up to four lowest, by name so two levels crossing never swap rings. */
export function btShown(list: readonly BtDevice[], version: "lowest" | "devices"): BtDevice[] {
  const charged = btPartRows(list).filter((d) => d.connected && d.battery !== null).sort((a, b) => a.battery! - b.battery! || a.name.localeCompare(b.name));
  return version === "lowest" ? charged.slice(0, 1) : charged.slice(0, BT_RINGS).sort((a, b) => a.name.localeCompare(b.name));
}
