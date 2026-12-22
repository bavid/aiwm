import { useEffect, useState } from "react";
import { SectionNav, type NavSection } from "../../components/SectionNav";
import { useModels } from "../../lib/hooks";
import type { ModelType } from "../../lib/ipc";
import { Catalog, type CatalogTab } from "./Catalog";
import { ColibriPanel } from "./ColibriPanel";
import { Discover } from "./Discover";
import { Downloads } from "./Downloads";
import { ImportForm } from "./ImportForm";
import { ModelLibrary } from "./ModelLibrary";
import { Packages } from "./Packages";
import { StoragePanel } from "./StoragePanel";
import { UpgradeChecks } from "./UpgradeChecks";
import "./models.css";

/** A request from another tab to open a specific part of this one — today
 *  only the Dataset tab's "More captioners…" link. */
export type ModelsFocus = "training";

type ModelsProps = {
  focus: ModelsFocus | null;
  /** Clears the hand-over so re-visiting the tab does not jump again. */
  onFocusConsumed: () => void;
};

const MODEL_SECTIONS: NavSection[] = [
  { id: "library", label: "Library" },
  { id: "packages", label: "Packages" },
  { id: "add", label: "Add models" },
  { id: "discover", label: "Discover" },
  { id: "downloads", label: "Downloads" },
  { id: "maintenance", label: "Maintenance" },
];

export function Models({ focus, onFocusConsumed }: ModelsProps) {
  const { data: models, error, refetch } = useModels();
  const [modelType, setModelType] = useState<ModelType>("chat");
  const [section, setSection] = useState<string>(MODEL_SECTIONS[0].id);
  const [catalogTab, setCatalogTab] = useState<CatalogTab>("image");
  /** Bumped to make the catalog scroll into view and focus its active tab. */
  const [catalogFocusRequest, setCatalogFocusRequest] = useState(0);

  useEffect(() => {
    if (focus !== "training") return;
    setSection("add");
    setCatalogTab("training");
    setCatalogFocusRequest((n) => n + 1);
    onFocusConsumed();
  }, [focus, onFocusConsumed]);

  return (
    <div className="models">
      <header className="models__head">
        <h1>Models</h1>
      </header>
      <div className="models-body">
        <SectionNav
          sections={MODEL_SECTIONS}
          activeId={section}
          onChange={setSection}
          ariaLabel="Models sections"
        />
        <div className="models-sections">
          {section === "library" && <ModelLibrary models={models} error={error} />}

          {section === "packages" && (
            <Packages
              onViewDownloads={() => setSection("downloads")}
              onAddModels={() => setSection("add")}
            />
          )}

          {section === "add" && (
            <>
              <Catalog
                tab={catalogTab}
                onTabChange={setCatalogTab}
                focusRequest={catalogFocusRequest}
              />
              <ImportForm modelType={modelType} setModelType={setModelType} onImported={refetch} />
            </>
          )}

          {section === "discover" && <Discover onViewDownloads={() => setSection("downloads")} />}

          {section === "downloads" && <Downloads />}

          {section === "maintenance" && (
            <>
              <UpgradeChecks />
              <StoragePanel />
              <ColibriPanel />
            </>
          )}
        </div>
      </div>
    </div>
  );
}
