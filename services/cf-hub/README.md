# DMRun Serverless Hub（Cloudflare Workers + D1）

本目录提供无服务器的 DMRun 社区大厅、统一身份通行证与**社区自愿镜像网**服务（`dmrun-cf-hub`），运行于 Cloudflare Workers 与 D1 数据库之上，零常驻后端运维成本。

## 核心能力

- **离线可验证 Ed25519 通行证（`dmrp1`）**：签发 `dmrp1.<payload_b64url>.<sig_b64url>`，各游戏服只需配置 64 位十六进制公钥（`DMRUN_HUB_PUBLIC_KEY`）即可离线验签，无需每次登录回源请求 Hub。
- **公开公钥与 JWKS 端点**：
  - `GET /.well-known/jwks.json`（OKP Ed25519 JWK）
  - `GET /api/v1/pubkey`（`alg`、`issuer`、`pubkey_hex`、`pubkey_b64url`）
- **社区服务器目录**：
  - `GET /api/v1/servers`（支持 `?lang=`、`?codebase=`、`?tag=`、`?q=` 过滤，响应内嵌已校验健康镜像列表 `mirrors`）
  - `GET /servers.json`（适合中国大陆 CDN / Nginx 缓存的静态镜像路径，同样内嵌 `mirrors`）
  - `POST /api/v1/servers/heartbeat`（Bearer 鉴权，支持全局 `HEARTBEAT_SECRET` 或 D1 单服 `token_hash`，自动按 180 秒 TTL 过期清理离线服）
  - 游戏启动、验证或关闭时，`/status` 即使返回 HTTP 200，也可能带有布尔值 `admission_open: false`。自助注册探测遇到该值时返回 422。已注册的服上报该值或 `online: false` 时，新生成的两个目录均隐藏该服。下一次正常上报可恢复显示。省略准入字段的旧客户端兼容。已有缓存可能仍显示上一版目录，最终由游戏服务控制连接。
- **自愿社区镜像网（密码学防投毒）**：
  - `GET /api/v1/mirrors`（支持 `?region=CN` 过滤，`CN` 区域优先并按最近校验时间倒序，60 秒边缘缓存，自动隐藏超过 7 天未校验的失联镜像）
  - `POST /api/v1/mirrors/register`（向所有 SS13 社区开放自愿注册；SSRF 严审 + 主动 4 秒探针校验 `<url>/api/v1/pubkey` 的 `pubkey_hex` + 每 IP 每小时 10 次限流 + 最多 100 个活跃镜像）
  - `POST /api/v1/mirrors/verify`（无鉴权保活重验心跳，重新探测公钥并续期 `last_verified_ms`）
  - `DELETE /api/v1/mirrors/:id`（凭首次注册下发的 `manage_token` 或管理员 `HEARTBEAT_SECRET` 随时下线）
- **邮箱注册与登录（PBKDF2-SHA256 + Resend）**：
  - `POST /api/v1/auth/send-code`（6 位随机验证码、60 秒冷却、15 分钟过期）
  - `POST /api/v1/auth/register`
  - `POST /api/v1/auth/login`
  - `POST /api/v1/auth/verify`
  - `POST /api/v1/auth/reset-password`
- **健康检查**：`GET /healthz` 返回 `{"status":"ok","service":"dmrun-cf-hub"}`。

---

## Cloudflare Workers + D1 + 域名 + Resend 精确成本明细表

对绝大部分 SS13 社区而言，整套 Serverless Hub 的运行费用为 **\$0 / 月**（仅在需要新购域名时支付域名注册局原价年费）：

| 组件 | 免费档（Free）价格与精确额度 | 典型 SS13 社区消耗估算 | 付费档阈值与升级成本 |
| --- | --- | --- | --- |
| **Cloudflare Workers** | **\$0 / 月**：每日 **100,000 次请求**（UTC 0 点重置）、单请求 10 ms CPU、128 MB 内存 | 配合大陆镜像 15 秒缓存，1,000 人同时在线的 `/servers.json` 回源约 5,760 次/日；10 台服 60s 心跳约 14,400 次/日，合计 < 25% 免费额度 | 日请求稳定超 10 万次时升级 **Workers Paid \$5 / 月**（含 1,000 万次请求/月 + 3,000 万 CPU-ms/月，超出 \$0.30 / 百万次） |
| **Cloudflare D1（SQLite）** | **\$0 / 月**：每日 **500 万行读取**、每日 **10 万行写入**、总存储 **5 GB**（最多 10 库） | 心跳 + 目录查询 + 镜像表均走索引，日读 < 50 万行、日写 < 2 万行、总容量 < 50 MB | 升级 Workers Paid（**\$5 / 月**已包含 D1 付费档）即获 **250 亿行读/月 + 5,000 万行写/月 + 5 GB** |
| **域名 + DNS + SSL + Worker 自定义域名** | **DNS / Universal SSL / Worker `custom_domain` 全 \$0 / 月**；Cloudflare Registrar 仅按注册局批发原价收域名续费（如 `.com` 约 \$10.44/年，无加价） | 若社区已有现成域名（如 `example.org`），托管 DNS 或新增二级域名额外花费 **\$0** | 无月费升级门槛 |
| **Resend 邮件验证码** | **\$0 / 月**：每月 **3,000 封**（每日上限 100 封，最多 3 个发信域名） | 仅在**新玩家注册 / 重置密码**时发信（日常登录与游戏服离线验签均为 0 发信） | 单日注册 > 100 人或月 > 3,000 封时，可升级 **Resend Pro \$20 / 月**（50,000 封/月、无日上限）或改用社区自有 SMTP |
| **大陆加速镜像（复用现有服）** | **\$0 / 月**：直接在现有生产服 Nginx 挂载 `/hub/` 子路径（见下文） | 15 秒缓存仅占用数 MB 磁盘与极低内存，零干扰游戏服与 TGS | 无额外 VPS 费用 |

