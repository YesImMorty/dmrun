import { tr } from "./copy";

export type LiveValues = Record<string, string | number>;

const KNOWN = {
  error: "error", cancel: "cancel", demo: "liveDemoUnavailable", started: "liveStartedToast", startFailed: "liveStartError",
  attached: "liveAttachedToast", addressMissing: "liveAttachUrlHint", stopped: "liveStoppedToast", checkpointSaved: "liveCheckpointSaved",
  rewound: "liveRewound", noCheckpoint: "liveNoCheckpoint", nothingToPush: "liveNothingToPush", pushed: "livePushedToast",
  spawned: "liveVvSpawned", deleted: "liveVvDeleted",
} as const;

const PAIRS = {
  startTimeout: ["Live start request timed out after {n}s — check Studio logs or workspace .dme and retry.", "Live start request timed out after {n}s — check Studio logs or workspace .dme and retry."],
  attachTimeout: ["Live attach request timed out after {n}s.", "Live attach request timed out after {n}s."],
  exited: ["Live VM exited (code {code})", "Live VM exited (code {code})"],
  resumedBeforeDetach: ["断开挂载前已自动恢复在线服务器运行", "Automatically resumed attached live server before detaching"],
  leavePaused: ["当前挂载的在线服务器仍处于暂停状态，关闭页面不会自动恢复运行！", "The attached live server is still PAUSED; closing this tab will NOT resume it!"],
  remoteLoopback: ["无法在远程浏览器中打开回环地址 {url}", "Cannot open loopback address {url} from a remote browser"],
  remoteLoopbackHelp: [
    "当前 Studio 部署在远程服务器，但该实机没有配置公开访问地址（public_url）。请在「服主台 → 实例设置」中填写该服务器的公开 URL（如 https://spacestation14cn.com/play/），或通过「连接服主台实例」重新附加。",
    "Studio is hosted remotely, but this live target has no public_url configured. Set public_url in Operator → Instance Settings (e.g. https://your-domain/play/) and re-attach via the Operator instance button.",
  ],
  varSet: ["VV {name} = {value}", "VV {name} = {value}"],
  pickPlayer: ["请先在「角色工具」中明确选择目标玩家，避免误操作影响其他在线玩家。", "Select a target player in Actor Tools first so other online players are not affected."],
  manyPlayers: ["当前有多个在线玩家，请先在「角色工具」中指定目标玩家后再操作。", "Multiple players are online — choose an explicit target player in Actor Tools first."],
  pickToLocate: ["请先选择要定位的玩家。", "Select a player to locate first."],
  notOnTile: ["{who} 当前不在地图格上（可能在容器或大厅中）。", "{who} is not currently on a map tile."],
  outsideSnapshot: [
    "{who} 当前位于 ({x}, {y}, Z{z})，不在当前拉取快照范围内（{x1}..{x2}, {y1}..{y2}, Z{liveZ}）。",
    "{who} is at ({x}, {y}, Z{z}), outside this snapshot ({x1}..{x2}, {y1}..{y2}, Z{liveZ}).",
  ],
  located: ["已定位到 {who} ({x}, {y}, Z{z})", "Located {who} at ({x}, {y}, Z{z})"],
  waitingForClient: ["已打开实时画面，正在等待客户端自动连入…", "Opened Live View — waiting for client to auto-connect…"],
  noClientYet: ["实时客户端尚未连入，请等待画面连接后再点击一次「{action}」", "No live client connected yet — click \"{action}\" again once Live View connects."],
  human: ["操控角色", "Control Character"],
  ghost: ["自由视角", "Free Ghost"],
  teleport: ["传送到此格", "Teleport Here"],
  possess: ["附身控制", "Possess"],
  humanDone: ["已切换操控角色 {path} @ ({x}, {y}, Z{z}) — 可直接使用 WASD 移动", "Controlling {path} @ ({x}, {y}, Z{z}) — use WASD to move"],
  ghostDone: ["已切换自由观察视角 @ ({x}, {y}, Z{z})", "Free Ghost camera active @ ({x}, {y}, Z{z})"],
  teleportDone: ["已传送到 ({x}, {y}, Z{z})", "Teleported to ({x}, {y}, Z{z})"],
  possessDone: ["已附身控制 #{id} ({path})", "Possessing #{id} ({path})"],
  nativeNoAddress: ["当前远程实机仅绑定回环地址，未配置 public_url。请在服主台设置公开地址后再打开原生窗口。", "Remote instance has no public_url configured — set public_url in Operator first."],
  nativeOpened: ["已打开原生客户端窗口（{name}）", "Opened native client window ({name})"],
  noMapReported: ["当前实机未上报源码 .dmm 路径，可直接用「↓ 从实机拉回」拉取整层快照。", "Live server did not report a source .dmm file path; use Pull from Live to capture a snapshot."],
  station: ["主站 Z{z}", "Station Z{z}"],
  server: ["在线服务器", "Live Server"],

  pullTitle: ["从实机世界拉回地图", "Pull Map from Live Server"],
  pullFromMap: ["当前实机地图：{name}（{w}×{h}，共 {n} 个 Z 层）", "Live Map: {name} ({w}×{h}, {n} Z-levels)"],
  pullFromServer: ["当前实机：{name}（{w}×{h}，共 {n} 个 Z 层）", "Live Server: {name} ({w}×{h}, {n} Z-levels)"],
  pullPreviewHint: ["点击预览中的色块可直接选中对应遗迹或区域", "Click any box on the Z-level preview to select an area/ruin"],
  pullByArea: ["按遗迹 / 区域拉回（适合拉瓦兰、太空遗迹）", "By Ruin / Area (Lavaland & Space Ruins)"],
  pullLevel: ["整层快照 ({w}×{h})", "Full Z-Level Snapshot ({w}×{h})"],
  pullPlayer: ["以在线玩家为中心拉回", "Around Online Player"],
  pullView: ["当前选区 / 视口 ({x1}..{x2}, {y1}..{y2})", "Current Selection / Viewport ({x1}..{x2}, {y1}..{y2})"],
  pullKeepAll: ["调试模式：原样拉回（保留生物、物品、血迹用于复现问题）", "Debug: Full Live State (keep mobs, items, blood)"],
  pullStrip: ["制图模式：过滤运行期噪点（排除生物、血迹、子弹、特效）", "Mapping: Clean Runtime Noise (strip mobs, blood, effects)"],
  pullToSnapshot: ["打开为独立虚拟快照（仅导出，绝不覆盖原图）", "Open as Virtual Snapshot (Export-Only, safe)"],
  pullToMap: ["合并到当前画布对应坐标（便于看修改差异）", "Apply onto Current Canvas (same coords, shows diff)"],
  pullFilterAreas: ["筛选遗迹或区域名、路径…", "Filter ruin or area name / path…"],
  pullPadNone: ["边距 0 格", "Padding 0"],
  pullPad: ["边距 +{n} 格", "Padding +{n}"],
  pullPlayerLabel: ["选择在线玩家", "Online Player"],
  pullSizeLabel: ["拉取尺寸", "Region Size"],
  pullStart: ["开始拉回", "Pull from Live"],
  pullNoPlayers: ["暂无在线玩家", "No online players"],
  pullScanning: ["正在扫描 Z 层区域分布…", "Scanning Z-level areas…"],
  pullNoAreas: ["该层无命名区域（可拉整层）", "No named areas (pull full Z)"],
  pullRuinMark: ["[遗迹] ", "[遗迹] "],
  pullScanningList: ["正在扫描该 Z 层的所有遗迹与区域…", "Scanning areas & ruins on this Z-level…"],
  pullUseLevel: ["改用「整层快照」拉回", "Switch to Full Z-Level"],
  pullUsePlayer: ["改用「以玩家为中心」", "Switch to Around Player"],
  pullNoMatch: ["未找到匹配的区域。", "No matching areas found."],
  pullNoAreasList: ["该 Z 层没有检测到特殊遗迹/命名区域，可切换「整层快照」直接拉满整层。", "No named areas/ruins found on this Z-level; switch to Full Z-Level Snapshot."],
  pullRuin: ["遗迹", "RUIN"],
  pullTiles: ["{n}格", "{n}格"],
  pullOldServer: [
    "当前运行中的游戏服务端尚未重启加载 /admin/map/areas 接口（本局结束或重启后会自动列出所有 Z 层名称与拉瓦兰/太空遗迹）。现在可点击下方按钮直接使用「整层快照」或「以玩家为中心」拉回：",
    "Running game server binary does not expose /admin/map/areas yet (restart/next round enables Z-level names & ruin listing). Use Full Z-Level or Around Player below:",
  ],
  pullPickFirst: ["请先选择要拉回的目标区域或在线玩家。", "Select a target area or online player first."],
  pullSummary: [
    "拉取坐标：X {x1}..{x2}, Y {y1}..{y2}, Z={z} ({w}×{h}，分 {n} 块无卡顿拉取)",
    "Target: X {x1}..{x2}, Y {y1}..{y2}, Z={z} ({w}×{h}, {n} chunk{s})",
  ],
  pullLevelLabel: ["目标实机 Z 层", "Target Live Z-Level"],
  pullScopeLabel: ["拉回方式", "Pull Scope"],
  pullFilterLabel: ["实体过滤", "Capture Filter"],
  pullTargetLabel: ["打开方式", "Destination"],
  pullStarting: ["准备拉取…", "Starting capture…"],
  pullProgress: ["正在拉回区块 {done} / {total} ({pct}%)…", "Capturing chunk {done} / {total} ({pct}%)…"],
  pulledSnapshot: ["已将实机 Z{z} ({w}×{h}，{n} 格) 打开为只读导出快照", "Opened live Z{z} ({w}×{h}, {n} tiles) as export-only snapshot"],
  pulledTiles: ["已拉回 {n} 格到当前画布 (X {x1}..{x2}, Y {y1}..{y2}, Z{z})", "Pulled {n} tiles into canvas (X {x1}..{x2}, Y {y1}..{y2}, Z{z})"],
} as const satisfies Record<string, readonly [string, string]>;

export type LiveText = keyof typeof KNOWN | keyof typeof PAIRS;

/** What the shared live code says in the default style */
export function classicText(key: LiveText, values: LiveValues = {}): string {
  const pair: readonly [string, string] | undefined = PAIRS[key as keyof typeof PAIRS];
  return fill(pair ? liveText(...pair) : tr(KNOWN[key as keyof typeof KNOWN]), values);
}

export function liveText(zh: string, en: string): string {
  return document.documentElement.lang?.toLowerCase().startsWith("zh") ? zh : en;
}

function fill(text: string, values: LiveValues): string {
  return text.replace(/\{(\w+)\}/g, (all, name: string) => name in values ? String(values[name]) : all);
}
