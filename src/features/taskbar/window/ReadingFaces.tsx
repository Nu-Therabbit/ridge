import type { ReactNode } from "react";
import { Dial, ICON_COLORS, READING_GAP, ReadingView, digits, readingWidth, type Reading } from "../../../notch/row/parts/Readings";
import { settings } from "../../../settings/store";
import { schemeColor, type Level } from "../../system/levels";
import { tempLevel } from "../../system/temps";
import { TEMP_FLOOR, TEMP_POINTS, TEMP_TOP, type Fans } from "../../system/thermals";
import { useIconColors } from "../../themes/hues";
import { activeTheme } from "../../themes/store";
import type { BarFeed } from "../barStores";
import { linePoints, netMax } from "../systemWidgets";

/*
 * The hardware's versions on Ridge's bar beside today's dials: CPU, RAM and GPU as bars, CPU's last 30 s as a line, and the network's
 * download and upload over the last 30 s as a line. The readings are the ones switched on for the notch (the network's line adds
 * download and upload); those a version has no shape for follow as today's dials. Fixed widths for their input. Then the
 * Temperatures widget: the last 10 minutes of the CPU's and the GPU's temperature as a line beside both now, or the fans.
 */

const BARRED = ["cpu", "ram", "gpu"] as const;
const LETTER: Record<(typeof BARRED)[number], string> = { cpu: "C", ram: "M", gpu: "G" };
/** A bar's letter, the room after it and the bar; Readings.tsx's dial; the line's box and the room on each side. */
const MARK = 6, MARK_GAP = 4, BAR = 34, BARS = MARK + MARK_GAP + BAR, DIAL = 16, LINE_W = 40, LINE_H = 16, LINE_GAP = 3;

const barred = (r: Reading) => (BARRED as readonly string[]).includes(r.id);
const sum = (widths: number[]) => widths.reduce((s, w, i) => s + (i ? READING_GAP : 0) + w, 0);

/** The value's colour as ReadingView takes it, and the icon's own while coloured icons are on (never on a themed closed notch). */
function useColors(r: Reading): { color: string; icon: string | undefined } {
  const sys = settings.use().system;
  const iconColors = useIconColors();
  const themedNotch = !!activeTheme.use().closedNotch;
  return { color: schemeColor(sys.colors, r.level), icon: iconColors && !themedNotch ? ICON_COLORS[r.id] : undefined };
}

const percent = (r: Reading) => (r.value === null ? "-" : `${Math.round(r.value)}%`);

/** One reading as a letter and a bar filled to its share. */
function Bar({ reading: r }: { reading: Reading }) {
  const { color, icon } = useColors(r);
  const share = Math.min(100, Math.max(0, r.value ?? 0));
  return (
    <span className="flex items-center" style={{ gap: MARK_GAP, color }} role="img" aria-label={`${r.id.toUpperCase()} ${percent(r)}`}>
      <span className="text-[8px] leading-none font-bold" style={{ width: MARK, color: icon }}>
        {LETTER[r.id as keyof typeof LETTER]}
      </span>
      <span className="relative block h-1 overflow-hidden rounded-full material:bg-fill-3!" style={{ width: BAR, background: "color-mix(in srgb, currentColor 25%, transparent)" }}>
        <span className="absolute inset-y-0 left-0 block rounded-full bg-current" style={{ width: (BAR * share) / 100 }} />
      </span>
    </span>
  );
}

/** The others as today's dials, after the version's own shape. */
const rest = (list: Reading[]) => list.map((r) => <ReadingView key={r.id} reading={r} />);
const inRow = (nodes: ReactNode[]) => <span className="flex shrink-0 items-center" style={{ gap: READING_GAP }}>{nodes}</span>;

export const barsWidth = (readings: Reading[]) => sum([...(readings.some(barred) ? [BARS] : []), ...readings.filter((r) => !barred(r)).map((r) => readingWidth(r.id))]);

/** CPU, RAM and GPU as switched on, one bar each in a column, then the other readings as dials. */
export function ReadingBars({ readings }: { readings: Reading[] }) {
  const bars = readings.filter(barred);
  return inRow([
    bars.length > 0 && (
      // 4 px apart, 2 with three bars, so three 8 px rows stay inside the closed row's 30 px.
      <span key="bars" className="flex shrink-0 flex-col" style={{ gap: bars.length > 2 ? 2 : 4 }}>
        {bars.map((r) => <Bar key={r.id} reading={r} />)}
      </span>
    ),
    ...rest(readings.filter((r) => !barred(r))),
  ]);
}

