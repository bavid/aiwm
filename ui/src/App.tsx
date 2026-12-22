import { lazy, Suspense, useCallback, useState, type ReactNode } from "react";
import { AgentsWorkbench } from "./features/agents/Agents";
import { Benchmark } from "./features/benchmark/Benchmark";
import { Chat } from "./features/chat/Chat";
import { Dashboard } from "./features/dashboard/Dashboard";
import { DatasetStudio } from "./features/dataset/Dataset";
import { Diagnostics } from "./features/diagnostics/Diagnostics";
import { ImageStudio, type ImagePrefill } from "./features/image/Image";
import { Jobs } from "./features/jobs/Jobs";
import { Models, type ModelsFocus } from "./features/models/Models";
import { Settings } from "./features/settings/Settings";
import { Stories } from "./features/stories/Stories";
import { Training } from "./features/training/Training";
import { VideoStudio } from "./features/video/Video";
import { Voice } from "./features/voice/Voice";
import { CommandPalette } from "./components/CommandPalette";
import { ConfirmProvider } from "./components/ConfirmProvider";
import { JobNotifications } from "./components/JobNotifications";
import { ShortcutsHelp } from "./components/ShortcutsHelp";
import { HelpNavigationContext, type HelpFocus } from "./help/HelpContext.ts";
import type { HelpArea } from "./help/index.ts";
import { Sidebar } from "./shell/Sidebar";
import { ViewPanel } from "./shell/ViewPanel";
import { VIEWS, type ViewId } from "./shell/views";

/** Help is its own chunk: pages of text most sessions never open. */
const Help = lazy(() => import("./features/help/Help").then((m) => ({ default: m.Help })));

export default function App() {
  const [active, setActive] = useState<ViewId>("dashboard");

  // Hand-overs between views. A view stays mounted once opened (`ViewPanel`),
  // so these are plain lifted state: the source sets one and switches view,
  // the target clears it once it has taken the value.
  /** Dataset -> Training: "train a LoRA from this dataset". */
  const [pendingDataset, setPendingDataset] = useState<string | null>(null);
  /** Training -> Image: "test this LoRA with its trigger word". */
  const [imagePrefill, setImagePrefill] = useState<ImagePrefill | null>(null);
  /** Dataset -> Models: "More captioners…" opens Training & captioning. */
  const [modelsFocus, setModelsFocus] = useState<ModelsFocus | null>(null);
  /** Any view -> Help: a `?` hint's "More in Help", or a palette topic. */
  const [helpFocus, setHelpFocus] = useState<HelpFocus | null>(null);

  // Stable identities: the targets clear their hand-over from an effect.
  const clearPendingDataset = useCallback(() => setPendingDataset(null), []);
  const clearImagePrefill = useCallback(() => setImagePrefill(null), []);
  const clearModelsFocus = useCallback(() => setModelsFocus(null), []);
  const clearHelpFocus = useCallback(() => setHelpFocus(null), []);

  const trainFromDataset = useCallback((datasetId: string) => {
    setPendingDataset(datasetId);
    setActive("training");
  }, []);
  const testLora = useCallback((loraModelId: string, prompt: string) => {
    setImagePrefill({ loraModelId, prompt });
    setActive("image");
  }, []);
  const openCaptionerCatalog = useCallback(() => {
    setModelsFocus("training");
    setActive("models");
  }, []);
  const openHelp = useCallback((area: HelpArea, key?: string) => {
    setHelpFocus({ area, key });
    setActive("help");
  }, []);
  const openHelpView = useCallback(() => setActive("help"), []);

  const views: Record<ViewId, ReactNode> = {
    dashboard: <Dashboard onNavigate={setActive} />,
    chat: <Chat />,
    image: <ImageStudio prefill={imagePrefill} onPrefillConsumed={clearImagePrefill} />,
    video: <VideoStudio />,
    voice: <Voice />,
    stories: <Stories />,
    agents: <AgentsWorkbench />,
    dataset: <DatasetStudio onTrainLora={trainFromDataset} onOpenCaptioners={openCaptionerCatalog} />,
    training: (
      <Training
        pendingDatasetId={pendingDataset}
        onPendingDatasetConsumed={clearPendingDataset}
        onTestLora={testLora}
      />
    ),
    benchmark: <Benchmark onNavigate={setActive} />,
    models: <Models focus={modelsFocus} onFocusConsumed={clearModelsFocus} />,
    jobs: <Jobs />,
    diagnostics: <Diagnostics />,
    settings: <Settings />,
    help: (
      <Suspense fallback={<p className="muted">Loading help…</p>}>
        <Help focus={helpFocus} onFocusConsumed={clearHelpFocus} />
      </Suspense>
    ),
  };

  return (
    <HelpNavigationContext value={openHelp}>
      <ConfirmProvider>
        <div className="app">
          <CommandPalette onNavigate={setActive} onOpenHelp={openHelp} />
          <JobNotifications onNavigate={setActive} />
          <ShortcutsHelp onOpenHelp={openHelpView} />
          <Sidebar active={active} onNavigate={setActive} />
          <main className="main">
            {VIEWS.map(({ id }) => (
              <ViewPanel key={id} isActive={id === active}>
                {views[id]}
              </ViewPanel>
            ))}
          </main>
        </div>
      </ConfirmProvider>
    </HelpNavigationContext>
  );
}
