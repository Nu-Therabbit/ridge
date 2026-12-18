import { useEffect, useState } from "react";
import { t } from "../../../i18n";
import { customUsage, type CustomReading } from "../../../platform/services";
import { settings, updateSettings } from "../../../settings/store";
import { Button, Group, Row, Switch, TextField } from "../../../ui/controls";
import { CodeEditor } from "../../scratchpad/CodeEditor";
import { SecretRow } from "../../settings/SettingsView";
import { refreshUsage } from "../store";
import { hostList, NAME_MAX, newProvider, type CustomProvider } from "./model";
import template from "./template.js?raw";

const add = () => updateSettings((s) => ({ customProviders: [...s.customProviders, newProvider(template)] }));

/** The quota source the user writes: its script, where it may connect, its key, and the user's yes to run it. */
export function CustomSettings() {
  const providers = settings.use().customProviders;
  if (!providers.length)
    return (
      <Group title={t("Custom provider")}>
        <Row icon="code" label={t("Read a quota with your own script")} hint={t("For a service Ridge doesn't know. The script is a short piece of JavaScript; BrimDeck's custom scripts work as they are.")}>
          <Button onClick={add}>{t("Add")}</Button>
        </Row>
      </Group>
    );
  return (
    <>
      {providers.map((p) => (
        <Editor key={p.id} saved={p} />
      ))}
    </>
  );
}

function Editor({ saved }: { saved: CustomProvider }) {
  // Edited here and saved in one step: a script half typed is not a change to confirm.
  const [draft, setDraft] = useState(saved);
  const [hosts, setHosts] = useState(saved.hosts.join(", "));
  const [confirmed, setConfirmed] = useState<boolean | null>(null);
  const [reached, setReached] = useState<string[]>([]);
  const [asked, setAsked] = useState(0);
  const [trial, setTrial] = useState<(CustomReading & { log: string[] }) | "running" | null>(null);
  const [removing, setRemoving] = useState(false);
  const [error, setError] = useState("");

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
        updateSettings((s) => ({ customProviders: s.customProviders.filter((p) => p.id !== saved.id) }));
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
