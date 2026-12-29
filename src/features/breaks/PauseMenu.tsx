import { BellSimpleSlash, Coffee } from "../../ui/iconset";
import { Select } from "../../ui/controls";
import { t } from "../../i18n";
import { formatTime } from "../../lib/format";
import { useSecondTick } from "../timer/store";
import { PAUSE_MINUTES, activePause, type BreaksPause, type PauseChoice } from "./breaks";
import { breaksActions, breaksConfig, breaksPause } from "./store";

/** The pause that holds now, null once it ends: while one holds the view looks again every second. */
function usePause(): BreaksPause {
  const saved = breaksPause.use();
  useSecondTick(activePause(saved, Date.now()) !== null);
  return activePause(saved, Date.now());
}

const CHOICES: PauseChoice[] = [...PAUSE_MINUTES, "tomorrow"];
const label = (c: PauseChoice) => (c === "tomorrow" ? t("Until tomorrow") : c < 60 ? t("{n} Min.", { n: c }) : t("{n} Std.", { n: c / 60 }));
const choices = () => CHOICES.map((c) => ({ value: String(c), label: label(c) }));

function pick(value: string) {
  if (value === "end") return breaksActions.resume();
  const choice = CHOICES.find((c) => String(c) === value);
  if (choice) breaksActions.pause(choice);
}

/** Settings → Timer → Breaks: Off or the time the pause ends, with the choices and its early end in the menu. */
export function PauseSelect() {
  const pause = usePause();
  const now = pause
    ? [{ value: "now", label: t("Until {time}", { time: formatTime(pause.until) }) }, { value: "end", label: t("End pause") }]
    : [{ value: "now", label: t("Aus") }];
  return <Select<string> width="w-36" menuMax={200} value="now" options={[...now, ...choices()]} onChange={pick} />;
}

/** The Timer's header button: the same choices while the reminders are on, and the time a pause ends while one holds. */
export function PauseButton() {
  const { on } = breaksConfig.use();
  const pause = usePause();
  if (!on) return null;
  const time = pause && formatTime(pause.until);
  return (
    <Select<string>
      width="shrink-0"
      value=""
      options={[...(pause ? [{ value: "end", label: t("End pause") }] : []), ...choices()]}
      onChange={pick}
      trigger={{
        label: time ? t("Break reminders paused until {time}", { time }) : t("Pause break reminders"),
        menuWidth: 150,
        className: `pressable pressable-fill flex h-7 items-center justify-center gap-1.5 rounded-full ${
          time ? "bg-secondary-container px-2.5 text-on-secondary-container" : "w-7 text-label-3 hover:text-label-2"
        }`,
        content: time ? (
          <>
            <BellSimpleSlash size={14} weight="bold" />
            <span className="tabular text-caption font-medium whitespace-nowrap">{t("Until {time}", { time })}</span>
          </>
        ) : (
          <Coffee size={14} weight="bold" />
        ),
      }}
    />
  );
}
