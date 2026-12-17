import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ClipboardEvent, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import { content } from "../../design/motion";
import { locale, t } from "../../i18n";
import { isMac } from "../../platform/native";
import { settings } from "../../settings/store";
import { ListBullets, ListChecks, ListNumbers } from "../../ui/iconset";
import { useToolText } from "../window/panel";
import { listEdit } from "./list";
import { lineStart, toHtml, toText, unmarked } from "./listHtml";
import { note } from "./store";

const LIMIT = 1_000_000;

/** A single note that saves itself, no save button. Ctrl + and Ctrl - change the size of its text. Plain text, or with its lists drawn where Settings → Tools → Note says so. */
export function NotesView() {
  return settings.use().noteLists === true ? <ListNote /> : <PlainNote />;
}

/** "Saved", shown for a moment after each change. */
function useSaved(): [boolean, () => void] {
  const [saved, setSaved] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return [
    saved,
    () => {
      setSaved(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setSaved(false), 1200);
    },
  ];
}

/** The line under the note: its words, the buttons of the note with lists, and "Saved". */
function Foot({ text, saved, children }: { text: string; saved: boolean; children?: ReactNode }) {
  // Segmenter, not a split on spaces: Japanese and Chinese have none.
  const words = useMemo(() => [...new Intl.Segmenter(locale(), { granularity: "word" }).segment(text)].filter((s) => s.isWordLike).length, [text]);
  return (
    <div className="mt-1.5 flex h-4 items-center gap-3 px-1 text-caption text-label-3">
      <span className="tabular">{words} {words === 1 ? t("Wort") : t("Wörter")}</span>
      {children}
      <AnimatePresence>
        {saved && (
          <motion.span
            className="ms-auto"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1, transition: content.enter }}
            exit={{ opacity: 0, transition: { duration: 0.4 } }}
          >
            {t("Gespeichert")}
          </motion.span>
        )}
      </AnimatePresence>
    </div>
  );
}

/** The note as a plain text field. Lines that start with "- " or "1. " continue and indent as lists (list.ts). */
function PlainNote() {
  const value = note.use();
  const scale = useToolText("notes");
  const [saved, flash] = useSaved();

  return (
    <div className="flex h-full flex-col px-4 pt-1 pb-1">
      <textarea
        value={value}
        maxLength={LIMIT}
        autoFocus
        dir="auto"
        placeholder={t("Schnelle Notiz …")}
        onKeyDown={(e) => {
          // Enter during composition confirms the IME's candidate; it is not a new line.
          if (e.nativeEvent.isComposing || e.ctrlKey || e.altKey || e.metaKey) return;
          const field = e.currentTarget;
          const edit = listEdit(field.value, field.selectionStart, field.selectionEnd, e.key, e.shiftKey);
          if (!edit) return;
          e.preventDefault();
          field.setSelectionRange(edit.from, edit.to);
          // Through the field's own editing, which keeps Ctrl+Z and fires onChange. Setting the value would empty the undo history.
          if (!document.execCommand(edit.insert ? "insertText" : "delete", false, edit.insert)) {
            field.setRangeText(edit.insert, edit.from, edit.to);
            note.set(field.value);
          }
          field.setSelectionRange(edit.start, edit.end);
        }}
        onChange={(e) => {
          note.set(e.target.value);
          flash();
        }}
        style={{ fontSize: `calc(var(--text-body) * ${scale})`, lineHeight: `calc(var(--text-body--line-height) * ${scale})` }}
        className="flex-1 resize-none rounded-[12px] bg-fill-1 px-3 py-2.5 text-body text-label outline-none [scrollbar-width:none] placeholder:text-label-4"
      />
      <Foot text={value} saved={saved} />
    </div>
  );
}

const exec = (command: string, value?: string) => document.execCommand(command, false, value);
/** The nearest element of that kind the caret is in. */
const inside = (selector: string) => {
  const at = getSelection()?.anchorNode;
  const el = at instanceof Element ? at : at?.parentElement;
  return el?.closest(selector) ?? null;
};

/**
 * The note with its lists drawn: bullets, numbers and checkboxes to tick, where the plain note has "- ", "1. " and "- [ ] ". What
 * is saved is the same plain text (listHtml.ts), so the note reads the same with the setting off, in the bar's preview and in a
 * backup. A marker and a space at the start of a line start a list, Tab and Shift+Tab indent an item, Enter on an empty item ends
 * the list. The field edits through the web view's own commands, which keeps Ctrl+Z.
 */
