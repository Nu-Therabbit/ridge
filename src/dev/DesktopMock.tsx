import { useEffect, useState } from "react";
import { media, useNowPlaying } from "../platform/media";
import { demoOpen } from "../platform/native";
import { mockApps, mockDiscord, mockPrivacy, mockStatus } from "../platform/services";
import { settings, updateSettings, type Settings } from "../settings/store";
import { demoBarOffered } from "../features/taskbar/store";
import { bare, demo, framed, showcase, wall } from "./showcase-data";

/** Mixer: the playing app moves to the next one in the list (tests the reorder). */
function switchSource() {
  const i = mockApps.findIndex((a) => a.media);
  mockApps.forEach((a, j) => (a.media = j === (i + 1) % mockApps.length));
}

/**
 * Browser only: fakes a Windows 11 desktop so design and motion can be judged
 * without Tauri. Not rendered in the app.
 */
export function DesktopMock() {
  const [light, setLight] = useState(false);
  const np = useNowPlaying();
  // The full-screen demo's own bar (src/dev/demoBar.tsx): Windows' fake one gives way to it while it is on, and comes back when it is turned off.
  const barOffered = demoBarOffered.use();
  const barEnabled = settings.use().taskbar.enabled;
  const crestBar = barOffered && barEnabled;
  // The demo shows the clean desktop of the showcase, without the dev buttons.
  const clean = showcase || demo;
  if (bare) return null;

  return (
    <>
    <div
      className="fixed inset-0"
      style={{
        // Showcase: brighter at the top so the black notch reads clearly in captures.
        background: wall
          ? `#080c2a url("${wall}") center / cover`
          : clean
          ? "radial-gradient(60% 55% at 50% 0%, #6d8cff 0%, rgb(109 140 255 / 0) 72%), radial-gradient(70% 70% at 88% 105%, #8a4dff 0%, rgb(138 77 255 / 0) 62%), linear-gradient(180deg, #2a3c9e 0%, #121a5c 55%, #080c2a 100%)"
          : light
          ? "radial-gradient(120% 90% at 70% 110%, #9fc3ff 0%, #dbe7ff 45%, #f3f6fb 80%)"
          : "radial-gradient(90% 70% at 60% 115%, #3c7bff 0%, #1d3fa6 30%, #0b1a4a 60%, #050a1c 100%)",
        transition: "background 400ms ease",
      }}
    >
      {/* A maximized window so the notch sits over real content (not in the showcase: clean desktop). */}
      {!clean && <div
        className="absolute inset-x-[12%] top-[14%] bottom-[18%] overflow-hidden rounded-lg shadow-2xl"
        style={{ background: light ? "#ffffff" : "#202020", color: light ? "#111" : "#eee" }}
      >
        <div
          className="flex h-8 items-center px-3 text-xs opacity-70"
          style={{ background: light ? "#f3f3f3" : "#2b2b2b" }}
        >
          File Explorer
        </div>
        <div className="space-y-2 p-6 text-sm opacity-60">
          <div>Documents</div>
          <div>Downloads</div>
          <div>Pictures</div>
        </div>
      </div>}

      {/* Dev panel */}
      {!clean && <div className="fixed right-4 bottom-16 z-10 flex gap-2 rounded-xl bg-[#000]/60 p-2 text-xs text-white backdrop-blur">
        <DevButton onClick={media.toggle}>{np?.isPlaying ? "Pause" : "Play"}</DevButton>
        <DevButton onClick={media.next}>Next song</DevButton>
        <DevButton onClick={switchSource}>Switch source</DevButton>
        <DevButton onClick={() => mockDiscord.toggleCall()}>Discord call</DevButton>
        <DevButton onClick={() => (mockPrivacy.mic = !mockPrivacy.mic)}>Mic</DevButton>
        <DevButton onClick={() => (mockPrivacy.screen = !mockPrivacy.screen)}>Recording</DevButton>
        <DevButton onClick={mockStatus.unplug}>Unplug</DevButton>
        <DevButton onClick={mockStatus.offline}>Offline</DevButton>
        <DevButton onClick={mockStatus.bluetooth}>Bluetooth</DevButton>
        <DevButton onClick={mockStatus.volume}>Volume</DevButton>
        <DevButton onClick={mockStatus.brightness}>Brightness</DevButton>
        <DevButton onClick={mockStatus.mic}>Mic mute</DevButton>
        <DevButton onClick={mockStatus.output}>Output</DevButton>
        <DevButton onClick={mockStatus.focus}>DND</DevButton>
        <DevButton onClick={mockStatus.saver}>Saver</DevButton>
        <DevButton onClick={mockStatus.mode}>Power mode</DevButton>
        <DevButton onClick={mockStatus.airplane}>Airplane</DevButton>
        <DevButton onClick={mockStatus.display}>Monitor</DevButton>
        <DevButton onClick={() => setLight((l) => !l)}>{light ? "Dark" : "Light"}</DevButton>
      </div>}

      {/* The demo on its own page: the notch opens on hover, and this is the way in without a mouse. */}
      {demo && !framed && !crestBar && (
        <div className="absolute inset-x-0 top-28 flex flex-col items-center gap-3 text-center text-sm text-white">
          <p className="opacity-80">{crestBar ? "Point at the notch to open it, and try Ridge's taskbar at the bottom." : "Point at the notch to open it."}</p>
          <DevButton onClick={() => demoOpen(null)}>Open the notch</DevButton>
        </div>
      )}

      {/* With Ridge's bar on the desktop, the way back takes the top left corner, clear of the bar and the notch. */}
      {demo && !framed && barOffered && <a href="../" className={`absolute top-3 left-4 text-sm ${BACK}`}>Back to the site</a>}

      {/* The full-screen desktop: what to try, under the way back. */}
      {demo && !framed && crestBar && <Tips />}

      {/* Fake taskbar */}
      {!crestBar && (
        <div
          className="fixed inset-x-0 bottom-0 h-12 backdrop-blur-xl"
          style={{ background: light ? "rgb(243 243 243 / 0.8)" : "rgb(28 28 28 / 0.8)" }}
        >
          {clean && <WindowsLogo />}
          {/* The demo on its own page (not the project page's stage): the way back. */}
          {demo && !framed && !barOffered && <a href="../" className={`absolute inset-y-0 left-0 flex items-center px-4 text-sm pointer-coarse:text-xl ${BACK}`}>Back to the site</a>}
        </div>
      )}
    </div>
    {/* Outside the desktop's stacking context so it can sit above the notch. */}
    {showcase && <ShowcaseCursor />}
    </>
  );
}