---

## 快速部署步骤

### 1. 安装依赖与生成 Ed25519 密钥对

```bash
cd services/cf-hub
npm install
```

使用 Node 22+ 在本地一次性生成 Ed25519 私钥（PKCS#8 Base64）与对应的 64 位十六进制公钥：

```bash
node -e '
(async () => {
  const kp = await crypto.subtle.generateKey("Ed25519", true, ["sign", "verify"]);
  const pkcs8 = Buffer.from(await crypto.subtle.exportKey("pkcs8", kp.privateKey)).toString("base64");
  const pubHex = Buffer.from(await crypto.subtle.exportKey("raw", kp.publicKey)).toString("hex");
  console.log("HUB_SIGNING_KEY_PKCS8_B64 =", pkcs8);
  console.log("DMRUN_HUB_PUBLIC_KEY      =", pubHex);
})();
'
```

> 请妥善保管 `HUB_SIGNING_KEY_PKCS8_B64`，**切勿写入 `wrangler.jsonc` 或提交到 Git**；将 `DMRUN_HUB_PUBLIC_KEY` 分发给信任此 Hub 的 DMRun 游戏服即可。

### 2. 创建并初始化 D1 数据库

```bash
npx wrangler d1 create dmrun-hub
```

将命令行返回的 `database_id` 填入 `services/cf-hub/wrangler.jsonc` 的 `d1_databases[0].database_id`，随后初始化表结构（包含 `servers`、`users`、`email_codes`、`mirrors` 与 `rate_limits` 表）：

```bash
# 本地开发库
npx wrangler d1 execute dmrun-hub --local --file=./schema.sql

# 生产远端库
npx wrangler d1 execute dmrun-hub --remote --file=./schema.sql
```

### 3. 配置敏感环境变量（Wrangler Secrets）

```bash
# 必填：Ed25519 PKCS#8 Base64 私钥
npx wrangler secret put HUB_SIGNING_KEY_PKCS8_B64

# 必填：游戏服心跳鉴权密钥（建议使用 32 字节随机十六进制串）
npx wrangler secret put HEARTBEAT_SECRET

# 生产邮箱验证码必填：Resend API Key（开发调试可在本地设置 ALLOW_DEV_CODES=1）
npx wrangler secret put RESEND_API_KEY
```

如需生成 `wrangler.jsonc` 对应的 TypeScript 绑定类型，可运行：

```bash
npm run types
```

### 4. 绑定自定义域名（中国大陆可访问性关键步骤）

> **重要提示**：Cloudflare 默认分配的 `*.workers.dev` 域名在中国大陆网络环境下通常不可达或丢包严重。**生产环境务必绑定自定义域名**！

1. 将已托管在 Cloudflare DNS 的域名（例如 `hub-origin.yourdomain.com`）添加到 `wrangler.jsonc`：

```jsonc
"routes": [
  { "pattern": "hub-origin.yourdomain.com", "custom_domain": true }
]
```

2. 同步修改 `wrangler.jsonc` 中 `vars.HUB_ISSUER` 为对外正式域名（如 `https://hub.yourdomain.com`），并执行部署：

```bash
npm run deploy
```

3. 验证上线状态：

```bash
curl -fsS https://hub-origin.yourdomain.com/healthz
curl -fsS https://hub-origin.yourdomain.com/api/v1/pubkey
curl -fsS https://hub-origin.yourdomain.com/servers.json
curl -fsS https://hub-origin.yourdomain.com/api/v1/mirrors
```

---

## 中国大陆加速镜像与自愿社区镜像网

### 方式 A：零成本复用现有生产服挂载 `/hub/` 子路径（以 `station.example.org/hub/` 为例）

若社区已有正在运行网站或游戏服的主机（例如已有 `station.example.org` 的 `/play/`），无需新购 VPS，直接复用现有 Nginx 的 443 端口即可：

