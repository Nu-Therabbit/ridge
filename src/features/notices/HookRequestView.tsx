import { useEffect, useState } from "react";
import { motion } from "motion/react";
import { Check, Checks, Prohibit, Robot, WarningCircle } from "../../ui/iconset";
import { BrandLogo } from "../../ui/brands";
import { content } from "../../design/motion";
import { t } from "../../i18n";
import { keyboardFocus } from "../../platform/native";
import { Button, Empty, TextField } from "../../ui/controls";
import type { HookAnswerItem } from "../../platform/services";
import type { HookApproval, HookQuestion } from "./hooks";
import { answerHook, hookRequests } from "./hooksStore";

function agentLabel(agent: string): string {
  switch (agent) {
    case "claude-code":
    case "claude":
      return "Claude Code";
    case "codex":
      return "Codex";
    case "antigravity":
      return "Antigravity";
    case "cursor":
      return "Cursor";
    default:
      return agent || "Agent";
  }
}

/** Open-notch interactive panel for approving, denying, or answering agent hook requests. */
export function HookRequestView() {
  const queue = hookRequests.use();
  const req = queue[0] ?? null;

  useEffect(() => {
    keyboardFocus(true);
  }, []);

  if (!req) {
    return (
      <Empty
        icon={Robot}
        title={t("No pending requests")}
        text={t("Requests from coding agents appear here when an approval or question is waiting")}
      />
    );
  }

  return (
    <motion.div
      key={req.id}
      className="flex h-full flex-col gap-2.5 px-4 pt-1 pb-3"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1, transition: content.enter }}
    >
      <div className="flex shrink-0 items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          {req.agent === "claude-code" || req.agent === "claude" ? (
            <BrandLogo id="claude" size={14} className="shrink-0 text-label" />
          ) : (
            <Robot size={14} className="shrink-0 text-label" />
          )}
          <span className="truncate text-body font-semibold text-label">
            {req.kind === "question" ? `${agentLabel(req.agent)} · ${t("Question")}` : `${agentLabel(req.agent)} · ${req.tool}`}
          </span>
          {req.shortened && (
            <span className="shrink-0 rounded-full bg-orange/15 px-2 py-0.5 text-caption font-medium text-orange">
              {t("Preview, shortened")}
            </span>
          )}
        </div>
        {queue.length > 1 && (
          <span className="shrink-0 text-caption text-label-3">
            {t("1 of {n}", { n: queue.length })}
          </span>
        )}
      </div>

      {req.cwd && (
        <div dir="ltr" className="shrink-0 truncate text-caption text-label-3" title={req.cwd}>
          {req.cwd}
        </div>
      )}

      {req.kind === "approval" ? <ApprovalBody req={req} /> : <QuestionBody req={req} />}
    </motion.div>
  );
}

const ARM_DELAY_MS = 700;

function useArmed(id: number): boolean {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    setArmed(false);
    const timer = window.setTimeout(() => setArmed(true), ARM_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [id]);
  return armed;
}

function ApprovalBody({ req }: { req: HookApproval }) {
  const armed = useArmed(req.id);
  const [denying, setDenying] = useState(false);
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const send = async (decision: "allow" | "deny", option?: string) => {
    setBusy(true);
    setError("");
    const ok = await answerHook(req.id, {
      decision,
      ...(option ? { option } : {}),
      ...(decision === "deny" && reason.trim() ? { reason: reason.trim() } : {}),
    });
    setBusy(false);
    if (!ok) setError(t("Answer could not be sent (too long or already answered)"));
  };

  return (
    <>
      <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto rounded-[12px] bg-fill-1 p-3 [scrollbar-width:none]">
        {req.command && (
          <pre dir="ltr" className="font-mono text-[12px] leading-[18px] break-all whitespace-pre-wrap text-label">
            {req.command}
          </pre>
        )}
        {req.paths.length > 0 && (
          <div className="flex flex-col gap-0.5 text-caption text-label-2">
            {req.paths.map((p) => (
              <div key={p} dir="ltr" className="break-all whitespace-pre-wrap font-mono text-[11px]" title={p}>
                {p}
              </div>
            ))}
          </div>
        )}
        {req.preview && (
          <pre dir="ltr" className="border-t border-separator pt-2 font-mono text-[11px] leading-[16px] whitespace-pre-wrap text-label-2">
            {req.preview}
          </pre>
        )}
      </div>

      {error && (
        <div className="flex shrink-0 items-center gap-1.5 text-caption text-red" role="status">
          <WarningCircle size={13} weight="bold" />
          <span>{error}</span>
        </div>
      )}

      {denying ? (
        <div className="flex shrink-0 items-center gap-2">
          <TextField
            autoFocus
            value={reason}
            onChange={setReason}
            onSubmit={() => void send("deny")}
            placeholder={t("Reason for denying (optional)")}
            width="flex-1"
          />
          <Button disabled={busy} onClick={() => setDenying(false)}>
            {t("Cancel")}
          </Button>
          <Button primary disabled={busy} onClick={() => void send("deny")}>
            {t("Confirm deny")}
          </Button>
        </div>
      ) : (
        <div className="flex shrink-0 flex-wrap items-center justify-between gap-2">
          <Button disabled={busy} onClick={() => void answerHook(req.id, null)}>
            {t("Hand back")}
          </Button>
          <div className="flex flex-wrap items-center gap-1.5">
            <Button icon={Prohibit} disabled={busy} onClick={() => setDenying(true)}>
              {t("Deny")}
            </Button>
            {!req.shortened &&
              req.suggestions.map((s) => (
                <button
                  key={s.id}
                  type="button"
                  disabled={busy || !armed}
                  onClick={() => void send("allow", s.id)}
                  className="pressable pressable-fill flex min-h-7 items-center gap-1.5 rounded-[12px] bg-fill-2 px-3 py-1 text-start text-footnote font-medium whitespace-normal break-all text-label disabled:opacity-35"
                >
                  <Checks size={13} weight="bold" className="shrink-0" />
                  <span>{s.label}</span>
                </button>
              ))}
            <Button primary icon={Check} disabled={busy || !armed} onClick={() => void send("allow")}>
              {t("Allow")}
            </Button>
          </div>
        </div>
      )}
    </>
  );
}

