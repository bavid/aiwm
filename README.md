<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg">
    <img alt="AI Workstation Manager — your own GPU, one app: chat, image, video, voice and LoRA training." src="docs/assets/banner-light.svg" width="100%">
  </picture>
</p>

<p align="center">
  <strong>Your GPU, one app: chat, images, video, voice, datasets and LoRA training with open models, all on your own machine.</strong>
</p>

<p align="center">
  <img alt="Platform: Windows 11, Linux, Docker" src="https://img.shields.io/badge/platform-Windows%2011%20%7C%20Linux%20%7C%20Docker-0e8f86">
  <img alt="GPU: NVIDIA" src="https://img.shields.io/badge/GPU-NVIDIA-0e8f86">
  <img alt="Core: Rust" src="https://img.shields.io/badge/core-Rust-0e8f86">
  <img alt="UI: Tauri 2 + React 19" src="https://img.shields.io/badge/UI-Tauri%202%20%2B%20React%2019-0e8f86">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-0e8f86">
  <img alt="Status: preview" src="https://img.shields.io/badge/status-preview-5c6864">
</p>

<p align="center">
  <a href="https://drb-software.de/aiwm">Project page</a> ·
  <a href="#install--build-from-source">Install</a> ·
  <a href="#how-it-works">Architecture</a> ·
  <a href="#status--roadmap">Status</a>
</p>

---

**AI Workstation Manager (AIWM)** is a control room for local AI on one PC. It doesn't
reinvent the engines. It installs, supervises and schedules proven open runtimes
(llama.cpp, ComfyUI, ai-toolkit and others), keeps a single library of your models, and gives
each capability its own focused screen. Once your models are installed it runs **fully offline**.

## Why AIWM

- **One app instead of five.** Chat, image, video, voice, dataset preparation and LoRA training
  share one model library, one job queue and one interface. You no longer juggle separate tools
  and copies of the same weights.
- **It knows your VRAM.** A scheduler loads, pins and evicts models against the real budget of
  your card, so a render doesn't crash into a loaded chat model.
- **Packages, not loose files.** AIWM knows which base model a LoRA needs, what you already have,
  what's missing and what your card can't run. You find this out before you download anything.
- **Your machine, your data.** Unless you open it up yourself, only your own computer can reach it. There is no telemetry and
  no account. The network is used for searches and downloads, and you can switch it off.

## A quick tour

<p align="center">
  <img alt="The Models tab: the library grouped into packages by base model, showing what is ready, what works with an installed base and what is missing." src="docs/assets/screenshot-packages.png" width="92%">
  <br>
  <sub><b>Models:</b> your library grouped into packages by base model. You can see what's ready, what works with a base you have and what's missing.</sub>
</p>

<table>
  <tr>
    <td width="50%"><img alt="The Get dialog for a LoRA: it works with the installed SDXL base, is made for Pony, and offers the three most downloaded Pony checkpoints to choose from." src="docs/assets/screenshot-get-dialog.png"></td>
    <td width="50%"><img alt="The Agents tab: runtime status for OpenCode and Hermes, a profile ready to start, and what a session will show." src="docs/assets/screenshot-agents.png"></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Get:</b> a LoRA together with the base model it needs</sub></td>
    <td align="center"><sub><b>Agents:</b> coding agents on your own model, with approvals</sub></td>
  </tr>
</table>

## What you can do

| | |
|---|---|
| **Chat** | Local LLMs through llama.cpp. Includes personas, named sessions, side-by-side model comparison, documents attached to a session to ground answers (keyword search, BM25), and `/image` / `/video` commands right in the conversation. |
| **Image** | FLUX.2 [klein], FLUX.1, Krea 2, SDXL and SD 1.5 through ComfyUI. Supports a LoRA stack with per-LoRA strength, Hi-Res Fix, reference images and edits. Results are grouped into sessions with a gallery. |
| **Video** | Wan 2.2 TI2V-5B and LTX-Video. Text-to-video and image-to-video from a start frame, with LoRAs. |
| **Upscale** | Sharpen and enlarge finished images and videos with NVIDIA RTX Video Super Resolution, run as a ComfyUI node. |
| **Voice** | Kokoro and Dia narration, including your own voice identities, plus a noise-cleanup pass. |
| **Stories** | A story studio that keeps characters consistent across scenes. |
| **Datasets** | Drop in a folder of videos and pictures. AIWM extracts frames, filters out blurred frames and duplicates, and captions them with a local captioner (WD tagger, Florence-2 or Qwen2.5-VL). You then sort the results on a Keep / Discard board. |
| **LoRA training** | Train your own LoRA with ai-toolkit using presets, with sample images during training and pause / resume. It's proven end to end on FLUX.2 [klein], and SDXL and Wan 2.2 profiles are included. You can keep training the same LoRA on new datasets, and its history is kept. |
| **Document models** | Read PDFs such as invoices into JSON with fields you define, correct the values beside the text, export an XRechnung, and train a small model of your own on what you confirmed. See [docs/DOCUMENT_MODELS.md](docs/DOCUMENT_MODELS.md). |
| **Models** | Search Hugging Face and Civitai and see what fits your card before you download. **Get** downloads a model together with everything it needs (base, text encoder, VAE) in one step. |
| **Agents** | Coding agents (OpenCode, Hermes) on your own model. Each runs in a single project folder and waits for your approval before every command. |
| **Benchmark** | Measure tokens per second, load time and VRAM for each model on your hardware. The scheduler then prefers the models that are actually fast. |
| **Local API** | An OpenAI-compatible `/v1` endpoint on loopback, protected by a token, for other tools on the same machine. You can also attach an Ollama, LM Studio or other OpenAI-compatible server that's already running. |

