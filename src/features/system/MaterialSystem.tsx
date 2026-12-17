import { useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { AnimatePresence, motion, useMotionValue, useMotionValueEvent, type MotionValue } from "motion/react";
import { ArrowsDownUp, BatteryHigh, Cpu, Lightning, Thermometer, WifiHigh, type Icon } from "../../ui/iconset";
import { GpuIcon, RamIcon } from "../../ui/icons";
import { Segmented } from "../../ui/controls";
import { Glide, useGlide } from "../../ui/Glide";
import { Ring } from "../../ui/Ring.tsx";
import { content } from "../../design/motion";
import { t } from "../../i18n";
import type { GpuReading, ProcReading } from "../../platform/services";
import { settings, updateSettings } from "../../settings/store";
import { batteryLevel } from "./battery";
import { compactRate, driveSizes, gigabytes, processMemory, processShare, watts } from "./format";
import { ofRate, ofShare, type Level } from "./levels";
import { degrees, tempLevel } from "./temps";
import { holdProcesses, type SystemState } from "./store";
import { SHAPES, loadShape, niceMax, styledPoints, systemFit, type ShapeName } from "./hero";
import { MorphPath } from "./Morph";
import { BatteryHealth, CoreColumns, LocalIpChip, NetDetail, ProcessCard, ProcessRow, PublicIpChip, Trend } from "./SystemView";
import { useHue, type Hue } from "../themes/hues";
import { PortsEntry } from "../ports/PortsPanel";
import { IntervalSwitch } from "./IntervalSwitch";
import { keepFit } from "../weather/fit";

type Fit = ReturnType<typeof systemFit>;

// Cards rise into place one after the other, 30 ms apart in each column.
const enter = (i: number) => ({
  initial: { opacity: 0, transform: "translateY(6px)" },
  animate: { opacity: 1, transform: "translateY(0px)" },
  transition: { ...content.enter, delay: 0.03 * i },
});

// A card that acts as a button, with the keyboard of today's GPU row.
const press = (click: (() => void) | undefined) =>
  click ? { role: "button", tabIndex: 0, onClick: click, onKeyDown: (e: KeyboardEvent) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), click()) } : {};

// Under the calm scheme the readings at rest take the theme's roles, as in Stellaria's dashboard; orange and red still mark the high levels.
const PRIMARY = "var(--color-primary)", TERTIARY = "var(--color-tertiary)";

// Ridge writes a space before the percent sign (SystemView.tsx).
const percent = (n: number) => `${n} %`;

/*
 * The hardware under Material, laid out like the hardware page of Stellaria's dashboard:
 *
 *   [◯ CPU  detail     ] [◯ GPU  detail     ]   [ ◠ RAM ] [ ◠ C: ]
 *   [ 54 °C ━━━  ▂▅▂▇ ✿] [ 61 °C ━━━━━━━━ ✿]   [ Processes  CPU|Mem ]
 *   [ ⇅ Net  ↓ ↑ [LAN]    the minute's graph ]   [ ◧ Chrome      12.4 ]
 *   [ Power ] [ Battery health ] [ Ping [IP] ]    [ …                  ]
 */
