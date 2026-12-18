import { useEffect, useRef, useState } from "react";
import { Reorder } from "motion/react";
import { Check, DotsSixVertical, PencilSimple, Plus } from "../../../ui/iconset";
import { springs } from "../../../design/motion";
import { t } from "../../../i18n";
import { customUsage, type CustomReading } from "../../../platform/services";
import { settings, updateSettings } from "../../../settings/store";
import { Button, Group, Row, Switch, TextField } from "../../../ui/controls";
import { CodeEditor } from "../../scratchpad/CodeEditor";
import { SecretRow } from "../../settings/SettingsView";
import { refreshUsage } from "../store";
import { ProviderLogo } from "./look";
import { hostList, moveProvider, NAME_MAX, newProvider, removeProvider, renameProvider, reorderProviders, usageIdOf, type CustomProvider } from "./model";
import template from "./template.js?raw";

/** The quota sources the user writes: their order, names, scripts, allowed hosts, keys, and confirmations. */
export function CustomSettings() {
  const providers = settings.use().customProviders;
  const [editingId, setEditingId] = useState<string | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [nameDraft, setNameDraft] = useState("");
  // While dragging, the order lives here and is saved once on drop, not on every step.
  const [moving, setMovingState] = useState<string[] | null>(null);
  const movingRef = useRef<string[] | null>(null);
  const setMoving = (next: string[] | null) => setMovingState((movingRef.current = next));

  const add = () => {
    const created = newProvider(template, undefined, settings.get().customProviders.map((p) => p.id));
    updateSettings((s) => ({ customProviders: [...s.customProviders, created] }));
    setEditingId(created.id);
  };

  if (!providers.length)
    return (
      <Group title={t("Custom provider")}>
        <Row icon="code" label={t("Read a quota with your own script")} hint={t("For a service Ridge doesn't know. The script is a short piece of JavaScript; BrimDeck's custom scripts work as they are.")}>
          <Button onClick={add}>{t("Add")}</Button>
        </Row>
      </Group>
    );

  const shown = moving ? reorderProviders(providers, moving) : providers;
  const saveOrder = (ids: string[]) => updateSettings((s) => ({ customProviders: reorderProviders(s.customProviders, ids) }));
  const move = (id: string, by: number) => updateSettings((s) => ({ customProviders: moveProvider(s.customProviders, id, by) }));
  const commitRename = () => {
    if (!renaming) return;
    const id = renaming;
    updateSettings((s) => ({ customProviders: renameProvider(s.customProviders, id, nameDraft) }));
    setRenaming(null);
  };
  const editing = providers.find((p) => p.id === editingId) ?? null;

  return (
    <>
      <Group title={t("Custom providers")}>
        <Reorder.Group as="div" axis="y" values={shown.map((p) => p.id)} onReorder={setMoving} className="divide-y divide-separator">
          {shown.map((p) => {
            const open = editing?.id === p.id;
            return (
              <Reorder.Item
                key={p.id}
                value={p.id}
                as="div"
                transition={springs.snappy}
                onDragStart={() => setDragging(p.id)}
                onDragEnd={() => {
                  setDragging(null);
                  if (movingRef.current) saveOrder(movingRef.current);
                  setMoving(null);
                }}
                whileDrag={{ scale: 1.02 }}
                tabIndex={0}
                aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
                onKeyDown={(e) => {
                  if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
                  e.preventDefault();
                  move(p.id, e.key === "ArrowUp" ? -1 : 1);
                }}
                className={`group relative flex min-h-11 cursor-grab items-center gap-2.5 px-3 py-1.5 outline-none focus-visible:bg-fill-2 active:cursor-grabbing ${
                  dragging === p.id ? "z-10 rounded-[10px] bg-elevated shadow-[0_6px_18px_rgb(0_0_0/0.45)] material:shadow-level4 m3-dragged" : ""
                }`}
              >
                <span title={t("Drag or Alt+Up/Down to reorder")} className="-ms-1 shrink-0">
                  <DotsSixVertical size={13} weight="bold" className="text-label-4 transition-colors group-hover:text-label-3" />
                </span>
                <ProviderLogo id={usageIdOf(p.id)} size={14} className="shrink-0 text-label-2" />
                <div className="min-w-0 flex-1 select-none">
                  {renaming === p.id ? (
                    <div
                      onPointerDown={(e) => e.stopPropagation()}
                      onKeyDown={(e) => {
                        e.stopPropagation();
                        if (e.key === "Escape") setRenaming(null);
                      }}
                    >
                      <TextField autoFocus value={nameDraft} onChange={setNameDraft} onSubmit={commitRename} placeholder={t("Custom provider")} width="w-40" />
                    </div>
                  ) : (
                    <div className="truncate text-body text-label">{p.name || t("Custom provider")}</div>
                  )}
                  <div className="truncate text-caption text-label-3">{p.site || t("No site set")}</div>
                </div>
                <div className="flex items-center gap-1.5" onPointerDown={(e) => e.stopPropagation()}>
                  <button
                    aria-label={renaming === p.id ? t("Save") : t("Rename")}
                    title={renaming === p.id ? t("Save") : t("Rename")}
                    onClick={() => {
                      if (renaming === p.id) return commitRename();
                      setNameDraft(p.name);
                      setRenaming(p.id);
                    }}
                    className={`pressable flex size-6 items-center justify-center rounded-full text-label-3 hover:text-label-2 ${renaming === p.id ? "" : "opacity-0 group-hover:opacity-100 focus-visible:opacity-100"}`}
                  >
                    {renaming === p.id ? <Check size={12} weight="bold" /> : <PencilSimple size={12} weight="bold" />}
                  </button>
                  <Button onClick={() => setEditingId(open ? null : p.id)}>{open ? t("Done") : t("Edit")}</Button>
                </div>
              </Reorder.Item>
            );
          })}
        </Reorder.Group>
        <Row icon="add" label="">
          <Button icon={Plus} onClick={add}>
            {t("Add custom provider")}
          </Button>
        </Row>
      </Group>
      {editing && <Editor key={editing.id} saved={editing} onRemoved={() => setEditingId((cur) => (cur === editing.id ? null : cur))} />}
    </>
  );
}