## Made for one workstation

- **VRAM-aware scheduling.** Before a model loads, AIWM estimates weights, KV cache and overhead
  against your card, including memory other programs on the GPU are using. If it won't fit, you
  get a plain-language "blocked" message instead of an out-of-memory crash.
- **Verified downloads.** One download queue with resume. Every file is re-hashed with SHA-256
  after download rather than trusted on the source's word. Catalogue entries are pinned to exact
  revisions, and API keys are only sent to the host they belong to.
- **Packages, not loose files.** LoRAs, checkpoints, text encoders and VAEs are resolved as a set.
  AIWM shows what's ready, what works with a base you already have, and what's missing.
- **Safe cleanup.** Cleanup only deletes files the app created itself, after a preview, and goes
  through tested safety checks. It never touches models, your source media or anything a running
  job needs.
- **Offline by design.** Once installed, everything runs without a network. Data lives next to the
  app by default and can be moved per folder. Settings shows every location with its size and
  free space.
- **No orphaned processes.** Every runtime belongs to the app (a job object on Windows, a process group on
  Linux) and closes when the app closes. A training run is the deliberate exception: it is detached so it survives a restart, and
  AIWM picks it up again.
- **Help built in.** Every non-obvious setting has a `?` that explains what it does and when to
  change it. There is also a searchable Help tab.

### Measured on the reference machine

These numbers come from real runs on an RTX 4080 SUPER 16 GB with 32 GB RAM and a Ryzen 7 7800X3D.

| What | Result |
|---|---|
| LoRA training, FLUX.2 [klein] 4B, *Fast* preset | 600 steps in 16 min 55 s (1.69 s/step), VRAM peak 12,340 of 16,376 MB |
| Continue an existing LoRA on a new dataset | 50 steps in 190.7 s, VRAM peak 11,915 MiB |
| Dataset preparation from one video | 1,368 frames extracted and filtered in 298.6 s, 40 distinct frames kept |
| Cleanup of discarded frames | 1.16 GB freed in 0.28 s |

## Requirements

- **Windows 11** for the desktop app, or **Linux / Docker** with the interface in your browser
- **An NVIDIA GPU.** 16 GB VRAM is recommended for image, video and training. Chat works on
  less, and the scheduler tells you up front what fits your card.
- **System RAM matters too.** It's the real limit for offloading large models, video and long
  context (see [docs/HARDWARE.md](docs/HARDWARE.md)).
- **Disk space** for your model library. Models are large, and the app checks free space before
  each download.

## Install / build from source

### Docker (Linux, or Windows with Docker Desktop)

```sh
git clone https://github.com/bavid/aiwm.git
cd aiwm
echo "AIWM_WEB_PASSWORD=choose-a-password" > .env
docker compose up -d --build
```

Then open <http://localhost:48160>. [docs/DOCKER.md](docs/DOCKER.md) covers your own model
folder, access from other computers, and running it on Linux without Docker.

### Two editions

The NSFW edition (the default) includes civitai.red; the Business edition neither finds nor
loads models marked as adult. [docs/EDITIONS.md](docs/EDITIONS.md) shows how to build each.

### Windows desktop app

There is no packaged installer yet. The desktop app runs from source.

```powershell
git clone https://github.com/bavid/aiwm.git
cd aiwm

# One-time setup, safe to re-run. It installs the toolchain via winget
# (Node.js, Rust, uv, MSVC build tools, pnpm, Python 3.11 through uv), then builds
# the core, syncs the Python sidecar, installs the UI dependencies and sets up git hooks.
./scripts/install.ps1            # add -SkipWinget if the toolchain is already there

# Start the desktop app (Tauri dev mode)
./scripts/start.ps1
./scripts/start.ps1 -Headless    # core + loopback API only, on http://127.0.0.1:48160
```

After a fresh Node, Rust or uv install, open a new shell and run `install.ps1` again so `PATH`
picks up the new tools.

<details>
<summary>Manual build and quality gate</summary>

```powershell
cargo build                        # core + Tauri shell
uv sync --directory sidecar        # Python sidecar venv
pnpm -C ui install                 # UI dependencies

# Run from the repo root. Don't use `pnpm -C ui exec tauri dev`, because the Tauri
# CLI must find src-tauri/ as a subfolder of the current directory.
.\ui\node_modules\.bin\tauri.cmd dev
cargo run -p aiwm-core --bin aiwm-cored   # headless core

# Formatting, lints and tests for Rust, the UI and the sidecar
powershell -ExecutionPolicy Bypass -File scripts/check.ps1
```

