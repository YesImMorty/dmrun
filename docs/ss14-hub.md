# Space Station 14 Launcher & Hub Guide

DMRun includes a pure-Rust, MIT-licensed Space Station 14 / OpenDream wire server (`--ss14`) so players can join your unmodified DreamMaker / SS13 server directly from the **official Space Station 14 Launcher** — with **zero `.NET` runtime** and **zero GPL-3.0 code** on your game server.

When a player connects, the official SS14 Launcher downloads `RobustToolbox 299.2.2` directly from Space Wizards' CDN and fetches your static MIT `Content.Client.zip` plus preloaded DM sprites and sounds from DMRun over HTTP Zstd ACZ (`/manifest.txt`, `/download`).

---

## Step 1: Build the Static MIT Client Content Pack

Build `Content.Client.zip` once on any build machine with `.NET 10 SDK`, `git`, and `python3` installed (your production game server does **not** need `.NET`):

```sh
./tools/ss14-client-pack/build-client-pack.sh \
  --out /path/to/ss14-client-pack
```

For Chinese or CJK SS13 servers, bundle an external SIL OFL-1.1 / Apache-2.0 `.ttf` or `.otf` fallback font (such as **Fusion Pixel** or **Noto Sans SC**) at pack build time:

```sh
./tools/ss14-client-pack/build-client-pack.sh \
  --out /path/to/ss14-client-pack \
  --cjk-font /path/to/fusion_pixel_10px_zh_hans.ttf
```

The script writes `/path/to/ss14-client-pack/Content.Client.zip` (along with `acz/` and `metadata.json`). Copy `Content.Client.zip` to your game server.

---

## Step 2: Launch DMRun with SS14 Enabled

Start DMRun with `--ss14` pointing at your chosen port and `--ss14-client-pack` pointing at the built `Content.Client.zip` (or its `acz/` directory). You can run `--ss14` alongside `--http` (DMRun web/desktop clients) and `--byond-native` (classic `DreamSeeker`) on the same world:

```sh
./target/release/dmrun run /path/to/tgstation.dme \
  --lenient -D CBT \
  --http 8380 \
  --ss14 12121 \
  --ss14-client-pack /path/to/ss14-client-pack/Content.Client.zip \
  --server-name "My Station 13" \
  --ss14-auth optional \
  --ss14-public-address "ss14://play.example.com:12121/" \
  --ss14-hub "https://hub.spacestation14.com/" \
  --ss14-tag "lang:zh-Hans" \
  --ss14-tag "rp:med" \
  --ss14-desc "Classic SS13 running on DMRun — join from the official SS14 Launcher!" \
  --ss14-data /var/lib/dmrun/ss14
```

Players can join immediately by entering `ss14://play.example.com:12121` in the official SS14 Launcher's **Direct Connect** tab, or by clicking your server on any SS14 Hub you advertise to.

### CLI Flags & Environment Variables

| CLI Flag | Env Var | Default | Description |
| --- | --- | --- | --- |
| `--ss14 <port>` / `--ss14-port <port>` | `DMRUN_SS14_PORT` | *(off)* | Enables the SS14 HTTP ACZ + UDP Lidgren listener on `<port>`. |
| `--ss14-client-pack <path>` | `DMRUN_SS14_CLIENT_PACK` | `<dme_dir>/data/ss14/Content.Client.zip` | Path to `Content.Client.zip` or extracted ACZ directory. |
| `--server-name <name>` | `DMRUN_SERVER_NAME` | DM `world.name` | Server display name reported in `/status` (overrides `world.name`). |
| `--ss14-auth <mode>` | `DMRUN_SS14_AUTH` | `optional` | `optional` (SS14 accounts + guests), `required` (verified SS14 accounts only, X25519 + XChaCha20-Poly1305), or `disabled` (guests only). |
| `--ss14-auth-url <url>` | `DMRUN_SS14_AUTH_URL` | `https://auth.spacestation14.com/` | SS14 authentication verification server URL. |
| `--ss14-public-address <url>` | `DMRUN_SS14_PUBLIC_ADDRESS` | *(none)* | Public `ss14://` or `ss14s://` address advertised to hubs. Required when `--ss14-hub` is set. |
| `--ss14-hub <url>` *(repeatable)* | `DMRUN_SS14_HUB` *(comma-separated)* | *(none)* | SS14 Hub URL(s) to advertise to every 120 seconds (e.g. `https://hub.spacestation14.com/`). |
| `--ss14-tag <tag>` *(repeatable)* | `DMRUN_SS14_TAGS` *(comma-separated)* | *(none)* | SS14 Hub tags (e.g. `lang:zh-Hans`, `rp:med`, `region:asia_e`). |
| `--ss14-desc <text>` | `DMRUN_SS14_DESC` | *(empty)* | Server description shown in the SS14 Launcher info panel (`GET /info`). |
| `--ss14-data <dir>` | `DMRUN_SS14_DATA` | `<dme_dir>/data/ss14` | Persistent directory for `ss14_accounts.json` identity mappings. |
| `--ss14-preload-rsc` / `--no-ss14-preload-rsc` | `DMRUN_SS14_PRELOAD_RSC` | `true` | Preloads static DM resources into HTTP Zstd ACZ `Rsc/<id>` (up to 16 MiB/file, 512 MiB total). |