export const lineWidth = (readings: Reading[]) => sum([DIAL + LINE_GAP + LINE_W + LINE_GAP + digits("cpu"), ...readings.filter((r) => r.id !== "cpu").map((r) => readingWidth(r.id))]);

const polyline = (pts: [number, number][]) => pts.map((p) => p.join(",")).join(" ");

/** CPU's dial, its last 30 s as a line and its figure; the other readings as dials after it. The caller draws it only with CPU among `readings`. */
export function ReadingLine({ readings, spark }: { readings: Reading[]; spark: (number | null)[] }) {
  const cpu = readings.find((r) => r.id === "cpu")!;
  const { color, icon } = useColors(cpu);
  const pts = linePoints(spark, 100, LINE_W, LINE_H), line = polyline(pts);
  return inRow([
    <span key="cpu" className="flex shrink-0 items-center" style={{ gap: LINE_GAP, color }} role="img" aria-label={`CPU ${percent(cpu)}`}>
      <span className="flex shrink-0" style={{ color: icon }}>
        <Dial letter="C" value={cpu.value ?? 0} arc={icon ? color : undefined} />
      </span>
      <svg width={LINE_W} height={LINE_H} viewBox={`0 0 ${LINE_W} ${LINE_H}`} className="shrink-0" aria-hidden>
        {pts.length > 1 && (
          <>
            <polygon points={`${pts[0][0]},${LINE_H} ${line} ${pts[pts.length - 1][0]},${LINE_H}`} fill="currentColor" fillOpacity={0.15} />
            <polyline points={line} fill="none" stroke="currentColor" strokeWidth={1.5} strokeLinejoin="round" strokeLinecap="round" />
          </>
        )}
      </svg>
      <span className="tabular text-left text-footnote font-medium" style={{ width: digits("cpu") }} aria-hidden>
        {percent(cpu)}
      </span>
    </span>,
    ...rest(readings.filter((r) => r.id !== "cpu")),
  ]);
}

const net = (r: Reading) => r.id === "down" || r.id === "up";

export const netLineWidth = (readings: Reading[]) =>
  sum([LINE_W + LINE_GAP + readingWidth("down") + READING_GAP + readingWidth("up"), ...readings.filter((r) => !net(r)).map((r) => readingWidth(r.id))]);

/**
 * The network's last 30 s as a line, both scaled to the busier: download over its faint area in its reading's colour, upload fainter
 * behind it; then download and upload as today's readings, the other readings as dials after them. The caller draws it only with
 * download among `readings`; under 2 points the line stays empty and keeps its room.
 */
export function NetLine({ readings, spark }: { readings: Reading[]; spark: BarFeed["netSpark"] }) {
  const down = readings.find((r) => r.id === "down")!, up = readings.find((r) => r.id === "up");
  const { color } = useColors(down);
  const max = netMax(spark.down, spark.up);
  const d = linePoints(spark.down, max, LINE_W, LINE_H), u = linePoints(spark.up, max, LINE_W, LINE_H);
  return inRow([
    <span key="net" className="flex shrink-0 items-center" style={{ gap: LINE_GAP }}>
      <svg width={LINE_W} height={LINE_H} viewBox={`0 0 ${LINE_W} ${LINE_H}`} className="shrink-0" style={{ color }} aria-hidden>
        {d.length > 1 && <polygon points={`${d[0][0]},${LINE_H} ${polyline(d)} ${d[d.length - 1][0]},${LINE_H}`} fill="currentColor" fillOpacity={0.15} />}
        {u.length > 1 && <polyline points={polyline(u)} fill="none" stroke="currentColor" strokeWidth={1.25} strokeOpacity={0.55} strokeLinejoin="round" strokeLinecap="round" />}
        {d.length > 1 && <polyline points={polyline(d)} fill="none" stroke="currentColor" strokeWidth={1.5} strokeLinejoin="round" strokeLinecap="round" />}
      </svg>
      <span className="flex shrink-0 items-center" style={{ gap: READING_GAP }}>
        <ReadingView reading={down} />
        {up && <ReadingView reading={up} />}
      </span>
    </span>,
    ...rest(readings.filter((r) => !net(r))),
  ]);
}

