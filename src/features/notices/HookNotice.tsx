import type { ReactNode } from "react";
import { ArrowRight, Robot, X } from "../../ui/iconset";
import { BrandLogo, brandColor } from "../../ui/brands";
import { t } from "../../i18n";
import { navigate, openOn } from "../../notch/nav";
import { measureText } from "../../notch/row/measure";
import { NOTICE_BUTTON as BUTTON, NOTICE_BUTTON_PAD as PAD, NoticeButton } from "../../notch/row/NoticeButton";
import { noticeCard } from "../../notch/row/NoticeCard";
import type { HookRestorePrompt } from "../../platform/services";
import type { HookNoticeItem, HookRequest } from "./hooks";
import { agentLabel, answerHook, answerHookRestore, dismissHookPop } from "./hooksStore";

const ICON = 16, BUTTON_GAP = 4, LABEL_MAX = 110;

function summary(req: HookRequest): string {
  if (req.kind === "question") {
    return req.questions.map((q) => q.question).join(" · ");
  }
  // An arrow only for one path to one other; anything more is told apart in the open view.
  const move = req.paths.length === 2 && req.paths[0].role === "source" && req.paths[1].role === "destination";
  return [req.command, req.paths.map((p) => p.path).join(move ? " → " : ", "), req.preview].filter(Boolean).join(" · ") || req.tool;
}

/** A pending agent approval or question in the closed notch: opens the interactive view or hands back to the agent. */
export function hookNotice(req: HookRequest, max: number) {
  const actionLabel = req.kind === "question" ? t("Answer") : t("Review");
  const buttons = Math.min(LABEL_MAX, measureText(actionLabel)) + 2 * PAD + BUTTON_GAP + BUTTON;
  return noticeCard(
    {
      key: `hook:${req.id}`,
      icon: req.agent === "claude-code" || req.agent === "claude" ? <BrandLogo id="claude" size={ICON} /> : <Robot size={ICON} />,
      hue: "amber",
      color: brandColor.claude,
      title: req.kind === "question" ? `${agentLabel(req.agent)} · ${t("Question")}` : `${agentLabel(req.agent)} · ${req.tool}`,
      text: summary(req),
      read: true,
      onOpen: () => openOn("hook"),
      actionsWidth: buttons,
      actions: (
        <span className="flex" style={{ gap: BUTTON_GAP }}>
          <button
            type="button"
            aria-label={actionLabel}
            title={actionLabel}
            className="pressable pointer-events-auto flex shrink-0 items-center justify-center rounded-full bg-fill-2 text-label hover:bg-fill-3"
            style={{ height: BUTTON, paddingInline: PAD }}
            onClick={() => openOn("hook")}
          >
            <span className="truncate text-footnote font-medium" style={{ maxWidth: LABEL_MAX }}>
              {actionLabel}
            </span>
          </button>
          <NoticeButton label={t("Hand back")} onClick={() => void answerHook(req.id, null)}>
            <X size={12} weight="bold" />
          </NoticeButton>
        </span>
      ),
    },
    max,
  );
}

/** A transient finished, notification, or notice-only card from an agent hook. */
export function hookPopNotice(pop: HookNoticeItem, max: number) {
  return noticeCard(
    {
      key: `hook-pop:${pop.id}`,
      icon: <BrandLogo id="claude" size={ICON} />,
      hue: pop.kind === "notice_only" ? "amber" : "green",
      color: brandColor.claude,
      title: pop.title,
      text: pop.body || undefined,
      onOpen: () => openOn("agents"),
      actionsWidth: BUTTON,
      actions: (
        <NoticeButton label={t("Close")} onClick={dismissHookPop}>
          <X size={12} weight="bold" />
        </NoticeButton>
      ),
    },
    max,
  );
}

/** Side-edge column variant for a pending hook request. */
export function hookColumn(req: HookRequest): { w: number; h: number; draw: () => ReactNode } {
  return {
    w: BUTTON,
    h: ICON + 2 * (BUTTON + BUTTON_GAP),
    draw: () => (
      <span className="flex flex-col items-center" style={{ gap: BUTTON_GAP }} title={summary(req)}>
        <Robot size={ICON} weight="bold" />
        <button
          type="button"
          aria-label={req.kind === "question" ? t("Answer") : t("Review")}
          title={req.kind === "question" ? t("Answer") : t("Review")}
          className="pressable pointer-events-auto flex shrink-0 items-center justify-center rounded-full bg-fill-2 text-label hover:bg-fill-3"
          style={{ width: BUTTON, height: BUTTON }}
          onClick={() => openOn("hook")}
        >
          <ArrowRight size={12} weight="bold" />
        </button>
        <NoticeButton label={t("Hand back")} onClick={() => void answerHook(req.id, null)}>
          <X size={12} weight="bold" />
        </NoticeButton>
      </span>
    ),
  };
}