export function MaterialSystemLayout(p: {
  st: SystemState;
  tone: (l: Level) => string;
  roles: boolean;
  cpuDetail: string;
  /** Why the CPU has no temperature, on hover over "- °C"; undefined while it has one. */
  noCpuTemp: string | undefined;
  gpuDetail: string;
  gpuBadge: string | undefined;
  onGpu: (() => void) | undefined;
  /** The GPUs besides the one shown, each with a card of its own, when every GPU is shown (#193). */
  others: GpuReading[];
  memLevel: Level;
  powerDetail: string;
  batteryDetail: string;
  batteryHealth: { text: string; color: string } | null;
  plan: ReactNode;
  detail: ProcReading | null;
  setDetail: (proc: ProcReading | null) => void;
}) {
  const body = useRef<HTMLDivElement>(null);
  // The Standard size, for the first render only: the layout effect measures before anything is painted.
  const [fit, setFit] = useState(() => systemFit(688, 286));
  useLayoutEffect(() => {
    const el = body.current;
    if (!el) return;
    const measure = (w: number, h: number) => setFit((prev) => keepFit(prev, systemFit(w, h)));
    const rect = el.getBoundingClientRect();
    measure(rect.width, rect.height);
    const observer = new ResizeObserver(([entry]) => measure(entry.contentRect.width, entry.contentRect.height));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const { st, tone } = p;
  const at = (role: string) => (l: Level) => (p.roles && l === 0 ? role : tone(l));
  const s = st.stats!;
  const g = st.gpu;
  const cores = s.cores.length;
  const chips = fit.tiles === "chips";
  // Three cards or more (every GPU shown, #193) leave no room for the shape: each card draws its minute as a line instead (#194).
  const graph = p.others.length > 0;
  const line = (values: number[]) => (graph ? { values, tick: st.tick } : undefined);
  // The readings share one line under the graph: no room for their bars or icons, and the VRAM closes up.
  const bar = fit.tempBar && !graph;
  const vram = (used: number, total: number) => `${gigabytes(used)}${graph ? "/" : " / "}${gigabytes(total)} GB`;

  return (
    <div className="flex h-full px-4 pt-1 pb-2">
      <div ref={body} className="grid min-w-0 flex-1 grid-cols-[minmax(0,1.93fr)_minmax(0,1fr)] gap-2">
        <div className={`grid min-h-0 min-w-0 gap-2 ${chips ? "grid-rows-[minmax(100px,120fr)_minmax(64px,76fr)_28px]" : "grid-rows-[minmax(100px,min(150px,42%))_minmax(64px,1fr)_minmax(64px,min(74px,26%))]"}`}>
          <div className="grid min-h-0 gap-2" style={{ gridTemplateColumns: `repeat(${2 + p.others.length}, minmax(0, 1fr))` }}>
            <GaugeCard i={0} icon={Cpu} hue="red" label="CPU" detail={p.cpuDetail} percent={s.cpu} tone={at(PRIMARY)} fit={fit} line={line(st.history.cpu)}>
              {st.cpuTemp !== null ? (
                <Reading icon={Thermometer} text={`${degrees(st.cpuTemp)} °C`} color={tone(tempLevel("cpu", st.cpuTemp))} fraction={st.cpuTemp / 100} bar={bar} compact={graph} title={st.cpuTempFrom ?? undefined} />
              ) : (
                p.noCpuTemp && <Reading icon={Thermometer} text="- °C" color="var(--color-label-3)" fraction={0} bar={false} compact={graph} title={p.noCpuTemp} label={p.noCpuTemp} />
              )}
              {fit.cores && cores > 0 && (
                <div className={graph ? "h-4 min-w-0 flex-1" : "min-h-0 max-h-10 flex-1"}>
                  <CoreColumns cores={s.cores} tone={tone} fill />
                </div>
              )}
            </GaugeCard>
            <GaugeCard i={1} icon={GpuIcon} hue="emerald" label="GPU" detail={p.gpuDetail} badge={p.gpuBadge} percent={g?.usage ?? null} tone={at(TERTIARY)} fit={fit} onClick={p.onGpu} line={line(st.history.gpu)}>
              {st.gpuTemp !== null && <Reading icon={Thermometer} text={`${degrees(st.gpuTemp)} °C`} color={tone(tempLevel("gpu", st.gpuTemp))} fraction={st.gpuTemp / 100} bar={bar} compact={graph} title={st.gpuTempFrom ?? undefined} />}
              {g && g.memTotal > 0 && <Reading icon={RamIcon} text={vram(g.memUsed, g.memTotal)} color={tone(ofShare((g.memUsed / g.memTotal) * 100))} fraction={g.memUsed / g.memTotal} bar={bar} compact={graph} />}
            </GaugeCard>
            {p.others.map((x, n) => (
              <GaugeCard key={x.key} i={2 + n} icon={GpuIcon} hue="emerald" label="GPU" detail={x.name} percent={x.usage} tone={at(TERTIARY)} fit={fit} line={line(st.gpuLines[x.key] ?? [])}>
                {x.temp !== null && <Reading icon={Thermometer} text={`${degrees(x.temp)} °C`} color={tone(tempLevel("gpu", x.temp))} fraction={x.temp / 100} bar={bar} compact={graph} />}
                {x.memTotal > 0 && <Reading icon={RamIcon} text={vram(x.memUsed, x.memTotal)} color={tone(ofShare((x.memUsed / x.memTotal) * 100))} fraction={x.memUsed / x.memTotal} bar={bar} compact={graph} />}
              </GaugeCard>
            ))}
          </div>
          <NetCard st={st} tone={at(PRIMARY)} up={at(TERTIARY)} />
          <Tiles st={st} tone={tone} chips={chips} plan={p.plan} powerDetail={p.powerDetail} batteryDetail={p.batteryDetail} batteryHealth={p.batteryHealth} />
        </div>

        <div className="relative grid min-h-0 min-w-0 grid-rows-[minmax(104px,126fr)_minmax(80px,152fr)] gap-2">
          <div className={`grid min-h-0 gap-2 ${st.drives.length ? "grid-cols-2" : "grid-cols-1"}`}>
            <MemoryCard st={st} tone={at(PRIMARY)} level={p.memLevel} ring={fit.ring} />
            {st.drives.length > 1 ? (
              <DriveList drives={st.drives} tone={at(TERTIARY)} />
            ) : (
              st.drives.length === 1 && <DriveCard drive={st.drives[0]} tone={tone} ringTone={at(TERTIARY)} ring={fit.ring} />
            )}
          </div>
          <ProcessesCard st={st} fit={fit} cores={cores} setDetail={p.setDetail} />
          <AnimatePresence>{p.detail && <ProcessCard key="card" proc={st.processes?.cpu.find((x) => x.id === p.detail!.id) ?? p.detail} cores={cores} onClose={() => p.setDetail(null)} />}</AnimatePresence>
        </div>
      </div>
      <PortsEntry before={<IntervalSwitch />} />
    </div>
  );
}

/** CPU or GPU: a ring of the load around the icon, the name and detail, and in the corner the shape of the load with its percent; with
 *  `line`, the percent over the minute's graph instead, the readings under it at full width. */
function GaugeCard(p: { i: number; icon: Icon; hue: Hue; label: string; detail: string; badge?: string; percent: number | null; tone: (l: Level) => string; fit: Fit; onClick?: () => void; line?: { values: number[]; tick: number }; children?: ReactNode }) {
  const I = p.icon;
  const iconColor = useHue(p.hue);
  // From 0 on opening, so ring, number and shape fill together.
  const glided = useGlide(p.percent ?? 0, 0);
  const color = p.tone(ofShare(p.percent ?? 0));
  const shape = p.fit.shape;
  return (
    <motion.div
      {...enter(p.i)}
      {...press(p.onClick)}
      title={p.onClick ? t("Klicken für die nächste GPU") : undefined}
      className={`relative flex min-h-0 min-w-0 flex-col rounded-[24px] bg-fill-1 p-3 ${p.onClick ? "pressable cursor-pointer" : ""}`}
    >
      {/* With the graph a smaller ring, so names like "GeForce MX550" fit the narrower card. */}
      <div className={`flex items-center ${p.line ? "gap-1.5" : "gap-2"}`}>
        <Ring size={p.line ? 28 : 40} stroke={p.line ? 3 : 4} sweep={360} arcs={[{ value: glided, color }]}>
          <I size={p.line ? 15 : 18} weight="regular" className={iconColor ? "" : "text-label-2"} style={iconColor ? { color: iconColor } : undefined} />
        </Ring>
        <div className={`flex min-w-0 flex-1 flex-col ${shape === 48 && !p.line ? "pe-14" : ""}`}>
          <span className="flex items-center gap-1.5">
            <span className="text-[15px] leading-5 font-medium text-label">{p.label}</span>
            {p.badge && <span className="tabular shrink-0 rounded-full bg-fill-2 px-1.5 text-[10px] text-label-2">{p.badge}</span>}
            {p.line && (
              <span className="ms-auto shrink-0 text-[15px] leading-5 font-semibold tabular" style={{ color: p.percent === null ? "var(--color-label-3)" : color }}>
                {p.percent === null ? "-" : <Glide value={glided} format={percent} />}
              </span>
            )}
          </span>
          <span className="tabular truncate text-caption text-label-2" title={p.detail}>
            {p.detail}
          </span>
        </div>
      </div>
      {p.line ? (
        <>
          <div className="mt-1.5 min-h-0 flex-1">
            <Trend area w={160} h={40} values={p.line.values} max={100} color={color} tick={p.line.tick} className="block size-full" />
          </div>
          <div className="mt-1.5 flex h-4 shrink-0 items-center gap-2.5 overflow-hidden">{p.children}</div>
        </>
      ) : (
        <>
          <div className="mt-2 flex min-h-0 flex-1 flex-col justify-end gap-1" style={{ marginInlineEnd: shape + 8 }}>
            {p.children}
          </div>
          <div className="absolute end-3 bottom-3 flex items-center justify-center" style={{ width: shape, height: shape }}>
            <LoadShape value={p.percent === null ? null : glided} size={shape} />
            {p.percent === null ? (
              <span className="relative text-[15px] leading-5 font-semibold text-on-secondary-container forced-colors:text-[CanvasText]">-</span>
            ) : (
              <Glide value={glided} format={percent} className="relative text-[15px] leading-5 font-semibold tabular text-on-secondary-container forced-colors:text-[CanvasText]" />
            )}
          </div>
        </>
      )}
    </motion.div>
  );
}

/** A reading under the gauge: icon, value in its level's colour, and with `bar` a bar filled to `fraction` from the start. */
/** `label`: what a screen reader says instead of the icon and text, for a reading whose meaning is in its `title`. `compact`: on one line
 *  with the others under a graph, without the icon, the last one giving way when the card is narrow. */
function Reading({ icon: I, text, color, fraction, bar, title, label, compact = false }: { icon: Icon; text: string; color: string; fraction: number; bar: boolean; title?: string; label?: string; compact?: boolean }) {
  return (
    <div className={`flex h-4 min-w-0 shrink-0 items-center gap-1.5 ${compact ? "last:shrink" : ""}`} title={title} role={label ? "img" : undefined} aria-label={label}>
      {!compact && <I size={14} weight="regular" className="shrink-0 text-label-3" />}
      <span dir="ltr" className={`tabular text-caption font-medium ${compact ? "truncate" : "shrink-0"}`} style={{ color }}>
        {text}
      </span>
      {bar && (
        <span className="relative h-1.5 min-w-0 flex-1 overflow-hidden rounded-[3px] bg-fill-2">
          <span className="absolute inset-0 origin-left rounded-[3px] rtl:origin-right" style={{ transform: `scaleX(${Math.min(1, Math.max(0, fraction))})`, background: color }} />
        </span>
      )}
    </div>
  );
}

/** The shape of a load, from Stellaria: it changes only when the gliding percent crosses a threshold, and morphs then; a circle or
 *  a rounded square stays as it is (Themes, Shapes). */
function LoadShape({ value, size }: { value: MotionValue<number> | null; size: 48 | 60 | 72 }) {
  const style = settings.use().themes.materialShape;
  // Under reduced motion the value is already the load at mount, and no change comes to tell.
  const [shape, setShape] = useState<ShapeName>(() => (value ? loadShape("cookie4", value.get()) : "cookie4"));
  const idle = useMotionValue(0);
  useMotionValueEvent(value ?? idle, "change", (v) => value && setShape((prev) => loadShape(prev, v)));
  const shown = value ? shape : "cookie4";
  const points = useMemo(() => styledPoints(style, SHAPES[shown][0], SHAPES[shown][1]), [style, shown]);
  return (
    <svg viewBox="0 0 100 100" width={size} height={size} className="absolute inset-0" aria-hidden>
      <MorphPath points={points} className="fill-secondary-container forced-colors:fill-[Canvas] forced-colors:stroke-[CanvasText] [vector-effect:non-scaling-stroke]" />
    </svg>
  );
}

/** The network: rates on one line, and the minute's graph with its area filling the rest of the card. */
function NetCard({ st, tone, up }: { st: SystemState; tone: (l: Level) => string; up: (l: Level) => string }) {
  const net = st.net;
  const iconColor = useHue("cyan");
  const level = ofRate(net ? Math.max(net.down, net.up) : 0);
  const color = tone(level);
  return (
    <motion.div {...enter(2)} className="flex min-h-0 min-w-0 flex-col rounded-[20px] bg-fill-1 px-3 pt-2 pb-2">
      <div className="flex h-5 shrink-0 items-center gap-2">
        <ArrowsDownUp size={15} weight="regular" className={`shrink-0 ${iconColor ? "" : "text-label-2"}`} style={iconColor ? { color: iconColor } : undefined} />
        <span className="shrink-0 text-footnote font-medium text-label">{t("Netz")}</span>
        <span className="tabular min-w-0 flex-1 truncate text-caption text-label-2">{net && <NetDetail down={net.down} up={net.up} />}</span>
        {st.stats?.localIp && <LocalIpChip ip={st.stats.localIp} />}
        <span className="tabular shrink-0 text-footnote font-semibold" style={{ color }}>
          {net ? compactRate(net.down) : "-"}
        </span>
      </div>
      <div className="relative mt-1 min-h-0 flex-1">
        <Trend area w={424} h={40} values={st.history.down} second={st.history.up} max={niceMax([...st.history.down, ...st.history.up])} color={color} secondColor={up(level)} tick={st.tick} className="block size-full" />
        {/* Right after Ridge starts the graph is only a baseline. */}
        {st.history.down.filter(Number.isFinite).length < 2 && <span className="pointer-events-none absolute inset-0 flex items-center justify-center text-caption text-label-3">{t("Wird gelesen …")}</span>}
      </div>
    </motion.div>
  );
}

/** Power, battery and ping; a tile without a reading is left out and the others widen. */
function Tiles(p: { st: SystemState; tone: (l: Level) => string; chips: boolean; plan: ReactNode; powerDetail: string; batteryDetail: string; batteryHealth: { text: string; color: string } | null }) {
  const { st, tone } = p;
  const pw = st.power, b = st.battery, ping = st.stats!.ping;
  let i = 3;
  return (
    <div className="flex min-h-0 min-w-0 gap-2">
      {(pw || p.plan) && (
        <Tile
          i={i++}
          chips={p.chips}
          icon={Lightning}
          hue="amber"
          label={t("Leistung")}
          value={pw ? pw.watts * 10 : null}
          format={(n) => `${pw?.estimate ? "~" : ""}${watts(n / 10)} W`}
          empty="-"
          color={tone(0)}
          detail={p.powerDetail}
          control={p.plan}
        />
      )}
      {b && (
        <Tile
          i={i++}
          chips={p.chips}
          icon={BatteryHigh}
          hue="green"
          label={t("Akku")}
          value={b.percent}
          format={percent}
          empty="-"
          color={tone(batteryLevel(b))}
          detail={p.batteryDetail}
          control={p.batteryHealth && <BatteryHealth health={p.batteryHealth} className="tabular min-w-0 truncate text-caption font-medium" />}
        />
      )}
      <Tile i={i++} chips={p.chips} icon={WifiHigh} hue="sky" label="Ping" value={ping} format={(n) => `${n} ms`} empty={t("Offline")} color={tone(ping === null ? 2 : ping >= 150 ? 2 : ping >= 60 ? 1 : 0)} detail="1.1.1.1" control={<PublicIpChip />} />
    </div>
  );
}

// A component of its own so each tile calls its hooks once. Tiles start at their value and glide from sample to sample.
function Tile(p: { i: number; chips: boolean; icon: Icon; hue: Hue; label: string; value: number | null; format: (n: number) => string; empty: string; color: string; detail: string; control?: ReactNode }) {
  const I = p.icon;
  const iconColor = useHue(p.hue);
  const glided = useGlide(p.value);
  const icon = <I size={14} weight="regular" className={`shrink-0 ${iconColor ? "" : "text-label-2"}`} style={iconColor ? { color: iconColor } : undefined} />;
  const value = (className: string) =>
    p.value === null ? (
      <span className={className} style={{ color: p.color }}>
        {p.empty}
      </span>
    ) : (
      <Glide value={glided} format={p.format} className={`tabular ${className}`} />
    );
  // Chips grow from their content, so the plan menu in the power chip never squeezes its value.
  if (p.chips)
    return (
      <motion.div {...enter(p.i)} className="flex h-7 min-w-0 flex-auto items-center gap-1.5 rounded-[14px] bg-fill-1 px-2.5" title={[p.label, p.detail].filter(Boolean).join(" · ")}>
        {icon}
        <span className="shrink-0" style={{ color: p.color }}>
          {value("text-footnote font-semibold")}
        </span>
        {p.control && <span className="ms-auto flex min-w-0">{p.control}</span>}
      </motion.div>
    );
  return (
    <motion.div {...enter(p.i)} className="flex min-h-0 min-w-0 flex-1 flex-col justify-center rounded-[20px] bg-fill-1 px-3 py-2">
      <div className="flex h-3.5 min-w-0 items-center gap-1">
        {icon}
        <span className="min-w-0 truncate text-caption text-label-2">{p.label}</span>
        {p.control && <span className="ms-auto flex min-w-0">{p.control}</span>}
      </div>
      <span className="truncate" style={{ color: p.color }}>
        {value("text-display font-semibold")}
      </span>
      <span className="tabular truncate text-caption text-label-3">{p.detail}</span>
    </motion.div>
  );
}

/** Memory in use and file cache after it on a ring open at the bottom; under pressure the detail says so in its colour. */
function MemoryCard({ st, tone, level, ring }: { st: SystemState; tone: (l: Level) => string; level: Level; ring: Fit["ring"] }) {
  const s = st.stats!;
  const used = s.memTotal ? (s.memUsed / s.memTotal) * 100 : 0;
  const cached = s.memTotal ? Math.min(100 - used, (s.memCached / s.memTotal) * 100) : 0;
  const usedGlide = useGlide(used, 0);
  const cacheGlide = useGlide(cached, 0);
  const color = tone(level);
  return (
    <motion.div
      {...enter(0)}
      className="flex min-h-0 min-w-0 flex-col items-center justify-center rounded-[24px] bg-fill-1 pt-2.5 pb-1.5"
      title={`${t("Cache")} ${gigabytes(s.memCached)} · ${t("Zugesichert")} ${gigabytes(s.memCommit)} / ${gigabytes(s.memCommitLimit)} GB`}
    >
      <Ring size={ring} stroke={8} sweep={270} arcs={[{ value: usedGlide, color }, { value: cacheGlide, offset: usedGlide, color, opacity: 0.35 }]}>
        <Glide value={usedGlide} format={percent} className="text-[15px] leading-5 font-semibold tabular text-label" />
      </Ring>
      {/* Up into the ring's open bottom, so the label and detail fit the smallest card. */}
      <span className="-mt-2 text-caption font-medium text-label">RAM</span>
      {level > 0 ? (
        <span className="max-w-full truncate px-2 text-caption font-medium" style={{ color }}>
          {t(level === 2 ? "Druck kritisch" : "Druck hoch")}
        </span>
      ) : (
        <span className="tabular max-w-full truncate px-2 text-caption text-label-2">
          {gigabytes(s.memUsed)} / {gigabytes(s.memTotal)} GB
        </span>
      )}
    </motion.div>
  );
}

/** The only drive, like Stellaria's button: the ring of its share, its letters and its sizes. */
function DriveCard({ drive: d, tone, ringTone, ring }: { drive: SystemState["drives"][number]; tone: (l: Level) => string; ringTone: (l: Level) => string; ring: Fit["ring"] }) {
  const share = d.total ? (d.used / d.total) * 100 : 0;
  const glided = useGlide(share, 0);
  const sz = driveSizes(d.used, d.total);
  return (
    <motion.div {...enter(1)} title={d.model} className="relative flex min-h-0 min-w-0 flex-col items-center justify-center rounded-[24px] bg-fill-1 pt-2.5 pb-1.5">
      <Ring size={ring} stroke={8} sweep={270} arcs={[{ value: glided, color: ringTone(ofShare(share)) }]}>
        <Glide value={glided} format={percent} className="text-[15px] leading-5 font-semibold tabular text-label" />
      </Ring>
      <span className="-mt-2 flex max-w-full items-center gap-1 px-2 text-caption font-medium">
        <span className="tabular truncate text-label">{d.letters}</span>
        {d.temp !== null && (
          <span className="tabular shrink-0" style={{ color: tone(d.tempLevel) }}>
            {degrees(d.temp)}°
          </span>
        )}
      </span>
      <span className="tabular max-w-full truncate px-2 text-caption text-label-2">
        {sz.used}/{sz.total} {sz.unit}
      </span>
    </motion.div>
  );
}

/**
 * Two drives or more, all at once as the Ridge style lists them, the first three: each its letters and its share over a bar of it,
 * its model, sizes and temperature under the pointer.
 */
function DriveList({ drives, tone }: { drives: SystemState["drives"]; tone: (l: Level) => string }) {
  return (
    <motion.div {...enter(1)} className="flex min-h-0 min-w-0 flex-col justify-center gap-2 overflow-hidden rounded-[24px] bg-fill-1 px-3 py-2">
      {drives.slice(0, 3).map((d) => {
        const share = d.total ? (d.used / d.total) * 100 : 0;
        const sz = driveSizes(d.used, d.total);
        return (
          <div key={d.key} title={[d.model, `${sz.used}/${sz.total} ${sz.unit}`, d.temp !== null ? `${degrees(d.temp)} °C` : null].filter(Boolean).join(" · ")} className="flex min-w-0 flex-col gap-1">
            <span className="flex items-center justify-between gap-1 text-caption font-medium">
              <span className="tabular truncate text-label">{d.letters}</span>
              <span className="tabular shrink-0 text-label-2">{percent(Math.round(share))}</span>
            </span>
            <span className="relative h-1.5 overflow-hidden rounded-full bg-fill-2">
              <span className="absolute inset-y-0 start-0 rounded-full" style={{ width: `${share}%`, background: tone(ofShare(share)) }} />
            </span>
          </div>
        );
      })}
    </motion.div>
  );
}

/** Today's process list, as many rows as fit the card; the ranking holds still while the pointer is over it. */
function ProcessesCard({ st, fit, cores, setDetail }: { st: SystemState; fit: Fit; cores: number; setDetail: (proc: ProcReading) => void }) {
  const { sort } = settings.use().system;
  const procs = st.processes ? (sort === "mem" ? st.processes.mem : st.processes.cpu).slice(0, fit.rows) : [];
  return (
    <motion.div {...enter(2)} className="min-h-0 min-w-0 rounded-[24px] bg-fill-1 pb-1" onPointerEnter={() => holdProcesses.set(true)} onPointerLeave={() => holdProcesses.set(false)}>
      <div className="flex h-7 items-center justify-between gap-1 pe-1.5 ps-3">
        {/* At the smallest sizes the column is narrower than the label and the switch together: the label gives way. */}
        <span className="min-w-0 truncate text-caption font-medium tracking-wide text-label-3 uppercase">{t("Prozesse")}</span>
        <Segmented
          id="system-sort"
          label={t("Prozesse")}
          size="sm"
          value={sort}
          onChange={(v) => updateSettings((cur) => ({ system: { ...cur.system, sort: v } }))}
          options={[{ value: "cpu", label: "CPU" }, { value: "mem", label: t("Speicher") }]}
        />
      </div>
      {procs.map((proc) => (
        <ProcessRow key={proc.id} proc={proc} value={sort === "mem" ? processMemory(proc.mem) : `${processShare(proc.cpu, cores || navigator.hardwareConcurrency)} %`} onClick={() => setDetail(proc)} />
      ))}
      {!procs.length && <div className="px-3 py-2 text-caption text-label-3">{t("Wird gelesen …")}</div>}
    </motion.div>
  );
}