function ListNote() {
  const value = note.use();
  const scale = useToolText("notes");
  const [saved, flash] = useSaved();
  /** The list the caret is in, by the command that makes it, for the pressed button. */
  const [on, setOn] = useState<string | null>(null);
  const field = useRef<HTMLDivElement>(null);

  const look = () => {
    const list = inside("ul, ol");
    setOn(!list || !field.current?.contains(list) ? null : list.tagName === "OL" ? "insertOrderedList" : list.hasAttribute("data-check") ? "check" : "insertUnorderedList");
  };
  const save = () => {
    note.set(toText(field.current!.innerHTML));
    look();
    flash();
  };
  const run = (command: string) => {
    const list = inside("ul, ol");
    const checks = list?.matches("ul[data-check]") ? list : null;
    if (command === "check") {
      // Out of the checklist, or the list the caret is in (a new one where there is none) becomes one.
      if (checks || list?.tagName !== "UL") exec("insertUnorderedList");
      if (!checks) inside("ul")?.setAttribute("data-check", "");
    } else if (command === "insertUnorderedList" && checks) {
      checks.removeAttribute("data-check");
      checks.querySelectorAll(":scope > li[data-done]").forEach((li) => li.removeAttribute("data-done"));
    } else {
      exec(command);
    }
    // A change of attribute is no input to the field, so it does not save itself.
    save();
  };
  /** Ticks an item of a checklist, or takes its tick off. */
  const tick = (li: Element) => {
    li.toggleAttribute("data-done");
    save();
  };
  /** The selection onto the clipboard as the note's text, list markers included; false when nothing is selected. */
  const copy = (e: ClipboardEvent) => {
    const sel = getSelection();
    if (!sel?.rangeCount || sel.isCollapsed) return false;
    const range = sel.getRangeAt(0);
    const from = range.commonAncestorContainer;
    const box = document.createElement("div");
    // Items picked out of one list come without it; its copy around them says which markers they take.
    const list = from instanceof HTMLUListElement || from instanceof HTMLOListElement ? box.appendChild(from.cloneNode(false)) : box;
    list.appendChild(range.cloneContents());
    e.preventDefault();
    e.clipboardData.setData("text/plain", toText(box.innerHTML));
    return true;
  };

  // ponytail: the field is filled once, when the tool opens. A note typed in another Ridge window while this one shows it arrives
  // at the next opening; follow `note` here if two windows ever edit at once.
  useLayoutEffect(() => {
    const el = field.current!;
    el.innerHTML = toHtml(note.get());
    el.focus();
    const typed = (e: InputEvent) => {
      // Bold, italic and the like, which the web view offers on its own keys: the note is plain text.
      if (e.inputType.startsWith("format") && e.inputType !== "formatIndent" && e.inputType !== "formatOutdent") return e.preventDefault();
      // The field has no maxLength of its own.
      if (e.inputType.startsWith("insert") && el.innerText.length >= LIMIT) return e.preventDefault();
      // The space after "-", "1." or "[]" at the start of a paragraph starts a list. Here and not on the key, so an IME's space counts too.
      const sel = getSelection();
      if (e.inputType !== "insertText" || e.data !== " " || !sel?.isCollapsed || inside("li")) return;
      const line = inside("div");
      const before = document.createRange();
      before.setStart(line && line !== el && el.contains(line) ? line : el, 0);
      before.setEnd(sel.anchorNode!, sel.anchorOffset);
      const command = lineStart(before.toString());
      if (!command) return;
      e.preventDefault();
      sel.setBaseAndExtent(before.startContainer, before.startOffset, before.endContainer, before.endOffset);
      exec("delete");
      run(command);
    };
    el.addEventListener("beforeinput", typed);
    return () => el.removeEventListener("beforeinput", typed);
  }, []);

  const mod = isMac ? "⌘" : "Ctrl+";
  const space = t("Leertaste");
  const tools: [command: string, label: string, hint: string, face: ReactNode][] = [
    ["insertUnorderedList", t("Aufzählung"), `- + ${space}`, <ListBullets size={14} />],
    ["insertOrderedList", t("Nummerierte Liste"), `1. + ${space}`, <ListNumbers size={14} />],
    ["check", t("Checkliste"), `[] + ${space} · ${mod}Enter ✓`, <ListChecks size={14} />],
  ];

  return (
    <div className="flex h-full flex-col px-4 pt-1 pb-1">
      <div className="relative flex min-h-0 flex-1">
        <div
          ref={field}
          contentEditable
          suppressContentEditableWarning
          role="textbox"
          aria-multiline
          aria-label={t("Notiz")}
          dir="auto"
          spellCheck
          onInput={(e) => {
            // The item Enter starts in a checklist is a copy of the one before it, tick included.
            if ((e.nativeEvent as InputEvent).inputType === "insertParagraph") inside("li")?.removeAttribute("data-done");
            save();
          }}
          onKeyUp={look}
          onMouseUp={look}
          onMouseDown={(e) => {
            // A press on an item's box ticks it. The box is the item's own padding, so the press lands on the item, not its text.
            const li = e.target instanceof HTMLLIElement && e.target.parentElement?.matches("ul[data-check]") ? e.target : null;
            if (!li) return;
            const box = li.getBoundingClientRect();
            const rtl = getComputedStyle(li).direction === "rtl";
            if ((rtl ? box.right - e.clientX : e.clientX - box.left) > 22 * scale) return;
            e.preventDefault();
            tick(li);
          }}
          onKeyDown={(e) => {
            // Enter during composition belongs to the IME.
            if (e.nativeEvent.isComposing) return;
            const li = inside("li");
            // The box by keyboard.
            if (e.key === "Enter" && (isMac ? e.metaKey : e.ctrlKey) && li?.parentElement?.matches("ul[data-check]")) {
              e.preventDefault();
              return tick(li);
            }
            if (e.ctrlKey || e.altKey || e.metaKey || e.key !== "Tab" || !li) return;
            // Shift+Tab on an item that is not indented leaves the note, as it does on any line.
            if (e.shiftKey && !li.parentElement?.parentElement?.closest("ul, ol")) return;
            e.preventDefault();
            exec(e.shiftKey ? "outdent" : "indent");
            // The list the web view makes for an indented item is a plain one; in a checklist it is a checklist too.
            const list = inside("ul");
            if (list?.parentElement?.closest("ul, ol")?.hasAttribute("data-check")) list.setAttribute("data-check", "");
            save();
          }}
          onCopy={copy}
          onCut={(e) => copy(e) && exec("delete")}
          onPaste={(e) => {
            // As text: what a page or another app puts on the clipboard brings its own fonts, colours and pictures.
            e.preventDefault();
            const room = LIMIT - e.currentTarget.innerText.length;
            if (room > 0) exec("insertText", e.clipboardData.getData("text/plain").slice(0, room));
          }}
          onDrop={(e) => e.preventDefault()}
          style={{ fontSize: `calc(var(--text-body) * ${scale})`, lineHeight: `calc(var(--text-body--line-height) * ${scale})` }}
          className="note-text min-w-0 flex-1 overflow-y-auto rounded-[12px] bg-fill-1 px-3 py-2.5 text-body break-words whitespace-pre-wrap text-label outline-none [scrollbar-width:none]"
        />
        {value === "" && (
          <span
            aria-hidden
            style={{ fontSize: `calc(var(--text-body) * ${scale})`, lineHeight: `calc(var(--text-body--line-height) * ${scale})` }}
            className="pointer-events-none absolute start-3 top-2.5 text-body text-label-4"
          >
            {t("Schnelle Notiz …")}
          </span>
        )}
      </div>
      <Foot text={unmarked(value)} saved={saved}>
        <span role="toolbar" aria-label={t("Listen und Checklisten")} className="flex items-center gap-0.5">
          {tools.map(([command, label, hint, face]) => (
            <button
              key={command}
              type="button"
              title={`${label} (${hint})`}
              aria-label={label}
              aria-pressed={on === command}
              // The press must not take the caret out of the note.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => run(command)}
              className={`grid h-4 w-5 place-items-center rounded-[5px] transition-colors duration-150 ${on === command ? "bg-fill-2 text-label" : "hover:text-label-2"}`}
            >
              {face}
            </button>
          ))}
        </span>
      </Foot>
    </div>
  );
}