function Editor({ saved, onRemoved }: { saved: CustomProvider; onRemoved: () => void }) {
  // Edited here and saved in one step: a script half typed is not a change to confirm.
  const [draft, setDraft] = useState(saved);
  const prevSavedName = useRef(saved.name);
  const [hosts, setHosts] = useState(saved.hosts.join(", "));
  const [confirmed, setConfirmed] = useState<boolean | null>(null);
  const [reached, setReached] = useState<string[]>([]);
  const [asked, setAsked] = useState(0);
  const [trial, setTrial] = useState<(CustomReading & { log: string[] }) | "running" | null>(null);
  const [removing, setRemoving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (saved.name !== prevSavedName.current) {
      const oldName = prevSavedName.current;
      prevSavedName.current = saved.name;
      setDraft((cur) => (cur.name === oldName ? { ...cur, name: saved.name } : cur));
    }
  }, [saved.name]);

  // "Remove for good" is for the click that follows, not for one made much later.
  useEffect(() => {
    if (!removing) return;
    const id = setTimeout(() => setRemoving(false), 6000);
    return () => clearTimeout(id);
  }, [removing]);

  useEffect(() => {
    let live = true;
    // Until the answer for what is saved now comes, nothing of the last one stays on screen.
    setConfirmed(null);
    setReached([]);
    customUsage.confirmed(saved).then(
      (answer) => {
        if (!live) return;
        setConfirmed(answer.confirmed);
        setReached(answer.hosts);
      },
      () => live && setConfirmed(false),
    );
    return () => {
      live = false;
    };
  }, [saved, asked]);

  const next: CustomProvider = { ...draft, name: draft.name.trim().slice(0, NAME_MAX), site: draft.site.trim(), hosts: hostList(hosts) };
  const dirty = JSON.stringify(next) !== JSON.stringify(saved);
  const save = () => {
    setTrial(null);
    updateSettings((s) => ({ customProviders: s.customProviders.map((p) => (p.id === saved.id ? next : p)) }));
  };
  const allow = () => {
    setError("");
    customUsage.confirm(saved).then(
      () => {
        setAsked((n) => n + 1);
        void refreshUsage();
      },
      (e) => setError(String(e)),
    );
  };
  const test = () => {
    setTrial("running");
    customUsage.test(saved).then(setTrial, (e) => setTrial({ plan: null, items: [], error: "failed", message: String(e), updatedAt: 0, log: [] }));
  };
  const remove = () => {
    if (!removing) return setRemoving(true);
    customUsage.remove(saved.id).then(
      () => {
        updateSettings((s) => ({ customProviders: removeProvider(s.customProviders, saved.id) }));
        onRemoved();
        void refreshUsage();
      },
      (e) => setError(String(e)),
    );
  };

  const reach = reached.join(", ");
  return (
    <Group title={saved.name || t("Custom provider")}>
      <Row icon="label" label={t("Name")}>
        <TextField value={draft.name} onChange={(name) => setDraft({ ...draft, name })} placeholder={t("Custom provider")} width="w-52" />
      </Row>
      <Row icon="language" label={t("Site address")} hint={t("The script gets this as ctx.site and may connect to its host.")}>
        <TextField value={draft.site} onChange={(site) => setDraft({ ...draft, site })} placeholder="https://api.example.com" width="w-52" />
      </Row>
      <Row icon="dns" label={t("More allowed hosts")} hint={t("Other hosts the script may connect to, separated by commas.")}>
        <TextField value={hosts} onChange={setHosts} placeholder="usage.example.com" width="w-52" />
      </Row>
      <Row icon="cable" label={t("Allow local addresses")} hint={t("Lets the script reach this PC and your network, for a proxy you run yourself. Still HTTPS only.")}>
        <Switch label={t("Allow local addresses")} checked={draft.allowLocal} onChange={(allowLocal) => setDraft({ ...draft, allowLocal })} />
      </Row>
      <div className="px-3 py-2.5">
        <CodeEditor value={draft.script} lang="javascript" onChange={(script) => setDraft({ ...draft, script })} label={t("Script")} maxLength={128_000} className="max-h-72 min-h-40" />
        {dirty && (
          <div className="mt-2 flex justify-end gap-2">
            <Button
              onClick={() => {
                setDraft(saved);
                setHosts(saved.hosts.join(", "));
              }}
            >
              {t("Discard")}
            </Button>
            <Button onClick={save}>{t("Save")}</Button>
          </div>
        )}
      </div>
      {!dirty && confirmed === false && (
        <Row icon="check_circle" label={t("This script is not allowed to run yet")} hint={reach ? t("Allowing it gives the script your key for this provider. It may send the key to: {hosts}. Read the script first if you didn't write it.", { hosts: reach }) : t("Allowing it runs the script with your key for this provider. It has no host it may connect to.")}>
          <Button onClick={allow}>{t("Allow this script")}</Button>
        </Row>
      )}
      <SecretRow name={`usage.custom.${saved.id}`} icon="key" label={t("API key")} hint={t("The script gets it as ctx.secrets.key. It stays on this PC.")} onSaved={() => void refreshUsage()} />
      <Row icon="data_usage" label={t("Test connection")} hint={dirty ? t("Save your changes first.") : confirmed === false ? t("Allow the script first.") : undefined}>
        <Button disabled={dirty || !confirmed || trial === "running"} onClick={test}>
          {trial === "running" ? t("Running …") : t("Run")}
        </Button>
      </Row>
      {trial !== null && trial !== "running" && (
        <div className="px-3 py-2.5" role="status">
          <pre className="max-h-48 overflow-auto rounded-[12px] bg-fill-1 px-3 py-2 font-mono text-[12px] leading-[18px] whitespace-pre-wrap text-label-2">
            {[
              trial.error ? trial.message || trial.error : trial.items.map((i) => [i.label, i.percent !== null ? `${Math.round(i.percent)} %` : "", i.value, i.suffix, i.note, i.reset].filter(Boolean).join("  ")).join("\n"),
              ...(trial.log.length ? ["", t("Log"), ...trial.log] : []),
            ].join("\n")}
          </pre>
        </div>
      )}
      <Row icon="delete" label={t("Remove this provider")} hint={removing ? t("Its key is deleted from this PC too.") : error || undefined}>
        <Button onClick={remove}>{removing ? t("Remove for good") : t("Remove")}</Button>
      </Row>
    </Group>
  );
}
