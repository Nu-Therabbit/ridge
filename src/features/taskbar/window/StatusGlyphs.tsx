// Stato's other styles beside the iPhone and Mac glyphs (ui/glyphs.tsx): as on Windows 11, Ridge's icon set, and cells lit as the
// Battery widget's Cells version. Each draws the network, the volume and the battery from the same states Stato reads.

import type { ReactNode } from "react";
import { NetGlyph } from "../../../ui/glyphs";
import { DIM, arc, poly, strip, wedge, type BatteryTint, type NetGlyphName } from "../../../ui/glyphModel";
import {
  BatteryFull,
  BatteryHigh,
  BatteryLow,
  BatteryWarning,
  GlobeHemisphereWest,
  Monitor,
  SpeakerHigh,
  SpeakerLow,
  SpeakerNone,
  SpeakerX,
  WifiHigh,
  WifiSlash,
} from "../../../ui/iconset";
import type { PowerState } from "../../../notch/row/status";
import type { StatusStyle } from "../model";
import { batteryIcon, batteryRatio, wifiBars } from "../statusModel";

type Sound = "muted" | "low" | "mid" | "high";
type Other = Exclude<StatusStyle, "apple">;
const deg = Math.PI / 180;
const WAVES_OF: Record<Sound, number> = { muted: 0, low: 1, mid: 2, high: 3 };
const fill = (tint: BatteryTint) => (tint ? `var(--color-${tint})` : "currentColor");

function Svg({ size, width = 16, children }: { size: number; width?: number; children: ReactNode }) {
  return (
    <svg width={Math.ceil((size * width) / 16)} height={size} viewBox={`0 0 ${width} 16`} fill="currentColor" aria-hidden>
      {children}
    </svg>
  );
}

const Stroke = ({ d, opacity }: { d: string; opacity?: number }) => (
  <path d={d} fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" opacity={opacity} />
);

// Windows 11: the fan with three arcs over its wedge, 80 degrees wide, a step lit per signal; the speaker with a wave per volume step
// and a cross where the waves were when muted; the battery's body lit as far as the charge, the cap at 100, a bolt there while charging.
const WIN_FAN_A = 40 * deg;
const WIN_FAN = { wedge: wedge(8, 14.5, 3.5, -WIN_FAN_A, WIN_FAN_A), arcs: [5.5, 8.5, 11.5].map((r) => arc(8, 14.5, r, -WIN_FAN_A, WIN_FAN_A)) };
const WIN_SPEAKER = poly([[1, 6], [3, 6], [6, 3], [6, 13], [3, 10], [1, 10]]);
const WIN_WAVES = [4.5, 7.5, 10.5].map((r) => arc(4, 8, r, 55 * deg, 125 * deg));
const WIN_MUTE = "M9 5.5L14 10.5M14 5.5L9 10.5";
const WIN_CAP = poly([[22, 5], [24, 5], [24, 11], [22, 11]]);
const WIN_BOLT = "M26.5 2L25.5 8H27L22.5 14L23.5 8H22Z";

/** The network in a style other than iPhone and Mac. */
export function StyledNet({ style, glyph, size }: { style: Other; glyph: NetGlyphName; size: number }) {
  if (style === "icons") {
    const I = glyph === "wired" ? Monitor : glyph === "offline" ? GlobeHemisphereWest : glyph === "wifi-off" ? WifiSlash : WifiHigh;
    return <I size={size} weight="fill" style={{ opacity: glyph === "wifi-unlinked" ? DIM : undefined }} />;
  }
  // The screen and the globe are the same in every style but the icon set's.
  if (glyph === "wired" || glyph === "offline") return <NetGlyph glyph={glyph} size={size} />;
  if (style === "cells") {
    const lit = wifiBars(glyph);
    return (
      <Svg size={size}>
        {[0, 1, 2, 3].map((i) => (
          <rect key={i} x={1 + i * 3.75} y={14 - (i + 1) * 3} width={2.5} height={(i + 1) * 3} rx={1} opacity={i < lit ? undefined : DIM} />
        ))}
        {glyph === "wifi-off" && <Stroke d="M2.5 2.5L13.5 13.5" />}
      </Svg>
    );
  }
  const arcs = { "wifi-0": 0, "wifi-1": 1, "wifi-2": 2, "wifi-3": 3 }[glyph as "wifi-0"] ?? 0;
  const linked = glyph.startsWith("wifi-") && glyph !== "wifi-unlinked" && glyph !== "wifi-off";
  return (
    <Svg size={size}>
      <path d={WIN_FAN.wedge} opacity={linked ? undefined : DIM} />
      {WIN_FAN.arcs.map((d, i) => (
        <Stroke key={d} d={d} opacity={linked && i < arcs ? undefined : DIM} />
      ))}
      {glyph === "wifi-off" && <Stroke d="M2.5 2.5L13.5 13.5" />}
    </Svg>
  );
}

