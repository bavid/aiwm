import { useEffect, useState } from "react";
import { SectionNav, type NavSection } from "../../components/SectionNav";
import { humanize } from "../../lib/errors";
import { useAbout } from "../../lib/hooks";
import { getConfig, saveConfig, type PathsUpdate } from "../../lib/ipc";
import { AppearanceCard } from "./AppearanceCard";
import { BackupCard } from "./BackupCard";
import { Cleanup } from "./Cleanup";
import { DataLocations, type PathField } from "./DataLocations";
import { GeneratedMediaCard } from "./GeneratedMediaCard";
import { NetworkSection } from "./NetworkSection";
import { PerformanceSection } from "./PerformanceSection";
import { RuntimesSection } from "./RuntimesSection";
import { isSameForm, toForm, type SettingsForm } from "./settings-form";
import "./settings.css";

const SECTIONS: NavSection[] = [
  { id: "general", label: "General" },
  { id: "storage", label: "Storage & data" },
  { id: "cleanup", label: "Cleanup" },
  { id: "performance", label: "Performance" },
  { id: "runtimes", label: "Runtimes" },
  { id: "network", label: "Network & API" },
  { id: "backup", label: "Backup" },
];

/** The sections whose fields are part of the saved form. */
const FORM_SECTIONS = new Set(["storage", "performance", "runtimes", "network"]);

export function Settings() {
  const about = useAbout();
  const [loaded, setLoaded] = useState<SettingsForm | null>(null);
  const [form, setForm] = useState<SettingsForm | null>(null);
  const [section, setSection] = useState<string>(SECTIONS[0].id);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [status, setStatus] = useState<{ kind: "ok" | "err"; text: string } | null>(null);

  useEffect(() => {
    getConfig()
      .then((c) => {
        const f = toForm(c);
        setLoaded(f);
        setForm(f);
      })
      .catch((e) => setLoadError(humanize(e)));
  }, []);

  if (loadError) {
    return (
      <div className="settings">
        <p className="error-text">Could not load settings: {loadError}</p>
      </div>
    );
  }
  if (!form || !loaded) {
    return (
      <div className="settings">
        <p className="muted">Loading…</p>
      </div>
    );
  }

  const dirty = !isSameForm(form, loaded);
  const patch = (next: Partial<SettingsForm>) => {
    setForm({ ...form, ...next });
    setStatus(null);
  };
  const patchPaths = (next: Partial<PathsUpdate>) =>
    patch({ paths: { ...form.paths, ...next } });
  const changePath = (field: PathField, value: string) =>
    field === "store_path" ? patch({ store_path: value }) : patchPaths({ [field]: value });

  const save = async () => {
    setSaving(true);
    setStatus(null);
    try {
      const saved = await saveConfig(form);
      const f = toForm(saved);
      setLoaded(f);
      setForm(f);
      setStatus({
        kind: "ok",
        text: "Saved. Offline mode and ComfyUI options apply now; store path, data locations, VRAM budget, model selection and llama.cpp options take effect after a restart.",
      });
    } catch (e) {
      setStatus({ kind: "err", text: humanize(e) });
    } finally {
      setSaving(false);
    }
  };

  // Not every section edits the form; the bar shows where there is something
  // to save, and wherever edits made elsewhere are still waiting.
  const showSaveBar = section !== "cleanup" && (FORM_SECTIONS.has(section) || dirty);

  return (
    <div className="settings">
      <header className="settings__head">
        <h1>Settings</h1>
        <p className="muted">
          Stored in <code>config.toml</code>. Most changes need an app restart —
          each field says which.
        </p>
      </header>

      <div className="settings-body">
        <SectionNav
          sections={SECTIONS}
          activeId={section}
          onChange={setSection}
          ariaLabel="Settings sections"
        />
        <div className="settings-sections">
          {section === "general" && <AppearanceCard />}
          {section === "storage" && (
            <>
              <DataLocations
                paths={form.paths}
                storePath={form.store_path}
                savedPaths={loaded.paths}
                savedStorePath={loaded.store_path}
                about={about}
                onChange={changePath}
              />
              <GeneratedMediaCard
                form={form}
                patch={patch}
                saved={loaded.retention}
                dirty={dirty}
              />
            </>
          )}
          {section === "performance" && <PerformanceSection form={form} patch={patch} />}
          {section === "runtimes" && <RuntimesSection form={form} patch={patch} />}
          {section === "network" && <NetworkSection form={form} patch={patch} />}
          {section === "cleanup" && <Cleanup />}
          {section === "backup" && <BackupCard />}
        </div>
      </div>

      {showSaveBar && (
        <div className="settings__bar">
          {status && (
            <span className={status.kind === "ok" ? "settings__ok" : "error-text"} role="status">
              {status.text}
            </span>
          )}
          {!status && dirty && <span className="muted">Unsaved changes</span>}
          <button
            type="button"
            className="btn btn--primary settings__save"
            disabled={!dirty || saving}
            onClick={save}
          >
            {saving ? "Saving…" : "Save changes"}
          </button>
        </div>
      )}
    </div>
  );
}