1. 创建缓存目录：
   ```bash
   sudo mkdir -p /var/cache/nginx/dmrun-hub
   sudo chown www-data:www-data /var/cache/nginx/dmrun-hub
   ```
2. 将 [ops/nginx-hub-mirror.conf](../../ops/nginx-hub-mirror.conf) 顶部的 `proxy_cache_path`、`limit_req_zone`、`upstream dmrun_cf_hub_origin` 放入 Nginx `http {}` 上下文，将上游域名替换为你的 Worker 自定义域名（**不可填 `*.workers.dev`**）。
3. 将文件末尾的 **TEMPLATE 2（`location ^~ /hub/ { ... }`）** 取消注释并粘贴进现有 `server { server_name station.example.org; ... }` 中：
   - 自动剥离 `/hub/` 前缀并启用 `proxy_ssl_server_name on` 转发至 CF Worker 自定义域名；
   - `/hub/servers.json`、`/hub/api/v1/servers`、`/hub/api/v1/mirrors`、`/.well-known/jwks.json`、`/hub/api/v1/pubkey` 开启 15 秒微缓存 + 断源兜底 `stale`；
   - `/hub/api/v1/auth/*`、`/hub/api/v1/servers/heartbeat`、`/hub/api/v1/mirrors/*` 不缓存透传；
   - `client_max_body_size 32k` 仅作用于 `location ^~ /hub/` 内，零干扰同一站点下的其他业务路径。
4. 重载并验证：
   ```bash
   sudo nginx -t && sudo systemctl reload nginx
   curl -fsS https://station.example.org/hub/api/v1/pubkey
   curl -fsS https://station.example.org/hub/servers.json
   ```

如需使用独立子域名（如 `mirror.example.org`）或边缘 CDN 节点，详见 [ops/nginx-hub-mirror.conf](../../ops/nginx-hub-mirror.conf) 中的 **TEMPLATE 1** 与顶部注释。

### 方式 B：1 条 `curl` 命令自愿加入社区镜像网（密码学防投毒）

任意 SS13 社区部署完上述 Nginx / CDN 镜像后，无需人工审核，执行 **1 条 `curl` 命令** 即可自愿注册到 Hub 镜像网：

```bash
curl -fsS -X POST https://hub-origin.yourdomain.com/api/v1/mirrors/register \
  -H "Content-Type: application/json" \
  -d '{
    "url": "https://station.example.org/hub",
    "operator": "Example Community",
    "region": "CN",
    "note": "Community Nginx 15s cache mirror"
  }'
```

- **密码学防投毒机制**：
  1. **SSRF 严审**：仅允许公网 `https://` 域名（自动去除末尾 `/`），拒绝 `http://`、内网/回环 IP、IPv6 字面量、带凭据/查询参数 URL 及 `*.workers.dev`（非法输入直接返回 `400`），并按 IP 每小时限流 10 次、总活跃镜像上限 100 个。
  2. **主动探针校验 `pubkey_hex`**：Hub 在入库前主动以 4 秒超时 + `redirect: "error"` 请求 `<url>/api/v1/pubkey`，恒定时间比对返回的 `pubkey_hex` 与本 Hub 的 Ed25519 公钥。伪造、劫持或回源配置错误的镜像会被直接拒绝（`HTTP 422 mirror_verification_failed`），永远无法污染镜像列表。
  3. **运行期离线 `dmrp1` 验签**：镜像节点不持有 Hub 私钥，任何游戏服均凭本地 `DMRUN_HUB_PUBLIC_KEY` 离线验证 Ed25519 签名，即便镜像后续失陷也无法伪造玩家身份通行证。
- **自主管理与退出**：
  - 首次注册（`201`）仅返回一次 `manage_token`（D1 仅存其 SHA-256 哈希），请妥善保存。
  - **定期保活**（超过 7 天未验证将自动隐藏，可配合 cron 每日执行，无需 token）：
    ```bash
    curl -fsS -X POST https://hub-origin.yourdomain.com/api/v1/mirrors/verify \
      -H "Content-Type: application/json" \
      -d '{"url":"https://station.example.org/hub"}'
    ```
  - **优雅下线**（凭 `manage_token` 随时删除）：
    ```bash
    curl -fsS -X DELETE "https://hub-origin.yourdomain.com/api/v1/mirrors/<MIRROR_ID>" \
      -H "Authorization: Bearer <MANAGE_TOKEN>"
    ```

---

## 本地离线测试与类型检查

本服务测试使用 Node 22.13+（推荐 Node 24 LTS）内置 `node:test` 与 `node:sqlite` 内存 D1 模拟器，无需任何外部网络或第三方依赖即可运行：

```bash
node --test services/cf-hub/test/hub.test.mjs
```

执行 TypeScript 严格类型检查：

```bash
./client/node_modules/.bin/tsc -p services/cf-hub/tsconfig.json --noEmit
```