/** The volume in a style other than iPhone and Mac. */
export function StyledSound({ style, glyph, size }: { style: Other; glyph: Sound; size: number }) {
  if (style === "icons") {
    const I = glyph === "muted" ? SpeakerX : glyph === "low" ? SpeakerNone : glyph === "mid" ? SpeakerLow : SpeakerHigh;
    return <I size={size} weight="fill" />;
  }
  const waves = WAVES_OF[glyph];
  if (style === "cells")
    return (
      <Svg size={size}>
        <path d={WIN_SPEAKER} />
        {[0, 1, 2].map((i) => (
          <rect key={i} x={8 + i * 2.75} y={8 - (i + 2) * 1.25} width={1.75} height={(i + 2) * 2.5} rx={0.875} opacity={i < waves ? undefined : DIM} />
        ))}
      </Svg>
    );
  return (
    <Svg size={size}>
      <path d={WIN_SPEAKER} />
      {WIN_WAVES.slice(0, waves).map((d) => (
        <Stroke key={d} d={d} />
      ))}
      {glyph === "muted" && <Stroke d={WIN_MUTE} />}
    </Svg>
  );
}

/** The battery in a style other than iPhone and Mac, as wide as batteryRatio says; `tint` colours it as Stato's battery. */
export function StyledBattery({ style, power, tint, size }: { style: Other; power: PowerState; tint: BatteryTint; size: number }) {
  const share = Math.min(100, Math.max(0, power.percent ?? 100));
  if (style === "icons") {
    const I = { full: BatteryFull, high: BatteryHigh, low: BatteryLow, warning: BatteryWarning }[batteryIcon(power)];
    return <I size={size} weight="fill" style={{ color: tint ? `var(--color-${tint})` : undefined }} />;
  }
  if (style === "cells") {
    const lit = power.percent === null ? 5 : Math.min(5, Math.max(0, Math.ceil((share * 5) / 100)));
    return (
      <Svg size={size} width={16 * batteryRatio("cells")}>
        <rect x={0.75} y={2.75} width={21.5} height={10.5} rx={2.5} fill="none" stroke="currentColor" strokeWidth={1.5} strokeOpacity={0.5} />
        <rect x={23.5} y={6} width={2} height={4} rx={1} opacity={0.5} />
        {[0, 1, 2, 3, 4].map((i) => (
          <rect key={i} x={2.5 + i * 3.7} y={4.5} width={3.2} height={7} rx={1} fill={fill(tint)} opacity={i < lit ? undefined : DIM} />
        ))}
      </Svg>
    );
  }
  const w = Math.round((share * 20) / 100);
  return (
    <Svg size={size} width={16 * batteryRatio("windows")}>
      {w > 0 && <path d={strip(1, 2, 21, 14, 1, 1 + w)} fill={fill(tint)} />}
      {w < 20 && <path d={strip(1, 2, 21, 14, 1 + w, 21)} opacity={DIM} />}
      {power.charging ? <path d={WIN_BOLT} fill={fill(tint)} /> : <path d={WIN_CAP} opacity={share >= 100 ? undefined : DIM} />}
    </Svg>
  );
}