/** What to try on the full-screen desktop, and how. */
const TIPS: [string, string][] = [
  ["The notch", "Point at the top of the screen. The row at its bottom switches tools; scroll over the panel for the next one."],
  ["Now Playing", "Press play: the lyrics follow the song, line by line."],
  ["Search", "Click the box beside Start and type \"volume 30\", \"time in tokyo\" or \"20 usd in eur\"."],
  ["Live previews", "Rest the pointer on an app on the bar. A right click opens its menu."],
  ["Start", "Opens the Launcher with the bar's apps."],
  ["The clock", "Opens the notices and the calendar."],
  ["Settings", "The gear in the notch opens them: try Themes, the Material style or the bar's Shape."],
  ["Widgets", "Drag one along the bar to move it."],
];

/** Whether the visitor folded the tips away, kept in this browser only. */
const TIPS_KEY = "crest-demo-tips";
const tipsHidden = () => {
  try {
    return localStorage.getItem(TIPS_KEY) === "hidden";
  } catch {
    return false;
  }
};

/** A card of things to try on the full-screen desktop, folded to a small button on request. */
function Tips() {
  const [hidden, setHidden] = useState(tipsHidden);
  const fold = (on: boolean) => {
    setHidden(on);
    try {
      localStorage.setItem(TIPS_KEY, on ? "hidden" : "shown");
    } catch {
      // Private window or blocked storage: the choice lasts for this page only.
    }
  };
  if (hidden)
    return (
      <button onClick={() => fold(false)} className="absolute top-10 left-4 rounded-full bg-[#000]/55 px-3 py-1.5 text-sm font-medium text-white ring-1 ring-white/10 backdrop-blur-xl hover:bg-[#000]/70">
        Things to try
      </button>
    );
  return (
    <>
    <section aria-labelledby="tips-title" className="absolute top-10 left-4 max-h-[calc(100vh-7rem)] w-[320px] overflow-y-auto rounded-2xl bg-[#000]/55 p-4 text-white ring-1 ring-white/10 backdrop-blur-xl">
      <div className="mb-3 flex items-center justify-between">
        <h2 id="tips-title" className="text-[15px] font-semibold">Things to try</h2>
        <button onClick={() => fold(true)} className="rounded-md px-2 py-0.5 text-xs text-white/70 hover:bg-white/10 hover:text-white">Hide</button>
      </div>
      <ol className="space-y-2.5 text-[13px] leading-snug">
        {TIPS.map(([what, how], i) => (
          <li key={what} className="flex gap-2.5">
            <span className="mt-px size-5 shrink-0 rounded-full bg-white/15 text-center text-[11px] leading-5 font-semibold tabular-nums">{i + 1}</span>
            <span>
              <strong className="font-semibold">{what}.</strong> <span className="text-white/75">{how}</span>
            </span>
          </li>
        ))}
      </ol>
      <button onClick={() => demoOpen(null)} className="mt-4 w-full rounded-lg bg-white/15 py-2 text-sm font-medium hover:bg-white/25">Open the notch</button>
    </section>
    <QuickChanges />
    </>
  );
}

