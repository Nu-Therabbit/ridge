import { useRef, useState } from "react";
import { ArrowCounterClockwise, Check, Copy, Trash, X } from "../../ui/iconset";
import { HeaderActions, HeaderButton } from "../../notch/header";
import { createStore } from "../../lib/store";
import { Select } from "../../ui/controls";
import { t } from "../../i18n";
import { LANGUAGES, type Language } from "./highlight";
import { CodeEditor } from "./CodeEditor";

interface Pad { lang: Language; texts: Partial<Record<Language, string>> }
/** One draft per language, saved on every keystroke (localStorage, nothing leaves the PC). */
const pad = createStore<Pad>({ lang: "javascript", texts: {} }, { persist: "scratchpad" });
pad.set((s) => ({ lang: LANGUAGES.includes(s?.lang) ? s.lang : "javascript", texts: typeof s?.texts === "object" && s.texts ? s.texts : {} }));

const names: Record<Language, string> = { javascript: "JavaScript", typescript: "TypeScript", rust: "Rust", python: "Python", plain: "Nur Text" };
/** The draft taken by the last Clear, for one undo; kept while the notch closes, dropped on the next edit. */
let cleared: { lang: Language; text: string } | null = null;

export function ScratchpadView() {
  const { lang, texts } = pad.use();
  const text = texts[lang] ?? "";
  const [copied, setCopied] = useState<"ok" | "failed" | null>(null);
  const [, redraw] = useState(0);
  const canUndo = !text && cleared?.lang === lang;
  const area = useRef<HTMLTextAreaElement>(null);
  const setText = (v: string) => pad.set((s) => ({ ...s, texts: { ...s.texts, [s.lang]: v } }));

  const edit = (v: string) => {
    cleared = null;
    setText(v);
  };
  const clearOrUndo = () => {
    if (canUndo) {
      setText(cleared!.text);
      cleared = null;
    } else {
      cleared = { lang, text };
      setText("");
    }
    redraw((n) => n + 1);
    area.current?.focus();
  };

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied("ok");
    } catch {
      setCopied("failed");
    }
    window.setTimeout(() => setCopied(null), 1600);
  };

  return (
    <div className="flex h-full flex-col px-4 pt-1 pb-1">
      <HeaderActions>
        <Select width="w-32" value={lang} onChange={(l) => pad.set((s) => ({ ...s, lang: l }))} options={LANGUAGES.map((l) => ({ value: l, label: t(names[l]) }))} />
        <HeaderButton label={copied === "ok" ? t("Kopiert") : copied === "failed" ? t("Kopieren fehlgeschlagen") : t("Kopieren")} disabled={!text} onClick={() => void copy()}>
          {copied === "ok" ? <Check size={14} weight="bold" /> : copied === "failed" ? <X size={14} weight="bold" className="text-red" /> : <Copy size={14} weight="bold" />}
        </HeaderButton>
        <HeaderButton label={canUndo ? t("Leeren rückgängig") : t("Leeren")} disabled={!text && !canUndo} onClick={clearOrUndo}>
          {canUndo ? <ArrowCounterClockwise size={14} weight="bold" /> : <Trash size={14} weight="bold" />}
        </HeaderButton>
      </HeaderActions>

      <CodeEditor ref={area} value={text} lang={lang} onChange={edit} label={t("Code")} placeholder={t("Code hier schreiben, wird lokal gespeichert")} maxLength={200_000} className="min-h-0 flex-1" />
    </div>
  );
}