App data (config, database, logs, outputs, managed runtimes) goes to `<repo>\data\` by default.
Set `AIWM_DATA_DIR` to move all of it, or move individual folders in Settings.
Full details: [docs/DEV_SETUP.md](docs/DEV_SETUP.md).
</details>

To add models, open the **Models** tab and pick a curated package or search Hugging Face and
Civitai. AIWM downloads and verifies everything the model needs.

## Status & roadmap

**Private preview.** Everything listed above is built and in daily use on one reference machine.
It has not been tested on a wide range of hardware yet, and there are no releases or installer.
Every change passes the same gate before it lands: formatting, Clippy, about 1,700 Rust tests,
the sidecar's pytest suite, and UI typecheck and lint. CI runs the same gate on Windows.

Open and deliberately postponed work:

- Calibrating the VRAM estimator against more real ComfyUI workloads
- A packaged installer
- Plugin / adapter platform for third-party runtimes
- Opt-in LAN / remote access
- Multi-GPU scheduling

The full roadmap and decision log are in [docs/ROADMAP.md](docs/ROADMAP.md) and
[docs/DECISIONS.md](docs/DECISIONS.md). Most internal docs are written in German.

## Privacy

- The core API and every runtime bind to `127.0.0.1` only. Nothing listens on your network.
- No telemetry, no analytics, no account.
- Prompts, images, videos, datasets, agent sessions and job history stay on your disk.
- The network is used only when you search or download models, or check for runtime and model
  updates. Offline mode turns all of that off.
- Optional Hugging Face and Civitai tokens are stored locally and sent only to their own host.

Details: [docs/SECURITY.md](docs/SECURITY.md).

## How it works

```mermaid
flowchart LR
  UI["Desktop UI<br/>Tauri 2 · React 19"] -->|IPC| Core
  API["Loopback API<br/>127.0.0.1 only"] --> Core
  subgraph Core["aiwm-core (Rust)"]
    Scheduler["VRAM-aware<br/>scheduler"]
    Jobs["Job engine"]
    Library["Model library<br/>+ packages"]
    Downloads["Downloads<br/>resume · SHA-256"]
  end
  Core --> DB[("SQLite")]
  Core --> Llama["llama.cpp<br/>chat"]
  Core --> Comfy["ComfyUI<br/>image · video · upscale"]
  Core --> Trainer["ai-toolkit<br/>LoRA training"]
  Core --> Sidecar["Python sidecar<br/>voice · captioning"]
  Core --> Agents["OpenCode · Hermes<br/>coding agents"]
```

The core is a single Rust process that owns state, scheduling and every runtime it starts. The
desktop UI (over Tauri IPC) and the loopback HTTP/WebSocket API both talk to the same core.
More detail: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Credits

AIWM orchestrates other projects' work. The heavy lifting is done by these open runtimes and
models. The runtimes run as separate processes that AIWM supervises:

- [llama.cpp](https://github.com/ggml-org/llama.cpp) for LLM inference
- [ComfyUI](https://github.com/comfyanonymous/ComfyUI) with
  [ComfyUI-GGUF](https://github.com/city96/ComfyUI-GGUF) and
  [NVIDIA RTX Nodes](https://github.com/Comfy-Org/Nvidia_RTX_Nodes_ComfyUI) for image, video and
  upscaling
- [ai-toolkit](https://github.com/ostris/ai-toolkit) for LoRA training
- [OpenCode](https://opencode.ai) and [Hermes Agent](https://github.com/NousResearch/hermes-agent)
  for coding agents
- [kokoro-onnx](https://github.com/thewh1teagle/kokoro-onnx) and
  [Dia](https://huggingface.co/nari-labs/Dia-1.6B-0626) for voice
- [WD tagger](https://huggingface.co/SmilingWolf/wd-eva02-large-tagger-v3),
  [Florence-2](https://huggingface.co/microsoft/Florence-2-large) and
  [Qwen2.5-VL](https://huggingface.co/Qwen/Qwen2.5-VL-7B-Instruct) for captioning
- [Colibri](https://github.com/JustVugg/colibri) as an optional CPU engine for large MoE models
- Built with [Tauri](https://tauri.app), [React](https://react.dev) and
  [uv](https://github.com/astral-sh/uv)

Every model you download keeps its own license, and AIWM shows it before the download.

## License

AIWM is free and open source under the [MIT License](LICENSE): use it, change it, share it.
Models and runtimes you install through AIWM keep their own licenses (some image models, such as
FLUX.1/FLUX.2 [dev], are non-commercial), and AIWM shows each license before the download.

---

<p align="center"><sub>Project page: <a href="https://drb-software.de/aiwm">drb-software.de/aiwm</a></sub></p>