/** One quick change: its name, its choices as [label, value], the value now, and what a choice writes to the settings. */
interface Quick {
  name: string;
  choices: [string, string][];
  now: (s: Settings) => string;
  set: (v: string) => (s: Settings) => Partial<Settings>;
}

/** Looks and settings worth seeing, a click each, without the settings window; each is the same setting the window changes. */
const QUICK: Quick[] = [
  { name: "Style", choices: [["Ridge", "crest"], ["Material", "material"]], now: (s) => s.themes.design, set: (v) => (s) => ({ themes: { ...s.themes, design: v as Settings["themes"]["design"] } }) },
  { name: "Theme", choices: [["Dark", "dark"], ["Light", "light"], ["Dracula", "dracula"], ["Nord", "nord"]], now: (s) => s.themes.id, set: (v) => (s) => ({ themes: { ...s.themes, id: v } }) },
  { name: "Notch glass", choices: [["Off", "off"], ["Liquid Glass", "on"]], now: (s) => (s.themes.glass ? "on" : "off"), set: (v) => (s) => ({ themes: { ...s.themes, glass: v === "on" } }) },
  { name: "Closed notch", choices: [["Notch", "notch"], ["Capsule", "capsule"], ["Line", "line"]], now: (s) => s.display.idleStyle, set: (v) => (s) => ({ display: { ...s.display, idleStyle: v as Settings["display"]["idleStyle"] } }) },
  { name: "Bar shape", choices: [["Docked", "docked"], ["Floating", "floating"], ["Capsule", "capsule"], ["Tiles", "tiles"]], now: (s) => s.taskbar.shape, set: (v) => (s) => ({ taskbar: { ...s.taskbar, shape: v as Settings["taskbar"]["shape"] } }) },
  {
    name: "Bar glass",
    choices: [["Off", "off"], ["Glass", "crest"], ["Liquid Glass +", "plus"]],
    now: (s) => (s.taskbar.glass ? s.taskbar.glassLook : "off"),
    // Liquid Glass + as clear as it goes and Glass nearly so, to show the wallpaper; without glass the plain bar nearly opaque.
    set: (v) => (s) => ({ taskbar: { ...s.taskbar, glass: v !== "off", transparency: v === "off" ? 20 : v === "plus" ? 100 : 85, glassLook: v === "off" ? s.taskbar.glassLook : (v as Settings["taskbar"]["glassLook"]) } }),
  },
  { name: "Pet", choices: [["None", ""], ["Cat", "cat"]], now: (s) => s.closed.pet.id ?? "", set: (v) => (s) => ({ closed: { ...s.closed, pet: { ...s.closed.pet, id: (v || null) as Settings["closed"]["pet"]["id"] } } }) },
];