function QuestionBody({ req }: { req: HookQuestion }) {
  const armed = useArmed(req.id);
  const [selected, setSelected] = useState<string[][]>(() => req.questions.map(() => []));
  const [texts, setTexts] = useState<string[]>(() => req.questions.map(() => ""));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const toggle = (qIndex: number, label: string, multi: boolean) => {
    setSelected((cur) =>
      cur.map((list, i) => {
        if (i !== qIndex) return list;
        if (!multi) return list.includes(label) ? [] : [label];
        return list.includes(label) ? list.filter((x) => x !== label) : [...list, label];
      }),
    );
  };

  const canSubmit = req.questions.every((_, i) => selected[i]?.length > 0 || texts[i]?.trim().length > 0);

  const submit = async () => {
    if (!canSubmit || busy) return;
    setBusy(true);
    setError("");
    const answers: HookAnswerItem[] = req.questions.map((_, i) => ({
      selected: selected[i] ?? [],
      ...(texts[i]?.trim() ? { text: texts[i].trim() } : {}),
    }));
    const ok = await answerHook(req.id, { decision: "answer", answers });
    setBusy(false);
    if (!ok) setError(t("Answer could not be sent (too long or already answered)"));
  };

  return (
    <>
      <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto pr-1 [scrollbar-width:none]">
        {req.questions.map((q, qi) => (
          <div key={qi} className="flex flex-col gap-1.5 rounded-[12px] bg-fill-1 p-3">
            {q.header && <div className="text-caption font-semibold text-label-3">{q.header}</div>}
            <div className="text-body font-medium whitespace-pre-wrap text-label">{q.question}</div>
            {q.options.length > 0 && (
              <div className="mt-1 flex flex-col gap-1">
                {q.options.map((opt, oi) => {
                  const picked = selected[qi]?.includes(opt.value) ?? false;
                  return (
                    <button
                      key={`${qi}-${oi}`}
                      type="button"
                      onClick={() => toggle(qi, opt.value, q.multiSelect)}
                      className={`pressable flex items-start gap-2 rounded-[8px] px-2.5 py-1.5 text-start transition-colors ${
                        picked ? "bg-accent/20 text-label ring-1 ring-accent" : "bg-fill-2 text-label-2 hover:text-label"
                      }`}
                    >
                      <span className="mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border border-separator text-caption">
                        {picked && <Check size={11} weight="bold" />}
                      </span>
                      <span className="min-w-0 flex-1">
                        <span className="block text-footnote font-medium">{opt.label}</span>
                        {opt.description && <span className="block text-caption text-label-3">{opt.description}</span>}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
            <div className="mt-1">
              <TextField
                value={texts[qi] ?? ""}
                onChange={(v) => setTexts((cur) => cur.map((t, i) => (i === qi ? v : t)))}
                placeholder={q.options.length > 0 ? t("Or type your own answer …") : t("Type your answer …")}
                width="w-full"
              />
            </div>
          </div>
        ))}
      </div>

      {error && (
        <div className="flex shrink-0 items-center gap-1.5 text-caption text-red" role="status">
          <WarningCircle size={13} weight="bold" />
          <span>{error}</span>
        </div>
      )}

      <div className="flex shrink-0 items-center justify-between gap-2">
        <Button disabled={busy} onClick={() => void answerHook(req.id, null)}>
          {t("Hand back")}
        </Button>
        <Button primary icon={Check} disabled={!canSubmit || busy || !armed} onClick={() => void submit()}>
          {t("Submit")}
        </Button>
      </div>
    </>
  );
}