---

## Step 3: Firewall & Reverse Proxy Notes

- **Open BOTH TCP and UDP on the same `--ss14` port**:
  - **TCP `<port>`** serves the launcher discovery & ACZ asset HTTP API (`GET /status`, `GET /info`, `GET /manifest.txt`, `OPTIONS/POST /download`).
  - **UDP `<port>`** carries real-time Lidgren gameplay traffic (optionally encrypted with X25519 + XChaCha20-Poly1305).
  - Example (`ufw`):
    ```sh
    sudo ufw allow 12121/tcp
    sudo ufw allow 12121/udp
    ```
- **Match `--ss14-public-address` to your public hostname and port**:
  - For direct connections without TLS on the SS14 port, set `--ss14-public-address "ss14://play.example.com:12121/"`.
  - SS14 Hubs validate your server by fetching `GET /status` and `GET /info` from the advertised address before listing it.
- **Reverse proxy guidance**:
  - Standard HTTP reverse proxies (Nginx, Caddy, Cloudflare HTTP proxy) only proxy TCP HTTP — they **cannot** proxy UDP Lidgren gameplay. Keep UDP `<port>` reachable directly on the host (or via L4 UDP forwarding).
  - If you terminate HTTPS in front of the HTTP ACZ endpoints (`ss14s://play.example.com:12121/` or port 443), disable proxy response buffering for `POST /download` so Zstd asset streams transfer cleanly without timeouts, and verify that UDP gameplay remains reachable on the target host/port.

---

## Feature Notes

- **Smooth pixel movement**: DMRun maps `step_x`/`step_y` directly into `TransformComponent.LocalPosition` (`x + step_x / icon_w`, `y + step_y / icon_h`) while preserving `pixel_x`/`pixel_y` in `DreamAppearance.PixelOffset` without double-counting `step_x`/`step_y`.
- **TGStation multi-plane lighting & emissives**: Translates DM `plane`, `PLANE_MASTER`, `render_target`, `render_source`, `blend_mode`, 4×5 `color` matrices, `vis_contents`, and `DreamFilter` (`alpha`, `color`, `blur`, `greyscale`, etc.) onto OpenDreamClient's multi-plane renderer.
- **TGUI & fancy chat (`tgui-panel`)**: Serves `browse` and `browse_rsc` assets through an in-memory cache in OpenDreamClient's CEF browser and injects a local `window.hubStorage` fallback shim so `tgui-panel` chat and TGUI windows function cleanly without BYOND's IE/WebView2 host.
- **CJK font fallback**: Passing `--cjk-font` to `build-client-pack.sh` packages `Fonts/CJK-Fallback.ttf` (or `.otf`) and enables a `StackedFont` fallback across interface controls, maptext, chat, and menus.
- **Audio**: Serves `.ogg` and `.wav` natively and automatically transcodes `.mp3` resources to cached 16-bit PCM `.wav` for OpenDreamClient playback.
- **Account & ban identity persistence (`--ss14-data`)**: Each authenticated SS14 account UUID is persistently mapped to a collision-free DM `ckey`, display `key`, and deterministic 10-digit `computer_id` saved atomically to `<ss14-data>/ss14_accounts.json`, keeping existing SS13 admin, whitelist, and ban databases working across restarts.

---

## License Hygiene

- **DMRun server (`server/`, `crates/dmrun-ss14/`) and `Content.Client.zip` remain 100% MIT** (plus Apache-2.0 Noto Sans and any externally supplied **SIL OFL-1.1** CJK fallback font such as Fusion Pixel).
- **Zero RobustToolbox / GPL-3.0 binaries bundled**: `tools/ss14-client-pack/build-client-pack.sh` clones `RobustToolbox` only inside an ephemeral build directory to compile `OpenDreamClient` and extract the wire schema, then enforces an allowlist/blocklist check to ensure zero `Robust.*`, `SpaceWizards.*`, `Lidgren.*`, or native binaries ever enter `Content.Client.zip`. The official Space Station 14 Launcher downloads the `RobustToolbox 299.2.2` engine runtime directly from Space Wizards' CDN at launch time.