/** Side-edge column variant for a transient hook finished/notification notice (`hookPop`). */
export function hookPopColumn(pop: HookNoticeItem): { w: number; h: number; draw: () => ReactNode } {
  const label = pop.body ? `${pop.title}: ${pop.body}` : pop.title;
  return {
    w: BUTTON,
    h: BUTTON + BUTTON_GAP + BUTTON,
    draw: () => (
      <span className="flex flex-col items-center" style={{ gap: BUTTON_GAP }} title={label}>
        <button
          type="button"
          aria-label={label}
          title={label}
          className="pressable pointer-events-auto flex shrink-0 items-center justify-center rounded-full bg-fill-2 hover:bg-fill-3"
          style={{ width: BUTTON, height: BUTTON, color: pop.kind === "notice_only" ? "var(--color-orange)" : brandColor.claude }}
          onClick={() => openOn("agents")}
        >
          <BrandLogo id="claude" size={13} />
        </button>
        <NoticeButton label={t("Close")} onClick={dismissHookPop}>
          <X size={12} weight="bold" />
        </NoticeButton>
      </span>
    ),
  };
}

/** One-time closed-notch prompt to restore agent hooks after an uninstall that kept app data. */
export function hookRestoreNotice(prompt: HookRestorePrompt, max: number) {
  const restoreLabel = t("Restore");
  const buttons = Math.min(LABEL_MAX, measureText(restoreLabel)) + 2 * PAD + BUTTON_GAP + BUTTON;
  const agentsText = prompt.agents.map(agentLabel).join(", ");
  return noticeCard(
    {
      key: `hook-restore:${prompt.agents.join(",")}`,
      icon: <Robot size={ICON} />,
      hue: "amber",
      color: brandColor.claude,
      title: t("Restore agent hooks?"),
      text: agentsText,
      read: true,
      onOpen: () => navigate("settings", "settings-hooks"),
      actionsWidth: buttons,
      actions: (
        <span className="flex" style={{ gap: BUTTON_GAP }}>
          <button
            type="button"
            aria-label={restoreLabel}
            title={restoreLabel}
            className="pressable pointer-events-auto flex shrink-0 items-center justify-center rounded-full bg-fill-2 text-label hover:bg-fill-3"
            style={{ height: BUTTON, paddingInline: PAD }}
            onClick={() => void answerHookRestore(true)}
          >
            <span className="truncate text-footnote font-medium" style={{ maxWidth: LABEL_MAX }}>
              {restoreLabel}
            </span>
          </button>
          <NoticeButton label={t("Not now")} onClick={() => void answerHookRestore(false)}>
            <X size={12} weight="bold" />
          </NoticeButton>
        </span>
      ),
    },
    max,
  );
}

/** Side-edge column variant for the one-time agent hook restore prompt. */
export function hookRestoreColumn(prompt: HookRestorePrompt): { w: number; h: number; draw: () => ReactNode } {
  const label = `${t("Restore agent hooks?")}: ${prompt.agents.map(agentLabel).join(", ")}`;
  return {
    w: BUTTON,
    h: ICON + 2 * (BUTTON + BUTTON_GAP),
    draw: () => (
      <span className="flex flex-col items-center" style={{ gap: BUTTON_GAP }} title={label}>
        <Robot size={ICON} weight="bold" />
        <button
          type="button"
          aria-label={t("Restore")}
          title={t("Restore")}
          className="pressable pointer-events-auto flex shrink-0 items-center justify-center rounded-full bg-fill-2 text-label hover:bg-fill-3"
          style={{ width: BUTTON, height: BUTTON }}
          onClick={() => void answerHookRestore(true)}
        >
          <ArrowRight size={12} weight="bold" />
        </button>
        <NoticeButton label={t("Not now")} onClick={() => void answerHookRestore(false)}>
          <X size={12} weight="bold" />
        </NoticeButton>
      </span>
    ),
  };
}