/** The quick changes, a card on the right of the desktop: a row of choices for each, the one in use lit. */
function QuickChanges() {
  const s = settings.use();
  return (
    <section aria-labelledby="quick-title" className="absolute top-10 right-4 max-h-[calc(100vh-7rem)] w-[280px] overflow-y-auto rounded-2xl bg-[#000]/55 p-4 text-white ring-1 ring-white/10 backdrop-blur-xl">
      <h2 id="quick-title" className="mb-3 text-[15px] font-semibold">Quick changes</h2>
      <div className="space-y-2">
        {QUICK.map((q) => (
          <div key={q.name} role="radiogroup" aria-label={q.name}>
            <p className="mb-1 text-[11px] text-white/60">{q.name}</p>
            <div className="flex flex-wrap gap-1">
              {q.choices.map(([label, value]) => {
                const on = q.now(s) === value;
                return (
                  <button
                    key={value}
                    role="radio"
                    aria-checked={on}
                    onClick={() => updateSettings(q.set(value))}
                    className={`rounded-md px-2 py-1 text-[12px] font-medium transition-colors ${on ? "bg-[#fff] text-[#000]" : "bg-white/10 text-white/85 hover:bg-white/20"}`}
                  >
                    {label}
                  </button>
                );
              })}
            </div>
          </div>
        ))}
      </div>
    </section>
  );
}

/** The "Back to the site" link's look, wherever it sits. */
const BACK = "text-white/80 underline underline-offset-2 hover:text-white";

/** Start button in the middle of the fake taskbar. */
function WindowsLogo() {
  return (
    <div className="absolute top-1/2 left-1/2 grid -translate-x-1/2 -translate-y-1/2 grid-cols-2 gap-[2px]">
      {[0, 1, 2, 3].map((i) => (
        <span key={i} className="size-[9px] rounded-[1px]" style={{ background: "linear-gradient(135deg, #5ec8ff, #1f7ae0)" }} />
      ))}
    </div>
  );
}

/** Headless captures draw no cursor; this one follows the (synthetic) mouse. */
function ShowcaseCursor() {
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  useEffect(() => {
    const move = (e: PointerEvent) => setPos({ x: e.clientX, y: e.clientY });
    window.addEventListener("pointermove", move, { capture: true });
    return () => window.removeEventListener("pointermove", move, { capture: true });
  }, []);
  if (!pos) return null;
  return (
    <svg className="pointer-events-none fixed z-[60]" style={{ left: pos.x - 1, top: pos.y - 1 }} width="17" height="25" viewBox="0 0 17 25" aria-hidden>
      <path d="M1.5 1.5v19.2l4.6-4.4 3 7 3.2-1.4-3-6.9h6.4z" fill="#fff" stroke="#000" strokeWidth="1.2" strokeLinejoin="round" />
    </svg>
  );
}

function DevButton({ onClick, children }: { onClick: () => void; children: React.ReactNode }) {
  return (
    <button onClick={onClick} className="rounded-lg bg-white/10 px-3 py-1.5 hover:bg-white/20">
      {children}
    </button>
  );
}
