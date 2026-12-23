# AIWM in Docker

AIWM runs in a container and shows its interface in your browser. This works on
Linux and on Windows with Docker Desktop. Engines (llama.cpp, ComfyUI, the
trainer), models and settings are kept on two volumes, so a new version of the
image does not touch them.

## Start

Needs Docker with Compose 2.24 or newer. For an NVIDIA card on Linux also the
[NVIDIA Container Toolkit](https://docs.nvidia.com/datacenter/cloud-native/container-toolkit/latest/install-guide.html);
Docker Desktop on Windows brings what it needs.

```sh
git clone https://github.com/bavid/aiwm.git
cd aiwm
echo "AIWM_WEB_PASSWORD=choose-a-password" > .env
docker compose up -d --build
```

Then open <http://localhost:48160>. The browser asks for the password; the user
name does not matter. Under **Diagnostics → Runtimes** set up
llama.cpp for chat, and ComfyUI for images and video.

Without an NVIDIA card:

```sh
docker compose -f compose.yaml -f compose.cpu.yaml up -d --build
```

## Settings

Put them into a file named `.env` next to `compose.yaml`.

| Setting | Default | What it does |
|---|---|---|
| `AIWM_WEB_PASSWORD` | none, required | At least 8 characters |
| `AIWM_EDITION` | `nsfw` | `business` builds the edition without adult models ([EDITIONS.md](EDITIONS.md)). Rebuild after a change: `docker compose up -d --build` |
| `AIWM_PORT` | `48160` | Port on your computer |
| `AIWM_MODELS` | a Docker volume | A folder with your models, for example `/srv/models`. AIWM runs as user 1000 and must be able to write there |
| `AIWM_BIND` | `127.0.0.1` | Address the port is opened on |
| `AIWM_WEB_HOSTS` | none | Names or addresses you type into the browser besides `localhost`, separated by commas |
| `AIWM_OFFLINE` | off | `1` stops all searches and downloads |

### Use it from another computer

```ini
AIWM_BIND=0.0.0.0
AIWM_WEB_HOSTS=192.168.1.20
AIWM_WEB_PASSWORD=a-long-password
```

- Whoever has the password can read files in the container and start programs
  in it.
- The connection is not encrypted. Only do this in a network you trust, or put a
  proxy with HTTPS in front.
- Give AIWM its own host name. Browsers send its login cookie to every service on
  the same name, whatever the port.

## Update, stop, remove

```sh
git pull && docker compose up -d --build   # update
docker compose down                        # stop, keeps everything
docker compose down --volumes              # also deletes models, settings, pictures
```

## What is different from the desktop app

- Files you choose are copied into `/data/uploads` in the container and stay there.
- "Open folder" shows the path instead of opening it.
- Agents work in folders inside the container. To let one work on a project,
  mount the folder into the container in `compose.yaml`.
- Programs with their own window, such as a terminal, cannot be opened.

## Without Docker, directly on Linux

With `cargo`, `pnpm`, `uv` and `ffmpeg` installed, `scripts/start.sh` builds the
interface and serves it at the same address.
