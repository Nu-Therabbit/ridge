import { providerColor, providerName } from "../../../features/usage/custom/look";
import type { ProviderId, UsageProvider } from "../../../platform/services";
import { windowLabel } from "../../../features/usage/windowLabel";
import { ringWindows } from "./ringWindows";

export const RING = 12, RING_GAP = 8;

/** Providers that have a quota to show: windows and no error. */
export const ringProviders = (providers: UsageProvider[]) => providers.filter((p) => p.windows.length > 0 && !p.error);

const clamp = (v: number) => Math.min(100, Math.max(0, v));

/** A provider's rings in the row, outermost first (ringWindows.ts), each named for a screen reader. `inner`: those inside the outer one. */
export function ringProps(p: UsageProvider): { value: number; inner: number[]; label: string } {
  const [outer, ...inside] = ringWindows(p.windows);
  if (!outer) return { value: 0, inner: [], label: providerName(p.id) };
  const part = (w: { kind: string; usedPercent: number }) => `${windowLabel(w.kind)} ${Math.round(clamp(w.usedPercent))}%`;
  return {
    value: clamp(outer.usedPercent),
    inner: inside.map((w) => clamp(w.usedPercent)),
    label: [`${providerName(p.id)} ${part(outer)}`, ...inside.map(part)].join(", "),
  };
}

/** One arc of `v` (0..100) on radius `r`, filling counter-clockwise from the top. */
function Arc({ id, v, r, width, opacity = 1 }: { id: ProviderId; v: number; r: number; width: number; opacity?: number }) {
  return (
    <>
      <circle cx="6" cy="6" r={r} fill="none" stroke="currentColor" strokeOpacity={0.25} strokeWidth={width} />
      {v > 0 && (
        <circle
          cx="6" cy="6" r={r} fill="none" stroke={providerColor(id)} strokeOpacity={opacity} strokeWidth={width} strokeLinecap={v >= 99.9 ? "butt" : "round"}
          pathLength={100} strokeDasharray={v >= 99.9 ? "100 0" : `${v} 100`}
          // Rotated to start at the top, then mirrored: counter-clockwise.
          transform="matrix(-1 0 0 1 12 0) rotate(-90 6 6)"
        />
      )}
    </>
  );
}

/** Radius, stroke and opacity of each ring in the 12 px box, outermost first, by how many there are: three need thinner strokes. */
const NESTED = [
  [[5, 2, 1]],
  [[5, 2, 1], [2.25, 1.5, 0.8]],
  [[5.25, 1.5, 1], [3.25, 1.3, 0.85], [1.35, 1.3, 0.7]],
] as const;

/**
 * One provider's quota (0..100) as a ring in its colour, 12 px in the row; no letter (three of them start with C). `inner`: up to
 * two more rings nested inside it, outermost first. `label`: its name for a screen reader, when no text beside it says it.
 */
export function Ring({ id, value, inner = [], size = RING, label }: { id: ProviderId; value: number; inner?: readonly number[]; size?: number; label?: string }) {
  const values = [value, ...inner.slice(0, NESTED.length - 1)];
  const look = NESTED[values.length - 1];
  return (
    <svg width={size} height={size} viewBox="0 0 12 12" className="shrink-0 text-label" role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      {values.map((v, i) => <Arc key={i} id={id} v={v} r={look[i][0]} width={look[i][1]} opacity={look[i][2]} />)}
    </svg>
  );
}