type Temps = BarFeed["temps"];

/** The series the line draws: one with a value now or a line this session (thermals.ts tempsFeed). */
const tempSeries = (t: Temps) => ({ cpu: t.cpu !== null || t.cpuLine.length > 0, gpu: t.gpu !== null || t.gpuLine.length > 0 });

export const tempLineWidth = (cpu: boolean, gpu: boolean) => LINE_W + LINE_GAP + sum([...(cpu ? [readingWidth("temp")] : []), ...(gpu ? [readingWidth("temp")] : [])]);

/** A series as the line's points on the fixed scale, padded at its start so a line younger than 10 minutes grows in from the right. */
function tempPoints(line: (number | null)[]) {
  const padded = [...Array<null>(Math.max(0, TEMP_POINTS - line.length)).fill(null), ...line.slice(-TEMP_POINTS)];
  return linePoints(padded.map((v) => (v === null ? null : v - TEMP_FLOOR)), TEMP_TOP - TEMP_FLOOR, LINE_W, LINE_H);
}

/**
 * The last 10 minutes from 20 to 100 °C: the CPU over its faint area, the GPU fainter behind it, in the colour of the hotter one's level;
 * then each temperature now as the closed row's reading. The caller draws it only with a series to show.
 */
export function TempLine({ temps: t }: { temps: Temps }) {
  const colors = settings.use().system.colors;
  const shown = tempSeries(t);
  const level = Math.max(t.cpu === null ? 0 : tempLevel("cpu", t.cpu), t.gpu === null ? 0 : tempLevel("gpu", t.gpu)) as Level;
  const c = shown.cpu ? tempPoints(t.cpuLine) : [], g = shown.gpu ? tempPoints(t.gpuLine) : [];
  const reading = (source: "cpu" | "gpu", v: number | null): Reading => ({ id: "temp", value: v, level: v === null ? 0 : tempLevel(source, v), source });
  return (
    <span className="flex shrink-0 items-center" style={{ gap: LINE_GAP }}>
      <svg width={LINE_W} height={LINE_H} viewBox={`0 0 ${LINE_W} ${LINE_H}`} className="shrink-0" style={{ color: schemeColor(colors, level) }} aria-hidden>
        {c.length > 1 && <polygon points={`${c[0][0]},${LINE_H} ${polyline(c)} ${c[c.length - 1][0]},${LINE_H}`} fill="currentColor" fillOpacity={0.15} />}
        {g.length > 1 && <polyline points={polyline(g)} fill="none" stroke="currentColor" strokeWidth={1.25} strokeOpacity={0.55} strokeLinejoin="round" strokeLinecap="round" />}
        {c.length > 1 && <polyline points={polyline(c)} fill="none" stroke="currentColor" strokeWidth={1.5} strokeLinejoin="round" strokeLinecap="round" />}
      </svg>
      {inRow([shown.cpu && <ReadingView key="cpu" reading={reading("cpu", t.cpu)} />, shown.gpu && <ReadingView key="gpu" reading={reading("gpu", t.gpu)} />])}
    </span>
  );
}

/** The temperatures' face and width; null without a series to show. */
export function tempsBody(t: Temps): { node: ReactNode; width: number } | null {
  const { cpu, gpu } = tempSeries(t);
  return cpu || gpu ? { node: <TempLine temps={t} />, width: tempLineWidth(cpu, gpu) } : null;
}

/** The fans known, in the order CPU, GPU, case, as readings: a speed is neither good nor bad, so level 0. */
export const fanReadings = (f: Fans): Reading[] =>
  (["cpu", "gpu", "case"] as const).flatMap((source) => (f[source] === null ? [] : [{ id: "fan" as const, value: f[source], level: 0 as const, source, percent: source === "gpu" && f.gpuPercent === true }]));

export const fansWidth = (n: number) => sum(Array<number>(n).fill(readingWidth("fan")));

/** The fans as the closed row's readings, each with its glyph and letter. */
export const FanReadings = ({ fans }: { fans: Fans }) => inRow(fanReadings(fans).map((r) => <ReadingView key={r.source} reading={r} />));
