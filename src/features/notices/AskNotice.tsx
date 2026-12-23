import type { ReactNode } from "react";
import { Check, Checks, Prohibit, X } from "../../ui/iconset";
import { t } from "../../i18n";
import { measureText } from "../../notch/row/measure";
import { NOTICE_BUTTON as BUTTON, NOTICE_BUTTON_PAD as PAD, NoticeButton } from "../../notch/row/NoticeButton";
import { ICON_BOX, noticeCard } from "../../notch/row/NoticeCard";
import { AppIcon, brandAccent } from "./NoticePop";
import { askLine, optionLabel, type Ask } from "./asks";
import { answerAsk } from "./store";
import { useArmed } from "./useArmed";

const ICON = 16, LOGO = ICON_BOX, BUTTON_GAP = 4, LABEL_MAX = 110;

/** One button per option and close (no choice); none of them acts in the question's first moments. */
function AskButtons({ a, wide }: { a: Ask; wide?: boolean }) {
  const waits = !useArmed(a.id);
  return (
    <>
      {a.options.map((o) => {
        const label = optionLabel(o, t);
        return (
          <NoticeButton key={o} wide={wide} waits={waits} label={label} onClick={() => answerAsk(a.id, o)}>
            {wide ? <span className="truncate text-footnote font-medium" style={{ maxWidth: LABEL_MAX }}>{label}</span> : <OptionIcon id={o} label={label} />}
          </NoticeButton>
        );
      })}
      <NoticeButton label={t("Schließen")} waits={waits} onClick={() => answerAsk(a.id, null)}>
        <X size={12} weight="bold" />
      </NoticeButton>
    </>
  );
}

/** A question in the closed notch as a card: the logo, the source, the text scrolling three laps, one button per option, and close (no choice). */
export function askNotice(a: Ask, max: number) {
  const labels = a.options.map((o) => optionLabel(o, t));
  const buttons = labels.reduce((w, l) => w + Math.min(LABEL_MAX, measureText(l)) + 2 * PAD + BUTTON_GAP, 0) + BUTTON;
  return noticeCard(
    {
      key: `ask:${a.id}`,
      image: <AppIcon n={a} size={LOGO} rounded />,
      hue: "amber",
      color: brandAccent(a.appName),
      title: a.appName,
      text: askLine(a),
      // Three laps: the command has to be read before it is allowed.
      read: true,
      actionsWidth: buttons,
      actions: (
        <span className="flex" style={{ gap: BUTTON_GAP }}>
          <AskButtons key={a.id} a={a} wide />
        </span>
      ),
    },
    max,
  );
}

function OptionIcon({ id, label }: { id: string; label: string }) {
  if (id === "allow") return <Check size={12} weight="bold" />;
  if (id === "always") return <Checks size={12} weight="bold" />;
  if (id === "deny") return <Prohibit size={12} weight="bold" />;
  return <span className="text-caption font-semibold">{Array.from(label)[0]?.toUpperCase()}</span>;
}

/** The column on a side edge has no room for text: the logo, then round buttons whose labels show as tooltips. */
export function askColumn(a: Ask): { w: number; h: number; draw: () => ReactNode } {
  const n = a.options.length + 1;
  return {
    w: BUTTON,
    h: ICON + n * (BUTTON + BUTTON_GAP),
    draw: () => (
      <span className="flex flex-col items-center" style={{ gap: BUTTON_GAP }} title={askLine(a)}>
        <AppIcon n={a} size={ICON} />
        <AskButtons key={a.id} a={a} />
      </span>
    ),
  };
}
