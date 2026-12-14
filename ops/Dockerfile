# syntax=docker/dockerfile:1.7
# ==============================================================================
# DMRun 5-Minute Community Server Container — Multi-Stage Production Dockerfile
# ==============================================================================
# Build from repository root:
#   docker build -f ops/Dockerfile -t dmrun:latest .
# ==============================================================================

ARG NODE_IMAGE=node:22-bookworm-slim
ARG RUST_IMAGE=rust:1-bookworm
ARG RUNTIME_IMAGE=debian:bookworm-slim

# ------------------------------------------------------------------------------
# Stage 1: Build TypeScript browser client bundle
# ------------------------------------------------------------------------------
FROM ${NODE_IMAGE} AS client-builder

WORKDIR /build/client

COPY client/package.json client/package-lock.json ./
RUN npm ci

COPY client/tsconfig.json client/build-entry.mjs client/index.html ./
COPY client/src ./src
COPY client/brand ./brand
COPY client/tracker ./tracker

RUN npm run build

# Stage only runtime static assets served by DMRun's HTTP server (server/src/net.rs).
RUN mkdir -p /opt/dmrun/client/node_modules \
    && cp index.html /opt/dmrun/client/ \
    && cp -r dist brand tracker /opt/dmrun/client/ \
    && cp -r node_modules/chiptune3 /opt/dmrun/client/node_modules/chiptune3

# ------------------------------------------------------------------------------
# Stage 2: Build Rust DMRun server (--release --features jemalloc,jit)
# ------------------------------------------------------------------------------
FROM ${RUST_IMAGE} AS server-builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential \
        lld \
        pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build

# Copy workspace config, linker wrapper, and all workspace crates.
COPY Cargo.toml Cargo.lock ./
COPY .cargo ./.cargo
COPY scripts/fast-linker.sh ./scripts/fast-linker.sh
COPY crates ./crates
COPY server ./server
COPY tools/dm-lsp ./tools/dm-lsp
COPY tools/dm-pack ./tools/dm-pack

ENV CARGO_PROFILE_RELEASE_LTO=thin \
    DMRUN_LINKER=lld

RUN cargo build --locked --release --features jemalloc,jit -p dmrun \
    && install -Dm755 target/release/dmrun /opt/dmrun/dmrun

# ------------------------------------------------------------------------------
# Stage 3: Minimal hardened non-root runtime image
# ------------------------------------------------------------------------------
FROM ${RUNTIME_IMAGE} AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 dmrun \
    && useradd --system --uid 10001 --gid dmrun --home-dir /opt/dmrun --shell /usr/sbin/nologin dmrun \
    && mkdir -p /opt/dmrun /data/cache /game \
    && chown -R dmrun:dmrun /opt/dmrun /data /game

COPY --from=server-builder --chown=dmrun:dmrun /opt/dmrun/dmrun /opt/dmrun/dmrun
COPY --from=client-builder --chown=dmrun:dmrun /opt/dmrun/client /opt/dmrun/client

WORKDIR /opt/dmrun

# Runtime & jemalloc tuning defaults.
ENV DMRUN_CLIENT_DIR=/opt/dmrun/client \
    DMRUN_CACHE_DIR=/data/cache \
    DMRUN_DME=/game/tgstation.dme \
    DMRUN_HTTP_PORT=8380 \
    DMRUN_ARGS="--lenient -D CBT --behind-proxy --max-players 100 --max-conns-per-ip 32" \
    MALLOC_CONF=thp:always,metadata_thp:always \
    _RJEM_MALLOC_CONF=thp:always,metadata_thp:always \
    # Self-describing community branding defaults (override in docker-compose.yml).
    DMRUN_SERVER_NAME="DMRun Community Server" \
    DMRUN_SERVER_TAGLINE="Powered by DMRun" \
    DMRUN_SERVER_CODEBASE="tg" \
    DMRUN_SERVER_LANGUAGE="en" \
    DMRUN_SERVER_TAGS="DMRun" \
    # Offline Ed25519 Passport & Hub directory defaults (leave empty for standalone mode).
    DMRUN_AUTH_MODE="legacy" \
    DMRUN_HUB_PUBLIC_KEY="" \
    DMRUN_HUB_URL=""

VOLUME ["/data", "/game"]

EXPOSE 8380 8382

USER dmrun

STOPSIGNAL SIGTERM

HEALTHCHECK --interval=15s --timeout=5s --start-period=60s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${DMRUN_HTTP_PORT:-8380}/healthz" >/dev/null || exit 1

# Use exec so SIGTERM is delivered directly to dmrun for clean savefile flushing.
ENTRYPOINT ["/bin/sh", "-c", "exec /opt/dmrun/dmrun run \"${DMRUN_DME}\" --http \"${DMRUN_HTTP_PORT:-8380}\" ${DMRUN_ARGS}"]
