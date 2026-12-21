"use strict";(()=>{var it=document.currentScript,{action:F,addMessages:tr,api:k,area:Sn,badge:G,btn:H,buildApiUrl:rr,buildAtelierImageUrl:nr,copy:Ye,disclosure:At,el:s,field:Z,form:xt,grid:xe,HttpError:Pe,imports:ar,input:se,modal:st,mono:E,muted:S,numeric:be,panel:J,poll:lt,row:R,run:X,scoped:kt,segment:Bt,select:ce,stack:re,t:c,toast:K,toggle:Ce,withBridgeToken:or,withBrowse:Cn}=it.services;function ke(e,t={}){return t.signal?.aborted?Promise.resolve(!1):new Promise(r=>{let a=!1,i=f=>{a||(a=!0,r(f))},n=s("button","",t.cancelLabel||c("cancel"));n.type="button",n.dataset.confirmCancel="true";let p=s("button",t.danger?"danger":"primary",t.confirmLabel||c("confirm"));p.type="button",p.dataset.confirmOk="true";let o=s("p","confirm-modal-msg",e),l=s("div","row confirm-modal-actions",n,p),d=st(t.title||"confirm",o,l);d.classList.add("confirm-modal"),d.dataset.confirmModal="true";let m=()=>{i(!1),d.open&&d.close()};t.signal?.addEventListener("abort",m,{once:!0}),n.onclick=()=>{i(!1),d.close()},p.onclick=()=>{i(!0),d.close()},d.addEventListener("cancel",()=>i(!1),{once:!0}),d.addEventListener("close",()=>{t.signal?.removeEventListener("abort",m),i(!1)},{once:!0}),(t.danger?n:p).focus()})}var ir=`/* Workbench & Tool Views (loaded lazily with tools.js) */
button.dm-cselect-trigger.wb2-z-select { width: auto !important; min-width: 60px; min-height: 26px; padding: 3px 7px !important; font-size: 11px; font-weight: 600; background: var(--sf) !important; border-color: var(--bs) !important; color: var(--tl) !important; }
button.dm-cselect-trigger.wb2-connect-preset { width: auto !important; min-width: 170px; max-width: 300px; min-height: 24px; padding: 2px 7px !important; font-size: 11px !important; background: var(--sf) !important; border-color: var(--bs) !important; }
button.dm-cselect-trigger.wb-live-snap-sel { width: auto !important; min-width: 104px; max-width: 150px; min-height: 25px; padding: 2px 6px !important; font-size: 11px !important; background: var(--sf) !important; }
.wb-srch-row > button.dm-cselect-trigger { width: 96px !important; flex: none; min-height: 26px; padding: 3px 6px !important; font-size: 11px; }
.wb-srch-replace-body button.dm-cselect-trigger { min-height: 26px; padding: 3px 7px !important; font-size: 11.5px; }
.dev-grid,
.live-grid,
.rounds-grid,
.access-grid,
.inspector-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 14px;
  align-items: start;
}
.dev-grid > .span-full,
.live-grid > .span-full,
.dev-grid > .panel:has(.replay-list) {
  grid-column: 1 / -1;
}
.form-grid-3 { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; }
.atelier-layout {
  display: grid;
  grid-template-columns: clamp(190px, 18vw, 260px) minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}
.rail .panel { overflow: hidden; padding: 11px; }
.rail .panel .row { max-width: 100%; min-width: 0; }
.rail .panel button,
.file-choice {
  display: block;
  width: 100%;
  max-width: 100%;
  min-width: 0;
  flex-shrink: 0;
  align-self: stretch;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  text-align: left;
  background: transparent;
  font: 12px/1.5 var(--mn);
}
.hit-list { max-height: 55vh; overflow-x: hidden; overflow-y: auto; display: grid; gap: 4px; }
.pixel-layout { display: grid; grid-template-columns: minmax(0, 1.7fr) minmax(210px, 1fr); gap: 14px; }
.pixel-layout button { font-size: 12px; }

/* Stats & Flamebars */
.stat-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; }
.stat {
  display: grid;
  gap: 2px;
  padding: 9px 11px;
  background: var(--s2);
  border: 1px solid var(--bd);
  border-radius: 7px;
}
.stat .mono { font-size: 16px; font-weight: 660; }
.phase-bar { display: flex; height: 14px; overflow: hidden; border-radius: 5px; background: var(--s2); }
.phase-bar i { min-width: 2px; }
.phase-0 { --phase: #e6a446; }
.phase-1 { --phase: #5999bf; }
.phase-2 { --phase: #22b2a3; }
.phase-3 { --phase: #938aac; }
.phase-4 { --phase: #b17356; }
.phase-bar i, .phase-label::before { background: var(--phase); }
.phase-label { font: 11px var(--mn); color: var(--tm); }
.phase-label::before { content: ""; display: inline-block; width: 7px; height: 7px; border-radius: 2px; margin-right: 4px; }
.flame { position: relative; isolation: isolate; padding: 5px 8px; border-radius: 5px; }
.flame > i {
  position: absolute;
  inset: 0 auto 0 0;
  background: var(--ts);
  border-left: 2px solid var(--tl);
  border-radius: 4px;
  z-index: -1;
}
.flame .row { justify-content: space-between; font-size: 12px; }

/* Toolchain Compact Strip */
.toolchain-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
  flex-wrap: wrap;
  padding: 10px 14px;
  border: 1px solid var(--bd);
  background: var(--sf);
  border-radius: 10px;
}
.toolchain-pills { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }

/* Pixel & GAGS & DMM */
.pixel-board,
.gags-stage {
  background-color: var(--s2);
  background-image: repeating-conic-gradient(var(--bd) 0 25%, transparent 0 50%);
  background-size: 16px 16px;
  border-radius: 6px;
  border: 1px solid var(--bd);
  min-height: 220px;
  overflow: auto;
  display: grid;
  align-items: safe center;
  justify-content: safe center;
  padding: 12px;
  max-height: 65vh;
}
.pixel-layers { position: relative; isolation: isolate; outline: 1px solid var(--bs); }
.pixel-layers canvas, .pixel-grid { position: absolute; inset: 0; width: 100%; height: 100%; }
.pixel-layers canvas:first-child { opacity: .3; pointer-events: none; }
.pixel-layers canvas { touch-action: none; cursor: crosshair; }
.pixel-grid {
  pointer-events: none;
  background-image: linear-gradient(to right, #8695a64d 1px, transparent 1px),
    linear-gradient(to bottom, #8695a64d 1px, transparent 1px);
}
.pixel-image, .map-image { image-rendering: pixelated; }
.pixel-layout .stack > canvas {
  align-self: center;
  width: min(144px, 100%);
  height: auto;
  background: var(--s2);
  border: 1px solid var(--bd);
  border-radius: 6px;
}
.frames { display: flex; gap: 4px; overflow-x: auto; }
.frames button { flex-direction: column; padding: 4px; min-width: 44px; }
.frames canvas { width: 32px; }
.frames .mono { font-size: 10px; }
.swatch { width: 21px; height: 21px; padding: 0; min-height: 0; border-radius: 4px; }
.gags-stage .pixel-image { display: block; max-width: none; }
.map-viewport { overflow: auto; max-height: 58vh; background: var(--bg); border: 1px solid var(--bd); border-radius: 6px; }
.map-sheet { width: 100%; position: relative; cursor: crosshair; touch-action: none; }
.map-image { display: block; width: 100%; }
.map-pins { position: absolute; inset: 0; pointer-events: none; }
.pin {
  position: absolute;
  transform: translate(-50%, -50%);
  width: 8px;
  height: 8px;
  min-height: 0;
  border-radius: 50%;
  padding: 0;
  background: var(--ac);
  border: 1px solid #042428;
  pointer-events: auto;
}
.pin.focus { width: 14px; height: 14px; background: transparent; border: 2px solid white; box-shadow: 0 0 0 1px black; }
.legend-color { width: 12px; height: 12px; border-radius: 2px; }

/* Replays & Incidents */
.replay-list { display: grid; gap: 8px; max-height: 22rem; overflow: auto; overflow-wrap: anywhere; }
.bookmark { flex: 1 1 18rem; max-width: 24rem; }
.bookmark input { flex: 1 1 9rem; }
.replay-list > .row { background: var(--s2); border: 1px solid var(--bd); border-radius: 7px; padding: 8px 11px; }
.replay-list .muted { margin-inline-end: auto; }
.replay-list pre { max-height: 10rem; overflow: auto; white-space: pre-wrap; }
.incident {
  flex-wrap: wrap;
  justify-content: flex-start;
  gap: 6px 12px;
  padding: 8px 11px;
  text-align: start;
}
.incident[aria-expanded=true] { background: var(--as); border-color: var(--ac); }
.incident .muted { margin: 0 0 0 auto; }
.tick-history { display: flex; align-items: center; gap: 10px; }
.tick-history input { min-width: 0; flex: 1; }
.panel > .stack:empty { display: none; }
.hot-procs > .row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  padding: 4px 0;
  border-bottom: 1px solid var(--bd);
}

/* Storage Meter */
.storage-meter {
  display: grid;
  gap: 5px;
  padding: 9px 11px;
  border-radius: 8px;
  background: var(--s2);
  border: 1px solid var(--bd);
}
.storage-bar { height: 7px; border-radius: 999px; background: var(--bg); border: 1px solid var(--bd); overflow: hidden; }
.storage-fill { height: 100%; background: var(--tl); transition: width .2s ease; }
.storage-fill.warn { background: var(--ac); }
.storage-fill.full { background: var(--red); }

/* Access, Live Ops & VV */
.access-secret-card {
  border: 1px solid var(--ac);
  background: color-mix(in srgb, var(--ac) 10%, var(--s2));
}
.access-token-row,
.audit-row,
.live-player-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 8px 10px;
  border-radius: 7px;
  background: var(--s2);
  border: 1px solid var(--bd);
}
.audit-scroll { max-height: 460px; overflow: auto; }
.vv-controls { display: flex; align-items: flex-end; gap: 8px; flex-wrap: wrap; }
.vv-controls .vv-coord { width: 70px; }
.vv-controls .vv-oid { width: 130px; }
.vv-controls .vv-search { flex: 1 1 180px; }
.vv-list { max-height: 420px; overflow: auto; }
.vv-row {
  display: grid;
  grid-template-columns: minmax(140px, 230px) minmax(0, 1fr);
  gap: 8px;
  align-items: center;
  padding: 5px 8px;
  border-radius: 5px;
  background: var(--s2);
  border: 1px solid var(--bd);
}
.vv-row-edit { grid-template-columns: minmax(130px, 210px) minmax(0, 1fr) auto; }

@media (max-width: 1020px) {
  .dev-grid, .live-grid, .rounds-grid, .access-grid, .inspector-grid, .pixel-layout { grid-template-columns: 1fr; }
  .atelier-layout { grid-template-columns: 180px minmax(0, 1fr); gap: 12px; }
}
@media (max-width: 780px) {
  .atelier-layout, .form-grid-3 { grid-template-columns: 1fr; }
  .stat-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}
`;var sr=`editRegion|在此建造|Build here|在此建造|ここで建築|여기서 건축|Строить здесь|Construir aquí
selectInstance|目标实例|Target instance|目標實例
detected|已检测到|Detected
roundTick|回合 Tick {n}|Round tick {n}
roundQueued|已提交请求|Request accepted
unsupportedRound|此功能需要更新版本的 dmrun 服务器。|Upgrade the dmrun server to use this feature.
recoverPartial|恢复中断录制|Recover Partial|恢復中斷錄製
recoverTarget|恢复 {name} 中所有未锁定的录制|Recover all unlocked recordings on {name}
recoverOffline|请选择运行中的实例来恢复录制。|Select a running instance to recover recordings.
recoveryResult|已恢复 {n} · 已跳过 {skip} · 失败 {errors}|Recovered {n} · Skipped {skip} · Failed {errors}
lostTail|录制不完整，丢弃末尾 {size}|Incomplete recording, discarded {size} at the end
blackbox|飞行记录器 · 黑匣子|Flight Recorder · Blackbox|飛行記錄器 · 黑匣子
captureBlackbox|捕获黑匣子|Capture Blackbox|擷取黑匣子
captureUnavailable|飞行记录器已停用或正在捕获。|Flight recorder is disabled or a capture is pending.
incidentGone|事件已不可用，请刷新列表。|Incident unavailable. Refresh the list.
emptyStacks|无调用栈。捕获时需开启性能采样。|No stacks recorded. Start profiling before capture.
clientsCount|{n} 个客户端|{n} clients|{n} 個用戶端
spikeBudget|耗时 / 预算|Spike / budget|耗時 / 預算
tickHistory|历史 Tick|Tick history|歷史 Tick
objectsCount|{n} 个对象|{n} objects
listsCount|{n} 个列表|{n} lists
gcQueue|GC 待处理 {pending} · 回收中 {active}|GC pending {pending} · collecting {active}
heapSummary|堆内存摘要|Heap summary|堆記憶體摘要
hotProcedures|热点过程|Hot procedures|熱點程序
markers|{n} 个标记|{n} markers
oneMarker|1 个标记|1 marker
exitCode|退出码 {n}|Exit code {n}
verifyReplay|验证确定性|Verify Determinism
verifyingReplay|正在验证…|Verifying…
verifyPass|验证通过|Passed
verifyFail|验证失败|Failed
verifyTimeout|验证超时|Timed out
watched_files|监听文件|Watched files
reload_count|重载次数|Reloads|重載次數
failed_reload_count|失败次数|Failed reloads|失败次數
last_reload_ms|上次重载|Last reload|上次重載
total_procs_reloaded|累计过程|Total procs
total_assets_reloaded|累计资源|Total assets
procs|重新编译的过程|Recompiled procs|重新編譯的过程
profile|实时性能剖析器|Live proc profiler|實時性能剖析器|プロファイラ|프로파일러|Профилер|Perfilador
analyze|停止并分析|Stop & analyze
trace|下载 Chrome Trace JSON|Download Chrome Trace JSON|下載 Chrome Trace JSON
sampling|正在采样|Recording
calls|{n} 次调用|{n} calls|{n} 次調用
vscode|复制 VS Code 配置|Copy VS Code settings|復制 VS Code 配置
newDmi|新建 DMI|Create DMI
newState|新增状态|Add state|新增状態
stateName|状态名|State name|状態名
zoom|缩放|Zoom
onion|洋葱皮|Onion skin
pencil|铅笔 (B)|Pencil (B)
eraser|橡皮 (E)|Eraser (E)
dropper|吸色 (I)|Eyedropper (I)
stopPlay|暂停|Pause
addFrame|添加帧|Add frame|添加幀
delFrame|移除帧|Remove frame|移除幀
saveDmi|保存 .dmi|Save .dmi
pushSent|已保存并请求热推至 {name}|Saved and requested hot-push to {name}|已保存并请求熱推至 {name}
random|随机配色|Random palette
palette|调色板|Palette|調色板
legend|区域图例|Area legend|區域圖例
mapSearch|查找预制体路径|Search prefab paths|查找預制体路径
hits|匹配 {n} 项|{n} matches|匹配 {n} 項
noAssets|没有匹配的资源|No matching assets
tileHint|点击地图或搜索结果查看图块。|Select a tile or a search result.|点击地圖或搜索结果查看圖块。
duplicate|名称已存在|Name already exists
blankState|默认状态|Default state|默认状態
top_procs|DM 过程|DM procs
top_natives|原生调用|Native calls|原生調用
partialPush|文件已保存，热推失败 · {error}|File saved, hot-push failed · {error}|文件已保存，熱推失败 · {error}`;var lr={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var qt=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];var dr=`brand|DMRun Studio
overview|生态总览|Overview|生態總覽|概要|개요|Обзор|Resumen
operator|服主台|Operator|服主臺|運営|운영|Оператор|Operador
developer|开发者台|Developer|開發者臺|開発|개발|Разработка|Desarrollo
world|世界建造|World builder|世界建造|ワールド建築|월드 건축|Строительство|Construcción
atelier|绘图师工坊|Atelier|繪圖師工坊|アトリエ|아틀리에|Ателье|Taller
online|已连接|Connected|已連接|接続済|연결됨|В сети|Conectado
demo|演示预览|Offline demo|演示預覽|デモ|데모|Демо|Demo
connecting|连接中|Connecting|連接中|接続中|연결 중|Подкл…|Conectando
offline|连接中断|Disconnected|連接中斷|切断|연결 끊김|Откл.|Desconectado
banner|演示预览模式 · 更改仅保留在本次会话中。|Offline demo · Changes stay in this session.|演示預覽模式 · 更改仅保留在本次会话中。
close|关闭|Close|關閉|閉じる|닫기|Закрыть|Cerrar
lock|解锁|Unlock|解鎖|解除|잠금 해제|Открыть|Desbloquear
unlocked|令牌|Token||トークン|토큰|Токен
token|访问令牌|Access token
unlockTitle|连接到 Studio|Connect to Studio|連接到 Studio
tokenHint|输入 Studio 启动时输出的访问令牌。|Enter the access token printed when Studio started.|输入 Studio 啟動時输出的访问令牌。
theme|切换明暗主题|Switch theme|切換明暗主题|テーマ|테마|Тема|Tema
language|切换语言|Switch language|切換語言|言語|언어|Язык|Idioma
langButton|中文 / EN|EN / 中文
nav|工作区导航|Workspace navigation|工作區導航|ナビ|탐색|Навигация|Navegación
hero|空间站控制中心|Station control|空間站控制中心|制御センター|제어 센터|Центр управления|Control estación
deck|管理服务器实例、调试 DM 运行时，创作空间站像素与地图。|Operate your fleet, debug the DM runtime, and build station art and maps.|管理服務器實例、調试 DM 运行時，创作空間站像素与地圖。
health|Studio 就绪|Studio ready||準備完了|준비됨|Готово|Listo
runningCount|运行实例|Running instances|运行實例
players|在线人数|Players online|在線人數
newServer|新建服务器实例|New server instance|新建服務器實例|新規サーバー|새 서버|Новый сервер|Nuevo servidor
newInstance|新建实例|New instance|新建實例
workspaces|工作台|Workspaces|工作臺|作業場|작업 공간|Разделы|Espacios
templates|快速导入|Quick import|快速導入
fleet|实例舰队|Active fleet|實例艦隊|フリート|인스턴스|Флот|Flota
enter|进入工作台|Open workspace|进入工作臺
operatorDesc|管理实例、同步仓库与回合部署|Manage instances, Git sync and round deployments|管理實例、同步仓库与回合部署
developerDesc|实时热重载、性能剖析与黑匣子调试|Hot reload, profiling & blackbox debugging|實時熱重載、效能剖析與黑匣子除錯
atelierDesc|编辑 DMI 动画、调色与地图检查|Edit DMI animations, palettes and maps|編辑 DMI 動畫、調色与地圖检查
nova|NovaSector / TGstation 模板|TGstation / NovaSector
splurt|TGstation 模板|TGstation server
custom|自定义 GitHub 仓库|Custom GitHub repository
emptyFleet|从模板创建你的第一个实例。|Create your first instance from a template.|从模板创建你的第一个實例。
name|实例名称|Instance name|實例名称
repo_url|GitHub 仓库 URL|GitHub repository URL
branch|分支|Branch
dme_path|DME 入口|DME entry point
http_port|HTTP 端口|HTTP port
create|创建|Create
cancel|取消|Cancel||キャンセル|취소|Отмена|Cancelar
saved|已保存|Saved
done|操作完成|Completed
copy|复制|Copy|復制
copied|已复制|Copied|已復制
loading|加载中…|Loading…|加載中…
none|暂无记录|No records|暂無记录
remove|删除|Delete|刪除
confirmDelete|删除实例 {name}？|Delete instance {name}?|刪除實例 {name}？
confirm|确认|Confirm|確认
save|保存配置|Save configuration||保存|저장|Сохранить|Guardar
refresh|刷新|Refresh||更新|새로고침|Обновить|Actualizar
search|搜索|Search
clear|清空|Clear
enabled|已启用|Enabled|已啟用
disabled|已关闭|Disabled|已關閉
missing|未检测到|Unavailable
pending|待处理|Pending
running|运行中|Running
stopped|已停止|Stopped
starting|启动中|Starting|啟動中
stopping|停止中|Stopping
crashed|已崩溃|Crashed
merged|已合并|Merged
conflict|有冲突|Conflict
start|启动|Start|啟動|起動|시작|Старт|Iniciar
stop|平滑停止|Graceful stop||停止|중지|Стоп|Detener
restart|立即重启|Restart now|立即重啟|再起動|재시작|Рестарт|Reiniciar
deploy|回合结束部署|Deploy at round end
prewarm|预热缓存|Prewarm cache|預熱缓存
roundControls|下回合待命与回放|Next-Round Standby & Replay
standby|内存待命|In-memory standby
warmNext|预热下回合|Prewarm Next Round
warming|预热中|Warming
snapshotReady|快照就绪|Snapshot ready
liveReady|下回合已在内存中就绪|Live standby ready
standbyDisabled|此实例未启用回合待命。|Warm standby is disabled on this instance.
recording|录制中|Recording
liveReplay|本回合录制|Round recording
replayDropped|丢弃 {n}|Dropped {n}
startReplay|开始录制|Start recording
stopReplay|停止录制|Stop recording
bookmarkName|书签名称|Bookmark label
addBookmark|添加书签|Add Bookmark
archives|回合存档|Archived rounds
unpublished|回放发布未开启或服务器版本不支持。|Replay publishing is disabled or unsupported.
downloadReplay|下载 .dmrec|Download .dmrec
watchReplay|在客户端观看|Watch in Client
copyReplay|复制回放链接|Copy replay URL
replays|工作区回放|Workspace Replays
rollback|回退版本|Roll back
game|打开游戏|Open game|打開游戏
git|Git 与定时更新|Git & scheduling|Git 与定時更新
engine|引擎与游戏配置|Engine & configuration
console|实时控制台与指标|Console & metrics|實時控制臺与指標
policy|仓库同步策略|Repository sync policy
interval|定时拉取周期|Pull interval|定時拉取周期
minutes|每 {n} 分钟|Every {n} min
hours|每 {n} 小时|Every {n} h|每 {n} 小時
manual|手动|Manual|手動
hot_reload|热更新（不重启）|Hot reload (live)|熱更新（不重啟）
round_end|回合结束|Round end
immediate|立即|Immediate
deployMode|部署模式|Deployment mode
savePolicy|保存同步策略|Save sync policy
sync|立即拉取同步|Sync now
webhook|GitHub Webhook
secret|Webhook 密钥|Webhook secret
reveal|显示 / 隐藏|Show / hide
merges|PR 测试合并|PR test merges
pr|PR 编号|PR number|PR 編号
prTitle|标题（可选）|Title (optional)|標题（可選）
addPr|加入测试合并|Add test merge
syncResult|最近同步|Recent sync
worktree_dir|工作树目录|Worktree directory
network|网络与端口|Network & ports|網絡与端口
bind_addr|绑定地址|Bind address
byond_native_port|BYOND 原生端口|BYOND native port
byond_topic_port|BYOND Topic 端口|BYOND Topic port
public_url|公开 URL|Public URL|公開 URL
runtime|运行参数|Runtime options|运行參數
defines|宏定义 (-D)|Defines (-D)
add|添加|Add
auto_start|随 Studio 自启|Auto-start on boot|隨 Studio 自啟
auto_restart|崩溃自动重启|Auto restart|崩溃自動重啟
auth_mode|身份验证|Authentication|身份驗证
community|社区信息|Community|社區信息
server_name|服务器名称|Server name|服務器名称
server_desc|服务器介绍|Description|服務器介绍
server_region|地区|Region|地區
server_tags|服务器标签|Server tags|服務器標簽
hub_url|Hub URL
hub_public_key|Hub 公钥|Hub public key
admin_token|管理员令牌|Admin token
extra_env|环境变量|Environment variables
extra_args|额外参数（每行一个）|Extra arguments (one per line)|额外參數（每行一个）
key|键|Key
value|值|Value
files|配置文件|Configuration files
file|文件|File
visual|键值表单|Key / value
raw|原始文本|Raw text
previewDiff|预览更改|Preview changes|預覽更改
backup|备份已写入 {path}|Backup written to {path}
backupHint|覆盖已有文件时将自动创建备份。|Existing files are backed up on save.|覆盖已有文件時将自動创建备份。
all|全部|All
pause|暂停滚动|Pause scrolling|暂停滚動
resume|恢复滚动|Resume scrolling|恢復滚動
tickMs|目标 Tick 间隔|Target tick interval|目標 Tick 間隔
phase|阶段|Phase|階段
uptime|运行时间|Uptime|运行時間
logs|实时日志|Live logs|實時日志
stream|日志来源|Log stream
ready|就绪|Ready
waiting|等待数据|Awaiting data|等待數据
hot|实时热重载|Hot reload|實時熱重載|ホットリロード|핫 리로드|Перезагрузка|Recarga
reload|立即热重载|Reload now|立即熱重載|再読込|다시 로드|Обновить|Recargar
watch|文件监听|File watcher
changes|变更文件|Changed files
errors|编译诊断|Diagnostics|編譯診斷
sample|开始采样|Start capture|開始采样
idle|空闲|Idle
preset|示例|Preset
tools|IDE 工具链|IDE toolchain
dmi|DMI 像素与动画|DMI pixels & animation|DMI 像素与動畫|DMI 編集|DMI 편집|DMI|DMI
gags|GAGS 灰度调色|GAGS palette|GAGS 灰度調色|GAGS 配色|GAGS 팔레트|GAGS|GAGS
dmm|DMM 地图速览|DMM map inspector|DMM 地圖速覽|DMM マップ|DMM 맵|DMM|DMM
paths|资源文件|Asset files
states|状态|States|状態
path|路径|Path
width|宽度|Width|寬度
height|高度|Height
dirs|方向|Directions
frames|帧数|Frames|幀數
grid|像素网格|Pixel grid|像素網格
fill|填充 (G)|Flood fill (G)
mirror|水平镜像 (M)|Mirror X (M)|水平鏡像 (M)
color|颜色|Color|顏色
undo|撤销|Undo
redo|重做|Redo
animation|动画预览|Animation preview|動畫預覽
play|播放|Play
rewind|往返播放|Rewind
delay|帧延迟 (ds)|Frame delay (ds)|幀延迟 (ds)
frame|帧 {n}|Frame {n}|幀 {n}
push|保存并热推|Save & hot-push|保存并熱推
layers|图层追踪|Layer trace|圖层追踪
level|Z 层|Z level
tile|图块详情|Tile inspector|圖块详情
status|状态|Status|状態
preview|预览|Preview|預覽
editor|像素画布|Pixel canvas|像素畫布
invalid|输入无效|Invalid input|输入無效
error|请求失败|Request failed
openFleet|查看全部|View all
templateDesc|从 GitHub 部署|Deploy from GitHub
signout|清除令牌|Clear token
pendingDeploy|等待回合结束|Deploy queued
locked|需要令牌|Token required
rsc_rev|rsc_rev
skin_rev|skin_rev
client_rev|client_rev
INFO|信息|INFO
WARN|警告|WARN
ERROR|错误|ERROR|錯误
turf|地块|Turf
area|区域|Area|區域
mob|生物|Mob
obj|物体|Object
release|发布状态|Deployment|發佈狀態|デプロイ|배포 상태|Развёртывание|Despliegue
currentVer|当前版本|Current|當前版本|現在|현재|Сейчас|Actual
candidateVer|候选版本|Candidate|候選版本|候補|후보|Кандидат|Candidata
previousVer|回退版本|Fallback|回退版本|直前|이전|Резерв|Anterior
lastOK|最近成功|Last success||最終成功|최근 성공|Последний успех|Último éxito
nextPull|下次同步|Next sync||次の同期|다음 동기화|След. синхр.|Próxima sinc.
lastPull|最近同步|Last sync||最終同期|최근 동기화|Синхронизация|Última sinc.
sampleAt|采样时间|Sampled|採樣時間|計測時刻|샘플 시간|Замер|Muestra
outdated|状态未知|Status unknown|狀態未知|状態不明|상태 미상|Нет данных|Sin datos
noProbe|未收到新状态，操作已暂停|No fresh sample. Actions are paused.|未收到新狀態，操作已暫停
confirmAction|此操作会断开在线玩家。确定继续吗？|This disconnects active players. Continue?|此操作會讓線上玩家斷線。確定繼續嗎？
roundHealth|本轮性能|Round metrics|本輪效能|ラウンド計測|라운드 성능|Раунд|Rendimiento
firstView|首个视图|First view|首個畫面|最初の表示|첫 화면|Первый кадр|Primer cuadro
overBudget|超预算|Over budget|超預算|超過|초과|Превышения|Excesos
slowest|最长帧|Slowest tick|最長幀|最長|최장|Максимум|Peor ciclo
maxInput|最长输入等待|Max input wait|最長輸入等待
fast_init|快速初始化|Fast init|快速初始化|初期化|초기화|Загрузка|Inicio
steady|稳态|Steady|穩態|定常|안정|Стабильно|Estable
saveWarnings|仅内存写入|Memory-only changes|僅記憶體寫入|未保存|미저장|Без записи|Sin persistir
errorsSinceBoot|本轮异常|Runtime errors|本輪異常|実行時エラー|실행 오류|Ошибки|Errores
active|已验证|Verified|已驗證|検証済|검증됨|Проверено|Verificada
synced|已同步|Synced||同期済|동기화됨|Готово|Sincronizado
staged|已暂存|Staged|已暫存
prepared|已预检|Checked|已預檢
draining|等待安全退出|Draining|等待安全結束
switching|切换中|Switching|切換中
verifying|验证中|Verifying|驗證中
opening|准备开放|Opening admission|準備開放
failed|已阻止|Blocked||ブロック|차단됨|Блокировка|Bloqueado
rolled_back|已自动回退|Rolled back|已自動回退
cancelled|已取消|Cancelled
interrupted|待核查|Needs review|待核查|要確認|확인 필요|Нужна проверка|Revisar
orphaned|原进程待核查|World may still be running|原程序待核查|旧プロセスを確認|기존 프로세스 확인|Проверить процесс|Verificar proceso
world_lease_held|无法取得世界独占锁，请保留现有进程及文件|World lock unavailable. Leave the process and files in place.|無法取得世界鎖，請保留原程序與檔案
reviewGuide|仍可能有玩家在线。请核实原进程已正常退出，再检查版本、存档和日志。不要删除锁文件。|Players may still be online. Verify a clean exit, then review the revision, saves and logs. Keep lock files in place.|仍可能有玩家在線。請確認原程序正常退出，再檢查版本、存檔與日誌。不要刪除鎖檔。
reviewStart|核查后启动|Review and start|核查後啟動|確認して起動|확인 후 시작|Проверить и запустить|Revisar e iniciar
reviewConfirm|我已确认原进程退出，并核对了所选版本与存档。继续启动吗？|Have you verified that the original process exited and checked the selected build and saves? Start it now?|已確認原程序退出並核對版本與存檔。繼續啟動嗎？
recovering|正在验证恢复|Verifying recovery|正在驗證恢復
deploying|正在部署|Deploying|正在部署
prepared_offline|候选已就绪|Prepared offline|候選已就緒
noCacheNotice|已关闭缓存，未预热解析结果|Cache disabled. Parsed inputs were not prewarmed.|快取已關閉，未預熱解析結果
preparedGuide|实例仍处于停止状态。启动会验证并启用候选版本，取消部署会保留原版本。|The instance is stopped. Start verifies and activates the candidate. Cancel to keep the existing version.|實例仍停止。啟動會驗證並啟用候選版本，取消會保留原版本。
prepareOffline|离线准备候选|Prepare offline|離線準備候選|オフライン準備|오프라인 준비|Подготовить офлайн|Preparar sin conexión
activateOffline|启动候选版本|Start candidate|啟動候選版本
wrong_plan|部署编号不一致，请核对版本|Plan changed. Check the selected revision.|部署編號不符，請核對版本
startup_errors|启动时发生错误|Startup errors|啟動時發生錯誤
cancelDeploy|取消部署|Cancel deployment|取消部署|デプロイ中止|배포 취소|Отменить|Cancelar
confirming|正在确认空服|Checking for idle|正在確認空服
occupied|等待玩家离开|Waiting for players to leave|等待玩家離開
handshake|连接建立中|Join in progress|連線建立中
incomplete_probe|等待完整的进程确认|Waiting for process confirmation|等待完整的程序確認
volatile_saves|旧档修改未落盘，已暂停更新|Legacy saves have unsaved changes. Update paused.|舊檔修改未寫入，已暫停更新
flush_failed|刷盘失败，将重试|Save flush failed. Retrying.|寫入失敗，將重試
startup_failed|候选启动失败|Candidate failed to start|候選啟動失敗
prewarm_failed|预热失败|Prewarm failed|預熱失敗
rollback_blocked|回退条件不满足，请检查存档与日志|Rollback blocked. Check saves and logs.|回退條件不符，請檢查存檔與紀錄
opening_unknown|无法确认准入状态，请检查进程|Check process before taking any action.|請檢查程序與准入狀態
supervisor_changed|管理进程已更换，请核查中断的部署|Supervisor changed. Review the interrupted deployment.|管理程序已更換，請核查中斷的部署
restart_limit|重启过于频繁，已暂停|Restart limit reached|重啟過於頻繁，已暫停
candidate_changed|版本校验失败|Candidate identity check failed|版本驗證失敗
sync_failed|同步失败|Sync failed|同步失敗
unconfirmed_exit|未确认安全退出|Exit unconfirmed|未確認安全結束
drain_deferred|等待下一次排空检查|Waiting for the next drain check|等待下一次清空檢查
browse|浏览…|Browse…|瀏覽…|参照…|찾아보기…|Обзор…|Examinar…
pickerUnavailable|本地选择器不可用|Local picker unavailable|本機選取器不可用|選択不可|선택 불가|Недоступно|No disponible
browseLocalDmm|浏览本地 .dmm…|Browse local .dmm…|瀏覽本機 .dmm…
switchWorkspace|选择项目文件夹…|Switch project folder…|選擇專案資料夾…
workspaceSwitched|已切换工作区：{path}|Workspace switched: {path}|已切換工作區：{path}
flag_lenient|宽松模式|Lenient mode
flag_fast_init|快速启动|Fast init
flag_hot_reload|启用热更新|Enable hot reload
flag_hot_reload_watch|自动监听代码|Auto-watch files
flag_no_cache|禁用预编译缓存|Disable parse cache
replayEnabled|自动录制整局|Auto-record rounds
replayPublish|回合结束公开|Publish to players
replayIncludeChat|采集聊天|Record chat
replayIncludeStatpanel|采集状态栏|Record status panel
hotWatchInterval|轮询间隔|Poll interval
access|权限与令牌|Access & Tokens
liveOps|实时运维|Live Ops
externalManaged|外部托管|External
role_owner|服主|Owner
role_operator|运维|Operator
role_moderator|管理|Moderator
role_developer|开发|Developer
role_viewer|只读|Viewer
studioUpdateReady|检测到新版 Studio 已就绪（空闲/换局后自动切换）|New Studio binary ready (auto-replaces on idle / round swap)|偵測到新版 Studio 已就緒（空閒/換局後自動切換）
studioRestartNow|立即重启 Studio|Restart Studio now|立即重啟 Studio
studioRestarting|正在重启 Studio，稍后自动重连…|Restarting Studio, reconnecting shortly…|正在重啟 Studio，稍後自動重連…
platformUpdateTitle|平台自更新 · Web 客户端 & DMRun 引擎|Platform Auto-Update · Web Client & Engine|平台自更新 · Web 客戶端 & DMRun 引擎
platformUpdateBanner|检测到新版 Web 客户端或 DMRun 引擎可更新|Update available for Web client or DMRun engine|偵測到新版 Web 客戶端或 DMRun 引擎可更新
platformUpdateApplyAll|一键更新|Update now|一鍵更新
platformUpdateQueued|已开始后台更新，请稍候…|Background update started…|已開始背景更新，請稍候…
platformUpdateCheck|检查更新|Check now|檢查更新
platformUpdateChannel|更新通道|Channel|更新通道
platformChannelOff|关闭（手动）|Off (manual)|關閉（手動）
platformChannelMain|主干滚动 (main)|Main rolling (main)|主幹滾動 (main)
platformChannelStable|稳定发布 (stable)|Stable release (stable)|穩定發佈 (stable)
platformPollInterval|轮询间隔|Poll interval|輪詢間隔
platformPollManual|仅手动|Manual only|僅手動
platformAutoWeb|自动更新 Web 客户端|Auto-update Web client|自動更新 Web 客戶端
platformAutoEngine|自动更新 DMRun 引擎|Auto-update DMRun engine|自動更新 DMRun 引擎
platformWebClient|Web 客户端|Web client|Web 客戶端
platformEngine|DMRun 引擎 & Studio|DMRun engine & Studio|DMRun 引擎 & Studio
platformUpToDate|已是最新|Up to date|已是最新
platformHasUpdate|有新版本|Update available|有新版本
platformNotConfigured|未配置路径|Not configured|未配置路徑
platformUpdating|更新中…|Updating…|更新中…
platformApplyWeb|更新 Web 客户端|Update Web client|更新 Web 客戶端
platformApplyEngine|更新引擎|Update engine|更新引擎
platformRollback|回退上一版|Rollback|回退上一版
platformRollbackWebConfirm|确定将 Web 客户端回退到上一版本吗？|Roll back Web client to previous bundle?|確定將 Web 客戶端回退到上一版本嗎？
platformRollbackEngineConfirm|确定将 DMRun 引擎与 Studio 软链回退到上一版本吗？|Roll back DMRun engine & Studio links to previous release?|確定將 DMRun 引擎與 Studio 軟鏈回退到上一版本嗎？
platformEngineNote|新引擎将在空服或本局结束后自动切换，不中断当前回合。|New engine activates cleanly at round end or when idle.|新引擎將在空服或本局結束後自動切換，不中斷當前回合。
platformLastCheck|上次检查：{time}|Last check: {time}|上次檢查：{time}
platformHistory|最近更新记录|Recent update events|最近更新紀錄
unsavedCount|有 {n} 项未保存修改|{n} unsaved change(s)|有 {n} 項未儲存修改
discardChanges|放弃修改|Discard|放棄修改
unsavedConfirm|当前配置有未保存修改，确定放弃并离开吗？|Discard unsaved configuration changes?|目前設定有未儲存修改，確定放棄並離開嗎？
systemdManagedRestart|由 systemd ({unit}) 托管|Managed by systemd ({unit})|由 systemd ({unit}) 託管
externalRuntimeNote|当前实例由外部 systemd 服务 ({unit}) 托管：进程启停与崩溃重启由系统服务负责，热更新、回放与配置文件可在此直接修改生效。|Externally managed by systemd ({unit}): lifecycle & crash restart are controlled by systemd; hot reload, replays & configs apply here.|目前實例由外部 systemd 服務 ({unit}) 託管：進程啟停與崩潰重啟由系統服務負責，熱更新、回放與設定檔可在此直接修改生效。
advancedSettings|网络、社区与高级参数|Network, community & advanced|網路、社群與進階參數
copyLogs|复制日志|Copy logs|複製日誌
levelFilter|日志级别|Level|日誌級別
externalGitHint|外部托管实例：拉取更新后将直接原地同步并触发实时热更新，不会等待回合结束或重启进程。|External systemd instance: pulls fast-forward in place and trigger live hot reload without waiting for round end or restarting.|外部託管實例：拉取更新後將直接原地同步並觸發即時熱更新，不會等待回合結束或重啟進程。`;var cr=["zh-Hans","zh-Hant","en","ja","ko","ru","es"];var je=Object.fromEntries(cr.map(e=>[e,Object.create(null)]));je.zh=je["zh-Hans"];function nn(e){for(let t of e.split(`
`)){if(!t)continue;let[r,a,i,n,...p]=t.split("|");je.zh[r]=a,je.en[r]=i||a,je["zh-Hant"][r]=n||a,cr.slice(3).forEach((o,l)=>je[o][r]=p[l]||je.en[r])}}nn(dr);var an="zh-Hans";function We(e,t={}){return(je[an][e]??je.en[e]??e).replace(/\{(\w+)\}/g,(r,a)=>String(t[a]??r))}var De=new Map,pr="icons/objects/maintenance_drone.dmi",ur="greyscale/configs/maintenance_drone.json",on="_maps/station/orbital.dmm";function Pt(e,t=1,r=1){return{name:e,dirs:t,frames:r,delays:Array(r).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function Ht(e,t){let r=document.createElement("canvas");return r.width=e,r.height=t,r}function hr(e,t,r,a,i,n){let p=r+(i%3===1?1:0),o=(l,d,m,f,u)=>{e.fillStyle=u,e.fillRect(t+l,p+d,m,f)};o(6,9,20,14,"#192735"),o(4,12,24,8,n[0]),o(8,7,16,16,n[0]),o(7,10,18,8,n[1]),o(9,11,14,5,"#153144"),o(10+a%3,12,4,2,n[2]),o(19,12,2,2,n[2]),o(5,21,6,4,"#52657b"),o(21,21,6,4,"#52657b"),o(7,25,2,1+i%3,n[2]),o(23,25,2,1+i%3,n[2]),o(13,18,6,2,"#334155"),o(18,4,2,4,"#8795a4"),o(17,3,3,2,n[2])}function mr(e,t,r,a,i=!1){let n=Ht(t*a.dirs,r*a.frames),p=n.getContext("2d");if(i)for(let l=0;l<a.frames;l++)for(let d=0;d<a.dirs;d++)hr(p,d*t,l*r,d,l,["#c17825","#efd395","#5eead4"]);let o={path:e,width:t,height:r,cols:a.dirs,rows:a.frames,sheet_width:n.width,sheet_height:n.height,states:[a],png_base64:n.toDataURL().split(",")[1]};return De.set(e,o),o}function gr(e){return"data:image/png;base64,"+De.get(e).png_base64}var Mt=[["space","#131e30"],["hallway","#527385"],["engineering","#ce9340"],["medical","#66afa7"],["bridge","#7589ab"]],Ze=64,Ve=40;function br(e,t,r){return e<4||e>60||t<5||t>35?0:t>=18&&t<=21||e>=30&&e<=33?1:t<8||t>32||e%14<2?0:2+(Math.floor(e/14)+Math.floor(t/20)+r)%3}function fr(e,t,r){let a=br(e,t,r),i=[{path:"/area/"+Mt[a][0],kind:"area",vars:[]},{path:a?"/turf/open/floor/plating":"/turf/open/space",kind:"turf",vars:[]}];return a&&e%7===0&&t%5===0&&i.push({path:"/obj/machinery/light",kind:"obj",vars:[{key:"dir",value:"2"}]}),a&&e%19===0&&t%11===0&&i.push({path:"/mob/living/silicon/robot",kind:"mob",vars:[]}),{x:e,y:t,z:r,key:"a"+a,prefabs:i}}function yr(e,t,r){!De.size&&e.startsWith("dmi/")&&mr(pr,32,32,Pt("hover",4,4),!0);let a=String(t.path??r.path??""),i=Number(t.z??1),n=String(t.q??"").toLowerCase(),p=o=>o.filter(l=>l.toLowerCase().includes(n)).map(l=>({path:l,name:l.split("/").pop(),size:De.get(l)?.png_base64.length??2048}));switch(e){case"dmi/tree":return{files:p([...De.keys()]),total:De.size};case"dmi/meta":return structuredClone(De.get(a));case"dmi/create":if(De.has(a))throw Error(We("duplicate"));return mr(a,Number(r.width),Number(r.height),Pt(String(r.initial_state),Number(r.dirs),Number(r.frames)));case"dmi/save":{let o=De.get(a),l=structuredClone(r.states),d=l.reduce((y,P)=>y+P.frames*P.dirs,0),m=atob(String(r.png_base64).slice(0,32)),f=y=>[0,1,2,3].reduce((P,A)=>P*256+m.charCodeAt(y+A),0),u=f(16),v=f(20);return De.set(a,{...o,states:l,cols:u/o.width,rows:v/o.height,sheet_width:u,sheet_height:v,png_base64:String(r.png_base64)}),{path:a,state_count:l.length,slots:d}}case"gags/list":return{configs:p([ur]),total:1};case"gags/config":return{path:ur,name:"maintenance_drone",states:["hover","alert"],color_slots:3,color_ids:[1,2,3],inferred_icon_path:pr,raw_config:{}};case"gags/render":{let o=Ht(32,32),l=r.colors;return hr(o.getContext("2d"),0,0,Number(r.dir),r.icon_state==="alert"?1:0,l),{width:32,height:32,png_base64:o.toDataURL().split(",")[1],layers:l.map((d,m)=>({layer_type:"icon_state",icon_state:["body","shell","visor"][m],applied_color:d,blend_mode:"multiply",found:!0}))}}case"dmm/list":return{files:p([on]),total:1};case"dmm/summary":{let o=Ht(Ze,Ve),l=o.getContext("2d"),d=Mt.map(()=>0),m=0,f=0;for(let u=1;u<=Ve;u++)for(let v=1;v<=Ze;v++){let y=br(v,u,i);d[y]++,l.fillStyle=Mt[y][1],l.fillRect(v-1,Ve-u,1,1),y&&v%7===0&&u%5===0&&m++,y&&v%19===0&&u%11===0&&f++}return{width:Ze,height:Ve,z_levels:[1,2],z_level:i,areas:Ze*Ve,unique_areas:5,total_keys:5,turfs:Ze*Ve,objs:m,mobs:f,minimap_width:Ze,minimap_height:Ve,scale:1,minimap_png_base64:o.toDataURL().split(",")[1],legend:Mt.map(([u,v],y)=>({id:u,label:"/area/"+u,color:v,count:d[y]}))}}case"dmm/tile":return fr(Number(t.x),Number(t.y),i);case"dmm/search":{let o=[];for(let l of[1,2])for(let d=1;d<=Ve;d++)for(let m=1;m<=Ze;m++){let f=fr(m,d,l);for(let u of f.prefabs)u.path.includes(n)&&o.push({x:m,y:d,z:l,path:u.path,kind:u.kind,key:f.key})}return{matches:o.slice(0,200),total_matches:o.length,truncated:o.length>200}}default:throw Error(We("missing"))}}function xr(e,t){return{id:e,name:t,repo_url:lr.nova.repo,branch:"master",dme_path:"tgstation.dme",worktree_dir:null,auto_pull_interval_mins:15,auto_deploy_mode:"round_end",webhook_secret:"preview-hook-"+e,http_port:8390,bind_addr:"127.0.0.1",byond_native_port:8392,byond_topic_port:8392,lenient:!0,fast_init:!0,no_cache:!1,hot_reload:!0,hot_reload_watch:!0,defines:["CBT"],auth_mode:"legacy",server_name:t,server_desc:"",server_region:"APAC",server_tags:["SS13"],public_url:"",hub_url:"",hub_public_key:"",admin_token:"",auto_start:!0,auto_restart:!0,extra_args:[],extra_env:{},test_merges:[],resolved_worktree_dir:"worktrees/"+e,webhook_path:"/api/v1/instances/"+e+"/webhook",runtime:{state:"stopped",git_commit:"8b27a4f",previous_commit:"a65d7bc",git_dirty:!1,pending_deploy:!1,crash_count:0}}}var Re=xr("nova-sector","NovaSector");Re.runtime.state="running";Re.runtime.started_at_ms=Date.now()-724e4;Re.runtime.last_pull_at_ms=Date.now()-26e4;Re.runtime.deployment={phase:"active",last_success_ms:Re.runtime.started_at_ms,active_sha256:"abc4a1bdef",previous_sha256:"9c616ff240",rollback_count:0};Re.test_merges.push({pr_number:516,title:"Engineering shuttle lighting",enabled:!0,commit_sha:"2dc8a91",last_status:"merged",last_message:"Fast-forward"});var dt=[Re],ct=new Map,Vt=new Set,St={round_id:"42",map_name:"MetaStation",duration_ms:382e4,size_bytes:34078720,markers_count:3,kind:"visual",status:"final",path:"data/replays/42.dmrec"},kr={kind:"visual",status:"partial",round_id:"43",map_name:"Delta",size_bytes:131072,path:"data/replays/.pending/43.dmrec.partial"},Ut={...kr,status:"recovered",path:"data/replays/.recovered/43.recovered.dmrec",name:"43.recovered.dmrec",duration_ms:25e3},Dt=!1,vr=new Map([[Re.id,[{id:"1",captured_unix_ms:Date.now()-45e3,tick:139800,spike_ms:99,budget_ms:50,trigger_reason:"lag_spike",client_count:26}]]]),Wt=1;function sn(e){let t=Math.floor((Date.now()-(e.runtime.started_at_ms??Date.now()))/1e3),r=e.runtime.state==="running";e.runtime.telemetry={raw_status:{next_round_standby:Vt.has(e.id)},online:r,ready:r,phase:r?"playing":"offline",players:r?26+Math.round(3*Math.sin(t/33)):0,tick:r?t*20:0,tick_lag_ms:r?+(12.5+2*Math.sin(t/8)).toFixed(2):0,uptime_secs:r?t:0,boot:1,world_name:e.name,sampled_at_ms:Date.now(),save_warnings:0,runtime_errors:0,round:r?{first_view_ms:870,fast_init:{ticks:42,overruns:1,max_ms:56,input_wait_ms:0},first:{ticks:1200,overruns:6,max_ms:62,input_wait_ms:26},second:{ticks:1200,overruns:0,max_ms:20,input_wait_ms:7},steady:{ticks:122500,overruns:0,max_ms:13.4,input_wait_ms:6.5}}:void 0}}var wr=new Map,ln=[`{
  "defines": ["CBT"],
  "hot_reload": true
}
`,`SERVERNAME NovaSector
ALLOW_WEBCLIENT
`,`VOTE_DELAY 60
`,`preview_admin = Host
`,`Welcome aboard NovaSector.
`];function dn(e,t){return t?Object.entries(JSON.parse(e)).map(([r,a],i)=>({line:i+1,key:r,value:typeof a=="string"?a:JSON.stringify(a),kind:typeof a,comment:""})):e.trimEnd().split(`
`).map((r,a)=>{let[i,...n]=r.split(/\s+/);return{line:a+1,key:i,value:n.join(" "),kind:i?i.startsWith("#")?"comment":"string":"blank",comment:r.slice(1)}})}var _r={enabled:!0,watch:!0,watch_client:!0,interval_ms:500,configured_interval_ms:500,watched_files:148,rsc_rev:12,skin_rev:3,client_rev:7,reload_count:6,failed_reload_count:0,last_reload_ms:18,last_changed_files:["code/modules/shuttle/engine.dm"],recompiled_procs:["/obj/machinery/shuttle/engine/process"],total_procs_reloaded:14,total_assets_reloaded:3,errors:[]},pt=new Map,cn={ticks:{count:120,mean_ms:12.8},phases_ms:{vm:71,gc:8,view:16,input:4,hot_reload:1},top_procs:[{name:"/datum/controller/master/Loop",calls:120,self_ms:520,total_ms:780,share_pct:54},{name:"/datum/controller/subsystem/atmos/fire",calls:60,self_ms:310,total_ms:385,share_pct:32}],top_natives:[{name:"view",calls:2160,total_ms:48,share_pct:62},{name:"get_dist",calls:5490,total_ms:16,share_pct:21}]},Sr=(e,{method:t="GET",query:r={},body:a={}})=>{let i=a;if(e.startsWith("atelier/"))return yr(e.slice(8),r,i);if(e==="instances"){if(t==="POST"){let d=Object.assign(xr("preview-"+ ++Wt,String(i.name)),i);return dt.push(d),d}return dt.forEach(sn),structuredClone(dt)}if(e.startsWith("dev/")){if(e==="dev/replays")return[St,Dt?Ut:kr,{kind:"deterministic",status:"final",path:"audit.dmreplay",size_bytes:2048}];if(e==="dev/replays/verify")return{passed:!0,elapsed_ms:47,exit_code:0,stderr:"[demo] 40 checkpoints"};let d=String(r.instance??i.instance_id??Re.id);pt.has(d)||pt.set(d,{hot:structuredClone(_r),active:!1});let m=pt.get(d);if(e.endsWith("toolchain"))return Object.fromEntries(["dmrun-lsp","dmrun-dap","dmrun-pack","./dm"].map(f=>[f,{available:!0}]));if(e.endsWith("hot-reload"))return t==="POST"&&(m.hot.reload_count++,m.hot.total_procs_reloaded++,m.hot.rsc_rev++),m.hot;if(e.endsWith("/start")&&(m.active=!0),e.endsWith("/stop")&&(m.active=!1),r.format==="chrome")return{traceEvents:[{ph:"X",name:"world.tick",pid:1,tid:1,ts:0,dur:12800}]};if(e.includes("/profile/"))return{...cn,active:m.active}}let[,n,...p]=e.split("/"),o=p.join("/"),l=dt.find(d=>d.id===decodeURIComponent(n));if(!l)throw Error(We("missing"));if(p[0]==="incidents"){let d=vr.get(n)??[];if(!p[1])return d.slice();if(p[1]==="capture"&&t==="POST")return d.unshift({id:String(++Wt),captured_unix_ms:Date.now(),tick:l.runtime.telemetry?.tick??0,spike_ms:99,budget_ms:50,trigger_reason:"manual",client_count:26}),vr.set(n,d),{ok:!0};let m=d.find(f=>f.id===p[1]);if(!m)throw Error(We("missing"));return{manifest:m,ticks:[{tick:m.tick-1,vm_ms:22,gc_ms:1,view_ms:9,input_ms:0},{tick:m.tick,vm_ms:71,gc_ms:8,view_ms:16,input_ms:4}],heap_summary:{total_objs:24910,live_lists:1506,gc_pending:47,gc_collecting:9,top_types:[["/turf/open/floor",10481],["/obj/item",3245]]},stacks_folded:`tick;vm;/mob/Life 52000
tick;vm;/datum/controller/subsystem/atmos/fire 19000`}}if(o==="replay/recover"&&t==="POST"){let d=!Dt&&l===Re;return d&&(Dt=!0),{recovered:d?[{name:Ut.name,incomplete:!0,discarded_tail_bytes:38}]:[],skipped:0,errors:[]}}if(o==="replays")return[St];if(/^replay\/(archives|config|delete)$/.test(o)){let d=l._rc??={enabled:!0,record_hz:5,keyframe_secs:15,max_disk_mib:4096,max_rounds:50,publish_after_round_end:!0,include_chat:!0,include_statpanel:!0};o==="replay/config"&&t==="POST"&&Object.assign(d,i);let m={archive_count:1,archive_bytes:St.size_bytes,pending_count:0,pending_bytes:0,total_bytes:St.size_bytes,max_disk_mib:d.max_disk_mib,max_rounds:d.max_rounds,disk_available_bytes:336e9};return o==="replay/archives"?{items:[{...St,published:d.publish_after_round_end}],storage:m,config:d}:o==="replay/delete"?{deleted:!0,id:i.id,storage:m}:{recording:ct.has(n),ticks:0,bytes:0,config:d,storage:m}}if(o.startsWith("hot-reload/")){let d=pt.get(n)??(pt.set(n,{hot:structuredClone(_r),active:!1}),pt.get(n));return o==="hot-reload/config"&&t==="POST"?Object.assign(d.hot,i):o==="hot-reload/trigger"?d.hot.reload_count++:o==="hot-reload/reload-client"&&d.hot.client_rev++,{...d.hot,enabled:l.hot_reload}}if(o==="prewarm-next-round"&&Vt.add(n),o==="replay/start"&&ct.set(n,Date.now()),o==="replay/stop"&&ct.delete(n),o==="replay/status"){let d=Math.floor((Date.now()-(ct.get(n)??Date.now()))/50);return{recording:ct.has(n),ticks:d,bytes:d*128,recovered:Dt&&l===Re?[Ut]:[]}}if(!o)return t==="DELETE"?dt.splice(dt.indexOf(l),1):t==="PUT"&&Object.assign(l,i),l;if(["start","restart","stop"].includes(o)){Vt.delete(n),ct.delete(n);let d=l.runtime.deployment;o==="start"&&d?.phase==="prepared_offline"&&(l.runtime.previous_commit=l.runtime.git_commit,l.runtime.git_commit=d.candidate_commit,l.runtime.deployment={...d,phase:"active",candidate_commit:void 0,last_success_ms:Date.now()}),l.runtime.state=o==="stop"?"stopped":"running",l.runtime.started_at_ms=Date.now(),l.runtime.pending_deploy=!1}else if(o==="deploy"&&l.runtime.state==="stopped"&&i.mode==="manual")l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:"prepared_offline",blocked:void 0,candidate_commit:"f41d313"};else if(o==="deploy-round-end"||o==="cancel-deploy"){let d=o==="deploy-round-end";l.runtime.pending_deploy=d,l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:d?"waiting":"cancelled",blocked:d?"players":void 0,candidate_commit:d?"f41d313":void 0}}else if(o==="git/sync"||o==="git/rollback"){let d=l.runtime,m=d.git_commit;return d.git_commit=o.endsWith("sync")?(++Wt*745693).toString(16).padStart(7,"0"):d.previous_commit,d.previous_commit=m,d.last_pull_at_ms=Date.now(),l.test_merges.filter(f=>f.enabled).forEach(f=>{f.last_status="merged",f.commit_sha=d.git_commit}),{commit:d.git_commit,previous_commit:m,branch:l.branch,changed_files:["code/world.dm"],message:We("done"),has_conflicts:!1}}else if(o.startsWith("test-merges")){let d=Number(p[1]??i.pr_number),m=l.test_merges.find(f=>f.pr_number===d);if(t==="DELETE"&&m)l.test_merges.splice(l.test_merges.indexOf(m),1);else if(t==="PATCH"&&m)Object.assign(m,i);else{if(m)throw Error(We("duplicate"));l.test_merges.push({pr_number:d,title:String(i.title??""),enabled:!0,last_status:"pending",last_message:""})}}else{if(o==="configs")return qt.map(d=>({path:d,exists:!0}));if(o==="configs/file"){let d=String(r.path??i.path),m=n+"/"+d,f=d.endsWith(".json"),u=String(i.raw??wr.get(m)??ln[qt.indexOf(d)]??""),v={path:d,raw:u,entries:dn(u,f),format:f?"json":"ss13_txt",size_bytes:new TextEncoder().encode(u).length,modified_ms:Date.now()};return t==="PUT"?(wr.set(m,u),{...v,backup_path:"backups/"+m+".bak"}):v}else if(o==="logs")return[{ts:Date.now(),stream:"stdout",line:"[world] NovaSector station initialized"},{ts:Date.now(),stream:"runtime.log",line:"[INFO] Round controller ready"}]}return l};var pn={title:["权限、多令牌与审计日志","Access Tokens & Audit Log"],identity:["当前登录身份","Current Session Identity"],roleOwner:["服主 (Owner)","Owner"],roleOperator:["运维 / 副服主 (Operator)","Operator"],roleModerator:["管理 / 巡查 (Moderator)","Moderator"],roleDeveloper:["开发 / 美工 (Developer)","Developer"],roleViewer:["只读观察 (Viewer)","Viewer"],descOwner:["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。","Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],descOperator:["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。","Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],descModerator:["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。","Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],descDeveloper:["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。","Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],descViewer:["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。","Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],issueTitle:["签发新访问令牌","Issue New Access Token"],label:["令牌名称 / 成员备注","Token label / member"],labelPh:["例如：副服主-小明 / 巡查组-回放","e.g. Co-Host Alice / Mod Team"],role:["角色权限","Role"],expiry:["有效期","Expiration"],expNever:["永不过期","Never expires"],exp24h:["24 小时","24 hours"],exp7d:["7 天","7 days"],exp30d:["30 天","30 days"],exp90d:["90 天","90 days"],scope:["实例访问范围（不勾选 = 全部实例）","Instance scope (unchecked = all instances)"],allInstances:["全部实例","All instances"],issueBtn:["生成令牌","Generate Token"],secretTitle:["新令牌已生成（仅展示这一次，请立即复制保存）","Token Created (Shown Once — Copy Now)"],tokenSecret:["访问令牌 (Token)","Access Token"],directLogin:["网页一键直登链接","One-Click Web Login URL"],clientHint:["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。","Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],dismiss:["我已保存","Done"],tokensTitle:["已签发令牌列表","Issued Access Tokens"],emptyTokens:["尚未签发子令牌。当前仅使用主服主令牌（root）。","No scoped tokens issued yet. Only the master root token is active."],statusActive:["有效","Active"],statusRevoked:["已吊销","Revoked"],statusExpired:["已过期","Expired"],rotate:["轮换密钥","Rotate"],revoke:["吊销","Revoke"],restore:["恢复启用","Re-enable"],remove:["删除","Delete"],confirmRevoke:["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。","Revoke token '{label}' immediately? Existing sessions using it will be blocked."],confirmRotate:["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。","Rotate secret for '{label}'? The previous token will stop working immediately."],confirmDelete:["确定永久删除令牌记录「{label}」吗？","Permanently delete token record '{label}'?"],usageInfo:["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}","{n} uses · last IP: {ip} · last used: {at}"],neverUsed:["尚未使用","Never used"],expiresAt:["到期: {at}","Expires: {at}"],auditTitle:["操作审计日志","Audit Log"],auditEmpty:["暂无符合条件的审计记录。","No matching audit entries."],filterRole:["按角色筛选","Role"],filterInst:["按实例筛选","Instance"],filterQuery:["搜索操作 / 人员 / 路径","Search action / actor / path"],allRoles:["全部角色","All roles"],noAccess:["当前角色无权查看令牌或审计日志。","Your role does not have access to tokens or audit logs."],demoNote:["演示模式下权限管理为本地模拟预览。","Access control is read-only in demo mode."],copied:["已复制到剪贴板","Copied to clipboard"]};function N(e,t){let r=pn[e];if(!r)return c(e,t);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?i.replace(/\{(\w+)\}/g,(n,p)=>String(t[p]??n)):i}var Cr=["owner","operator","moderator","developer","viewer"];function ut(e){switch(e){case"owner":return N("roleOwner");case"operator":return N("roleOperator");case"moderator":return N("roleModerator");case"developer":return N("roleDeveloper");case"viewer":return N("roleViewer");default:return e||"—"}}function Ft(e){let t="desc"+e.slice(0,1).toUpperCase()+e.slice(1);return N(t)}function Et(e){return e==="owner"||e==="operator"?"ok":e==="moderator"||e==="developer"?"amber":""}function Gt(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Rr(e){let t=e.can("manage_access"),r=e.can("view_audit"),a=re();e.root.append(a);let i=e.info.principal;if(i){let u=i.allowed_instances?.length?i.allowed_instances.join(", "):N("allInstances");a.append(J("",R(s("h2","",N("identity")),G(ut(i.role),Et(i.role)),E(i.label+" ("+i.token_id+")")),S(Ft(i.role)),R(S(N("scope").split("（")[0]+":"),E(u))))}if(!t&&!r){a.append(J("",S(N("noAccess"))));return}if(k.demo){a.append(J("",S(N("demoNote"))));return}let n=s("div","access-reveal-wrap");n.hidden=!0,a.append(n);function p(u,v){let P=`${location.origin+location.pathname}?token=${encodeURIComponent(u)}`,A=se(u);A.readOnly=!0;let w=se(P);w.readOnly=!0,n.hidden=!1,n.replaceChildren(s("section","panel access-secret-card",R(s("strong","",N("secretTitle")),G(ut(v.role),Et(v.role)),E(v.label)),Z(N("tokenSecret"),R(A,F(c("copy"),()=>{Ye(u),K(N("copied"))},"primary"))),Z(N("directLogin"),R(w,F(c("copy"),()=>{Ye(P),K(N("copied"))}))),S(N("clientHint")),R(F(N("dismiss"),()=>{n.hidden=!0,n.replaceChildren()})))),n.scrollIntoView({behavior:"smooth",block:"nearest"})}if(t){let u=se();u.placeholder=N("labelPh"),u.maxLength=80;let v=ce(Cr.map(T=>[T,ut(T)]),"operator"),y=S(Ft(v.value));v.onchange=()=>{y.textContent=Ft(v.value)};let P=ce([["0",N("expNever")],["24",N("exp24h")],["168",N("exp7d")],["720",N("exp30d")],["2160",N("exp90d")]],"720"),A=new Set,w=R();for(let T of e.instances){let L=se("","checkbox");L.onchange=()=>{L.checked?A.add(T.id):A.delete(T.id)},w.append(s("label","check",L,`${T.name} (${T.id})`))}e.instances.length||w.append(S(N("allInstances")));let D=re(),x=F(N("issueBtn"),async()=>{let T=u.value.trim();if(!T){u.focus();return}let L=Number(P.value)||0,h=await k.request("access/tokens",{method:"POST",body:{label:T,role:v.value,allowed_instances:[...A],expires_in_hours:L>0?L:null},signal:e.signal});u.value="",p(h.token,h.record),K(c("done")),await C(),r&&await f()},"primary");a.append(s("div","access-grid",J("",s("h3","",N("issueTitle")),xe(s("label","field",s("span","",N("label")),u),s("label","field",s("span","",N("role")),v),s("label","field",s("span","",N("expiry")),P)),y,s("div","field",s("span","",N("scope")),w),R(x)),J("",s("div","row panel-head",s("h3","",N("tokensTitle")),H("refresh",C,"text-btn")),D)));async function C(){let T=await k.request("access/tokens",{signal:e.signal});if(e.signal.aborted)return;let L=T.tokens??[];if(!L.length){D.replaceChildren(S(N("emptyTokens")));return}D.replaceChildren(...L.map(h=>{let q=h.status==="active"?"statusActive":h.status==="revoked"?"statusRevoked":"statusExpired",M=h.status==="active"?"ok":h.status==="revoked"?"bad":"amber",oe=h.allowed_instances.length?h.allowed_instances.join(", "):N("allInstances"),ne=h.use_count>0?N("usageInfo",{n:h.use_count,ip:h.last_used_ip||"—",at:Gt(h.last_used_at_ms)}):N("neverUsed"),O=h.expires_at_ms?N("expiresAt",{at:Gt(h.expires_at_ms)}):N("expNever"),B=F(N("rotate"),async()=>{if(!await ke(N("confirmRotate",{label:h.label}),{signal:e.signal}))return;let pe=await k.request("access/tokens/"+encodeURIComponent(h.id)+"/rotate",{method:"POST",signal:e.signal});p(pe.token,pe.record),K(c("done")),await C(),r&&await f()}),j=h.revoked?F(N("restore"),async()=>{await k.request("access/tokens/"+encodeURIComponent(h.id),{method:"PATCH",body:{revoked:!1},signal:e.signal}),K(c("done")),await C(),r&&await f()}):F(N("revoke"),async()=>{await ke(N("confirmRevoke",{label:h.label}),{danger:!0,signal:e.signal})&&(await k.request("access/tokens/"+encodeURIComponent(h.id)+"/revoke",{method:"POST",signal:e.signal}),K(c("done")),await C(),r&&await f())},"danger"),Q=F(N("remove"),async()=>{await ke(N("confirmDelete",{label:h.label}),{danger:!0,signal:e.signal})&&(await k.request("access/tokens/"+encodeURIComponent(h.id),{method:"DELETE",signal:e.signal}),K(c("done")),await C(),r&&await f())},"text-btn");return s("div","record access-token-row",R(s("strong","",h.label),G(ut(h.role),Et(h.role)),G(N(q),M),E(h.token_prefix),E(oe)),S(`${ne} · ${O}`),R(B,j,Q))}))}X(C)}let o=s("div","stack audit-scroll"),l=ce([["",N("allRoles")],...Cr.map(u=>[u,ut(u)])],""),d=ce([["",N("allInstances")],...e.instances.map(u=>[u.id,u.name])],""),m=se("","search");m.placeholder=N("filterQuery");async function f(){if(!r)return;let u=await k.request("access/audit",{query:{limit:150,role:l.value||void 0,instance:d.value||void 0,action:m.value.trim()||void 0},signal:e.signal});if(e.signal.aborted)return;let v=u.entries??[];if(!v.length){o.replaceChildren(S(N("auditEmpty")));return}o.replaceChildren(...v.map(y=>{let P=y.status>=500?"bad":y.status===403?"amber":y.status>=400?"bad":"ok";return s("div","audit-row",R(E(Gt(y.ts_ms)),G(String(y.status),P),G(ut(y.role),Et(y.role)),s("strong","",y.actor_label),E(y.ip),E(`${y.method} ${y.action}`),y.instance_id&&G(y.instance_id)),S(y.path+(y.detail?` — ${y.detail}`:"")))}))}r&&(l.onchange=()=>X(f),d.onchange=()=>X(f),m.onkeydown=u=>{u.key==="Enter"&&X(f)},a.append(J("",s("div","row panel-head",s("h3","",N("auditTitle")),H("refresh",f,"text-btn")),s("div","form-grid-3",s("label","field",s("span","",N("filterRole")),l),s("label","field",s("span","",N("filterInst")),d),s("label","field",s("span","",N("filterQuery")),m)),o)),X(f))}function mt(e){let t=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(t)&&!/^[a-z]:/i.test(t))return t;let r=t.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(r.startsWith("//")?"/":"")+r.replace(/\/{2,}/g,"/")}var un=[2],mn=[2,1,4,8],fn=[2,1,4,8,6,10,5,9];function Ot(e){return e===8?fn:e===4?mn:un}function Tr(e,t,r,a){return e+a*t+r}function $t(e,t,r,a){return{x:e%t*r,y:Math.floor(e/t)*a,width:r,height:a}}function Ar(e,t,r){let a=Array.from({length:e},(i,n)=>n);return r&&a.push(...a.slice(1,-1).reverse()),a.map(i=>({frame:i,ms:(t[i]>0?t[i]:1)*100}))}function Kt(e,t,r,a,i,n){if(a<0||a>=t||i<0||i>=r)return 0;let p=i*t+a,o=e.slice(p*4,p*4+4);if(o.every((f,u)=>f===n[u]))return 0;let l=[p];e.set(n,p*4);let d=0;function m(f){o.every((u,v)=>u===e[f*4+v])&&(e.set(n,f*4),l.push(f))}for(;l.length;){let f=l.pop();d++,f%t&&m(f-1),f%t<t-1&&m(f+1),f>=t&&m(f-t),f<t*(r-1)&&m(f+t)}return d}function Mr(e,t,r,a){let i=[],n=Math.abs(r-e),p=-Math.abs(a-t),o=Math.sign(r-e),l=Math.sign(a-t),d=n+p;for(;;){if(i.push([e,t]),e===r&&t===a)return i;let m=d*2;m>=p&&(d+=p,e+=o),m<=n&&(d+=n,t+=l)}}var Lt=class{past=[];future=[];get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(t){this.past.push(t),this.past.length>30&&this.past.shift(),this.future=[]}undo(t){if(this.past.length)return this.future.push(t),this.past.pop()}redo(t){if(this.future.length)return this.past.push(t),this.future.pop()}};function Pr(e,t,r,a){let i=(n,p)=>Math.max(0,Math.min(p-1,Math.floor(n*p)));return{x:1+i(e,r),y:a-i(t,a)}}function Dr(e,t,r,a){return{left:100*(e-.5)/r,top:100*(a-t+.5)/a}}function Jt(e,t,r){let{x:a,y:i,width:n,height:p}=$t(r,e.cols,e.width,e.height),o=new Uint8ClampedArray(n*p*4);for(let l=0;l<p;l++){let d=((i+l)*t.width+a)*4;o.set(t.data.subarray(d,d+n*4),l*n*4)}return{data:o,width:n,height:p}}function It(e,t,r,a){let{x:i,y:n,width:p,height:o}=$t(r,e.cols,e.width,e.height);for(let l=0;l<o;l++)t.data.set(a.data.subarray(l*p*4,(l+1)*p*4),((n+l)*t.width+i)*4)}function Er(e,t,r,a){let i=0,n=r.map(m=>{let f=i;return i+=m.dirs*m.frames,{...m,first_slot:f}}),p=Math.min(Math.max(1,e.cols),i),o=Math.ceil(i/p),l={...e,states:n,cols:p,rows:o,sheet_width:p*e.width,sheet_height:o*e.height},d={width:l.sheet_width,height:l.sheet_height,data:new Uint8ClampedArray(l.sheet_width*l.sheet_height*4)};return l.states.forEach((m,f)=>{let u=e.states[f];if(u)for(let v=0;v<m.frames;v++)for(let y=0;y<Math.min(u.dirs,m.dirs);y++){let P=v+ +(a?.state===f&&v>=a.frame);P<u.frames&&It(l,d,m.first_slot+v*m.dirs+y,Jt(e,t,u.first_slot+P*u.dirs+y))}}),{sheet:l,pixels:d}}function ft(e,t){let r=s("canvas");return r.width=e,r.height=t,r.getContext("2d").imageSmoothingEnabled=!1,r}function Fe(e,t){let r=e.getContext("2d"),a=r.createImageData(t.width,t.height);a.data.set(t.data),r.putImageData(a,0,0)}function hn(e){let t=r=>parseInt(e.slice(r,r+2),16);return[t(1),t(3),t(5),255]}function Lr(e,t,r=3){return"#"+Array.from(e.subarray(t,t+r),a=>a.toString(16).padStart(2,"0")).join("")}var Or=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],Qt=new Map;function Ir(e,t){let r=se("icons/new.dmi"),a=se("idle"),i=be(32,1,512),n=be(32,1,512),p=ce(["1","4","8"]),o=be(1,1,128);r.required=i.required=n.required=o.required=!0,r.pattern=".+\\.[dD][mM][iI]";let l=st("newDmi",xt("create",[Z("path",r),Z("stateName",a),xe(Z("width",i),Z("height",n),Z("dirs",p),Z("frames",o))],async()=>{if(i.valueAsNumber*n.valueAsNumber*Number(p.value)*o.valueAsNumber>16777216)throw Error(c("invalid"));let d=mt(r.value);if((await k.request("atelier/dmi/tree",{query:{q:d,limit:500},wrap:"files",signal:t})).some(f=>mt(f.path).toLowerCase()===d.toLowerCase()))throw Error(c("duplicate"));await k.request("atelier/dmi/create",{method:"POST",signal:t,body:{path:d,width:i.valueAsNumber,height:n.valueAsNumber,initial_state:a.value,dirs:Number(p.value),frames:o.valueAsNumber}}),l.close(),await e(d)}))}async function gn(e,t){let r=await k.request("atelier/dmi/meta",{query:{path:e},signal:t,wrap:"meta"}),a=new Image;a.src=k.demo?gr(e):nr(e,k.token),await a.decode(),t.throwIfAborted();let i=ft(a.naturalWidth,a.naturalHeight),n=i.getContext("2d");return n.drawImage(a,0,0),{sheet:r,pixels:n.getImageData(0,0,i.width,i.height),history:new Lt,state:0,frame:0,dir:0,dirty:!1}}async function Nr(e,t,r,a){let i=(k.demo?"demo:":"live:")+r,n=Qt.get(i)??await gn(r,a);a.throwIfAborted();let{width:p,height:o}=n.sheet,l=()=>n.sheet.states[n.state],d=(g=n.frame)=>Tr(l().first_slot,l().dirs,n.dir,g),m=(g=n.frame)=>Jt(n.sheet,n.pixels,d(g)),f=()=>{n.dirty=!0,Qt.set(i,n),u.textContent=r+" *"},u=E(r),v=R(),y=R(),P=re(),A=s("div","frames"),w=ft(p,o),D=s("div","pixel-layers"),x=s("div","pixel-board"),C=ft(p,o),T=ft(p,o),L=s("div","pixel-grid"),h=E("—"),q=re(),M=re(),oe=new Map,ne=se(Or[0],"color"),O=be(8,1,24);O.type="range",O.setAttribute("aria-label",c("zoom"));let B=E("8×"),j=()=>l(),Q="pencil",pe=!1,ee=!1,ue=!0,U=!0,le=0,ye=0,ve=0,he;w.tabIndex=0,w.setAttribute("aria-label",c("editor")),C.setAttribute("aria-label",c("animation"));function ze(g=!1){return{state:n.state,dir:n.dir,frame:n.frame,cell:g?{...n.pixels,width:n.pixels.width,height:n.pixels.height,data:n.pixels.data.slice()}:m(),sheet:g?structuredClone(n.sheet):void 0}}function Be(g=!1){n.history.push(ze(g)),f()}function Ge(g){let _=g?n.history.redoTarget:n.history.undoTarget;if(!_)return;_.sheet||(n.state=_.state,n.frame=_.frame,n.dir=_.dir);let V=ze(!!_.sheet),de=g?n.history.redo(V):n.history.undo(V);n.state=de.state,n.frame=de.frame,n.dir=de.dir,de.sheet?(n.sheet=de.sheet,n.pixels=de.cell):It(n.sheet,n.pixels,d(),de.cell),f(),Ae()}function Ee(g){Q=g;for(let[_,V]of oe)V.classList.toggle("selected",_===Q),V.setAttribute("aria-pressed",String(_===Q))}for(let g of["pencil","eraser","fill","dropper"]){let _=H(g,()=>Ee(g));y.append(_),oe.set(g,_)}let bt=Ce("mirror",!1,g=>{pe=g});Ee(Q),y.append(bt,H("undo",()=>Ge(!1)),H("redo",()=>Ge(!0)));function $e(){let g=Number(O.value);D.style.width=p*g+"px",D.style.height=o*g+"px",L.style.backgroundSize=g+"px "+g+"px",L.hidden=!ue||g<3,B.textContent=g+"×"}O.oninput=$e;let qe=255;ne.oninput=()=>{qe=255},D.append(T,w,L),x.append(D);function He(g=!1){if(Fe(w,m()),T.hidden=!ee||j().frames<2,T.hidden||Fe(T,m((n.frame+j().frames-1)%j().frames)),g){let _=A.children[n.frame]?.querySelector("canvas");_&&Fe(_,m())}else for(let[_,V]of Array.from(A.querySelectorAll("canvas")).entries())Fe(V,m(_));U||Fe(C,m())}function Te(){if(clearTimeout(ye),a.aborted)return;if(!U){Fe(C,m());return}let g=Ar(j().frames,j().delays,j().rewind),_=g[le%g.length];Fe(C,m(_.frame)),ye=window.setTimeout(()=>{if(le=(le+1)%g.length,!le&&++ve>=j().loop_count&&j().loop_count>0){U=!1,yt.textContent=c("play");return}Te()},_.ms)}let yt=H("stopPlay",()=>{U=!U,ve=0,yt.textContent=c(U?"stopPlay":"play"),Te()});a.addEventListener("abort",()=>clearTimeout(ye),{once:!0});function Le(g,_){Be(!0),Object.assign(n,Er(n.sheet,n.pixels,g,_)),n.dir=Math.min(n.dir,j().dirs-1),n.frame=Math.min(n.frame,j().frames-1),Ae()}function tt(){let g=se(),_=ce(["1","4","8"]),V=st("newState",xt("add",[Z("stateName",g),Z("dirs",_)],()=>{if(n.sheet.states.some(de=>de.name===g.value))throw Error(c("duplicate"));Le([...n.sheet.states,Pt(g.value,Number(_.value))]),n.state=n.sheet.states.length-1,n.dir=n.frame=0,Ae(),V.close()}))}function Ae(){v.replaceChildren(...n.sheet.states.map((te,me)=>{let fe=(te.name||c("blankState"))+" · "+te.dirs+"×"+te.frames,Se=F(fe,()=>{n.state=me,n.frame=n.dir=0,Ae()},me===n.state?"selected":"");return Se.title=fe,Se}),H("newState",tt));let g=ce(["1","4","8"],String(j().dirs)),_=be(j().delays[n.frame]??1,.01);_.step="any",g.onchange=()=>{let te=structuredClone(n.sheet.states);te[n.state].dirs=Number(g.value),Le(te)},_.onchange=()=>{!_.value||!_.reportValidity()||(Be(!0),j().delays[n.frame]=_.valueAsNumber,Te())};let V={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};P.replaceChildren(Z("dirs",g),R(...Ot(j().dirs).map((te,me)=>F(V[te]+" "+te,()=>{n.dir=me,Ae()},me===n.dir?"selected":"")))),A.replaceChildren(...Array.from({length:j().frames},(te,me)=>{let fe=F("",()=>{n.frame=me,Ae()},me===n.frame?"selected":""),Se=ft(p,o);return fe.title=c("frame",{n:me+1}),fe.setAttribute("aria-label",fe.title),fe.append(Se,E(me+1)),fe}));let de=H("delFrame",()=>{let te=structuredClone(n.sheet.states),me=te[n.state];me.frames--,me.delays.splice(n.frame,1),Le(te,{state:n.state,frame:n.frame})});de.disabled=j().frames===1,M.replaceChildren(Z("delay",_),Ce("rewind",j().rewind,te=>{Be(!0),j().rewind=te,le=0,Te()}),R(H("addFrame",()=>{let te=structuredClone(n.sheet.states);te[n.state].frames++,te[n.state].delays.push(1),Le(te)}),de)),le=n.frame,ve=0,He(),Te(),$e()}function rt(g){let _=w.getBoundingClientRect();return{x:Math.min(p-1,Math.max(0,Math.floor((g.clientX-_.left)*p/_.width))),y:Math.min(o-1,Math.max(0,Math.floor((g.clientY-_.top)*o/_.height)))}}function Oe(g,_,V){h.textContent="("+_+", "+V+")  "+Lr(g.data,(V*p+_)*4,4).toUpperCase()}function Ke(g,_){if(!he)return;let{cell:V}=he,[de,te,me]=hn(ne.value),fe=Q==="eraser"?[0,0,0,0]:[de,te,me,qe];if(Q==="fill")Kt(V.data,p,o,g,_,fe),pe&&Kt(V.data,p,o,p-1-g,_,fe);else for(let[Se,b]of Mr(he.x,he.y,g,_))V.data.set(fe,(b*p+Se)*4),pe&&V.data.set(fe,(b*p+p-1-Se)*4);he.x=g,he.y=_,It(n.sheet,n.pixels,d(),V),He(!0),Oe(V,g,_)}w.onpointerdown=g=>{if(g.button!==0||he)return;let{x:_,y:V}=rt(g),de=m();if(w.focus(),Oe(de,_,V),Q==="dropper"){ne.value=Lr(de.data,(V*p+_)*4),qe=de.data[(V*p+_)*4+3];return}Be(),w.setPointerCapture(g.pointerId),he={id:g.pointerId,x:_,y:V,cell:de},Ke(_,V)},w.onpointermove=g=>{let{x:_,y:V}=rt(g);he?.id===g.pointerId&&Q!=="fill"?Ke(_,V):Oe(he?.cell??m(),_,V)},w.onlostpointercapture=()=>{he=void 0},w.onpointerup=g=>{w.hasPointerCapture(g.pointerId)&&w.releasePointerCapture(g.pointerId)},window.addEventListener("keydown",g=>{if(document.querySelector("dialog[open]")||g.target instanceof Element&&g.target.closest("input,textarea,select,[contenteditable]"))return;let _=g.key.toLowerCase();if(g.ctrlKey||g.metaKey){(_==="z"||_==="y")&&(g.preventDefault(),Ge(_==="y"||g.shiftKey));return}let V={b:"pencil",e:"eraser",g:"fill",i:"dropper"};V[_]&&Ee(V[_]),_==="m"&&bt.querySelector("input").click()},{signal:a}),q.append(C,yt,A,M);let Je=e.instances.filter(g=>g.runtime.state==="running"),Ue=ce(Je.map(g=>[g.id,g.name]));async function vt(g){let _=ft(n.pixels.width,n.pixels.height);Fe(_,n.pixels);let V={path:r,width:p,height:o,states:n.sheet.states,png_base64:_.toDataURL("image/png").split(",")[1],...g&&{live_push_target:Ue.value}},de=n.history.undoTarget,te=Ue.value,me=Ue.selectedOptions[0]?.text,fe=await k.request("atelier/dmi/save",{method:"POST",body:V,signal:a,wrap:"result"});if(n.history.undoTarget===de&&(Qt.delete(i),n.dirty=!1,u.textContent=r),K(c("saved")+" · "+r),g)try{fe.live_push||await k.request("dev/hot-reload",{method:"POST",body:{instance_id:te,paths:[r]},signal:a}),K(c("pushSent",{name:me}))}catch(Se){throw Error(c("partialPush",{error:String(Se)}))}}let nt=H("push",()=>vt(!0));nt.disabled=!Je.length;let Qe=R(...Or.map(g=>{let _=F("",()=>{ne.value=g,qe=255},"swatch");return _.style.backgroundColor=g,_.title=c("color")+" "+g,_.setAttribute("aria-label",_.title),_})),at=J("states",v);e.root.querySelector(".rail")?.append(at),a.addEventListener("abort",()=>at.remove(),{once:!0}),t.append(u,s("div","pixel-layout",J("editor",y,x,R(Z("zoom",O),B,Ce("grid",!0,g=>{ue=g,$e()}),Ce("onion",!1,g=>{ee=g,He()})),R(Z("color",ne),Qe),h),J("animation",P,q)),R(H("saveDmi",()=>vt(!1),"primary"),Z("selectInstance",Ue),nt)),n.dirty&&(u.textContent+=" *"),Ae()}var jr=(e,t)=>Math.max(1,Math.min(t,e));function zr(e,t,r,a,i,n){let p=Math.min(i,35),o=Math.min(n,23);return{path:e,z:a,width:p,height:o,x:jr(t-Math.floor(p/2),i-p+1),y:jr(r-Math.floor(o/2),n-o+1)}}async function Br(e,t,r,a){let i=await k.request("atelier/gags/config",{query:{path:r},wrap:"config",signal:a}),n=ce(i.states.map(x=>[x,x||c("blankState")])),p=ce(Ot(8).map(x=>String(x))),o=ce(["4","8","12"].map(x=>[x,x+"×"]),"8"),l=se(i.inferred_icon_path??""),d=be(0),m=s("img","pixel-image"),f=re(),u=S("");m.alt=c("preview");let v=s("div","gags-stage",m),y=32,P=0;function A(){m.style.width=y*Number(o.value)+"px"}let w=Array.from({length:i.color_slots},(x,C)=>se(["#d19345","#f5d6a0","#65e6d3","#7099ba"][C%4],"color"));async function D(){let x=++P,C=await k.request("atelier/gags/render",{method:"POST",signal:a,wrap:"result",body:{config_path:r,icon_state:n.value,dir:Number(p.value),frame:d.valueAsNumber||0,icon_path:l.value||void 0,colors:w.map(T=>T.value)}});x!==P||a.aborted||(y=C.width,m.src="data:image/png;base64,"+C.png_base64,A(),u.textContent=C.missing_icon??"",f.replaceChildren(...C.layers.map(T=>R(G(c(T.found?"detected":"missing"),T.found?"ok":"bad"),E(T.layer_type),E(T.icon_state),E(T.blend_mode),E(T.applied_color)))))}for(let x of[n,p,l,d,...w])x.onchange=()=>X(D);o.onchange=A,t.append(E(r),s("div","inspector-grid",J("palette",Z("path",l),xe(Z("states",n),Z("dirs",p),Z("frames",d),Z("zoom",o)),R(...w.map((x,C)=>Z(c("color")+" "+(i.color_ids[C]??C+1),x))),H("random",async()=>{for(let x of w)x.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await D()})),J("preview",v,u)),J("layers",f)),await D()}async function qr(e,t,r,a,i){let n=ce(["1"]),p=ce(["1","2","4","8"].map(O=>[O,O+"×"])),o=re(),l=E(""),d=re(S(c("tileHint"))),m=s("div","hit-list"),f=se("","search"),u=s("img","map-image"),v=s("div","map-pins"),y=s("div","map-sheet",u,v),P=s("div","map-viewport",y);u.draggable=!1,u.alt=c("dmm"),P.tabIndex=0;let A,w,D=[],x=0,C=0;function T(O,B,j,Q){let pe=Dr(O,B,A.width,A.height),ee=F("",()=>h(O,B),"pin"+(Q?" focus":""));return ee.style.left=pe.left+"%",ee.style.top=pe.top+"%",ee.title=j,ee.setAttribute("aria-label",j),ee}function L(){if(!A)return;let O=Number(n.value);v.replaceChildren(...D.filter(B=>B.z===O).map(B=>T(B.x,B.y,B.path+" ("+[B.x,B.y,B.z].join(",")+")",!1))),w?.z===O&&v.append(T(w.x,w.y,c("tile")+" "+[w.x,w.y,O].join(","),!0))}async function h(O,B,j=Number(n.value)){let Q=++C;if(j!==Number(n.value)&&(n.value=String(j),await q(j)),Q!==C||a.aborted)return;w={x:O,y:B,z:j},L();let pe=await k.request("atelier/dmm/tile",{query:{path:r,x:O,y:B,z:j},signal:a,wrap:"tile"});Q!==C||a.aborted||d.replaceChildren(E("("+[O,B,j].join(", ")+") · "+(pe.key??"—")),...pe.prefabs.map(ee=>s("div","record",R(G(c(ee.kind)),E(ee.path)),...(ee.vars??[]).map(ue=>E(ue.key+" = "+ue.value)))))}async function q(O){let B=++x,j=await k.request("atelier/dmm/summary",{query:{path:r,z:O},wrap:"summary",signal:a});B!==x||a.aborted||(A=j,n.replaceChildren(...A.z_levels.map(Q=>new Option(String(Q),String(Q)))),n.value=String(A.z_level),u.src="data:image/png;base64,"+A.minimap_png_base64,l.textContent=A.width+" × "+A.height+" · Z "+A.z_level,o.replaceChildren(...A.legend.map(Q=>{let pe=s("i","legend-color");return pe.style.backgroundColor=Q.color,R(pe,E(Q.label),G(String(Q.count)))})),L())}n.onchange=()=>{C++,w=void 0,d.replaceChildren(S(c("tileHint"))),X(()=>q(Number(n.value)))},p.onchange=()=>{y.style.width=Number(p.value)*100+"%"};let M;y.onpointerdown=O=>{O.button!==0||O.target.closest("button")||!A||(y.setPointerCapture(O.pointerId),M={x:O.clientX,y:O.clientY,left:P.scrollLeft,top:P.scrollTop,moved:!1})},y.onpointermove=O=>{if(!M)return;let B=O.clientX-M.x,j=O.clientY-M.y;Math.hypot(B,j)>4&&(M.moved=!0),M.moved&&(P.scrollLeft=M.left-B,P.scrollTop=M.top-j)},y.onpointerup=O=>{if(!M)return;let B=M.moved;if(M=void 0,!B){let j=y.getBoundingClientRect(),Q=Pr((O.clientX-j.left)/j.width,(O.clientY-j.top)/j.height,A.width,A.height);X(()=>h(Q.x,Q.y))}},y.onpointercancel=()=>{M=void 0},P.onkeydown=O=>{if(!A||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(O.key))return;O.preventDefault();let B=(w?.x??1)+ +(O.key==="ArrowRight")-+(O.key==="ArrowLeft"),j=(w?.y??1)+ +(O.key==="ArrowUp")-+(O.key==="ArrowDown");X(()=>h(Math.max(1,Math.min(A.width,B)),Math.max(1,Math.min(A.height,j))))};let oe=S(""),ne=xt("search",[Z("mapSearch",f)],async()=>{if(!f.value.trim()){D=[],m.replaceChildren(),oe.textContent="",L();return}let O=await k.request("atelier/dmm/search",{query:{path:r,q:f.value,limit:200},signal:a,wrap:"result"});D=O.matches,oe.textContent=c("hits",{n:O.total_matches})+(O.truncated?" · "+D.length:""),L(),m.replaceChildren(...D.map(B=>F("("+[B.x,B.y,B.z].join(", ")+") "+B.path,async()=>{await h(B.x,B.y,B.z),v.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});t.append(E(r),J("dmm",R(Z("level",n),Z("zoom",p),l,!k.demo&&H("editRegion",()=>{A&&i(zr(r,w?.x??Math.ceil(A.width/2),w?.y??Math.ceil(A.height/2),A.z_level,A.width,A.height))},"primary")),P),xe(J("tile",d),J("legend",o)),J("mapSearch",ne,oe,m)),await q(1)}var Yt;async function Hr(e,t,r){Yt??=new Promise((i,n)=>{let p=document.createElement("script");p.services=it.services;let o="?v=73cc5c2590";p.src=it.services.withBridgeToken(`./world.js${o}`),p.onload=p.onerror=()=>{p.remove(),p.mount?i(p.mount):(Yt=void 0,n(Error(c("error"))))},document.head.append(p)});let a=S(c("loading"));e.replaceChildren(a);try{let i=await Yt;t.aborted||i(e,t,r)}finally{a.remove()}}var Nt="world",Ur={};function Wr(e){e.initialTool&&(Nt=e.initialTool);let t=s("div",e.embedded?"embed-subtabs":""),r=s("div","atelier-layout"),a=e.embedded?null:s("h1","",c("atelier")),i=s("div","atelier-top row",a,t);e.root.append(i,r);let n=kt(e.signal);window.addEventListener("dmrun-studio-lang-changed",()=>{a&&(a.textContent=c("atelier")),t.replaceChildren(Bt(["world","dmm","dmi","gags"],Nt,p))},{signal:e.signal});function p(o,l){n.abort(),n=kt(e.signal),Nt=o;let d=n.signal;if(t.replaceChildren(Bt(["world","dmm","dmi","gags"],o,p)),r.className=o==="world"?"world-root":"atelier-layout",o==="world"){X(()=>Hr(r,d,l));return}let m=s("aside","rail stack"),f=s("div","atelier-editor stack"),u=re(),v=se("","search");r.replaceChildren(m,f),m.append(s("h3","",c("paths")),Z("search",v),u);let y=kt(n.signal),P=0,A="",w=0;function D(C){y.abort(),y=kt(n.signal),f.replaceChildren(),A=Ur[o]=C;for(let T of u.querySelectorAll("button"))T.classList.toggle("current",T.dataset.path===C);X(()=>o==="dmm"?qr(e,f,C,y.signal,T=>p("world",T)):(o==="dmi"?Nr:Br)(e,f,C,y.signal))}async function x(){let C=++P,T=o==="dmi"?"dmi/tree":o+"/list",L=await k.request("atelier/"+T,{query:{q:mt(v.value),limit:500},wrap:o==="gags"?"configs":"files",signal:d});if(!(C!==P||d.aborted)){for(let h of L)h.path=mt(h.path);if(u.replaceChildren(...L.map(h=>{let q=H(h.name,()=>D(h.path),"file-choice");return q.title=h.path,q.dataset.path=h.path,q.classList.toggle("current",h.path===A),q})),!L.length){u.append(S(c("noAssets")));return}A||D(L.find(h=>h.path===Ur[o])?.path??L[0].path)}}o==="dmi"&&m.append(H("newDmi",()=>Ir(async C=>{v.value="",await x(),D(C)},n.signal))),v.oninput=()=>{clearTimeout(w),P++,w=window.setTimeout(()=>X(x),150)},n.signal.addEventListener("abort",()=>clearTimeout(w),{once:!0}),X(x)}p(Nt)}function Vr(e){return e.status==="partial"?[".dmrec.partial","amber"]:e.status==="recovered"?[".recovered.dmrec","ok"]:[e.kind==="visual"?".dmrec":".dmreplay",""]}function Fr(e=""){let t=new Map;for(let r of e.split(`
`)){let a=r.trimEnd(),i=a.lastIndexOf(" ");if(i<1)continue;let n=a.slice(0,i).split(";"),p=n.at(-1).trim();if(!p||p==="(vm_overhead)"||n[0]==="tick"&&n.length<=2)continue;let o=Number(a.slice(i+1));o>0&&Number.isFinite(o)&&t.set(p,(t.get(p)??0)+o)}return[...t].sort((r,a)=>a[1]-r[1]).slice(0,8)}function Gr(e){let t=e?.next_round_standby??e?.warm_standby??e?.warmStandby??e?.prewarm_next_round??e?.next_round??e?.warm_standby_state,r=typeof t=="object"&&t?t.state??t.status??t.ready:t;return typeof r=="number"?["idle","warming","snapshotReady","liveReady","waitingVote"][r]??"missing":r==="waiting_vote"?"waitingVote":r==="snapshot"?"snapshotReady":r==="ready"?"liveReady":r===!0?"ready":r===!1?"idle":r||"missing"}function ge(e){if(e==null)return"—";if(e<1024)return e+" B";let t=e<1048576?1:e<1073741824?2:3;return(e/1024**t).toFixed(1)+[""," KiB"," MiB"," GiB"][t]}function jt(e){let t=Math.floor((e.duration_ms??0)/1e3),r=e.duration_ms==null?"":Math.floor(t/60)+":"+String(t%60).padStart(2,"0");return[e.map_name||e.header?.map_name||e.world_name||e.header?.world_name,r,ge(e.size_bytes??e.byte_len)].filter(Boolean).join(" · ")}function $r(e,t){let r=encodeURIComponent(t.id??t.round_id??t.filename??""),a=new URL(e);a.pathname.endsWith("/")||(a.pathname+="/");let i=a.href,n=a.origin;function p(o,l){if(o)try{let d=o.startsWith("/")&&!o.startsWith("//")&&a.pathname!=="/"&&!o.startsWith(a.pathname)?o.slice(1):o,m=new URL(d,i);if(m.origin===n&&!m.username&&!m.password&&/^https?:$/.test(m.protocol))return m.href}catch{}return new URL(l,i).href}return{download:p(t.download_url||(t.path?.startsWith("/api/replays/")?t.path:void 0),"api/replays/"+r+"/file"),watch:p(t.watch_url,"?replay="+r)}}function Zt(e){let t=0,r=s("div","phase-bar"),a=R();return Object.entries(e??{}).forEach(([i,n],p)=>{let o=typeof n=="number"?n:n.total_ms,l=s("i","phase-"+p),d=i+" "+o+" ms";t+=o,l.style.flex=String(o),l.title=d,r.append(l),a.append(s("span","phase-label phase-"+p,d))}),{total:t,bar:r,labels:a}}function Xe(e){return e instanceof Pe&&e.status===404?c("unsupportedRound"):e instanceof Error?e.message:c("error")}var ht=e=>+e.toFixed(3);function bn(e){let{ticks:t,heap_summary:r}=e,a=re(),i=re();if(t?.length){let l=function(){let d=t[o.valueAsNumber],{bar:m,labels:f}=Zt({VM:ht(d.vm_ms),GC:ht(d.gc_ms),View:ht(d.view_ms),Input:ht(d.input_ms)}),u=c("roundTick",{n:d.tick});o.setAttribute("aria-valuetext",u),i.replaceChildren(R(G(u),f),m)};var p=l;let o=se("","range");o.setAttribute("aria-label",c("tickHistory")),o.min="0",o.max=String(t.length-1),o.value=o.max,o.oninput=l,l(),a.append(i),t.length>1&&a.append(s("label","tick-history",S(c("tickHistory")),o))}else a.append(S(c("missing")));let n=Fr(e.stacks_folded);return re(a,s("h4","",c("hotProcedures")+" · stacks.folded"),n.length?s("div","hot-procs",...n.map(([o,l])=>R(E(o),S(l/1e3+" ms")))):S(c("emptyStacks")),s("h4","",c("heapSummary")),r?R(G(c("objectsCount",{n:r.total_objs})),G(c("listsCount",{n:r.live_lists})),S(c("gcQueue",{pending:r.gc_pending,active:r.gc_collecting}))):S(c("missing")),r?.top_types?.length?R(...r.top_types.slice(0,5).map(([o,l])=>E(o+" × "+l))):null)}function zt(e,t){let r=e+"/incidents",a=s("div","replay-list",S(c("loading"))),i=re();i.setAttribute("aria-live","polite");let n=0,p=0,o="",l="";function d(u){let v=new Date(u.captured_unix_ms).toLocaleString(),y=F("",async()=>{let A=++n;if(a.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),l===u.id){l="",i.replaceChildren();return}l=u.id,y.setAttribute("aria-expanded","true"),i.replaceChildren(S(c("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(u.id))throw Error(c("invalid"));let w=await k.request(r+"/"+u.id,{signal:t,wrap:"incident"});A===n&&i.replaceChildren(bn(w))}catch(w){!t.aborted&&A===n&&i.replaceChildren(S(w instanceof Pe&&w.status===404?c("incidentGone"):Xe(w)))}},"incident");y.setAttribute("aria-expanded",String(l===u.id));let P=G(ht(u.spike_ms)+" / "+ht(u.budget_ms)+" ms",u.spike_ms>u.budget_ms?"amber":"");return P.title=c("spikeBudget"),y.append(E(v),E(c("roundTick",{n:u.tick})),P,s("span","",u.trigger_reason),S(c("clientsCount",{n:u.client_count}))),y}async function m(){let u=++p;try{let v=await k.request(r,{signal:t,wrap:"incidents"});if(u!==p)return;if(!Array.isArray(v))throw Error(c("missing"));f.hidden=!1;let y=v.map(P=>P.id).join(",")||"empty";if(o===y)return;l&&!v.some(P=>P.id===l)&&(++n,l="",i.replaceChildren()),v.sort((P,A)=>A.captured_unix_ms-P.captured_unix_ms),a.replaceChildren(...v.map(d)),v.length||a.append(S(c("none"))),o=y}catch(v){if(u!==p||t.aborted)return;o="",f.hidden=v instanceof Pe&&v.status===404,a.replaceChildren(S(Xe(v)))}}let f=H("captureBlackbox",async()=>{try{await k.request(r+"/capture",{signal:t,method:"POST"}),K(c("roundQueued")),await new Promise(u=>setTimeout(u,500)),t.aborted||await m()}catch(u){t.aborted||K(u instanceof Pe&&u.status===503?c("captureUnavailable"):Xe(u),!0)}},"primary");return X(m),lt(t,15e3,async()=>{f.hidden||await m()}),J("",s("div","row panel-head",s("h3","",c("blackbox")),R(f,H("refresh",m,"text-btn"))),a,i)}function Kr(e){let{total:t,bar:r,labels:a}=Zt(e.phases_ms),i=typeof e.ticks=="object"?e.ticks.count:e.ticks,n=re(E((i??0)+" ticks · "+t.toFixed(2)+" ms"),r,a);for(let[p,o]of[["top_procs",e.top_procs],["top_natives",e.top_natives]])if(o?.length){n.append(s("h4","mono",c(p)));for(let l of[...o].sort((d,m)=>m.share_pct-d.share_pct)){let d=s("i");d.style.width=Math.max(0,Math.min(100,l.share_pct))+"%",n.append(s("div","flame",d,R(E(l.name),S(c("calls",{n:l.calls})+" · "+(l.self_ms??l.total_ms)+" ms · "+l.share_pct+"%"))))}}return n}async function yn(e,t){let r=await k.request("dev/toolchain",{signal:t,wrap:"toolchain"});e.replaceChildren();for(let[a,i]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"]]){let n=r[i]??r[a],p=Array.isArray(n)?n.length>0:n?.available,o=G(`${a} · ${c(p?"detected":"missing")}`,p?"ok":"");o.title=Array.isArray(n)?n.join(`
`):n?.path??n?.version??"",e.append(o)}}function vn(e,t,r){let a=s("div","replay-list"),i=re();i.setAttribute("role","status");let n=H("recoverPartial",async()=>{i.replaceChildren(S(c("loading")));try{let f=await k.request(t+"/replay/recover",{method:"POST",signal:e}),{recovered:u,skipped:v,errors:y}=f;i.replaceChildren(G(c("recoveryResult",{n:u.length,skip:v,errors:y.length}),y.length||v?"amber":"ok"),...u.map(P=>R(E(P.name),P.incomplete&&S(c("lostTail",{size:ge(P.discarded_tail_bytes)})))),...y.map(P=>s("span","bad mono",P.name+" · "+P.error))),await d()}catch(f){e.aborted||i.replaceChildren(s("span","bad",Xe(f)))}},"primary"),p=r?R(n,S(c("recoverTarget",{name:r}))):S(c("recoverOffline"));p.hidden=!0;function o(f){let u=f.kind==="visual",v=[u?jt(f):ge(f.size_bytes)];f.markers_count!=null&&v.push(c(f.markers_count===1?"oneMarker":"markers",{n:f.markers_count}));let[y,P]=Vr(f),A=R(G(y,P),E(f.path),S(v.join(" · "))),w=re();return w.setAttribute("role","status"),f.error&&w.append(S(f.error)),u||A.append(H("verifyReplay",async()=>{w.replaceChildren(G(c("verifyingReplay"),"amber"));try{let D=await k.request("dev/replays/verify",{method:"POST",body:{path:f.path},signal:e,allowFailure:!0}),x=D.timed_out?"verifyTimeout":D.passed?"verifyPass":"verifyFail";w.replaceChildren(R(G(c(x),D.passed?"ok":"bad"),E(D.elapsed_ms+" ms · "+c("exitCode",{n:D.exit_code}))));let C=[D.stdout,D.stderr].filter(Boolean).join(`
`);C&&w.append(s("pre","",C))}catch(D){e.aborted||w.replaceChildren(s("span","bad",String(D)))}})),s("div","detail",A,w)}let l=0;async function d(){let f=++l;p.hidden=!0,a.replaceChildren(S(c("loading")));try{let u=await k.request("dev/replays",{signal:e,wrap:"replays"});if(f!==l)return;p.hidden=!u.some(v=>v.status==="partial"),a.replaceChildren(...u.map(o)),u.length||a.append(S(c("none")))}catch(u){!e.aborted&&f===l&&a.replaceChildren(S(String(u)))}}X(d);let m=J("",s("div","row panel-head",s("h3","",c("replays")),H("refresh",d,"text-btn")),p,i,a);return m.classList.add("span-full"),m}function Jr(e){let{signal:t}=e,r=ce(e.instances.map(l=>[l.id,l.name]),e.selected);r.onchange=()=>e.navigate("developer",r.value);let a=e.instances.length>1?Z("selectInstance",r):e.instances.length===1?G(e.instances[0].name,"ok"):"";e.embedded?a&&e.root.append(R(a)):e.root.append(R(s("h1","",c("developer")),a));let i=s("div","dev-grid"),n="instances/"+encodeURIComponent(e.selected);if(e.root.append(i),!e.selected)i.append(J("newInstance",S(c("emptyFleet")),ar(e)));else{let l={instance:e.selected,instance_id:e.selected},d={instance_id:e.selected},m=re(),f=re(),u=G(c("waiting")),v=G(c("waiting")),y=!1;async function P(){let x=await k.request("dev/hot-reload",{signal:t,query:l,wrap:"status"});v.className="badge "+(x.enabled?"ok":""),v.textContent=c(x.enabled?"enabled":"disabled")+" · "+c("watch")+" "+c(x.watch?"enabled":"disabled");let C=s("div","stat-grid");for(let L of["watched_files","reload_count","failed_reload_count","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])C.append(s("div","stat",S(c(L)),E(x[L]??0)));let T=S(`rsc#${x.rsc_rev??0} · skin#${x.skin_rev??0} · client#${x.client_rev??0}`);m.replaceChildren(C,T);for(let[L,h]of[["changes",x.last_changed_files],["procs",x.recompiled_procs],["errors",x.errors]])h?.length&&m.append(s("div","detail",S(c(L)),s("pre",L==="errors"?"diagnostic":"",h.map(q=>typeof q=="string"?q:JSON.stringify(q)).join(`
`))))}async function A(){let x=await k.request("dev/profile/status",{signal:t,query:l,wrap:"status"});u.className="badge "+(x.active?"amber":"ok"),u.textContent=c(x.active?"sampling":"idle"),x.phases_ms&&!f.childElementCount&&f.append(Kr(x))}let w=x=>k.request("dev/profile/stop",{method:"POST",query:{format:x},body:d,signal:t,wrap:x==="json"?"summary":"trace"});i.append(J("",s("div","row panel-head",R(s("h3","",c("hot")),v),H("reload",async()=>{await k.request("dev/hot-reload",{method:"POST",body:d,signal:t}),await P(),K(c("reload")+" · "+c("done"))},"primary")),m),J("",s("div","row panel-head",R(s("h3","",c("profile")),u)),R(H("sample",async()=>{await k.request("dev/profile/start",{method:"POST",body:{...d,max_ticks:600,max_seconds:60},signal:t}),await A()},"primary"),H("analyze",async()=>{let x=await w("json");f.replaceChildren(Kr(x)),await A()}),H("trace",async()=>{let x=await w("chrome"),C=URL.createObjectURL(new Blob([JSON.stringify(x)],{type:"application/json"})),T=s("a");T.href=C,T.download="dmrun-trace.json",T.click(),setTimeout(()=>URL.revokeObjectURL(C),1e3),await A()})),f));async function D(){if(!y){y=!0;try{let x=await Promise.allSettled([P(),A()]);!t.aborted&&x[0].status==="rejected"&&m.replaceChildren(S(String(x[0].reason))),!t.aborted&&x[1].status==="rejected"&&(u.textContent=c("missing"))}finally{y=!1}}}X(D),lt(t,5e3,D)}let p=e.instances.find(l=>l.id===e.selected&&l.runtime.state==="running");if(p){let l=zt(n,t);l.classList.add("span-full"),i.append(l)}i.append(vn(t,n,p?.name));let o=s("div","toolchain-pills",S(c("loading")));e.root.append(s("div","toolchain-bar",R(s("strong","",c("tools")),o),H("vscode",()=>Ye(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),X(()=>yn(o,t))}var wn={playersTitle:["在线玩家实时列表","Live Online Players"],playersEmpty:["当前暂无在线玩家（或服务器尚未就绪）。","No players currently online (or server not ready)."],playersSearch:["搜索 ckey / 角色名 / 类型…","Search ckey / mob / type…"],playersCount:["{n} 人在线","{n} online"],inspectMob:["查看变量 (VV)","Inspect VV"],quickTitle:["快捷回合与世界管理","Quick Round & World Controls"],reboot:["优雅重启回合","Graceful Reboot"],rebootConfirm:["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。","Trigger graceful world reboot (/admin/reboot)? The current round will restart."],armUpgrade:["武装回合末热升级","Arm Round-End Upgrade"],armConfirm:["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。","Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],prewarmNext:["立即预热下一局","Prewarm Next Round"],captureIncident:["立即捕获性能事故包","Capture Incident"],snapshotName:["快照名称（可选）","Snapshot name (optional)"],snapshotSave:["保存世界快照","Save Snapshot"],snapshotRestore:["恢复世界快照","Restore Snapshot"],snapshotRestoreConfirm:["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。","Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],profilerTitle:["实时性能分析器 (Profiler)","Live Performance Profiler"],profTicks:["采样 Tick 数","Max ticks"],profSecs:["采样秒数","Max seconds"],profStart:["开始采样","Start Profiling"],profStop:["停止并查看热点","Stop & Inspect"],profChrome:["停止并导出 Chrome Trace","Stop & Export Chrome Trace"],profIdle:["未在采样","Idle"],profActive:["采样中…","Profiling…"],vvTitle:["实时变量检查器 (View Variables)","Live View Variables (VV)"],vvTileBtn:["查看格内对象","Inspect Tile"],vvObjBtn:["查看对象 ID","Inspect Object"],vvFilter:["筛选变量名 / 值…","Filter var name / value…"],vvSave:["修改","Set"],vvConfirm:["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？","Set var {key} on object #{id} to {val}?"],vvSaved:["已更新变量 {key}","Updated var {key}"],vvEmpty:["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。","Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],backupsTitle:["配置文件历史备份与回滚","Config Backup History & Restore"],backupsEmpty:["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。","No config backups yet (automatic backups are created on every config save)."],preview:["预览","Preview"],restore:["一键恢复","Restore"],restoreConfirm:["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。","Restore {target} from backup {name}? Current config will be backed up first."],restored:["已恢复 {path}","Restored {path}"],unavailable:["服务器未响应或接口未就绪：{msg}","Server unavailable or endpoint not ready: {msg}"]};function W(e,t){let r=wn[e];if(!r)return c(e,t);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?i.replace(/\{(\w+)\}/g,(n,p)=>String(t[p]??n)):i}function _n(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Qr(e){if(Array.isArray(e))return e;if(e&&typeof e=="object"){let t=e;if(Array.isArray(t.clients))return t.clients;if(Array.isArray(t.players))return t.players;if(t.data&&typeof t.data=="object")return Qr(t.data)}return[]}function Yr(e,t,r,a){let i=s("div","live-grid"),n=e.can("view_players"),p=e.can("operate_instance"),o=e.can("capture_incidents"),l=e.can("use_profiler"),d=e.can("inspect_vv"),m=e.can("edit_vv"),f=e.can("read_configs"),u=e.can("edit_configs"),v;if(p||o){let w=R();p&&w.append(F(W("armUpgrade"),async()=>{await ke(W("armConfirm"),{signal:a})&&(await k.request(r+"/arm-upgrade",{method:"POST",signal:a}),K(c("done")))},"primary"),F(W("prewarmNext"),async()=>{await k.request(r+"/prewarm-next-round",{method:"POST",signal:a}),K(c("done"))}),F(W("reboot"),async()=>{await ke(W("rebootConfirm"),{danger:!0,signal:a})&&(await k.request(r+"/reboot",{method:"POST",signal:a}),K(c("done")))},"danger")),o&&w.append(F(W("captureIncident"),async()=>{await k.request(r+"/incidents/capture",{method:"POST",signal:a}),K(c("done"))}));let D=se("manual");D.placeholder=W("snapshotName"),D.style.maxWidth="170px";let x=p?R(D,F(W("snapshotSave"),async()=>{await k.request(r+"/snapshot/save",{method:"POST",body:{name:D.value.trim()||"manual"},signal:a}),K(c("done"))}),F(W("snapshotRestore"),async()=>{let T=D.value.trim()||"manual";await ke(W("snapshotRestoreConfirm",{name:T}),{danger:!0,signal:a})&&(await k.request(r+"/snapshot/restore",{method:"POST",body:{name:T},signal:a}),K(c("done")))},"danger")):"",C=J("",s("div","row panel-head",s("h3","",W("quickTitle")),x),w);C.classList.add("span-full"),i.append(C)}if(n){let T=function(){let h=D.value.trim().toLowerCase(),q=h?C.filter(M=>[M.ckey,M.key,M.mob_name,M.mob_type].some(oe=>String(oe??"").toLowerCase().includes(h))):C;if(w.textContent=W("playersCount",{n:C.length}),!q.length){x.replaceChildren(S(W("playersEmpty")));return}x.replaceChildren(...q.map(M=>{let oe=typeof M.mob_id=="number"?M.mob_id:Number(M.mob_id??0),ne=M.x!=null&&M.y!=null?`(${M.x}, ${M.y}, ${M.z??1})`:"";return s("div","live-player-row",R(s("strong","",String(M.key||M.ckey||"—")),M.ckey&&M.key&&M.ckey!==M.key?E(String(M.ckey)):"",M.mob_name?G(String(M.mob_name)):"",ne?E(ne):"",d&&oe>0?F(W("inspectMob"),()=>v?.(oe),"text-btn"):""),M.mob_type?S(String(M.mob_type)):"")}))};var y=T;let w=G("0","ok"),D=se("","search");D.placeholder=W("playersSearch");let x=s("div","stack vv-list"),C=[];async function L(){try{let h=await k.request(r+"/players",{signal:a});if(a.aborted)return;C=Qr(h),T()}catch(h){if(a.aborted)return;w.textContent="—",x.replaceChildren(S(W("unavailable",{msg:h instanceof Error?h.message:String(h)})))}}D.oninput=T,i.append(J("",s("div","row panel-head",R(s("h3","",W("playersTitle")),w),H("refresh",L,"text-btn")),D,x)),X(L),lt(a,8e3,L)}if(l){let L=function(h){let q=[];if(h.ticks&&typeof h.ticks=="object"&&q.push(E(`Ticks: ${h.ticks.count} · Mean: ${Number(h.ticks.mean_ms??0).toFixed(2)} ms`)),h.phases_ms&&typeof h.phases_ms=="object"){let M=Object.entries(h.phases_ms).map(([oe,ne])=>{let O=typeof ne=="number"?ne:ne.total_ms,B=typeof ne=="object"&&ne.pct!=null?` (${ne.pct.toFixed(1)}%)`:"";return G(`${oe}: ${Number(O??0).toFixed(1)}ms${B}`)});q.push(R(...M))}if(h.top_procs?.length)for(let M of h.top_procs.slice(0,20))q.push(s("div","vv-row",E(M.name),E(`${M.calls}× · ${Number(M.total_ms??0).toFixed(2)} ms (${Number(M.share_pct??0).toFixed(1)}%)`)));C.replaceChildren(...q.length?q:[S(c("done"))])};var P=L;let w=G(W("profIdle")),D=be(200,1,1e4),x=be(15,1,300),C=re();async function T(){try{let h=await k.request(r+"/profile/status",{signal:a});if(a.aborted)return;w.textContent=W(h.active?"profActive":"profIdle"),w.className="badge "+(h.active?"amber":"ok")}catch{w.textContent="—"}}i.append(J("",s("div","row panel-head",R(s("h3","",W("profilerTitle")),w),H("refresh",T,"text-btn")),xe(s("label","field",s("span","",W("profTicks")),D),s("label","field",s("span","",W("profSecs")),x)),R(F(W("profStart"),async()=>{await k.request(r+"/profile/start",{method:"POST",body:{max_ticks:D.valueAsNumber||200,max_seconds:x.valueAsNumber||15},signal:a}),K(c("done")),await T()},"primary"),F(W("profStop"),async()=>{let h=await k.request(r+"/profile/stop",{method:"POST",body:{format:"json"},signal:a});L(h),await T()}),F(W("profChrome"),async()=>{let h=await k.request(r+"/profile/stop",{method:"POST",body:{format:"chrome"},signal:a}),q=typeof h=="string"?h:JSON.stringify(h),M=new Blob([q],{type:"application/json"}),oe=URL.createObjectURL(M),ne=s("a");ne.href=oe,ne.download=`${t.id}-profile-trace.json`,ne.click(),setTimeout(()=>URL.revokeObjectURL(oe),5e3),K(c("done")),await T()})),C)),X(T)}if(d){let oe=function(){let ee=T.value.trim().toLowerCase(),ue=ee?q.filter(U=>U.key.toLowerCase().includes(ee)||U.value.toLowerCase().includes(ee)):q;L.replaceChildren(s("div","row",s("strong","",M),E(`${ue.length}/${q.length}`)),...ue.slice(0,120).map(U=>{if(!m)return s("div","vv-row",E(U.key),E(U.value));let le=se(U.value);return s("div","vv-row vv-row-edit",E(U.key),le,F(W("vvSave"),async()=>{await ke(W("vvConfirm",{id:h,key:U.key,val:le.value}),{signal:a})&&(await k.request(r+"/vv/set",{method:"POST",body:{id:h,key:U.key,value:le.value},signal:a}),U.value=le.value,K(W("vvSaved",{key:U.key})))}))}))};var A=oe;let w=be(1,1,999),D=be(1,1,999),x=be(1,1,64),C=be("",1,999999999),T=se("","search");T.placeholder=W("vvFilter");let L=s("div","stack vv-list",S(W("vvEmpty"))),h=0,q=[],M="";v=async ee=>{C.value=String(ee),L.replaceChildren(S(c("loading")));let ue=await k.request(r+"/vv/obj",{query:{id:ee},signal:a});if(a.aborted)return;h=ee;let U=ue.obj&&typeof ue.obj=="object"?ue.obj:ue;M=`#${ee} ${String(U.type??U.path??"")} ${String(U.name??"")}`.trim();let le=U.vars;Array.isArray(le)?q=le.map(ye=>{if(Array.isArray(ye))return{key:String(ye[0]??""),value:String(ye[1]??"")};let ve=ye;return{key:String(ve.key??ve.name??""),value:String(ve.value??"")}}):le&&typeof le=="object"?q=Object.entries(le).map(([ye,ve])=>({key:ye,value:typeof ve=="string"?ve:JSON.stringify(ve)})):q=[],oe(),L.scrollIntoView({behavior:"smooth",block:"nearest"})},T.oninput=()=>{h>0&&oe()};let ne=s("label","field vv-coord",s("span","","X"),w),O=s("label","field vv-coord",s("span","","Y"),D),B=s("label","field vv-coord",s("span","","Z"),x),j=s("label","field vv-oid",s("span","","Object ID"),C),Q=s("div","vv-search",T),pe=J("",s("h3","",W("vvTitle")),s("div","vv-controls",ne,O,B,F(W("vvTileBtn"),async()=>{L.replaceChildren(S(c("loading")));let ee=await k.request(r+"/vv/tile",{query:{x:w.valueAsNumber||1,y:D.valueAsNumber||1,z:x.valueAsNumber||1},signal:a});if(a.aborted)return;let ue=[];for(let U of["turf","area"])ee[U]&&typeof ee[U]=="object"&&ue.push(ee[U]);for(let U of["contents","atoms","objs","mobs","items"])if(Array.isArray(ee[U]))for(let le of ee[U])ue.push(le);if(!ue.length){L.replaceChildren(E(JSON.stringify(ee,null,2)));return}L.replaceChildren(...ue.map(U=>{let le=Number(U.id??U.ref_id??0);return s("div","record",R(E(`#${le}`),s("strong","",String(U.name??"")),E(String(U.type??U.path??"")),le>0?F(W("vvObjBtn"),()=>v?.(le),"text-btn"):""))}))}),j,F(W("vvObjBtn"),()=>{if(C.valueAsNumber>0)return v?.(C.valueAsNumber)},"primary"),Q),L);pe.classList.add("span-full"),i.append(pe)}if(f){let w=re(S(c("loading"))),D=At(W("backupsTitle"),!1,R(H("refresh",()=>C(),"text-btn")),w);D.classList.add("span-full");let x=D.querySelector("summary");async function C(){let T=await k.request(r+"/configs/backups",{signal:a});if(a.aborted)return;let L=T.backups??[];if(x.textContent=`${W("backupsTitle")}${L.length?` (${L.length})`:""}`,!L.length){w.replaceChildren(S(W("backupsEmpty")));return}w.replaceChildren(...L.slice(0,40).map(h=>s("div","record",R(s("strong","",h.target_path||h.name),E(ge(h.size_bytes)),S(_n(h.modified_ms))),R(E(h.name),F(W("preview"),async()=>{let q=await k.request(r+"/configs/backups/read",{query:{name:h.name},signal:a}),M=s("pre","diff",q.raw),oe=st(q.target_path||h.name,M,H("cancel",()=>oe.close()))}),u?F(W("restore"),async()=>{let q=h.target_path||h.name;if(!await ke(W("restoreConfirm",{name:h.name,target:q}),{danger:!0,signal:a}))return;let M=await k.request(r+"/configs/backups/restore",{method:"POST",body:{name:h.name},signal:a});K(W("restored",{path:M.path||q})),await C()},"primary"):""))))}i.append(D),X(C)}return i}var xn={replaySettings:["整局回放配置","Full-round replay settings"],replayHz:["采样频率","Sample rate"],replayKeyframeSecs:["关键帧间隔","Keyframe interval"],replayMaxDisk:["磁盘配额","Disk quota"],replayMaxRounds:["最大保留回合数","Max archived rounds"],saveReplayConfig:["保存并实时生效","Save & apply live"],replayConfigSaved:["回放配置已保存并实时生效","Replay settings saved & applied"],replayStorage:["回放存储占用","Replay storage usage"],storageSummary:["已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}"],storageSummaryNoQuota:["已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}"],chatMessages:["{n} 条聊天","{n} chat"],statSnapshots:["{n} 次状态栏","{n} stats"],deleteReplay:["删除回放","Delete replay"],confirmDeleteReplay:["确定永久删除回放存档 {id} 吗？","Permanently delete replay archive {id}?"],replayDeleted:["已删除回放 {id}","Deleted replay {id}"],unpublishedBadge:["未公开","Private"],recoveredBadge:["恢复档","Recovered"],adminTrackBadge:["管理轨","Admin"],exportClipBtn:["导出视频","Export clip"],recoveredStoragePart:[" · 恢复档 {count} 个 ({size})"," · {count} recovered ({size})"],unlimited:["不限制","Unlimited"],hotReloadConfig:["热更新配置（服主台）","Hot-reload configuration"],hotWatchAuto:["自动监听文件变更","Auto-watch source files"],hotWatchClient:["监听网页前端资源","Watch web client assets"],saveHotReload:["保存热更新配置","Save & apply hot-reload"],hotReloadSaved:["热更新配置已保存并实时生效","Hot-reload configuration updated"],reloadClientNow:["热刷新网页客户端","Reload web client"],hotReloadDisabledHint:["实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。","Hot reload was disabled at boot; enable it and restart to activate live reload."],waitingVote:["等待地图投票…","Waiting for map vote…"],standbyRoundEndHint:["穿梭机返航 / 回合结束自动预热","Auto-prewarms on shuttle / round-end"],standbyReasonShuttle:["穿梭机返航触发","Shuttle departure"],standbyReasonVoted:["投票选图完成触发","Map vote finalized"],standbyReasonCountdown:["回合结束倒计时触发","Round-end countdown"],standbyReasonChanged:["地图变更自动重预热","Re-warming after map change"],standbyReasonManual:["手动触发","Manual"]};function Y(e,t){let r=xn[e];if(!r)return c(e,t);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?i.replace(/\{(\w+)\}/g,(n,p)=>String(t[p]??n)):i}function Ct(e,t){return s("label","field",s("span","",Y(e)),t)}function Zr(e,t,r){let a=se("","checkbox");return a.checked=t,a.onchange=()=>r?.(a.checked),s("label","check",a,Y(e))}function Xt(e,t,r=""){return F(Y(e),t,r)}function Rt(e,t,r){[...e.options].some(a=>a.value===t)||e.add(new Option(r,t)),e.value=t,e.dispatchEvent(new Event("change",{bubbles:!1}))}function gt(e,t){let r=e.querySelector("input");r&&(r.checked=t)}function et(e){return!!e.querySelector("input")?.checked}function kn(e){if(!e||e<1e3)return"";let t=Math.floor(e/1e3),r=Math.floor(t/3600),a=Math.floor(t%3600/60),i=t%60;return r>0?`${r}:${String(a).padStart(2,"0")}:${String(i).padStart(2,"0")}`:`${a}:${String(i).padStart(2,"0")}`}function Xr(e,t,r,a={}){let i=a.instance,n=a.can??(()=>!0),p=n("operate_instance"),o=n("operate_replays"),l=n("manage_replays"),d=n("manage_hot_reload"),m=G(""),f=S(""),u=G(c("waiting")),v=E(""),y=se();y.placeholder=c("bookmarkName"),y.setAttribute("aria-label",y.placeholder),y.maxLength=120;let P=s("div","replay-list",S(c("loading"))),A=[],w=s("div","storage-fill");w.style.width="0%";let D=S(c("waiting")),x=E(""),C=s("div","storage-meter",R(s("strong","",Y("replayStorage")),x),s("div","storage-bar",w),D);C.hidden=!0;function T(b){if(!b){C.hidden=!0;return}C.hidden=!1,x.textContent=b.dir||"data/replays";let I=b.max_disk_mib>0?b.max_disk_mib*1024*1024:0,$=I>0?Math.min(100,Math.round(b.total_bytes/I*100)):0;w.style.width=(I>0?Math.max($,b.total_bytes>0?2:0):0)+"%",w.className="storage-fill"+($>=90?" full":$>=70?" warn":"");let ae=b.disk_available_bytes!=null?ge(b.disk_available_bytes):"—",z=b.pending_bytes>0?ge(b.pending_bytes):"0 B",ie=b.recovered_count>0?Y("recoveredStoragePart",{count:b.recovered_count,size:ge(b.recovered_bytes)}):"";D.textContent=(I>0?Y("storageSummary",{used:ge(b.total_bytes),quota:ge(I),archives:b.archive_count,pending:z,free:ae}):Y("storageSummaryNoQuota",{used:ge(b.total_bytes),archives:b.archive_count,pending:z,free:ae}))+ie,V.hidden=b.pending_count===0}let L=!1,h=()=>{L=!0},q=Ce("replayEnabled",i?.replay_enabled??!0,h),M=Ce("replayPublish",i?.replay_publish??!0,h),oe=Ce("replayIncludeChat",i?.replay_include_chat??!0,h),ne=Ce("replayIncludeStatpanel",i?.replay_include_statpanel??!0,h),O=ce([["1","1 Hz"],["2","2 Hz"],["5","5 Hz"],["10","10 Hz"]],String(i?.replay_record_hz??2)),B=ce([["15","15 s"],["30","30 s"],["60","60 s"],["120","120 s"],["180","180 s"],["300","300 s"]],String(i?.replay_keyframe_secs??180)),j=ce([["1024","1 GiB"],["2048","2 GiB"],["4096","4 GiB"],["8192","8 GiB"],["16384","16 GiB"],["0",Y("unlimited")]],String(i?.replay_max_disk_mib??4096)),Q=ce([["10","10"],["30","30"],["50","50"],["100","100"],["0",Y("unlimited")]],String(i?.replay_max_rounds??50));for(let b of[O,B,j,Q])b.addEventListener("change",h);function pe(b){!b||L||(gt(q,b.enabled),gt(M,b.publish_after_round_end),gt(oe,b.include_chat),gt(ne,b.include_statpanel),Rt(O,String(b.record_hz),b.record_hz+" Hz"),Rt(B,String(b.keyframe_secs),b.keyframe_secs+" s"),Rt(j,String(b.max_disk_mib),b.max_disk_mib===0?Y("unlimited"):ge(b.max_disk_mib*1024*1024)),Rt(Q,String(b.max_rounds),b.max_rounds===0?Y("unlimited"):String(b.max_rounds)),L=!1)}let ee=Xt("saveReplayConfig",async()=>{let b=et(q),I=et(M),$=et(oe),ae=et(ne),z=Number(O.value)||2,ie=Number(B.value)||180,we=Number(j.value)||0,Me=Number(Q.value)||0;await k.request(e,{method:"PUT",signal:r,body:{replay_enabled:b,replay_publish:I,replay_include_chat:$,replay_include_statpanel:ae,replay_record_hz:z,replay_keyframe_secs:ie,replay_max_disk_mib:we,replay_max_rounds:Me}});try{await k.request(e+"/replay/config",{method:"POST",signal:r,body:{enabled:b,publish_after_round_end:I,include_chat:$,include_statpanel:ae,record_hz:z,keyframe_secs:ie,max_disk_mib:we,max_rounds:Me,apply_now:!0}})}catch(_e){if(!(_e instanceof Pe)||![404,409,502,503].includes(_e.status))throw _e}L=!1,await a.onInstanceUpdated?.(),K(Y("replayConfigSaved")),await Promise.allSettled([at(),Qe()])},"primary"),ue=At(Y("replaySettings"),!1,s("div","toggle-row",q,M,oe,ne),xe(Ct("replayHz",O),Ct("replayKeyframeSecs",B),Ct("replayMaxDisk",j),Ct("replayMaxRounds",Q)),R(ee)),U=!1,le=0,ye=!1,ve=!!(i?.hot_reload??!0),he=()=>{U=!0},ze=G(c("waiting")),Be=E(""),Ge=S(Y("hotReloadDisabledHint"));Ge.hidden=!0;let Ee=s("pre","diagnostic");Ee.hidden=!0;let bt=Ce("flag_hot_reload",i?.hot_reload??!0,he),$e=Zr("hotWatchAuto",i?.hot_reload_watch??!0,he),qe=Zr("hotWatchClient",!0,he),He=ce([["250","250 ms"],["500","500 ms"],["1000","1000 ms"],["2000","2000 ms"],["5000","5000 ms"]],String(i?.hot_reload_interval_ms??500));He.addEventListener("change",he);async function Te(){if(!(ye||r.aborted)){ye=!0,le=Date.now();try{let b=await k.request(e+"/hot-reload/status",{signal:r});if(r.aborted)return;ve=!!b.enabled,ze.className="badge "+(b.enabled?b.watch?"ok":"amber":""),ze.textContent=b.enabled?c("enabled")+" · "+c("watch")+" "+c(b.watch?"enabled":"disabled"):c("disabled"),Ge.hidden=b.enabled;let I=Array.isArray(b.watched_files)?b.watched_files.length:b.watched_files??0;if(Be.textContent=[c("watched_files")+" "+I,c("reload_count")+" "+(b.reload_count??0),b.failed_reload_count?c("failed_reload_count")+" "+b.failed_reload_count:"",b.last_reload_ms!=null?c("last_reload_ms")+" "+b.last_reload_ms+" ms":"","rsc#"+(b.rsc_rev??0)+" · client#"+(b.client_rev??0)].filter(Boolean).join(" · "),!U&&b.enabled){gt($e,!!b.watch),typeof b.watch_client=="boolean"&&gt(qe,b.watch_client);let ae=b.configured_interval_ms??b.interval_ms;typeof ae=="number"&&ae>0&&Rt(He,String(ae),ae+" ms"),U=!1}let $=(b.errors??[]).map(ae=>typeof ae=="string"?ae:JSON.stringify(ae)).filter(Boolean);Ee.hidden=!$.length,Ee.textContent=$.join(`
`),Le.hidden=tt.hidden=!b.enabled}catch{if(r.aborted)return;ze.className="badge",ze.textContent=c("stopped"),Be.textContent="",Ee.hidden=!0,Le.hidden=tt.hidden=!0}finally{ye=!1}}}let yt=Xt("saveHotReload",async()=>{let b=et(bt),I=et($e),$=et(qe),ae=Number(He.value)||500;if(await k.request(e,{method:"PUT",signal:r,body:{hot_reload:b,hot_reload_watch:I,hot_reload_interval_ms:ae}}),ve)try{await k.request(e+"/hot-reload/config",{method:"POST",signal:r,body:{watch:I,watch_client:$,interval_ms:ae}})}catch(z){if(!(z instanceof Pe)||![404,409,502,503].includes(z.status))throw z}U=!1,await a.onInstanceUpdated?.(),K(Y("hotReloadSaved")),await Te()},"primary"),Le=H("reload",async()=>{await k.request(e+"/hot-reload/trigger",{method:"POST",signal:r,body:{}}),K(c("reload")+" · "+c("done")),await Te()}),tt=Xt("reloadClientNow",async()=>{await k.request(e+"/hot-reload/reload-client",{method:"POST",signal:r}),K(Y("reloadClientNow")+" · "+c("done")),await Te()});Le.hidden=tt.hidden=!0;let Ae=s("section","panel stack",s("h3","",Y("hotReloadConfig")),R(ze,Be),Ge,s("div","toggle-row",bt,$e,qe),xe(Ct("hotWatchInterval",He)),R(yt,Le,tt),Ee);function rt(b){return b instanceof Error&&b.message==="warm standby disabled"?c("standbyDisabled"):Xe(b)}let Oe=0,Ke=0,Je=!1,Ue=!1,vt=0,nt;async function Qe(){let b=++Ke;vt=Date.now();try{let I;try{let z=await k.request(e+"/replay/archives",{signal:r});if(b!==Ke)return;I=z.items,z.storage&&T(z.storage),z.config&&pe(z.config)}catch(z){if(!(z instanceof Pe)||![404,405].includes(z.status))throw z;let ie=await k.request(e+"/replays",{signal:r,wrap:"replays"});if(b!==Ke)return;I=Array.isArray(ie)?ie:ie.items}if(!Array.isArray(I))throw Error(c("missing"));let $=new Set(I.map(z=>String(z.id??z.round_id??z.filename??"").replace(/\.dmrec$/,""))),ae=[...I];for(let z of A){let ie=String(z.id??z.filename??"").replace(/\.dmrec$/,"");ie&&!$.has(ie)&&($.add(ie),ae.push({...z,id:ie,recovered:!0,published:!1}))}P.replaceChildren(...ae.map(z=>{let ie=String(z.id??z.round_id??z.filename??"").replace(/\.dmrec$/,""),we=!!(z.recovered||ie.endsWith(".recovered")),Me=$r(t,z),_e=!we&&z.published!==!1,wt=or(rr(e+"/replay/archives/"+encodeURIComponent(ie)+"/file",k.token?{token:k.token}:void 0)),en=_e?Me.download:wt,_t=s("a","button",c("downloadReplay"));_t.href=en,_t.download=z.filename||ie+".dmrec";let ot=s("a","button",c("watchReplay"));ot.href=_e?Me.watch:wt;let er="";if(_e||a.embedded&&parent!==window){let Ie=s("a","button",Y("exportClipBtn"));if(a.embedded&&parent!==window)Ie.href=_e?Me.watch:wt,Ie.onclick=Ne=>{Ne.preventDefault();let Tt=_e?Me.download:new URL(wt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Tt,assetBase:t,title:z.map_name||ie,export:!0},location.origin)};else{let Ne=new URL(Me.watch);Ne.searchParams.set("export","1"),Ie.href=Ne.href,Ie.target="_blank",Ie.rel="noopener noreferrer"}er=Ie}a.embedded&&parent!==window?ot.onclick=Ie=>{Ie.preventDefault();let Ne=_e?Me.download:new URL(wt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Ne,assetBase:t,title:z.map_name||ie},location.origin)}:(ot.target="_blank",ot.rel="noopener noreferrer",_e||(ot.hidden=!0)),_t.target="_blank",_t.rel="noopener noreferrer";let tn=l?H("remove",async()=>{if(!await ke(Y("confirmDeleteReplay",{id:ie}),{title:"remove",danger:!0,signal:r}))return;let Ne=await k.request(e+"/replay/delete",{method:"POST",signal:r,body:{id:ie}});Ne.storage&&T(Ne.storage),A=A.filter(Tt=>String(Tt.id??Tt.filename??"").replace(/\.dmrec$/,"")!==ie),K(Y("replayDeleted",{id:ie})),await Qe()},"danger"):"";return R(E(ie),we&&G(Y("recoveredBadge"),"amber"),!_e&&!we&&G(Y("unpublishedBadge"),"amber"),z.admin_track&&G(Y("adminTrackBadge"),""),S(jt(z)),ot,er,_t,_e&&H("copyReplay",()=>Ye(Me.watch),"text-btn"),tn)})),ae.length||P.append(S(c("none")))}catch(I){b===Ke&&!r.aborted&&P.replaceChildren(S(I instanceof Pe&&I.status===404?c("unpublished"):rt(I)))}}async function at(){let b=++Oe;Ue=!0;try{let I=await k.request(e+"/replay/status",{signal:r});if(b!==Oe)return;if(typeof I.recording!="boolean")throw Error(c("missing"));let $=I.recording;A=(I.recovered??[]).map(we=>({...we,id:String(we.name??we.id??"").replace(/\.dmrec$/,""),filename:we.name??we.filename,recovered:!0,published:!1})),u.className="badge "+($?"ok":""),u.textContent=c($?"recording":"idle");let ae=I.ticks??I.total_ticks,z=I.bytes??I.bytes_written??I.size_bytes,ie=kn(I.duration_ms);v.textContent=[ae!=null?ae+" ticks":nt!=null?c("roundTick",{n:nt}):"— ticks",ie,z==null?"— B":ge(z),I.chat_count?Y("chatMessages",{n:I.chat_count}):"",I.stat_snapshots?Y("statSnapshots",{n:I.stat_snapshots}):"",I.dropped&&c("replayDropped",{n:I.dropped})].filter(Boolean).join(" · "),_.hidden=!o,_.textContent=c($?"stopReplay":"startReplay"),te.hidden=!$||!o,I.config&&pe(I.config),I.storage&&T(I.storage)}catch(I){if(b!==Oe||r.aborted)return;u.className="muted",u.textContent=rt(I),v.textContent="",_.hidden=te.hidden=!0}finally{b===Oe&&(Ue=!1)}}async function g(b,I){if(!Je){Je=me.inert=!0,++Oe;try{let $=await k.request(e+"/"+b,{method:"POST",signal:r,body:I});I&&(y.value=""),(b==="replay/stop"||b==="replay/recover")&&X(Qe),K($.message||c("roundQueued")),(b==="replay/start"||b==="replay/stop")&&await new Promise(ae=>setTimeout(ae,250))}catch($){r.aborted||K(rt($),!0)}finally{r.aborted||await at(),Je=me.inert=!1}}}let _=H("startReplay",()=>g(te.hidden?"replay/start":"replay/stop")),V=H("recoverPartial",()=>g("replay/recover"));V.hidden=!0;let de=H("addBookmark",()=>{if(y.value.trim())return g("replay/bookmark",{label:y.value.trim()});y.focus()});y.onkeydown=b=>{b.key==="Enter"&&!b.isComposing&&de.click()};let te=R(y,de);te.classList.add("bookmark"),_.hidden=te.hidden=!0,ue.hidden=!l,Ae.hidden=!d;let me=re(R(S(c("standby")),m,f,p&&H("warmNext",()=>g("prewarm-next-round"),"primary")),R(S(c("liveReplay")),u,v,_,l&&V,te)),fe=re(J("roundControls",me,C,R(s("h4","",c("archives")),H("refresh",Qe,"text-btn")),P,ue),s("div",d?"rounds-grid":"stack",Ae,zt(e,r)));function Se(b){let I=b?.raw_status,$=typeof I?.warm_standby=="object"&&I.warm_standby?I.warm_standby:void 0,ae=I?.warm_standby_bytes??$?.bytes;nt=b?.tick;let z=Gr(I);m.textContent=Y(z)+(ae?" · "+ge(ae):""),m.className="badge "+(z==="warming"||z==="waitingVote"?"amber":/ready/i.test(z)?"ok":"");let ie={shuttle_escape:Y("standbyReasonShuttle"),shuttle_map_voted:Y("standbyReasonVoted"),round_end_countdown:Y("standbyReasonCountdown"),map_changed:Y("standbyReasonChanged"),manual:Y("standbyReasonManual")},we=[$?.map_name?`🗺 ${$.map_name}`:"",$?.reason?ie[$.reason]??$.reason:$?.mode==="round-end"&&z==="idle"?Y("standbyRoundEndHint"):"",$?.build_ms&&/ready/i.test(z)?`${($.build_ms/1e3).toFixed(1)}s`:"",$?.swaps_total?`×${$.swaps_total}`:"",$?.last_error?`⚠ ${$.last_error}`:""].filter(Boolean);f.textContent=we.join(" · "),!Je&&!Ue&&X(at),Date.now()-vt>3e4&&X(Qe),Date.now()-le>5e3&&X(Te)}return{card:fe,update:Se}}tr(sr);document.head.append(s("style","",ir));it.tools={access:Rr,atelier:Wr,developer:Jr,liveOps:Yr,roundControls:Xr,demoTransport:Sr};})();
