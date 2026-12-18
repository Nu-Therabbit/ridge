import { useMemo, useRef, type Ref } from "react";
import { indentOf, tokenize, type Language, type TokenKind } from "./highlight";

const colors: Record<TokenKind, string | undefined> = {
  plain: undefined,
  comment: "var(--color-label-3)",
  string: "var(--color-green)",
  number: "var(--color-orange)",
  keyword: "var(--color-link)",
};

const COLOR_LIMIT = 100_000;

// Same metrics on the textarea and the coloured copy below it, or the caret drifts.
const TEXT = "font-mono text-[12px] leading-[18px] [tab-size:4] whitespace-pre";

/**
 * A plain textarea over a coloured <pre> with the same text. Both are sized by their content inside one
 * scroller, so nothing has to keep their scroll positions in sync.
 */
export function CodeEditor(props: { ref?: Ref<HTMLTextAreaElement>; value: string; lang: Language; onChange: (v: string) => void; label: string; placeholder?: string; maxLength: number; className?: string }) {
  const { value: text, lang } = props;
  const area = useRef<HTMLTextAreaElement | null>(null);
  // Past this size, one plain span: tens of thousands of coloured spans would make typing lag.
  const tokens = useMemo(() => (text.length > COLOR_LIMIT ? [{ kind: "plain" as const, text }] : tokenize(text, lang)), [text, lang]);
  const lines = text.split("\n").length;

  // Escape leaves the field first and stops there, so it does not also close the notch; the next Escape closes.
  // Tab indents instead of leaving the field; with a selection it indents every selected line, Shift+Tab outdents.
  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      return e.currentTarget.blur();
    }
    if (e.key !== "Tab" || e.ctrlKey || e.altKey) return;
    e.preventDefault();
    const el = e.currentTarget, ind = indentOf(lang);
    const { selectionStart: a, value } = el;
    // A selection ending at the start of a line (whole lines picked) leaves that next line alone.
    const b = el.selectionEnd > a && value[el.selectionEnd - 1] === "\n" ? el.selectionEnd - 1 : el.selectionEnd;
    const lineStart = value.lastIndexOf("\n", a - 1) + 1;
    if (a === b && !e.shiftKey) {
      el.setRangeText(ind, a, b, "end");
    } else {
      const block = value.slice(lineStart, b);
      const next = e.shiftKey ? block.replace(new RegExp(`^ {1,${ind.length}}`, "gm"), "") : block.replace(/^/gm, ind);
      // An empty selection stays a caret (after the text that was kept).
      el.setRangeText(next, lineStart, b, a === b ? "end" : "select");
    }
    props.onChange(el.value);
  };

  return (
    <div dir="ltr" className={`flex overflow-auto rounded-[12px] bg-fill-1 py-2 [scrollbar-width:thin] ${props.className ?? ""}`} onClick={() => area.current?.focus()}>
      <div aria-hidden className={`${TEXT} shrink-0 pr-3 pl-3 text-right text-label-4 select-none`}>
        {Array.from({ length: lines }, (_, i) => `${i + 1}\n`).join("")}
      </div>
      {/* No min-w-0: the box is at least as wide as the longest line, so the textarea covers all of it. */}
      <div className="relative flex-1 pr-3">
        <pre aria-hidden className={`${TEXT} m-0 min-h-full text-label`}>
          {tokens.map((tk, i) => (
            <span key={i} style={{ color: colors[tk.kind] }}>
              {tk.text}
            </span>
          ))}
          {/* A trailing newline needs a character after it to take up its line. */}
          {"\n"}
        </pre>
        <textarea
          ref={(el) => {
            area.current = el;
            if (typeof props.ref === "function") props.ref(el);
            else if (props.ref) props.ref.current = el;
          }}
          value={text}
          maxLength={props.maxLength}
          onChange={(e) => props.onChange(e.target.value)}
          onKeyDown={onKeyDown}
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          wrap="off"
          aria-label={props.label}
          placeholder={props.placeholder}
          className={`${TEXT} absolute inset-0 resize-none overflow-hidden bg-transparent text-transparent caret-label outline-none placeholder:text-label-4 selection:bg-link/40`}
        />
      </div>
    </div>
  );
}
