# AIWM for a Linux machine or Docker Desktop: the core serves the interface to
# a browser. Engines, models and settings live on the volumes, not in here.
# Start it with `docker compose up -d` (see docs/DOCKER.md).

FROM node:24-bookworm-slim AS ui
WORKDIR /src/ui
RUN npm install -g pnpm@12.3.4
COPY ui/package.json ui/pnpm-lock.yaml ui/pnpm-workspace.yaml* ./
RUN pnpm install --frozen-lockfile
COPY ui/ ./
RUN pnpm build

FROM rust:1.98.1-bookworm AS core
# `nsfw` or `business` (docs/EDITIONS.md)
ARG AIWM_EDITION=nsfw
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY core/ core/
# Only its manifest is read: the desktop shell is part of the workspace.
COPY src-tauri/ src-tauri/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    case "$AIWM_EDITION" in \
        nsfw) features="" ;; \
        business) features="--features business" ;; \
        *) echo "AIWM_EDITION is nsfw or business, not $AIWM_EDITION" >&2; exit 1 ;; \
    esac \
    && cargo build --release --locked -p aiwm-core --bin aiwm-cored $features \
    && cp target/release/aiwm-cored /usr/local/bin/aiwm-cored

FROM ghcr.io/astral-sh/uv:0.12.11 AS uv

FROM ubuntu:24.04
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates curl ffmpeg git libgl1 libglib2.0-0t64 libgomp1 libssl3t64 tini \
    && rm -rf /var/lib/apt/lists/* \
    && userdel --remove ubuntu \
    && useradd --uid 1000 --no-create-home --home-dir /data/home aiwm \
    && install -d -o aiwm -g aiwm /data /data/home /models
COPY --from=uv /uv /usr/local/bin/uv
COPY --from=core /usr/local/bin/aiwm-cored /usr/local/bin/aiwm-cored
COPY --from=ui /src/ui/dist /opt/aiwm/ui
COPY sidecar/ /opt/aiwm/sidecar/

ENV HOME=/data/home \
    AIWM_DATA_DIR=/data \
    AIWM_STORE_PATH=/models \
    AIWM_LISTEN=0.0.0.0 \
    AIWM_WEB_DIR=/opt/aiwm/ui \
    AIWM_SIDECAR_DIR=/opt/aiwm/sidecar \
    AIWM_SIDECAR_VENV=/data/sidecar-venv \
    UV_LINK_MODE=copy

USER aiwm
WORKDIR /data
VOLUME ["/data", "/models"]
EXPOSE 48160
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s \
    CMD ["sh", "-c", "curl -s -o /dev/null http://127.0.0.1:48160/"]
ENTRYPOINT ["tini", "--", "aiwm-cored"]
