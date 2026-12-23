import type { Job, Model, RuntimeStatus } from "../../lib/ipc";
import { POSTER_ART, type PosterArt } from "../../components/poster-art";
import type { ViewId } from "../../shell/views";
import "./home-tiles.css";

/** The job a tile stands for, where it is not called what the tile is. */
const JOB_TYPE: Partial<Record<PosterArt, string>> = { voice: "tts", train: "dataset_prep" };

const TILES: { tone: PosterArt; label: string; text: string; view: ViewId }[] = [
  { tone: "image", label: "Image", text: "Create pictures and change your own", view: "image" },
  { tone: "chat", label: "Chat", text: "Ask, write and code with a local model", view: "chat" },
  { tone: "video", label: "Video", text: "Turn a text or a picture into a clip", view: "video" },
  { tone: "voice", label: "Voice", text: "Have a text read aloud", view: "voice" },
  { tone: "stories", label: "Stories", text: "Text, pictures and voice in one", view: "stories" },
  { tone: "train", label: "Train", text: "Teach a style or a person", view: "dataset" },
];

type Props = {
  runtimes: RuntimeStatus[] | null;
  models: Model[] | null;
  jobs: Job[] | null;
  onNavigate: (view: ViewId) => void;
};

/** The start of the app: one large door per thing it can do. */
export function HomeTiles({ runtimes, models, jobs, onNavigate }: Props) {
  const chatId = runtimes?.find((r) => r.id === "llamacpp")?.loaded_models[0]?.model_id;
  const chatModel = models?.find((m) => m.id === chatId)?.name;

  const textOf = (tile: (typeof TILES)[number]): string => {
    const jobType = JOB_TYPE[tile.tone] ?? tile.tone;
    if (jobs?.some((j) => j.job_type === jobType && j.state === "running")) {
      return "Working on it right now";
    }
    if (tile.tone === "chat" && chatModel) return `Continue with ${chatModel}, it's already loaded`;
    return tile.text;
  };

  return (
    <section className="tiles" aria-label="What do you want to do?">
      {TILES.map((tile) => (
        <button
          key={tile.tone}
          type="button"
          className="home-tile"
          data-tile={tile.tone}
          onClick={() => onNavigate(tile.view)}
        >
          {POSTER_ART[tile.tone]}
          <span className="home-tile__name">{tile.label}</span>
          <span className="home-tile__text">{textOf(tile)}</span>
        </button>
      ))}
    </section>
  );
}
