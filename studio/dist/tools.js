"use strict";(()=>{var lt=document.currentScript,{action:$,api:A,area:Ht,badge:K,btn:U,buildApiUrl:nr,buildAtelierImageUrl:ar,copy:Xe,disclosure:dt,el:s,field:J,form:kt,grid:ye,HttpError:Me,imports:or,input:te,modal:Ve,mono:N,muted:D,numeric:ge,panel:ee,poll:ct,row:L,run:ae,scoped:St,segment:Ct,select:pe,stack:re,t:d,toast:Y,toggle:ke,withBridgeToken:ir,withBrowse:Ut}=lt.services;function Se(e,t={}){return t.signal?.aborted?Promise.resolve(!1):new Promise(r=>{let a=!1,i=f=>{a||(a=!0,r(f))},n=s("button","",t.cancelLabel||d("cancel"));n.type="button",n.dataset.confirmCancel="true";let p=s("button",t.danger?"danger":"primary",t.confirmLabel||d("confirm"));p.type="button",p.dataset.confirmOk="true";let o=s("p","confirm-modal-msg",e),c=s("div","row confirm-modal-actions",n,p),l=Ve(t.title||"confirm",o,c);l.classList.add("confirm-modal"),l.dataset.confirmModal="true";let m=()=>{i(!1),l.open&&l.close()};t.signal?.addEventListener("abort",m,{once:!0}),n.onclick=()=>{i(!1),l.close()},p.onclick=()=>{i(!0),l.close()},l.addEventListener("cancel",()=>i(!1),{once:!0}),l.addEventListener("close",()=>{t.signal?.removeEventListener("abort",m),i(!1)},{once:!0}),(t.danger?n:p).focus()})}var sr=`/* Workbench & Tool Views (loaded lazily with tools.js) */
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
`;var lr={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var Rt=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];var dr=`brand|DMRun Studio
overview|生态总览|Overview|生態總覽|概要|개요|Обзор|Resumen
operator|服主台|Operator|服主臺|運営|운영|Оператор|Operador
developer|开发者台|Developer|開發者臺|開発|개발|Разработка|Desarrollo
world|世界建造|World builder|世界建造|ワールド建築|월드 건축|Строительство|Construcción
editRegion|在此建造|Build here|在此建造|ここで建築|여기서 건축|Строить здесь|Construir aquí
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
selectInstance|目标实例|Target instance|目標實例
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
detected|已检测到|Detected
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
roundTick|回合 Tick {n}|Round tick {n}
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
roundQueued|已提交请求|Request accepted
unsupportedRound|此功能需要更新版本的 dmrun 服务器。|Upgrade the dmrun server to use this feature.
replays|工作区回放|Workspace Replays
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
watched_files|监听文件|Watched files
reload_count|重载次数|Reloads|重載次數
failed_reload_count|失败次数|Failed reloads|失败次數
last_reload_ms|上次重载|Last reload|上次重載
total_procs_reloaded|累计过程|Total procs
total_assets_reloaded|累计资源|Total assets
changes|变更文件|Changed files
procs|重新编译的过程|Recompiled procs|重新編譯的过程
errors|编译诊断|Diagnostics|編譯診斷
profile|实时性能剖析器|Live proc profiler|實時性能剖析器|プロファイラ|프로파일러|Профилер|Perfilador
sample|开始采样|Start capture|開始采样
analyze|停止并分析|Stop & analyze
trace|下载 Chrome Trace JSON|Download Chrome Trace JSON|下載 Chrome Trace JSON
sampling|正在采样|Recording
idle|空闲|Idle
calls|{n} 次调用|{n} calls|{n} 次調用
preset|示例|Preset
tools|IDE 工具链|IDE toolchain
vscode|复制 VS Code 配置|Copy VS Code settings|復制 VS Code 配置
dmi|DMI 像素与动画|DMI pixels & animation|DMI 像素与動畫|DMI 編集|DMI 편집|DMI|DMI
gags|GAGS 灰度调色|GAGS palette|GAGS 灰度調色|GAGS 配色|GAGS 팔레트|GAGS|GAGS
dmm|DMM 地图速览|DMM map inspector|DMM 地圖速覽|DMM マップ|DMM 맵|DMM|DMM
paths|资源文件|Asset files
newDmi|新建 DMI|Create DMI
states|状态|States|状態
newState|新增状态|Add state|新增状態
stateName|状态名|State name|状態名
path|路径|Path
width|宽度|Width|寬度
height|高度|Height
dirs|方向|Directions
frames|帧数|Frames|幀數
zoom|缩放|Zoom
grid|像素网格|Pixel grid|像素網格
onion|洋葱皮|Onion skin
pencil|铅笔 (B)|Pencil (B)
eraser|橡皮 (E)|Eraser (E)
fill|填充 (G)|Flood fill (G)
dropper|吸色 (I)|Eyedropper (I)
mirror|水平镜像 (M)|Mirror X (M)|水平鏡像 (M)
color|颜色|Color|顏色
undo|撤销|Undo
redo|重做|Redo
animation|动画预览|Animation preview|動畫預覽
play|播放|Play
stopPlay|暂停|Pause
rewind|往返播放|Rewind
delay|帧延迟 (ds)|Frame delay (ds)|幀延迟 (ds)
addFrame|添加帧|Add frame|添加幀
delFrame|移除帧|Remove frame|移除幀
frame|帧 {n}|Frame {n}|幀 {n}
saveDmi|保存 .dmi|Save .dmi
push|保存并热推|Save & hot-push|保存并熱推
pushSent|已保存并请求热推至 {name}|Saved and requested hot-push to {name}|已保存并请求熱推至 {name}
random|随机配色|Random palette
layers|图层追踪|Layer trace|圖层追踪
palette|调色板|Palette|調色板
level|Z 层|Z level
legend|区域图例|Area legend|區域圖例
tile|图块详情|Tile inspector|圖块详情
mapSearch|查找预制体路径|Search prefab paths|查找預制体路径
hits|匹配 {n} 项|{n} matches|匹配 {n} 項
noAssets|没有匹配的资源|No matching assets
tileHint|点击地图或搜索结果查看图块。|Select a tile or a search result.|点击地圖或搜索结果查看圖块。
status|状态|Status|状態
preview|预览|Preview|預覽
editor|像素画布|Pixel canvas|像素畫布
duplicate|名称已存在|Name already exists
invalid|输入无效|Invalid input|输入無效
error|请求失败|Request failed
blankState|默认状态|Default state|默认状態
openFleet|查看全部|View all
templateDesc|从 GitHub 部署|Deploy from GitHub
signout|清除令牌|Clear token
pendingDeploy|等待回合结束|Deploy queued
locked|需要令牌|Token required
rsc_rev|rsc_rev
skin_rev|skin_rev
client_rev|client_rev
top_procs|DM 过程|DM procs
top_natives|原生调用|Native calls|原生調用
INFO|信息|INFO
WARN|警告|WARN
ERROR|错误|ERROR|錯误
turf|地块|Turf
area|区域|Area|區域
mob|生物|Mob
obj|物体|Object
partialPush|文件已保存，热推失败 · {error}|File saved, hot-push failed · {error}|文件已保存，熱推失败 · {error}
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
externalGitHint|外部托管实例：拉取更新后将直接原地同步并触发实时热更新，不会等待回合结束或重启进程。|External systemd instance: pulls fast-forward in place and trigger live hot reload without waiting for round end or restarting.|外部託管實例：拉取更新後將直接原地同步並觸發即時熱更新，不會等待回合結束或重啟進程。`;var cr=["zh-Hans","zh-Hant","en","ja","ko","ru","es"];var je=Object.fromEntries(cr.map(e=>[e,Object.create(null)]));je.zh=je["zh-Hans"];for(let e of dr.split(`
`)){let[t,r,a,i,...n]=e.split("|");je.zh[t]=r,je.en[t]=a||r,je["zh-Hant"][t]=i||r,cr.slice(3).forEach((p,o)=>je[p][t]=n[o]||je.en[t])}var on="zh-Hans";function Fe(e,t={}){return(je[on][e]??je.en[e]??e).replace(/\{(\w+)\}/g,(r,a)=>String(t[a]??r))}var Ee=new Map,pr="icons/objects/maintenance_drone.dmi",ur="greyscale/configs/maintenance_drone.json",sn="_maps/station/orbital.dmm";function Dt(e,t=1,r=1){return{name:e,dirs:t,frames:r,delays:Array(r).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function Wt(e,t){let r=document.createElement("canvas");return r.width=e,r.height=t,r}function hr(e,t,r,a,i,n){let p=r+(i%3===1?1:0),o=(c,l,m,f,u)=>{e.fillStyle=u,e.fillRect(t+c,p+l,m,f)};o(6,9,20,14,"#192735"),o(4,12,24,8,n[0]),o(8,7,16,16,n[0]),o(7,10,18,8,n[1]),o(9,11,14,5,"#153144"),o(10+a%3,12,4,2,n[2]),o(19,12,2,2,n[2]),o(5,21,6,4,"#52657b"),o(21,21,6,4,"#52657b"),o(7,25,2,1+i%3,n[2]),o(23,25,2,1+i%3,n[2]),o(13,18,6,2,"#334155"),o(18,4,2,4,"#8795a4"),o(17,3,3,2,n[2])}function mr(e,t,r,a,i=!1){let n=Wt(t*a.dirs,r*a.frames),p=n.getContext("2d");if(i)for(let c=0;c<a.frames;c++)for(let l=0;l<a.dirs;l++)hr(p,l*t,c*r,l,c,["#c17825","#efd395","#5eead4"]);let o={path:e,width:t,height:r,cols:a.dirs,rows:a.frames,sheet_width:n.width,sheet_height:n.height,states:[a],png_base64:n.toDataURL().split(",")[1]};return Ee.set(e,o),o}function gr(e){return"data:image/png;base64,"+Ee.get(e).png_base64}var Et=[["space","#131e30"],["hallway","#527385"],["engineering","#ce9340"],["medical","#66afa7"],["bridge","#7589ab"]],et=64,Ge=40;function br(e,t,r){return e<4||e>60||t<5||t>35?0:t>=18&&t<=21||e>=30&&e<=33?1:t<8||t>32||e%14<2?0:2+(Math.floor(e/14)+Math.floor(t/20)+r)%3}function fr(e,t,r){let a=br(e,t,r),i=[{path:"/area/"+Et[a][0],kind:"area",vars:[]},{path:a?"/turf/open/floor/plating":"/turf/open/space",kind:"turf",vars:[]}];return a&&e%7===0&&t%5===0&&i.push({path:"/obj/machinery/light",kind:"obj",vars:[{key:"dir",value:"2"}]}),a&&e%19===0&&t%11===0&&i.push({path:"/mob/living/silicon/robot",kind:"mob",vars:[]}),{x:e,y:t,z:r,key:"a"+a,prefabs:i}}function yr(e,t,r){!Ee.size&&e.startsWith("dmi/")&&mr(pr,32,32,Dt("hover",4,4),!0);let a=String(t.path??r.path??""),i=Number(t.z??1),n=String(t.q??"").toLowerCase(),p=o=>o.filter(c=>c.toLowerCase().includes(n)).map(c=>({path:c,name:c.split("/").pop(),size:Ee.get(c)?.png_base64.length??2048}));switch(e){case"dmi/tree":return{files:p([...Ee.keys()]),total:Ee.size};case"dmi/meta":return structuredClone(Ee.get(a));case"dmi/create":if(Ee.has(a))throw Error(Fe("duplicate"));return mr(a,Number(r.width),Number(r.height),Dt(String(r.initial_state),Number(r.dirs),Number(r.frames)));case"dmi/save":{let o=Ee.get(a),c=structuredClone(r.states),l=c.reduce((g,M)=>g+M.frames*M.dirs,0),m=atob(String(r.png_base64).slice(0,32)),f=g=>[0,1,2,3].reduce((M,S)=>M*256+m.charCodeAt(g+S),0),u=f(16),y=f(20);return Ee.set(a,{...o,states:c,cols:u/o.width,rows:y/o.height,sheet_width:u,sheet_height:y,png_base64:String(r.png_base64)}),{path:a,state_count:c.length,slots:l}}case"gags/list":return{configs:p([ur]),total:1};case"gags/config":return{path:ur,name:"maintenance_drone",states:["hover","alert"],color_slots:3,color_ids:[1,2,3],inferred_icon_path:pr,raw_config:{}};case"gags/render":{let o=Wt(32,32),c=r.colors;return hr(o.getContext("2d"),0,0,Number(r.dir),r.icon_state==="alert"?1:0,c),{width:32,height:32,png_base64:o.toDataURL().split(",")[1],layers:c.map((l,m)=>({layer_type:"icon_state",icon_state:["body","shell","visor"][m],applied_color:l,blend_mode:"multiply",found:!0}))}}case"dmm/list":return{files:p([sn]),total:1};case"dmm/summary":{let o=Wt(et,Ge),c=o.getContext("2d"),l=Et.map(()=>0),m=0,f=0;for(let u=1;u<=Ge;u++)for(let y=1;y<=et;y++){let g=br(y,u,i);l[g]++,c.fillStyle=Et[g][1],c.fillRect(y-1,Ge-u,1,1),g&&y%7===0&&u%5===0&&m++,g&&y%19===0&&u%11===0&&f++}return{width:et,height:Ge,z_levels:[1,2],z_level:i,areas:et*Ge,unique_areas:5,total_keys:5,turfs:et*Ge,objs:m,mobs:f,minimap_width:et,minimap_height:Ge,scale:1,minimap_png_base64:o.toDataURL().split(",")[1],legend:Et.map(([u,y],g)=>({id:u,label:"/area/"+u,color:y,count:l[g]}))}}case"dmm/tile":return fr(Number(t.x),Number(t.y),i);case"dmm/search":{let o=[];for(let c of[1,2])for(let l=1;l<=Ge;l++)for(let m=1;m<=et;m++){let f=fr(m,l,c);for(let u of f.prefabs)u.path.includes(n)&&o.push({x:m,y:l,z:c,path:u.path,kind:u.kind,key:f.key})}return{matches:o.slice(0,200),total_matches:o.length,truncated:o.length>200}}default:throw Error(Fe("missing"))}}function xr(e,t){return{id:e,name:t,repo_url:lr.nova.repo,branch:"master",dme_path:"tgstation.dme",worktree_dir:null,auto_pull_interval_mins:15,auto_deploy_mode:"round_end",webhook_secret:"preview-hook-"+e,http_port:8390,bind_addr:"127.0.0.1",byond_native_port:8392,byond_topic_port:8392,lenient:!0,fast_init:!0,no_cache:!1,hot_reload:!0,hot_reload_watch:!0,defines:["CBT"],auth_mode:"legacy",server_name:t,server_desc:"",server_region:"APAC",server_tags:["SS13"],public_url:"",hub_url:"",hub_public_key:"",admin_token:"",auto_start:!0,auto_restart:!0,extra_args:[],extra_env:{},test_merges:[],resolved_worktree_dir:"worktrees/"+e,webhook_path:"/api/v1/instances/"+e+"/webhook",runtime:{state:"stopped",git_commit:"8b27a4f",previous_commit:"a65d7bc",git_dirty:!1,pending_deploy:!1,crash_count:0}}}var Re=xr("nova-sector","NovaSector");Re.runtime.state="running";Re.runtime.started_at_ms=Date.now()-724e4;Re.runtime.last_pull_at_ms=Date.now()-26e4;Re.runtime.deployment={phase:"active",last_success_ms:Re.runtime.started_at_ms,active_sha256:"abc4a1bdef",previous_sha256:"9c616ff240",rollback_count:0};Re.test_merges.push({pr_number:516,title:"Engineering shuttle lighting",enabled:!0,commit_sha:"2dc8a91",last_status:"merged",last_message:"Fast-forward"});var pt=[Re],ut=new Map,Gt=new Set,Tt={round_id:"42",map_name:"MetaStation",duration_ms:382e4,size_bytes:34078720,markers_count:3,kind:"visual",status:"final",path:"data/replays/42.dmrec"},kr={kind:"visual",status:"partial",round_id:"43",map_name:"Delta",size_bytes:131072,path:"data/replays/.pending/43.dmrec.partial"},Vt={...kr,status:"recovered",path:"data/replays/.recovered/43.recovered.dmrec",name:"43.recovered.dmrec",duration_ms:25e3},Lt=!1,vr=new Map([[Re.id,[{id:"1",captured_unix_ms:Date.now()-45e3,tick:139800,spike_ms:99,budget_ms:50,trigger_reason:"lag_spike",client_count:26}]]]),Ft=1;function ln(e){let t=Math.floor((Date.now()-(e.runtime.started_at_ms??Date.now()))/1e3),r=e.runtime.state==="running";e.runtime.telemetry={raw_status:{next_round_standby:Gt.has(e.id)},online:r,ready:r,phase:r?"playing":"offline",players:r?26+Math.round(3*Math.sin(t/33)):0,tick:r?t*20:0,tick_lag_ms:r?+(12.5+2*Math.sin(t/8)).toFixed(2):0,uptime_secs:r?t:0,boot:1,world_name:e.name,sampled_at_ms:Date.now(),save_warnings:0,runtime_errors:0,round:r?{first_view_ms:870,fast_init:{ticks:42,overruns:1,max_ms:56,input_wait_ms:0},first:{ticks:1200,overruns:6,max_ms:62,input_wait_ms:26},second:{ticks:1200,overruns:0,max_ms:20,input_wait_ms:7},steady:{ticks:122500,overruns:0,max_ms:13.4,input_wait_ms:6.5}}:void 0}}var wr=new Map,dn=[`{
  "defines": ["CBT"],
  "hot_reload": true
}
`,`SERVERNAME NovaSector
ALLOW_WEBCLIENT
`,`VOTE_DELAY 60
`,`preview_admin = Host
`,`Welcome aboard NovaSector.
`];function cn(e,t){return t?Object.entries(JSON.parse(e)).map(([r,a],i)=>({line:i+1,key:r,value:typeof a=="string"?a:JSON.stringify(a),kind:typeof a,comment:""})):e.trimEnd().split(`
`).map((r,a)=>{let[i,...n]=r.split(/\s+/);return{line:a+1,key:i,value:n.join(" "),kind:i?i.startsWith("#")?"comment":"string":"blank",comment:r.slice(1)}})}var _r={enabled:!0,watch:!0,watch_client:!0,interval_ms:500,configured_interval_ms:500,watched_files:148,rsc_rev:12,skin_rev:3,client_rev:7,reload_count:6,failed_reload_count:0,last_reload_ms:18,last_changed_files:["code/modules/shuttle/engine.dm"],recompiled_procs:["/obj/machinery/shuttle/engine/process"],total_procs_reloaded:14,total_assets_reloaded:3,errors:[]},mt=new Map,pn={ticks:{count:120,mean_ms:12.8},phases_ms:{vm:71,gc:8,view:16,input:4,hot_reload:1},top_procs:[{name:"/datum/controller/master/Loop",calls:120,self_ms:520,total_ms:780,share_pct:54},{name:"/datum/controller/subsystem/atmos/fire",calls:60,self_ms:310,total_ms:385,share_pct:32}],top_natives:[{name:"view",calls:2160,total_ms:48,share_pct:62},{name:"get_dist",calls:5490,total_ms:16,share_pct:21}]},Sr=(e,{method:t="GET",query:r={},body:a={}})=>{let i=a;if(e.startsWith("atelier/"))return yr(e.slice(8),r,i);if(e==="instances"){if(t==="POST"){let l=Object.assign(xr("preview-"+ ++Ft,String(i.name)),i);return pt.push(l),l}return pt.forEach(ln),structuredClone(pt)}if(e.startsWith("dev/")){if(e==="dev/replays")return[Tt,Lt?Vt:kr,{kind:"deterministic",status:"final",path:"audit.dmreplay",size_bytes:2048}];if(e==="dev/replays/verify")return{passed:!0,elapsed_ms:47,exit_code:0,stderr:"[demo] 40 checkpoints"};let l=String(r.instance??i.instance_id??Re.id);mt.has(l)||mt.set(l,{hot:structuredClone(_r),active:!1});let m=mt.get(l);if(e.endsWith("toolchain"))return Object.fromEntries(["dmrun-lsp","dmrun-dap","dmrun-pack","./dm"].map(f=>[f,{available:!0}]));if(e.endsWith("hot-reload"))return t==="POST"&&(m.hot.reload_count++,m.hot.total_procs_reloaded++,m.hot.rsc_rev++),m.hot;if(e.endsWith("/start")&&(m.active=!0),e.endsWith("/stop")&&(m.active=!1),r.format==="chrome")return{traceEvents:[{ph:"X",name:"world.tick",pid:1,tid:1,ts:0,dur:12800}]};if(e.includes("/profile/"))return{...pn,active:m.active}}let[,n,...p]=e.split("/"),o=p.join("/"),c=pt.find(l=>l.id===decodeURIComponent(n));if(!c)throw Error(Fe("missing"));if(p[0]==="incidents"){let l=vr.get(n)??[];if(!p[1])return l.slice();if(p[1]==="capture"&&t==="POST")return l.unshift({id:String(++Ft),captured_unix_ms:Date.now(),tick:c.runtime.telemetry?.tick??0,spike_ms:99,budget_ms:50,trigger_reason:"manual",client_count:26}),vr.set(n,l),{ok:!0};let m=l.find(f=>f.id===p[1]);if(!m)throw Error(Fe("missing"));return{manifest:m,ticks:[{tick:m.tick-1,vm_ms:22,gc_ms:1,view_ms:9,input_ms:0},{tick:m.tick,vm_ms:71,gc_ms:8,view_ms:16,input_ms:4}],heap_summary:{total_objs:24910,live_lists:1506,gc_pending:47,gc_collecting:9,top_types:[["/turf/open/floor",10481],["/obj/item",3245]]},stacks_folded:`tick;vm;/mob/Life 52000
tick;vm;/datum/controller/subsystem/atmos/fire 19000`}}if(o==="replay/recover"&&t==="POST"){let l=!Lt&&c===Re;return l&&(Lt=!0),{recovered:l?[{name:Vt.name,incomplete:!0,discarded_tail_bytes:38}]:[],skipped:0,errors:[]}}if(o==="replays")return[Tt];if(/^replay\/(archives|config|delete)$/.test(o)){let l=c._rc??={enabled:!0,record_hz:5,keyframe_secs:15,max_disk_mib:4096,max_rounds:50,publish_after_round_end:!0,include_chat:!0,include_statpanel:!0};o==="replay/config"&&t==="POST"&&Object.assign(l,i);let m={archive_count:1,archive_bytes:Tt.size_bytes,pending_count:0,pending_bytes:0,total_bytes:Tt.size_bytes,max_disk_mib:l.max_disk_mib,max_rounds:l.max_rounds,disk_available_bytes:336e9};return o==="replay/archives"?{items:[{...Tt,published:l.publish_after_round_end}],storage:m,config:l}:o==="replay/delete"?{deleted:!0,id:i.id,storage:m}:{recording:ut.has(n),ticks:0,bytes:0,config:l,storage:m}}if(o.startsWith("hot-reload/")){let l=mt.get(n)??(mt.set(n,{hot:structuredClone(_r),active:!1}),mt.get(n));return o==="hot-reload/config"&&t==="POST"?Object.assign(l.hot,i):o==="hot-reload/trigger"?l.hot.reload_count++:o==="hot-reload/reload-client"&&l.hot.client_rev++,{...l.hot,enabled:c.hot_reload}}if(o==="prewarm-next-round"&&Gt.add(n),o==="replay/start"&&ut.set(n,Date.now()),o==="replay/stop"&&ut.delete(n),o==="replay/status"){let l=Math.floor((Date.now()-(ut.get(n)??Date.now()))/50);return{recording:ut.has(n),ticks:l,bytes:l*128,recovered:Lt&&c===Re?[Vt]:[]}}if(!o)return t==="DELETE"?pt.splice(pt.indexOf(c),1):t==="PUT"&&Object.assign(c,i),c;if(["start","restart","stop"].includes(o)){Gt.delete(n),ut.delete(n);let l=c.runtime.deployment;o==="start"&&l?.phase==="prepared_offline"&&(c.runtime.previous_commit=c.runtime.git_commit,c.runtime.git_commit=l.candidate_commit,c.runtime.deployment={...l,phase:"active",candidate_commit:void 0,last_success_ms:Date.now()}),c.runtime.state=o==="stop"?"stopped":"running",c.runtime.started_at_ms=Date.now(),c.runtime.pending_deploy=!1}else if(o==="deploy"&&c.runtime.state==="stopped"&&i.mode==="manual")c.runtime.deployment={rollback_count:0,...c.runtime.deployment,phase:"prepared_offline",blocked:void 0,candidate_commit:"f41d313"};else if(o==="deploy-round-end"||o==="cancel-deploy"){let l=o==="deploy-round-end";c.runtime.pending_deploy=l,c.runtime.deployment={rollback_count:0,...c.runtime.deployment,phase:l?"waiting":"cancelled",blocked:l?"players":void 0,candidate_commit:l?"f41d313":void 0}}else if(o==="git/sync"||o==="git/rollback"){let l=c.runtime,m=l.git_commit;return l.git_commit=o.endsWith("sync")?(++Ft*745693).toString(16).padStart(7,"0"):l.previous_commit,l.previous_commit=m,l.last_pull_at_ms=Date.now(),c.test_merges.filter(f=>f.enabled).forEach(f=>{f.last_status="merged",f.commit_sha=l.git_commit}),{commit:l.git_commit,previous_commit:m,branch:c.branch,changed_files:["code/world.dm"],message:Fe("done"),has_conflicts:!1}}else if(o.startsWith("test-merges")){let l=Number(p[1]??i.pr_number),m=c.test_merges.find(f=>f.pr_number===l);if(t==="DELETE"&&m)c.test_merges.splice(c.test_merges.indexOf(m),1);else if(t==="PATCH"&&m)Object.assign(m,i);else{if(m)throw Error(Fe("duplicate"));c.test_merges.push({pr_number:l,title:String(i.title??""),enabled:!0,last_status:"pending",last_message:""})}}else{if(o==="configs")return Rt.map(l=>({path:l,exists:!0}));if(o==="configs/file"){let l=String(r.path??i.path),m=n+"/"+l,f=l.endsWith(".json"),u=String(i.raw??wr.get(m)??dn[Rt.indexOf(l)]??""),y={path:l,raw:u,entries:cn(u,f),format:f?"json":"ss13_txt",size_bytes:new TextEncoder().encode(u).length,modified_ms:Date.now()};return t==="PUT"?(wr.set(m,u),{...y,backup_path:"backups/"+m+".bak"}):y}else if(o==="logs")return[{ts:Date.now(),stream:"stdout",line:"[world] NovaSector station initialized"},{ts:Date.now(),stream:"runtime.log",line:"[INFO] Round controller ready"}]}return c};var un={title:["权限、多令牌与审计日志","Access Tokens & Audit Log"],identity:["当前登录身份","Current Session Identity"],roleOwner:["服主 (Owner)","Owner"],roleOperator:["运维 / 副服主 (Operator)","Operator"],roleModerator:["管理 / 巡查 (Moderator)","Moderator"],roleDeveloper:["开发 / 美工 (Developer)","Developer"],roleViewer:["只读观察 (Viewer)","Viewer"],descOwner:["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。","Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],descOperator:["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。","Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],descModerator:["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。","Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],descDeveloper:["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。","Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],descViewer:["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。","Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],issueTitle:["签发新访问令牌","Issue New Access Token"],label:["令牌名称 / 成员备注","Token label / member"],labelPh:["例如：副服主-小明 / 巡查组-回放","e.g. Co-Host Alice / Mod Team"],role:["角色权限","Role"],expiry:["有效期","Expiration"],expNever:["永不过期","Never expires"],exp24h:["24 小时","24 hours"],exp7d:["7 天","7 days"],exp30d:["30 天","30 days"],exp90d:["90 天","90 days"],scope:["实例访问范围（不勾选 = 全部实例）","Instance scope (unchecked = all instances)"],allInstances:["全部实例","All instances"],issueBtn:["生成令牌","Generate Token"],secretTitle:["新令牌已生成（仅展示这一次，请立即复制保存）","Token Created (Shown Once — Copy Now)"],tokenSecret:["访问令牌 (Token)","Access Token"],directLogin:["网页一键直登链接","One-Click Web Login URL"],clientHint:["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。","Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],dismiss:["我已保存","Done"],tokensTitle:["已签发令牌列表","Issued Access Tokens"],emptyTokens:["尚未签发子令牌。当前仅使用主服主令牌（root）。","No scoped tokens issued yet. Only the master root token is active."],statusActive:["有效","Active"],statusRevoked:["已吊销","Revoked"],statusExpired:["已过期","Expired"],rotate:["轮换密钥","Rotate"],revoke:["吊销","Revoke"],restore:["恢复启用","Re-enable"],remove:["删除","Delete"],confirmRevoke:["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。","Revoke token '{label}' immediately? Existing sessions using it will be blocked."],confirmRotate:["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。","Rotate secret for '{label}'? The previous token will stop working immediately."],confirmDelete:["确定永久删除令牌记录「{label}」吗？","Permanently delete token record '{label}'?"],usageInfo:["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}","{n} uses · last IP: {ip} · last used: {at}"],neverUsed:["尚未使用","Never used"],expiresAt:["到期: {at}","Expires: {at}"],auditTitle:["操作审计日志","Audit Log"],auditEmpty:["暂无符合条件的审计记录。","No matching audit entries."],filterRole:["按角色筛选","Role"],filterInst:["按实例筛选","Instance"],filterQuery:["搜索操作 / 人员 / 路径","Search action / actor / path"],allRoles:["全部角色","All roles"],noAccess:["当前角色无权查看令牌或审计日志。","Your role does not have access to tokens or audit logs."],demoNote:["演示模式下权限管理为本地模拟预览。","Access control is read-only in demo mode."],copied:["已复制到剪贴板","Copied to clipboard"]};function B(e,t){let r=un[e];if(!r)return d(e,t);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?i.replace(/\{(\w+)\}/g,(n,p)=>String(t[p]??n)):i}var Cr=["owner","operator","moderator","developer","viewer"];function ft(e){switch(e){case"owner":return B("roleOwner");case"operator":return B("roleOperator");case"moderator":return B("roleModerator");case"developer":return B("roleDeveloper");case"viewer":return B("roleViewer");default:return e||"—"}}function $t(e){let t="desc"+e.slice(0,1).toUpperCase()+e.slice(1);return B(t)}function Ot(e){return e==="owner"||e==="operator"?"ok":e==="moderator"||e==="developer"?"amber":""}function Kt(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Rr(e){let t=e.can("manage_access"),r=e.can("view_audit"),a=re();e.root.append(a);let i=e.info.principal;if(i){let u=i.allowed_instances?.length?i.allowed_instances.join(", "):B("allInstances");a.append(ee("",L(s("h2","",B("identity")),K(ft(i.role),Ot(i.role)),N(i.label+" ("+i.token_id+")")),D($t(i.role)),L(D(B("scope").split("（")[0]+":"),N(u))))}if(!t&&!r){a.append(ee("",D(B("noAccess"))));return}if(A.demo){a.append(ee("",D(B("demoNote"))));return}let n=s("div","access-reveal-wrap");n.hidden=!0,a.append(n);function p(u,y){let M=`${location.origin+location.pathname}?token=${encodeURIComponent(u)}`,S=te(u);S.readOnly=!0;let v=te(M);v.readOnly=!0,n.hidden=!1,n.replaceChildren(s("section","panel access-secret-card",L(s("strong","",B("secretTitle")),K(ft(y.role),Ot(y.role)),N(y.label)),J(B("tokenSecret"),L(S,$(d("copy"),()=>{Xe(u),Y(B("copied"))},"primary"))),J(B("directLogin"),L(v,$(d("copy"),()=>{Xe(M),Y(B("copied"))}))),D(B("clientHint")),L($(B("dismiss"),()=>{n.hidden=!0,n.replaceChildren()})))),n.scrollIntoView({behavior:"smooth",block:"nearest"})}if(t){let u=te();u.placeholder=B("labelPh"),u.maxLength=80;let y=pe(Cr.map(R=>[R,ft(R)]),"operator"),g=D($t(y.value));y.onchange=()=>{g.textContent=$t(y.value)};let M=pe([["0",B("expNever")],["24",B("exp24h")],["168",B("exp7d")],["720",B("exp30d")],["2160",B("exp90d")]],"720"),S=new Set,v=L();for(let R of e.instances){let x=te("","checkbox");x.onchange=()=>{x.checked?S.add(R.id):S.delete(R.id)},v.append(s("label","check",x,`${R.name} (${R.id})`))}e.instances.length||v.append(D(B("allInstances")));let O=re(),k=$(B("issueBtn"),async()=>{let R=u.value.trim();if(!R){u.focus();return}let x=Number(M.value)||0,h=await A.request("access/tokens",{method:"POST",body:{label:R,role:y.value,allowed_instances:[...S],expires_in_hours:x>0?x:null},signal:e.signal});u.value="",p(h.token,h.record),Y(d("done")),await C(),r&&await f()},"primary");a.append(s("div","access-grid",ee("",s("h3","",B("issueTitle")),ye(s("label","field",s("span","",B("label")),u),s("label","field",s("span","",B("role")),y),s("label","field",s("span","",B("expiry")),M)),g,s("div","field",s("span","",B("scope")),v),L(k)),ee("",s("div","row panel-head",s("h3","",B("tokensTitle")),U("refresh",C,"text-btn")),O)));async function C(){let R=await A.request("access/tokens",{signal:e.signal});if(e.signal.aborted)return;let x=R.tokens??[];if(!x.length){O.replaceChildren(D(B("emptyTokens")));return}O.replaceChildren(...x.map(h=>{let T=h.status==="active"?"statusActive":h.status==="revoked"?"statusRevoked":"statusExpired",P=h.status==="active"?"ok":h.status==="revoked"?"bad":"amber",Z=h.allowed_instances.length?h.allowed_instances.join(", "):B("allInstances"),ne=h.use_count>0?B("usageInfo",{n:h.use_count,ip:h.last_used_ip||"—",at:Kt(h.last_used_at_ms)}):B("neverUsed"),I=h.expires_at_ms?B("expiresAt",{at:Kt(h.expires_at_ms)}):B("expNever"),q=$(B("rotate"),async()=>{if(!await Se(B("confirmRotate",{label:h.label}),{signal:e.signal}))return;let W=await A.request("access/tokens/"+encodeURIComponent(h.id)+"/rotate",{method:"POST",signal:e.signal});p(W.token,W.record),Y(d("done")),await C(),r&&await f()}),H=h.revoked?$(B("restore"),async()=>{await A.request("access/tokens/"+encodeURIComponent(h.id),{method:"PATCH",body:{revoked:!1},signal:e.signal}),Y(d("done")),await C(),r&&await f()}):$(B("revoke"),async()=>{await Se(B("confirmRevoke",{label:h.label}),{danger:!0,signal:e.signal})&&(await A.request("access/tokens/"+encodeURIComponent(h.id)+"/revoke",{method:"POST",signal:e.signal}),Y(d("done")),await C(),r&&await f())},"danger"),b=$(B("remove"),async()=>{await Se(B("confirmDelete",{label:h.label}),{danger:!0,signal:e.signal})&&(await A.request("access/tokens/"+encodeURIComponent(h.id),{method:"DELETE",signal:e.signal}),Y(d("done")),await C(),r&&await f())},"text-btn");return s("div","record access-token-row",L(s("strong","",h.label),K(ft(h.role),Ot(h.role)),K(B(T),P),N(h.token_prefix),N(Z)),D(`${ne} · ${I}`),L(q,H,b))}))}ae(C)}let o=s("div","stack audit-scroll"),c=pe([["",B("allRoles")],...Cr.map(u=>[u,ft(u)])],""),l=pe([["",B("allInstances")],...e.instances.map(u=>[u.id,u.name])],""),m=te("","search");m.placeholder=B("filterQuery");async function f(){if(!r)return;let u=await A.request("access/audit",{query:{limit:150,role:c.value||void 0,instance:l.value||void 0,action:m.value.trim()||void 0},signal:e.signal});if(e.signal.aborted)return;let y=u.entries??[];if(!y.length){o.replaceChildren(D(B("auditEmpty")));return}o.replaceChildren(...y.map(g=>{let M=g.status>=500?"bad":g.status===403?"amber":g.status>=400?"bad":"ok";return s("div","audit-row",L(N(Kt(g.ts_ms)),K(String(g.status),M),K(ft(g.role),Ot(g.role)),s("strong","",g.actor_label),N(g.ip),N(`${g.method} ${g.action}`),g.instance_id&&K(g.instance_id)),D(g.path+(g.detail?` — ${g.detail}`:"")))}))}r&&(c.onchange=()=>ae(f),l.onchange=()=>ae(f),m.onkeydown=u=>{u.key==="Enter"&&ae(f)},a.append(ee("",s("div","row panel-head",s("h3","",B("auditTitle")),U("refresh",f,"text-btn")),s("div","form-grid-3",s("label","field",s("span","",B("filterRole")),c),s("label","field",s("span","",B("filterInst")),l),s("label","field",s("span","",B("filterQuery")),m)),o)),ae(f))}function Be(e){let t=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(t)&&!/^[a-z]:/i.test(t))return t;let r=t.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(r.startsWith("//")?"/":"")+r.replace(/\/{2,}/g,"/")}var mn=[2],fn=[2,1,4,8],hn=[2,1,4,8,6,10,5,9];function Nt(e){return e===8?hn:e===4?fn:mn}function Tr(e,t,r,a){return e+a*t+r}function Jt(e,t,r,a){return{x:e%t*r,y:Math.floor(e/t)*a,width:r,height:a}}function Ar(e,t,r){let a=Array.from({length:e},(i,n)=>n);return r&&a.push(...a.slice(1,-1).reverse()),a.map(i=>({frame:i,ms:(t[i]>0?t[i]:1)*100}))}function Qt(e,t,r,a,i,n){if(a<0||a>=t||i<0||i>=r)return 0;let p=i*t+a,o=e.slice(p*4,p*4+4);if(o.every((f,u)=>f===n[u]))return 0;let c=[p];e.set(n,p*4);let l=0;function m(f){o.every((u,y)=>u===e[f*4+y])&&(e.set(n,f*4),c.push(f))}for(;c.length;){let f=c.pop();l++,f%t&&m(f-1),f%t<t-1&&m(f+1),f>=t&&m(f-t),f<t*(r-1)&&m(f+t)}return l}function Pr(e,t,r,a){let i=[],n=Math.abs(r-e),p=-Math.abs(a-t),o=Math.sign(r-e),c=Math.sign(a-t),l=n+p;for(;;){if(i.push([e,t]),e===r&&t===a)return i;let m=l*2;m>=p&&(l+=p,e+=o),m<=n&&(l+=n,t+=c)}}var It=class{past=[];future=[];get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(t){this.past.push(t),this.past.length>30&&this.past.shift(),this.future=[]}undo(t){if(this.past.length)return this.future.push(t),this.past.pop()}redo(t){if(this.future.length)return this.past.push(t),this.future.pop()}};function Mr(e,t,r,a){let i=(n,p)=>Math.max(0,Math.min(p-1,Math.floor(n*p)));return{x:1+i(e,r),y:a-i(t,a)}}function Er(e,t,r,a){return{left:100*(e-.5)/r,top:100*(a-t+.5)/a}}function Dr(e,t){let r=e?e.split(`
`):[],a=t?t.split(`
`):[],i=[],n=0,p=0,o=r.length,c=a.length;for(;n<o&&p<c&&r[n]===a[p];)i.push({kind:"same",text:r[n++]}),p++;for(;o>n&&c>p&&r[o-1]===a[c-1];)o--,c--;let l=o-n,m=c-p,f=m+1,u=n,y=p,g=l*m<=1e6?new Uint32Array((l+1)*f):null;if(g)for(let M=l-1;M>=0;M--)for(let S=m-1;S>=0;S--){let v=M*f+S;g[v]=r[u+M]===a[y+S]?1+g[v+f+1]:Math.max(g[v+1],g[v+f])}for(;n<o||p<c;){let M=(n-u)*f+p-y;n<o&&p<c&&r[n]===a[p]?(i.push({kind:"same",text:r[n++]}),p++):n<o&&(p===c||!g||g[M+f]>=g[M+1])?i.push({kind:"remove",text:r[n++]}):i.push({kind:"add",text:a[p++]})}for(;n<r.length;n++)i.push({kind:"same",text:r[n]});return i}function Yt(e,t,r){let{x:a,y:i,width:n,height:p}=Jt(r,e.cols,e.width,e.height),o=new Uint8ClampedArray(n*p*4);for(let c=0;c<p;c++){let l=((i+c)*t.width+a)*4;o.set(t.data.subarray(l,l+n*4),c*n*4)}return{data:o,width:n,height:p}}function jt(e,t,r,a){let{x:i,y:n,width:p,height:o}=Jt(r,e.cols,e.width,e.height);for(let c=0;c<o;c++)t.data.set(a.data.subarray(c*p*4,(c+1)*p*4),((n+c)*t.width+i)*4)}function Lr(e,t,r,a){let i=0,n=r.map(m=>{let f=i;return i+=m.dirs*m.frames,{...m,first_slot:f}}),p=Math.min(Math.max(1,e.cols),i),o=Math.ceil(i/p),c={...e,states:n,cols:p,rows:o,sheet_width:p*e.width,sheet_height:o*e.height},l={width:c.sheet_width,height:c.sheet_height,data:new Uint8ClampedArray(c.sheet_width*c.sheet_height*4)};return c.states.forEach((m,f)=>{let u=e.states[f];if(u)for(let y=0;y<m.frames;y++)for(let g=0;g<Math.min(u.dirs,m.dirs);g++){let M=y+ +(a?.state===f&&y>=a.frame);M<u.frames&&jt(c,l,m.first_slot+y*m.dirs+g,Yt(e,t,u.first_slot+M*u.dirs+g))}}),{sheet:c,pixels:l}}function ht(e,t){let r=s("canvas");return r.width=e,r.height=t,r.getContext("2d").imageSmoothingEnabled=!1,r}function $e(e,t){let r=e.getContext("2d"),a=r.createImageData(t.width,t.height);a.data.set(t.data),r.putImageData(a,0,0)}function gn(e){let t=r=>parseInt(e.slice(r,r+2),16);return[t(1),t(3),t(5),255]}function Or(e,t,r=3){return"#"+Array.from(e.subarray(t,t+r),a=>a.toString(16).padStart(2,"0")).join("")}var Ir=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],Zt=new Map;function Nr(e,t){let r=te("icons/new.dmi"),a=te("idle"),i=ge(32,1,512),n=ge(32,1,512),p=pe(["1","4","8"]),o=ge(1,1,128);r.required=i.required=n.required=o.required=!0,r.pattern=".+\\.[dD][mM][iI]";let c=Ve("newDmi",kt("create",[J("path",r),J("stateName",a),ye(J("width",i),J("height",n),J("dirs",p),J("frames",o))],async()=>{if(i.valueAsNumber*n.valueAsNumber*Number(p.value)*o.valueAsNumber>16777216)throw Error(d("invalid"));let l=Be(r.value);if((await A.request("atelier/dmi/tree",{query:{q:l,limit:500},wrap:"files",signal:t})).some(f=>Be(f.path).toLowerCase()===l.toLowerCase()))throw Error(d("duplicate"));await A.request("atelier/dmi/create",{method:"POST",signal:t,body:{path:l,width:i.valueAsNumber,height:n.valueAsNumber,initial_state:a.value,dirs:Number(p.value),frames:o.valueAsNumber}}),c.close(),await e(l)}))}async function bn(e,t){let r=await A.request("atelier/dmi/meta",{query:{path:e},signal:t,wrap:"meta"}),a=new Image;a.src=A.demo?gr(e):ar(e,A.token),await a.decode(),t.throwIfAborted();let i=ht(a.naturalWidth,a.naturalHeight),n=i.getContext("2d");return n.drawImage(a,0,0),{sheet:r,pixels:n.getImageData(0,0,i.width,i.height),history:new It,state:0,frame:0,dir:0,dirty:!1}}async function jr(e,t,r,a){let i=(A.demo?"demo:":"live:")+r,n=Zt.get(i)??await bn(r,a);a.throwIfAborted();let{width:p,height:o}=n.sheet,c=()=>n.sheet.states[n.state],l=(w=n.frame)=>Tr(c().first_slot,c().dirs,n.dir,w),m=(w=n.frame)=>Yt(n.sheet,n.pixels,l(w)),f=()=>{n.dirty=!0,Zt.set(i,n),u.textContent=r+" *"},u=N(r),y=L(),g=L(),M=re(),S=s("div","frames"),v=ht(p,o),O=s("div","pixel-layers"),k=s("div","pixel-board"),C=ht(p,o),R=ht(p,o),x=s("div","pixel-grid"),h=N("—"),T=re(),P=re(),Z=new Map,ne=te(Ir[0],"color"),I=ge(8,1,24);I.type="range",I.setAttribute("aria-label",d("zoom"));let q=N("8×"),H=()=>c(),b="pencil",W=!1,F=!1,oe=!0,z=!0,ie=0,ue=0,we=0,be;v.tabIndex=0,v.setAttribute("aria-label",d("editor")),C.setAttribute("aria-label",d("animation"));function ze(w=!1){return{state:n.state,dir:n.dir,frame:n.frame,cell:w?{...n.pixels,width:n.pixels.width,height:n.pixels.height,data:n.pixels.data.slice()}:m(),sheet:w?structuredClone(n.sheet):void 0}}function qe(w=!1){n.history.push(ze(w)),f()}function Ke(w){let E=w?n.history.redoTarget:n.history.undoTarget;if(!E)return;E.sheet||(n.state=E.state,n.frame=E.frame,n.dir=E.dir);let Q=ze(!!E.sheet),me=w?n.history.redo(Q):n.history.undo(Q);n.state=me.state,n.frame=me.frame,n.dir=me.dir,me.sheet?(n.sheet=me.sheet,n.pixels=me.cell):jt(n.sheet,n.pixels,l(),me.cell),f(),Ae()}function De(w){b=w;for(let[E,Q]of Z)Q.classList.toggle("selected",E===b),Q.setAttribute("aria-pressed",String(E===b))}for(let w of["pencil","eraser","fill","dropper"]){let E=U(w,()=>De(w));g.append(E),Z.set(w,E)}let yt=ke("mirror",!1,w=>{W=w});De(b),g.append(yt,U("undo",()=>Ke(!1)),U("redo",()=>Ke(!0)));function Je(){let w=Number(I.value);O.style.width=p*w+"px",O.style.height=o*w+"px",x.style.backgroundSize=w+"px "+w+"px",x.hidden=!oe||w<3,q.textContent=w+"×"}I.oninput=Je;let He=255;ne.oninput=()=>{He=255},O.append(R,v,x),k.append(O);function Ue(w=!1){if($e(v,m()),R.hidden=!F||H().frames<2,R.hidden||$e(R,m((n.frame+H().frames-1)%H().frames)),w){let E=S.children[n.frame]?.querySelector("canvas");E&&$e(E,m())}else for(let[E,Q]of Array.from(S.querySelectorAll("canvas")).entries())$e(Q,m(E));z||$e(C,m())}function Te(){if(clearTimeout(ue),a.aborted)return;if(!z){$e(C,m());return}let w=Ar(H().frames,H().delays,H().rewind),E=w[ie%w.length];$e(C,m(E.frame)),ue=window.setTimeout(()=>{if(ie=(ie+1)%w.length,!ie&&++we>=H().loop_count&&H().loop_count>0){z=!1,vt.textContent=d("play");return}Te()},E.ms)}let vt=U("stopPlay",()=>{z=!z,we=0,vt.textContent=d(z?"stopPlay":"play"),Te()});a.addEventListener("abort",()=>clearTimeout(ue),{once:!0});function Le(w,E){qe(!0),Object.assign(n,Lr(n.sheet,n.pixels,w,E)),n.dir=Math.min(n.dir,H().dirs-1),n.frame=Math.min(n.frame,H().frames-1),Ae()}function nt(){let w=te(),E=pe(["1","4","8"]),Q=Ve("newState",kt("add",[J("stateName",w),J("dirs",E)],()=>{if(n.sheet.states.some(me=>me.name===w.value))throw Error(d("duplicate"));Le([...n.sheet.states,Dt(w.value,Number(E.value))]),n.state=n.sheet.states.length-1,n.dir=n.frame=0,Ae(),Q.close()}))}function Ae(){y.replaceChildren(...n.sheet.states.map((le,fe)=>{let he=(le.name||d("blankState"))+" · "+le.dirs+"×"+le.frames,Ce=$(he,()=>{n.state=fe,n.frame=n.dir=0,Ae()},fe===n.state?"selected":"");return Ce.title=he,Ce}),U("newState",nt));let w=pe(["1","4","8"],String(H().dirs)),E=ge(H().delays[n.frame]??1,.01);E.step="any",w.onchange=()=>{let le=structuredClone(n.sheet.states);le[n.state].dirs=Number(w.value),Le(le)},E.onchange=()=>{!E.value||!E.reportValidity()||(qe(!0),H().delays[n.frame]=E.valueAsNumber,Te())};let Q={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};M.replaceChildren(J("dirs",w),L(...Nt(H().dirs).map((le,fe)=>$(Q[le]+" "+le,()=>{n.dir=fe,Ae()},fe===n.dir?"selected":"")))),S.replaceChildren(...Array.from({length:H().frames},(le,fe)=>{let he=$("",()=>{n.frame=fe,Ae()},fe===n.frame?"selected":""),Ce=ht(p,o);return he.title=d("frame",{n:fe+1}),he.setAttribute("aria-label",he.title),he.append(Ce,N(fe+1)),he}));let me=U("delFrame",()=>{let le=structuredClone(n.sheet.states),fe=le[n.state];fe.frames--,fe.delays.splice(n.frame,1),Le(le,{state:n.state,frame:n.frame})});me.disabled=H().frames===1,P.replaceChildren(J("delay",E),ke("rewind",H().rewind,le=>{qe(!0),H().rewind=le,ie=0,Te()}),L(U("addFrame",()=>{let le=structuredClone(n.sheet.states);le[n.state].frames++,le[n.state].delays.push(1),Le(le)}),me)),ie=n.frame,we=0,Ue(),Te(),Je()}function at(w){let E=v.getBoundingClientRect();return{x:Math.min(p-1,Math.max(0,Math.floor((w.clientX-E.left)*p/E.width))),y:Math.min(o-1,Math.max(0,Math.floor((w.clientY-E.top)*o/E.height)))}}function Oe(w,E,Q){h.textContent="("+E+", "+Q+")  "+Or(w.data,(Q*p+E)*4,4).toUpperCase()}function Qe(w,E){if(!be)return;let{cell:Q}=be,[me,le,fe]=gn(ne.value),he=b==="eraser"?[0,0,0,0]:[me,le,fe,He];if(b==="fill")Qt(Q.data,p,o,w,E,he),W&&Qt(Q.data,p,o,p-1-w,E,he);else for(let[Ce,_]of Pr(be.x,be.y,w,E))Q.data.set(he,(_*p+Ce)*4),W&&Q.data.set(he,(_*p+p-1-Ce)*4);be.x=w,be.y=E,jt(n.sheet,n.pixels,l(),Q),Ue(!0),Oe(Q,w,E)}v.onpointerdown=w=>{if(w.button!==0||be)return;let{x:E,y:Q}=at(w),me=m();if(v.focus(),Oe(me,E,Q),b==="dropper"){ne.value=Or(me.data,(Q*p+E)*4),He=me.data[(Q*p+E)*4+3];return}qe(),v.setPointerCapture(w.pointerId),be={id:w.pointerId,x:E,y:Q,cell:me},Qe(E,Q)},v.onpointermove=w=>{let{x:E,y:Q}=at(w);be?.id===w.pointerId&&b!=="fill"?Qe(E,Q):Oe(be?.cell??m(),E,Q)},v.onlostpointercapture=()=>{be=void 0},v.onpointerup=w=>{v.hasPointerCapture(w.pointerId)&&v.releasePointerCapture(w.pointerId)},window.addEventListener("keydown",w=>{if(document.querySelector("dialog[open]")||w.target instanceof Element&&w.target.closest("input,textarea,select,[contenteditable]"))return;let E=w.key.toLowerCase();if(w.ctrlKey||w.metaKey){(E==="z"||E==="y")&&(w.preventDefault(),Ke(E==="y"||w.shiftKey));return}let Q={b:"pencil",e:"eraser",g:"fill",i:"dropper"};Q[E]&&De(Q[E]),E==="m"&&yt.querySelector("input").click()},{signal:a}),T.append(C,vt,S,P);let Ye=e.instances.filter(w=>w.runtime.state==="running"),We=pe(Ye.map(w=>[w.id,w.name]));async function wt(w){let E=ht(n.pixels.width,n.pixels.height);$e(E,n.pixels);let Q={path:r,width:p,height:o,states:n.sheet.states,png_base64:E.toDataURL("image/png").split(",")[1],...w&&{live_push_target:We.value}},me=n.history.undoTarget,le=We.value,fe=We.selectedOptions[0]?.text,he=await A.request("atelier/dmi/save",{method:"POST",body:Q,signal:a,wrap:"result"});if(n.history.undoTarget===me&&(Zt.delete(i),n.dirty=!1,u.textContent=r),Y(d("saved")+" · "+r),w)try{he.live_push||await A.request("dev/hot-reload",{method:"POST",body:{instance_id:le,paths:[r]},signal:a}),Y(d("pushSent",{name:fe}))}catch(Ce){throw Error(d("partialPush",{error:String(Ce)}))}}let ot=U("push",()=>wt(!0));ot.disabled=!Ye.length;let Ze=L(...Ir.map(w=>{let E=$("",()=>{ne.value=w,He=255},"swatch");return E.style.backgroundColor=w,E.title=d("color")+" "+w,E.setAttribute("aria-label",E.title),E})),it=ee("states",y);e.root.querySelector(".rail")?.append(it),a.addEventListener("abort",()=>it.remove(),{once:!0}),t.append(u,s("div","pixel-layout",ee("editor",g,k,L(J("zoom",I),q,ke("grid",!0,w=>{oe=w,Je()}),ke("onion",!1,w=>{F=w,Ue()})),L(J("color",ne),Ze),h),ee("animation",M,T)),L(U("saveDmi",()=>wt(!1),"primary"),J("selectInstance",We),ot)),n.dirty&&(u.textContent+=" *"),Ae()}var Br=(e,t)=>Math.max(1,Math.min(t,e));function zr(e,t,r,a,i,n){let p=Math.min(i,35),o=Math.min(n,23);return{path:e,z:a,width:p,height:o,x:Br(t-Math.floor(p/2),i-p+1),y:Br(r-Math.floor(o/2),n-o+1)}}async function qr(e,t,r,a){let i=await A.request("atelier/gags/config",{query:{path:r},wrap:"config",signal:a}),n=pe(i.states.map(k=>[k,k||d("blankState")])),p=pe(Nt(8).map(k=>String(k))),o=pe(["4","8","12"].map(k=>[k,k+"×"]),"8"),c=te(i.inferred_icon_path??""),l=ge(0),m=s("img","pixel-image"),f=re(),u=D("");m.alt=d("preview");let y=s("div","gags-stage",m),g=32,M=0;function S(){m.style.width=g*Number(o.value)+"px"}let v=Array.from({length:i.color_slots},(k,C)=>te(["#d19345","#f5d6a0","#65e6d3","#7099ba"][C%4],"color"));async function O(){let k=++M,C=await A.request("atelier/gags/render",{method:"POST",signal:a,wrap:"result",body:{config_path:r,icon_state:n.value,dir:Number(p.value),frame:l.valueAsNumber||0,icon_path:c.value||void 0,colors:v.map(R=>R.value)}});k!==M||a.aborted||(g=C.width,m.src="data:image/png;base64,"+C.png_base64,S(),u.textContent=C.missing_icon??"",f.replaceChildren(...C.layers.map(R=>L(K(d(R.found?"detected":"missing"),R.found?"ok":"bad"),N(R.layer_type),N(R.icon_state),N(R.blend_mode),N(R.applied_color)))))}for(let k of[n,p,c,l,...v])k.onchange=()=>ae(O);o.onchange=S,t.append(N(r),s("div","inspector-grid",ee("palette",J("path",c),ye(J("states",n),J("dirs",p),J("frames",l),J("zoom",o)),L(...v.map((k,C)=>J(d("color")+" "+(i.color_ids[C]??C+1),k))),U("random",async()=>{for(let k of v)k.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await O()})),ee("preview",y,u)),ee("layers",f)),await O()}async function Hr(e,t,r,a,i){let n=pe(["1"]),p=pe(["1","2","4","8"].map(I=>[I,I+"×"])),o=re(),c=N(""),l=re(D(d("tileHint"))),m=s("div","hit-list"),f=te("","search"),u=s("img","map-image"),y=s("div","map-pins"),g=s("div","map-sheet",u,y),M=s("div","map-viewport",g);u.draggable=!1,u.alt=d("dmm"),M.tabIndex=0;let S,v,O=[],k=0,C=0;function R(I,q,H,b){let W=Er(I,q,S.width,S.height),F=$("",()=>h(I,q),"pin"+(b?" focus":""));return F.style.left=W.left+"%",F.style.top=W.top+"%",F.title=H,F.setAttribute("aria-label",H),F}function x(){if(!S)return;let I=Number(n.value);y.replaceChildren(...O.filter(q=>q.z===I).map(q=>R(q.x,q.y,q.path+" ("+[q.x,q.y,q.z].join(",")+")",!1))),v?.z===I&&y.append(R(v.x,v.y,d("tile")+" "+[v.x,v.y,I].join(","),!0))}async function h(I,q,H=Number(n.value)){let b=++C;if(H!==Number(n.value)&&(n.value=String(H),await T(H)),b!==C||a.aborted)return;v={x:I,y:q,z:H},x();let W=await A.request("atelier/dmm/tile",{query:{path:r,x:I,y:q,z:H},signal:a,wrap:"tile"});b!==C||a.aborted||l.replaceChildren(N("("+[I,q,H].join(", ")+") · "+(W.key??"—")),...W.prefabs.map(F=>s("div","record",L(K(d(F.kind)),N(F.path)),...(F.vars??[]).map(oe=>N(oe.key+" = "+oe.value)))))}async function T(I){let q=++k,H=await A.request("atelier/dmm/summary",{query:{path:r,z:I},wrap:"summary",signal:a});q!==k||a.aborted||(S=H,n.replaceChildren(...S.z_levels.map(b=>new Option(String(b),String(b)))),n.value=String(S.z_level),u.src="data:image/png;base64,"+S.minimap_png_base64,c.textContent=S.width+" × "+S.height+" · Z "+S.z_level,o.replaceChildren(...S.legend.map(b=>{let W=s("i","legend-color");return W.style.backgroundColor=b.color,L(W,N(b.label),K(String(b.count)))})),x())}n.onchange=()=>{C++,v=void 0,l.replaceChildren(D(d("tileHint"))),ae(()=>T(Number(n.value)))},p.onchange=()=>{g.style.width=Number(p.value)*100+"%"};let P;g.onpointerdown=I=>{I.button!==0||I.target.closest("button")||!S||(g.setPointerCapture(I.pointerId),P={x:I.clientX,y:I.clientY,left:M.scrollLeft,top:M.scrollTop,moved:!1})},g.onpointermove=I=>{if(!P)return;let q=I.clientX-P.x,H=I.clientY-P.y;Math.hypot(q,H)>4&&(P.moved=!0),P.moved&&(M.scrollLeft=P.left-q,M.scrollTop=P.top-H)},g.onpointerup=I=>{if(!P)return;let q=P.moved;if(P=void 0,!q){let H=g.getBoundingClientRect(),b=Mr((I.clientX-H.left)/H.width,(I.clientY-H.top)/H.height,S.width,S.height);ae(()=>h(b.x,b.y))}},g.onpointercancel=()=>{P=void 0},M.onkeydown=I=>{if(!S||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(I.key))return;I.preventDefault();let q=(v?.x??1)+ +(I.key==="ArrowRight")-+(I.key==="ArrowLeft"),H=(v?.y??1)+ +(I.key==="ArrowUp")-+(I.key==="ArrowDown");ae(()=>h(Math.max(1,Math.min(S.width,q)),Math.max(1,Math.min(S.height,H))))};let Z=D(""),ne=kt("search",[J("mapSearch",f)],async()=>{if(!f.value.trim()){O=[],m.replaceChildren(),Z.textContent="",x();return}let I=await A.request("atelier/dmm/search",{query:{path:r,q:f.value,limit:200},signal:a,wrap:"result"});O=I.matches,Z.textContent=d("hits",{n:I.total_matches})+(I.truncated?" · "+O.length:""),x(),m.replaceChildren(...O.map(q=>$("("+[q.x,q.y,q.z].join(", ")+") "+q.path,async()=>{await h(q.x,q.y,q.z),y.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});t.append(N(r),ee("dmm",L(J("level",n),J("zoom",p),c,!A.demo&&U("editRegion",()=>{S&&i(zr(r,v?.x??Math.ceil(S.width/2),v?.y??Math.ceil(S.height/2),S.z_level,S.width,S.height))},"primary")),M),ye(ee("tile",l),ee("legend",o)),ee("mapSearch",ne,Z,m)),await T(1)}var Xt;async function Ur(e,t,r){Xt??=new Promise((i,n)=>{let p=document.createElement("script");p.services=lt.services;let o="?v=e495cce34c";p.src=lt.services.withBridgeToken(`./world.js${o}`),p.onload=p.onerror=()=>{p.remove(),p.mount?i(p.mount):(Xt=void 0,n(Error(d("error"))))},document.head.append(p)});let a=D(d("loading"));e.replaceChildren(a);try{let i=await Xt;t.aborted||i(e,t,r)}finally{a.remove()}}var Bt="world",Wr={};function Vr(e){e.initialTool&&(Bt=e.initialTool);let t=s("div",e.embedded?"embed-subtabs":""),r=s("div","atelier-layout"),a=e.embedded?null:s("h1","",d("atelier")),i=s("div","atelier-top row",a,t);e.root.append(i,r);let n=St(e.signal);window.addEventListener("dmrun-studio-lang-changed",()=>{a&&(a.textContent=d("atelier")),t.replaceChildren(Ct(["world","dmm","dmi","gags"],Bt,p))},{signal:e.signal});function p(o,c){n.abort(),n=St(e.signal),Bt=o;let l=n.signal;if(t.replaceChildren(Ct(["world","dmm","dmi","gags"],o,p)),r.className=o==="world"?"world-root":"atelier-layout",o==="world"){ae(()=>Ur(r,l,c));return}let m=s("aside","rail stack"),f=s("div","atelier-editor stack"),u=re(),y=te("","search");r.replaceChildren(m,f),m.append(s("h3","",d("paths")),J("search",y),u);let g=St(n.signal),M=0,S="",v=0;function O(C){g.abort(),g=St(n.signal),f.replaceChildren(),S=Wr[o]=C;for(let R of u.querySelectorAll("button"))R.classList.toggle("current",R.dataset.path===C);ae(()=>o==="dmm"?Hr(e,f,C,g.signal,R=>p("world",R)):(o==="dmi"?jr:qr)(e,f,C,g.signal))}async function k(){let C=++M,R=o==="dmi"?"dmi/tree":o+"/list",x=await A.request("atelier/"+R,{query:{q:Be(y.value),limit:500},wrap:o==="gags"?"configs":"files",signal:l});if(!(C!==M||l.aborted)){for(let h of x)h.path=Be(h.path);if(u.replaceChildren(...x.map(h=>{let T=U(h.name,()=>O(h.path),"file-choice");return T.title=h.path,T.dataset.path=h.path,T.classList.toggle("current",h.path===S),T})),!x.length){u.append(D(d("noAssets")));return}S||O(x.find(h=>h.path===Wr[o])?.path??x[0].path)}}o==="dmi"&&m.append(U("newDmi",()=>Nr(async C=>{y.value="",await k(),O(C)},n.signal))),y.oninput=()=>{clearTimeout(v),M++,v=window.setTimeout(()=>ae(k),150)},n.signal.addEventListener("abort",()=>clearTimeout(v),{once:!0}),ae(k)}p(Bt)}function Fr(e){return e.status==="partial"?[".dmrec.partial","amber"]:e.status==="recovered"?[".recovered.dmrec","ok"]:[e.kind==="visual"?".dmrec":".dmreplay",""]}function Gr(e=""){let t=new Map;for(let r of e.split(`
`)){let a=r.trimEnd(),i=a.lastIndexOf(" ");if(i<1)continue;let n=a.slice(0,i).split(";"),p=n.at(-1).trim();if(!p||p==="(vm_overhead)"||n[0]==="tick"&&n.length<=2)continue;let o=Number(a.slice(i+1));o>0&&Number.isFinite(o)&&t.set(p,(t.get(p)??0)+o)}return[...t].sort((r,a)=>a[1]-r[1]).slice(0,8)}function $r(e){let t=e?.next_round_standby??e?.warm_standby??e?.warmStandby??e?.prewarm_next_round??e?.next_round??e?.warm_standby_state,r=typeof t=="object"&&t?t.state??t.status??t.ready:t;return typeof r=="number"?["idle","warming","snapshotReady","liveReady","waitingVote"][r]??"missing":r==="waiting_vote"?"waitingVote":r==="snapshot"?"snapshotReady":r==="ready"?"liveReady":r===!0?"ready":r===!1?"idle":r||"missing"}function ve(e){if(e==null)return"—";if(e<1024)return e+" B";let t=e<1048576?1:e<1073741824?2:3;return(e/1024**t).toFixed(1)+[""," KiB"," MiB"," GiB"][t]}function zt(e){let t=Math.floor((e.duration_ms??0)/1e3),r=e.duration_ms==null?"":Math.floor(t/60)+":"+String(t%60).padStart(2,"0");return[e.map_name||e.header?.map_name||e.world_name||e.header?.world_name,r,ve(e.size_bytes??e.byte_len)].filter(Boolean).join(" · ")}function Kr(e,t){let r=encodeURIComponent(t.id??t.round_id??t.filename??""),a=new URL(e);a.pathname.endsWith("/")||(a.pathname+="/");let i=a.href,n=a.origin;function p(o,c){if(o)try{let l=o.startsWith("/")&&!o.startsWith("//")&&a.pathname!=="/"&&!o.startsWith(a.pathname)?o.slice(1):o,m=new URL(l,i);if(m.origin===n&&!m.username&&!m.password&&/^https?:$/.test(m.protocol))return m.href}catch{}return new URL(c,i).href}return{download:p(t.download_url||(t.path?.startsWith("/api/replays/")?t.path:void 0),"api/replays/"+r+"/file"),watch:p(t.watch_url,"?replay="+r)}}function er(e){let t=0,r=s("div","phase-bar"),a=L();return Object.entries(e??{}).forEach(([i,n],p)=>{let o=typeof n=="number"?n:n.total_ms,c=s("i","phase-"+p),l=i+" "+o+" ms";t+=o,c.style.flex=String(o),c.title=l,r.append(c),a.append(s("span","phase-label phase-"+p,l))}),{total:t,bar:r,labels:a}}function tt(e){return e instanceof Me&&e.status===404?d("unsupportedRound"):e instanceof Error?e.message:d("error")}var gt=e=>+e.toFixed(3);function yn(e){let{ticks:t,heap_summary:r}=e,a=re(),i=re();if(t?.length){let c=function(){let l=t[o.valueAsNumber],{bar:m,labels:f}=er({VM:gt(l.vm_ms),GC:gt(l.gc_ms),View:gt(l.view_ms),Input:gt(l.input_ms)}),u=d("roundTick",{n:l.tick});o.setAttribute("aria-valuetext",u),i.replaceChildren(L(K(u),f),m)};var p=c;let o=te("","range");o.setAttribute("aria-label",d("tickHistory")),o.min="0",o.max=String(t.length-1),o.value=o.max,o.oninput=c,c(),a.append(i),t.length>1&&a.append(s("label","tick-history",D(d("tickHistory")),o))}else a.append(D(d("missing")));let n=Gr(e.stacks_folded);return re(a,s("h4","",d("hotProcedures")+" · stacks.folded"),n.length?s("div","hot-procs",...n.map(([o,c])=>L(N(o),D(c/1e3+" ms")))):D(d("emptyStacks")),s("h4","",d("heapSummary")),r?L(K(d("objectsCount",{n:r.total_objs})),K(d("listsCount",{n:r.live_lists})),D(d("gcQueue",{pending:r.gc_pending,active:r.gc_collecting}))):D(d("missing")),r?.top_types?.length?L(...r.top_types.slice(0,5).map(([o,c])=>N(o+" × "+c))):null)}function qt(e,t){let r=e+"/incidents",a=s("div","replay-list",D(d("loading"))),i=re();i.setAttribute("aria-live","polite");let n=0,p=0,o="",c="";function l(u){let y=new Date(u.captured_unix_ms).toLocaleString(),g=$("",async()=>{let S=++n;if(a.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),c===u.id){c="",i.replaceChildren();return}c=u.id,g.setAttribute("aria-expanded","true"),i.replaceChildren(D(d("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(u.id))throw Error(d("invalid"));let v=await A.request(r+"/"+u.id,{signal:t,wrap:"incident"});S===n&&i.replaceChildren(yn(v))}catch(v){!t.aborted&&S===n&&i.replaceChildren(D(v instanceof Me&&v.status===404?d("incidentGone"):tt(v)))}},"incident");g.setAttribute("aria-expanded",String(c===u.id));let M=K(gt(u.spike_ms)+" / "+gt(u.budget_ms)+" ms",u.spike_ms>u.budget_ms?"amber":"");return M.title=d("spikeBudget"),g.append(N(y),N(d("roundTick",{n:u.tick})),M,s("span","",u.trigger_reason),D(d("clientsCount",{n:u.client_count}))),g}async function m(){let u=++p;try{let y=await A.request(r,{signal:t,wrap:"incidents"});if(u!==p)return;if(!Array.isArray(y))throw Error(d("missing"));f.hidden=!1;let g=y.map(M=>M.id).join(",")||"empty";if(o===g)return;c&&!y.some(M=>M.id===c)&&(++n,c="",i.replaceChildren()),y.sort((M,S)=>S.captured_unix_ms-M.captured_unix_ms),a.replaceChildren(...y.map(l)),y.length||a.append(D(d("none"))),o=g}catch(y){if(u!==p||t.aborted)return;o="",f.hidden=y instanceof Me&&y.status===404,a.replaceChildren(D(tt(y)))}}let f=U("captureBlackbox",async()=>{try{await A.request(r+"/capture",{signal:t,method:"POST"}),Y(d("roundQueued")),await new Promise(u=>setTimeout(u,500)),t.aborted||await m()}catch(u){t.aborted||Y(u instanceof Me&&u.status===503?d("captureUnavailable"):tt(u),!0)}},"primary");return ae(m),ct(t,15e3,async()=>{f.hidden||await m()}),ee("",s("div","row panel-head",s("h3","",d("blackbox")),L(f,U("refresh",m,"text-btn"))),a,i)}function Jr(e){let{total:t,bar:r,labels:a}=er(e.phases_ms),i=typeof e.ticks=="object"?e.ticks.count:e.ticks,n=re(N((i??0)+" ticks · "+t.toFixed(2)+" ms"),r,a);for(let[p,o]of[["top_procs",e.top_procs],["top_natives",e.top_natives]])if(o?.length){n.append(s("h4","mono",d(p)));for(let c of[...o].sort((l,m)=>m.share_pct-l.share_pct)){let l=s("i");l.style.width=Math.max(0,Math.min(100,c.share_pct))+"%",n.append(s("div","flame",l,L(N(c.name),D(d("calls",{n:c.calls})+" · "+(c.self_ms??c.total_ms)+" ms · "+c.share_pct+"%"))))}}return n}async function vn(e,t){let r=await A.request("dev/toolchain",{signal:t,wrap:"toolchain"});e.replaceChildren();for(let[a,i]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"]]){let n=r[i]??r[a],p=Array.isArray(n)?n.length>0:n?.available,o=K(`${a} · ${d(p?"detected":"missing")}`,p?"ok":"");o.title=Array.isArray(n)?n.join(`
`):n?.path??n?.version??"",e.append(o)}}function wn(e,t,r){let a=s("div","replay-list"),i=re();i.setAttribute("role","status");let n=U("recoverPartial",async()=>{i.replaceChildren(D(d("loading")));try{let f=await A.request(t+"/replay/recover",{method:"POST",signal:e}),{recovered:u,skipped:y,errors:g}=f;i.replaceChildren(K(d("recoveryResult",{n:u.length,skip:y,errors:g.length}),g.length||y?"amber":"ok"),...u.map(M=>L(N(M.name),M.incomplete&&D(d("lostTail",{size:ve(M.discarded_tail_bytes)})))),...g.map(M=>s("span","bad mono",M.name+" · "+M.error))),await l()}catch(f){e.aborted||i.replaceChildren(s("span","bad",tt(f)))}},"primary"),p=r?L(n,D(d("recoverTarget",{name:r}))):D(d("recoverOffline"));p.hidden=!0;function o(f){let u=f.kind==="visual",y=[u?zt(f):ve(f.size_bytes)];f.markers_count!=null&&y.push(d(f.markers_count===1?"oneMarker":"markers",{n:f.markers_count}));let[g,M]=Fr(f),S=L(K(g,M),N(f.path),D(y.join(" · "))),v=re();return v.setAttribute("role","status"),f.error&&v.append(D(f.error)),u||S.append(U("verifyReplay",async()=>{v.replaceChildren(K(d("verifyingReplay"),"amber"));try{let O=await A.request("dev/replays/verify",{method:"POST",body:{path:f.path},signal:e,allowFailure:!0}),k=O.timed_out?"verifyTimeout":O.passed?"verifyPass":"verifyFail";v.replaceChildren(L(K(d(k),O.passed?"ok":"bad"),N(O.elapsed_ms+" ms · "+d("exitCode",{n:O.exit_code}))));let C=[O.stdout,O.stderr].filter(Boolean).join(`
`);C&&v.append(s("pre","",C))}catch(O){e.aborted||v.replaceChildren(s("span","bad",String(O)))}})),s("div","detail",S,v)}let c=0;async function l(){let f=++c;p.hidden=!0,a.replaceChildren(D(d("loading")));try{let u=await A.request("dev/replays",{signal:e,wrap:"replays"});if(f!==c)return;p.hidden=!u.some(y=>y.status==="partial"),a.replaceChildren(...u.map(o)),u.length||a.append(D(d("none")))}catch(u){!e.aborted&&f===c&&a.replaceChildren(D(String(u)))}}ae(l);let m=ee("",s("div","row panel-head",s("h3","",d("replays")),U("refresh",l,"text-btn")),p,i,a);return m.classList.add("span-full"),m}function Qr(e){let{signal:t}=e,r=pe(e.instances.map(c=>[c.id,c.name]),e.selected);r.onchange=()=>e.navigate("developer",r.value);let a=e.instances.length>1?J("selectInstance",r):e.instances.length===1?K(e.instances[0].name,"ok"):"";e.embedded?a&&e.root.append(L(a)):e.root.append(L(s("h1","",d("developer")),a));let i=s("div","dev-grid"),n="instances/"+encodeURIComponent(e.selected);if(e.root.append(i),!e.selected)i.append(ee("newInstance",D(d("emptyFleet")),or(e)));else{let c={instance:e.selected,instance_id:e.selected},l={instance_id:e.selected},m=re(),f=re(),u=K(d("waiting")),y=K(d("waiting")),g=!1;async function M(){let k=await A.request("dev/hot-reload",{signal:t,query:c,wrap:"status"});y.className="badge "+(k.enabled?"ok":""),y.textContent=d(k.enabled?"enabled":"disabled")+" · "+d("watch")+" "+d(k.watch?"enabled":"disabled");let C=s("div","stat-grid");for(let x of["watched_files","reload_count","failed_reload_count","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])C.append(s("div","stat",D(d(x)),N(k[x]??0)));let R=D(`rsc#${k.rsc_rev??0} · skin#${k.skin_rev??0} · client#${k.client_rev??0}`);m.replaceChildren(C,R);for(let[x,h]of[["changes",k.last_changed_files],["procs",k.recompiled_procs],["errors",k.errors]])h?.length&&m.append(s("div","detail",D(d(x)),s("pre",x==="errors"?"diagnostic":"",h.map(T=>typeof T=="string"?T:JSON.stringify(T)).join(`
`))))}async function S(){let k=await A.request("dev/profile/status",{signal:t,query:c,wrap:"status"});u.className="badge "+(k.active?"amber":"ok"),u.textContent=d(k.active?"sampling":"idle"),k.phases_ms&&!f.childElementCount&&f.append(Jr(k))}let v=k=>A.request("dev/profile/stop",{method:"POST",query:{format:k},body:l,signal:t,wrap:k==="json"?"summary":"trace"});i.append(ee("",s("div","row panel-head",L(s("h3","",d("hot")),y),U("reload",async()=>{await A.request("dev/hot-reload",{method:"POST",body:l,signal:t}),await M(),Y(d("reload")+" · "+d("done"))},"primary")),m),ee("",s("div","row panel-head",L(s("h3","",d("profile")),u)),L(U("sample",async()=>{await A.request("dev/profile/start",{method:"POST",body:{...l,max_ticks:600,max_seconds:60},signal:t}),await S()},"primary"),U("analyze",async()=>{let k=await v("json");f.replaceChildren(Jr(k)),await S()}),U("trace",async()=>{let k=await v("chrome"),C=URL.createObjectURL(new Blob([JSON.stringify(k)],{type:"application/json"})),R=s("a");R.href=C,R.download="dmrun-trace.json",R.click(),setTimeout(()=>URL.revokeObjectURL(C),1e3),await S()})),f));async function O(){if(!g){g=!0;try{let k=await Promise.allSettled([M(),S()]);!t.aborted&&k[0].status==="rejected"&&m.replaceChildren(D(String(k[0].reason))),!t.aborted&&k[1].status==="rejected"&&(u.textContent=d("missing"))}finally{g=!1}}}ae(O),ct(t,5e3,O)}let p=e.instances.find(c=>c.id===e.selected&&c.runtime.state==="running");if(p){let c=qt(n,t);c.classList.add("span-full"),i.append(c)}i.append(wn(t,n,p?.name));let o=s("div","toolchain-pills",D(d("loading")));e.root.append(s("div","toolchain-bar",L(s("strong","",d("tools")),o),U("vscode",()=>Xe(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),ae(()=>vn(o,t))}var _n={playersTitle:["在线玩家实时列表","Live Online Players"],playersEmpty:["当前暂无在线玩家（或服务器尚未就绪）。","No players currently online (or server not ready)."],playersSearch:["搜索 ckey / 角色名 / 类型…","Search ckey / mob / type…"],playersCount:["{n} 人在线","{n} online"],inspectMob:["查看变量 (VV)","Inspect VV"],quickTitle:["快捷回合与世界管理","Quick Round & World Controls"],reboot:["优雅重启回合","Graceful Reboot"],rebootConfirm:["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。","Trigger graceful world reboot (/admin/reboot)? The current round will restart."],armUpgrade:["武装回合末热升级","Arm Round-End Upgrade"],armConfirm:["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。","Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],prewarmNext:["立即预热下一局","Prewarm Next Round"],captureIncident:["立即捕获性能事故包","Capture Incident"],snapshotName:["快照名称（可选）","Snapshot name (optional)"],snapshotSave:["保存世界快照","Save Snapshot"],snapshotRestore:["恢复世界快照","Restore Snapshot"],snapshotRestoreConfirm:["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。","Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],profilerTitle:["实时性能分析器 (Profiler)","Live Performance Profiler"],profTicks:["采样 Tick 数","Max ticks"],profSecs:["采样秒数","Max seconds"],profStart:["开始采样","Start Profiling"],profStop:["停止并查看热点","Stop & Inspect"],profChrome:["停止并导出 Chrome Trace","Stop & Export Chrome Trace"],profIdle:["未在采样","Idle"],profActive:["采样中…","Profiling…"],vvTitle:["实时变量检查器 (View Variables)","Live View Variables (VV)"],vvTileBtn:["查看格内对象","Inspect Tile"],vvObjBtn:["查看对象 ID","Inspect Object"],vvFilter:["筛选变量名 / 值…","Filter var name / value…"],vvSave:["修改","Set"],vvConfirm:["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？","Set var {key} on object #{id} to {val}?"],vvSaved:["已更新变量 {key}","Updated var {key}"],vvEmpty:["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。","Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],backupsTitle:["配置文件历史备份与回滚","Config Backup History & Restore"],backupsEmpty:["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。","No config backups yet (automatic backups are created on every config save)."],preview:["预览","Preview"],restore:["一键恢复","Restore"],restoreConfirm:["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。","Restore {target} from backup {name}? Current config will be backed up first."],restored:["已恢复 {path}","Restored {path}"],unavailable:["服务器未响应或接口未就绪：{msg}","Server unavailable or endpoint not ready: {msg}"]};function G(e,t){let r=_n[e];if(!r)return d(e,t);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?i.replace(/\{(\w+)\}/g,(n,p)=>String(t[p]??n)):i}function xn(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Yr(e){if(Array.isArray(e))return e;if(e&&typeof e=="object"){let t=e;if(Array.isArray(t.clients))return t.clients;if(Array.isArray(t.players))return t.players;if(t.data&&typeof t.data=="object")return Yr(t.data)}return[]}function Zr(e,t,r,a){let i=s("div","live-grid"),n=e.can("view_players"),p=e.can("operate_instance"),o=e.can("capture_incidents"),c=e.can("use_profiler"),l=e.can("inspect_vv"),m=e.can("edit_vv"),f=e.can("read_configs"),u=e.can("edit_configs"),y;if(p||o){let v=L();p&&v.append($(G("armUpgrade"),async()=>{await Se(G("armConfirm"),{signal:a})&&(await A.request(r+"/arm-upgrade",{method:"POST",signal:a}),Y(d("done")))},"primary"),$(G("prewarmNext"),async()=>{await A.request(r+"/prewarm-next-round",{method:"POST",signal:a}),Y(d("done"))}),$(G("reboot"),async()=>{await Se(G("rebootConfirm"),{danger:!0,signal:a})&&(await A.request(r+"/reboot",{method:"POST",signal:a}),Y(d("done")))},"danger")),o&&v.append($(G("captureIncident"),async()=>{await A.request(r+"/incidents/capture",{method:"POST",signal:a}),Y(d("done"))}));let O=te("manual");O.placeholder=G("snapshotName"),O.style.maxWidth="170px";let k=p?L(O,$(G("snapshotSave"),async()=>{await A.request(r+"/snapshot/save",{method:"POST",body:{name:O.value.trim()||"manual"},signal:a}),Y(d("done"))}),$(G("snapshotRestore"),async()=>{let R=O.value.trim()||"manual";await Se(G("snapshotRestoreConfirm",{name:R}),{danger:!0,signal:a})&&(await A.request(r+"/snapshot/restore",{method:"POST",body:{name:R},signal:a}),Y(d("done")))},"danger")):"",C=ee("",s("div","row panel-head",s("h3","",G("quickTitle")),k),v);C.classList.add("span-full"),i.append(C)}if(n){let R=function(){let h=O.value.trim().toLowerCase(),T=h?C.filter(P=>[P.ckey,P.key,P.mob_name,P.mob_type].some(Z=>String(Z??"").toLowerCase().includes(h))):C;if(v.textContent=G("playersCount",{n:C.length}),!T.length){k.replaceChildren(D(G("playersEmpty")));return}k.replaceChildren(...T.map(P=>{let Z=typeof P.mob_id=="number"?P.mob_id:Number(P.mob_id??0),ne=P.x!=null&&P.y!=null?`(${P.x}, ${P.y}, ${P.z??1})`:"";return s("div","live-player-row",L(s("strong","",String(P.key||P.ckey||"—")),P.ckey&&P.key&&P.ckey!==P.key?N(String(P.ckey)):"",P.mob_name?K(String(P.mob_name)):"",ne?N(ne):"",l&&Z>0?$(G("inspectMob"),()=>y?.(Z),"text-btn"):""),P.mob_type?D(String(P.mob_type)):"")}))};var g=R;let v=K("0","ok"),O=te("","search");O.placeholder=G("playersSearch");let k=s("div","stack vv-list"),C=[];async function x(){try{let h=await A.request(r+"/players",{signal:a});if(a.aborted)return;C=Yr(h),R()}catch(h){if(a.aborted)return;v.textContent="—",k.replaceChildren(D(G("unavailable",{msg:h instanceof Error?h.message:String(h)})))}}O.oninput=R,i.append(ee("",s("div","row panel-head",L(s("h3","",G("playersTitle")),v),U("refresh",x,"text-btn")),O,k)),ae(x),ct(a,8e3,x)}if(c){let x=function(h){let T=[];if(h.ticks&&typeof h.ticks=="object"&&T.push(N(`Ticks: ${h.ticks.count} · Mean: ${Number(h.ticks.mean_ms??0).toFixed(2)} ms`)),h.phases_ms&&typeof h.phases_ms=="object"){let P=Object.entries(h.phases_ms).map(([Z,ne])=>{let I=typeof ne=="number"?ne:ne.total_ms,q=typeof ne=="object"&&ne.pct!=null?` (${ne.pct.toFixed(1)}%)`:"";return K(`${Z}: ${Number(I??0).toFixed(1)}ms${q}`)});T.push(L(...P))}if(h.top_procs?.length)for(let P of h.top_procs.slice(0,20))T.push(s("div","vv-row",N(P.name),N(`${P.calls}× · ${Number(P.total_ms??0).toFixed(2)} ms (${Number(P.share_pct??0).toFixed(1)}%)`)));C.replaceChildren(...T.length?T:[D(d("done"))])};var M=x;let v=K(G("profIdle")),O=ge(200,1,1e4),k=ge(15,1,300),C=re();async function R(){try{let h=await A.request(r+"/profile/status",{signal:a});if(a.aborted)return;v.textContent=G(h.active?"profActive":"profIdle"),v.className="badge "+(h.active?"amber":"ok")}catch{v.textContent="—"}}i.append(ee("",s("div","row panel-head",L(s("h3","",G("profilerTitle")),v),U("refresh",R,"text-btn")),ye(s("label","field",s("span","",G("profTicks")),O),s("label","field",s("span","",G("profSecs")),k)),L($(G("profStart"),async()=>{await A.request(r+"/profile/start",{method:"POST",body:{max_ticks:O.valueAsNumber||200,max_seconds:k.valueAsNumber||15},signal:a}),Y(d("done")),await R()},"primary"),$(G("profStop"),async()=>{let h=await A.request(r+"/profile/stop",{method:"POST",body:{format:"json"},signal:a});x(h),await R()}),$(G("profChrome"),async()=>{let h=await A.request(r+"/profile/stop",{method:"POST",body:{format:"chrome"},signal:a}),T=typeof h=="string"?h:JSON.stringify(h),P=new Blob([T],{type:"application/json"}),Z=URL.createObjectURL(P),ne=s("a");ne.href=Z,ne.download=`${t.id}-profile-trace.json`,ne.click(),setTimeout(()=>URL.revokeObjectURL(Z),5e3),Y(d("done")),await R()})),C)),ae(R)}if(l){let Z=function(){let F=R.value.trim().toLowerCase(),oe=F?T.filter(z=>z.key.toLowerCase().includes(F)||z.value.toLowerCase().includes(F)):T;x.replaceChildren(s("div","row",s("strong","",P),N(`${oe.length}/${T.length}`)),...oe.slice(0,120).map(z=>{if(!m)return s("div","vv-row",N(z.key),N(z.value));let ie=te(z.value);return s("div","vv-row vv-row-edit",N(z.key),ie,$(G("vvSave"),async()=>{await Se(G("vvConfirm",{id:h,key:z.key,val:ie.value}),{signal:a})&&(await A.request(r+"/vv/set",{method:"POST",body:{id:h,key:z.key,value:ie.value},signal:a}),z.value=ie.value,Y(G("vvSaved",{key:z.key})))}))}))};var S=Z;let v=ge(1,1,999),O=ge(1,1,999),k=ge(1,1,64),C=ge("",1,999999999),R=te("","search");R.placeholder=G("vvFilter");let x=s("div","stack vv-list",D(G("vvEmpty"))),h=0,T=[],P="";y=async F=>{C.value=String(F),x.replaceChildren(D(d("loading")));let oe=await A.request(r+"/vv/obj",{query:{id:F},signal:a});if(a.aborted)return;h=F;let z=oe.obj&&typeof oe.obj=="object"?oe.obj:oe;P=`#${F} ${String(z.type??z.path??"")} ${String(z.name??"")}`.trim();let ie=z.vars;Array.isArray(ie)?T=ie.map(ue=>{if(Array.isArray(ue))return{key:String(ue[0]??""),value:String(ue[1]??"")};let we=ue;return{key:String(we.key??we.name??""),value:String(we.value??"")}}):ie&&typeof ie=="object"?T=Object.entries(ie).map(([ue,we])=>({key:ue,value:typeof we=="string"?we:JSON.stringify(we)})):T=[],Z(),x.scrollIntoView({behavior:"smooth",block:"nearest"})},R.oninput=()=>{h>0&&Z()};let ne=s("label","field vv-coord",s("span","","X"),v),I=s("label","field vv-coord",s("span","","Y"),O),q=s("label","field vv-coord",s("span","","Z"),k),H=s("label","field vv-oid",s("span","","Object ID"),C),b=s("div","vv-search",R),W=ee("",s("h3","",G("vvTitle")),s("div","vv-controls",ne,I,q,$(G("vvTileBtn"),async()=>{x.replaceChildren(D(d("loading")));let F=await A.request(r+"/vv/tile",{query:{x:v.valueAsNumber||1,y:O.valueAsNumber||1,z:k.valueAsNumber||1},signal:a});if(a.aborted)return;let oe=[];for(let z of["turf","area"])F[z]&&typeof F[z]=="object"&&oe.push(F[z]);for(let z of["contents","atoms","objs","mobs","items"])if(Array.isArray(F[z]))for(let ie of F[z])oe.push(ie);if(!oe.length){x.replaceChildren(N(JSON.stringify(F,null,2)));return}x.replaceChildren(...oe.map(z=>{let ie=Number(z.id??z.ref_id??0);return s("div","record",L(N(`#${ie}`),s("strong","",String(z.name??"")),N(String(z.type??z.path??"")),ie>0?$(G("vvObjBtn"),()=>y?.(ie),"text-btn"):""))}))}),H,$(G("vvObjBtn"),()=>{if(C.valueAsNumber>0)return y?.(C.valueAsNumber)},"primary"),b),x);W.classList.add("span-full"),i.append(W)}if(f){let v=re(D(d("loading"))),O=dt(G("backupsTitle"),!1,L(U("refresh",()=>C(),"text-btn")),v);O.classList.add("span-full");let k=O.querySelector("summary");async function C(){let R=await A.request(r+"/configs/backups",{signal:a});if(a.aborted)return;let x=R.backups??[];if(k.textContent=`${G("backupsTitle")}${x.length?` (${x.length})`:""}`,!x.length){v.replaceChildren(D(G("backupsEmpty")));return}v.replaceChildren(...x.slice(0,40).map(h=>s("div","record",L(s("strong","",h.target_path||h.name),N(ve(h.size_bytes)),D(xn(h.modified_ms))),L(N(h.name),$(G("preview"),async()=>{let T=await A.request(r+"/configs/backups/read",{query:{name:h.name},signal:a}),P=s("pre","diff",T.raw),Z=Ve(T.target_path||h.name,P,U("cancel",()=>Z.close()))}),u?$(G("restore"),async()=>{let T=h.target_path||h.name;if(!await Se(G("restoreConfirm",{name:h.name,target:T}),{danger:!0,signal:a}))return;let P=await A.request(r+"/configs/backups/restore",{method:"POST",body:{name:h.name},signal:a});Y(G("restored",{path:P.path||T})),await C()},"primary"):""))))}i.append(O),ae(C)}return i}var kn={replaySettings:["整局回放配置","Full-round replay settings"],replayHz:["采样频率","Sample rate"],replayKeyframeSecs:["关键帧间隔","Keyframe interval"],replayMaxDisk:["磁盘配额","Disk quota"],replayMaxRounds:["最大保留回合数","Max archived rounds"],saveReplayConfig:["保存并实时生效","Save & apply live"],replayConfigSaved:["回放配置已保存并实时生效","Replay settings saved & applied"],replayStorage:["回放存储占用","Replay storage usage"],storageSummary:["已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}"],storageSummaryNoQuota:["已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}"],chatMessages:["{n} 条聊天","{n} chat"],statSnapshots:["{n} 次状态栏","{n} stats"],deleteReplay:["删除回放","Delete replay"],confirmDeleteReplay:["确定永久删除回放存档 {id} 吗？","Permanently delete replay archive {id}?"],replayDeleted:["已删除回放 {id}","Deleted replay {id}"],unpublishedBadge:["未公开","Private"],recoveredBadge:["恢复档","Recovered"],adminTrackBadge:["管理轨","Admin"],exportClipBtn:["导出视频","Export clip"],recoveredStoragePart:[" · 恢复档 {count} 个 ({size})"," · {count} recovered ({size})"],unlimited:["不限制","Unlimited"],hotReloadConfig:["热更新配置（服主台）","Hot-reload configuration"],hotWatchAuto:["自动监听文件变更","Auto-watch source files"],hotWatchClient:["监听网页前端资源","Watch web client assets"],saveHotReload:["保存热更新配置","Save & apply hot-reload"],hotReloadSaved:["热更新配置已保存并实时生效","Hot-reload configuration updated"],reloadClientNow:["热刷新网页客户端","Reload web client"],hotReloadDisabledHint:["实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。","Hot reload was disabled at boot; enable it and restart to activate live reload."],waitingVote:["等待地图投票…","Waiting for map vote…"],standbyRoundEndHint:["穿梭机返航 / 回合结束自动预热","Auto-prewarms on shuttle / round-end"],standbyReasonShuttle:["穿梭机返航触发","Shuttle departure"],standbyReasonVoted:["投票选图完成触发","Map vote finalized"],standbyReasonCountdown:["回合结束倒计时触发","Round-end countdown"],standbyReasonChanged:["地图变更自动重预热","Re-warming after map change"],standbyReasonManual:["手动触发","Manual"]};function se(e,t){let r=kn[e];if(!r)return d(e,t);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?i.replace(/\{(\w+)\}/g,(n,p)=>String(t[p]??n)):i}function At(e,t){return s("label","field",s("span","",se(e)),t)}function Xr(e,t,r){let a=te("","checkbox");return a.checked=t,a.onchange=()=>r?.(a.checked),s("label","check",a,se(e))}function tr(e,t,r=""){return $(se(e),t,r)}function Pt(e,t,r){[...e.options].some(a=>a.value===t)||e.add(new Option(r,t)),e.value=t,e.dispatchEvent(new Event("change",{bubbles:!1}))}function bt(e,t){let r=e.querySelector("input");r&&(r.checked=t)}function rt(e){return!!e.querySelector("input")?.checked}function Sn(e){if(!e||e<1e3)return"";let t=Math.floor(e/1e3),r=Math.floor(t/3600),a=Math.floor(t%3600/60),i=t%60;return r>0?`${r}:${String(a).padStart(2,"0")}:${String(i).padStart(2,"0")}`:`${a}:${String(i).padStart(2,"0")}`}function en(e,t,r,a={}){let i=a.instance,n=a.can??(()=>!0),p=n("operate_instance"),o=n("operate_replays"),c=n("manage_replays"),l=n("manage_hot_reload"),m=K(""),f=D(""),u=K(d("waiting")),y=N(""),g=te();g.placeholder=d("bookmarkName"),g.setAttribute("aria-label",g.placeholder),g.maxLength=120;let M=s("div","replay-list",D(d("loading"))),S=[],v=s("div","storage-fill");v.style.width="0%";let O=D(d("waiting")),k=N(""),C=s("div","storage-meter",L(s("strong","",se("replayStorage")),k),s("div","storage-bar",v),O);C.hidden=!0;function R(_){if(!_){C.hidden=!0;return}C.hidden=!1,k.textContent=_.dir||"data/replays";let j=_.max_disk_mib>0?_.max_disk_mib*1024*1024:0,X=j>0?Math.min(100,Math.round(_.total_bytes/j*100)):0;v.style.width=(j>0?Math.max(X,_.total_bytes>0?2:0):0)+"%",v.className="storage-fill"+(X>=90?" full":X>=70?" warn":"");let de=_.disk_available_bytes!=null?ve(_.disk_available_bytes):"—",V=_.pending_bytes>0?ve(_.pending_bytes):"0 B",ce=_.recovered_count>0?se("recoveredStoragePart",{count:_.recovered_count,size:ve(_.recovered_bytes)}):"";O.textContent=(j>0?se("storageSummary",{used:ve(_.total_bytes),quota:ve(j),archives:_.archive_count,pending:V,free:de}):se("storageSummaryNoQuota",{used:ve(_.total_bytes),archives:_.archive_count,pending:V,free:de}))+ce,Q.hidden=_.pending_count===0}let x=!1,h=()=>{x=!0},T=ke("replayEnabled",i?.replay_enabled??!0,h),P=ke("replayPublish",i?.replay_publish??!0,h),Z=ke("replayIncludeChat",i?.replay_include_chat??!0,h),ne=ke("replayIncludeStatpanel",i?.replay_include_statpanel??!0,h),I=pe([["1","1 Hz"],["2","2 Hz"],["5","5 Hz"],["10","10 Hz"]],String(i?.replay_record_hz??2)),q=pe([["15","15 s"],["30","30 s"],["60","60 s"],["120","120 s"],["180","180 s"],["300","300 s"]],String(i?.replay_keyframe_secs??180)),H=pe([["1024","1 GiB"],["2048","2 GiB"],["4096","4 GiB"],["8192","8 GiB"],["16384","16 GiB"],["0",se("unlimited")]],String(i?.replay_max_disk_mib??4096)),b=pe([["10","10"],["30","30"],["50","50"],["100","100"],["0",se("unlimited")]],String(i?.replay_max_rounds??50));for(let _ of[I,q,H,b])_.addEventListener("change",h);function W(_){!_||x||(bt(T,_.enabled),bt(P,_.publish_after_round_end),bt(Z,_.include_chat),bt(ne,_.include_statpanel),Pt(I,String(_.record_hz),_.record_hz+" Hz"),Pt(q,String(_.keyframe_secs),_.keyframe_secs+" s"),Pt(H,String(_.max_disk_mib),_.max_disk_mib===0?se("unlimited"):ve(_.max_disk_mib*1024*1024)),Pt(b,String(_.max_rounds),_.max_rounds===0?se("unlimited"):String(_.max_rounds)),x=!1)}let F=tr("saveReplayConfig",async()=>{let _=rt(T),j=rt(P),X=rt(Z),de=rt(ne),V=Number(I.value)||2,ce=Number(q.value)||180,_e=Number(H.value)||0,Pe=Number(b.value)||0;await A.request(e,{method:"PUT",signal:r,body:{replay_enabled:_,replay_publish:j,replay_include_chat:X,replay_include_statpanel:de,replay_record_hz:V,replay_keyframe_secs:ce,replay_max_disk_mib:_e,replay_max_rounds:Pe}});try{await A.request(e+"/replay/config",{method:"POST",signal:r,body:{enabled:_,publish_after_round_end:j,include_chat:X,include_statpanel:de,record_hz:V,keyframe_secs:ce,max_disk_mib:_e,max_rounds:Pe,apply_now:!0}})}catch(xe){if(!(xe instanceof Me)||![404,409,502,503].includes(xe.status))throw xe}x=!1,await a.onInstanceUpdated?.(),Y(se("replayConfigSaved")),await Promise.allSettled([it(),Ze()])},"primary"),oe=dt(se("replaySettings"),!1,s("div","toggle-row",T,P,Z,ne),ye(At("replayHz",I),At("replayKeyframeSecs",q),At("replayMaxDisk",H),At("replayMaxRounds",b)),L(F)),z=!1,ie=0,ue=!1,we=!!(i?.hot_reload??!0),be=()=>{z=!0},ze=K(d("waiting")),qe=N(""),Ke=D(se("hotReloadDisabledHint"));Ke.hidden=!0;let De=s("pre","diagnostic");De.hidden=!0;let yt=ke("flag_hot_reload",i?.hot_reload??!0,be),Je=Xr("hotWatchAuto",i?.hot_reload_watch??!0,be),He=Xr("hotWatchClient",!0,be),Ue=pe([["250","250 ms"],["500","500 ms"],["1000","1000 ms"],["2000","2000 ms"],["5000","5000 ms"]],String(i?.hot_reload_interval_ms??500));Ue.addEventListener("change",be);async function Te(){if(!(ue||r.aborted)){ue=!0,ie=Date.now();try{let _=await A.request(e+"/hot-reload/status",{signal:r});if(r.aborted)return;we=!!_.enabled,ze.className="badge "+(_.enabled?_.watch?"ok":"amber":""),ze.textContent=_.enabled?d("enabled")+" · "+d("watch")+" "+d(_.watch?"enabled":"disabled"):d("disabled"),Ke.hidden=_.enabled;let j=Array.isArray(_.watched_files)?_.watched_files.length:_.watched_files??0;if(qe.textContent=[d("watched_files")+" "+j,d("reload_count")+" "+(_.reload_count??0),_.failed_reload_count?d("failed_reload_count")+" "+_.failed_reload_count:"",_.last_reload_ms!=null?d("last_reload_ms")+" "+_.last_reload_ms+" ms":"","rsc#"+(_.rsc_rev??0)+" · client#"+(_.client_rev??0)].filter(Boolean).join(" · "),!z&&_.enabled){bt(Je,!!_.watch),typeof _.watch_client=="boolean"&&bt(He,_.watch_client);let de=_.configured_interval_ms??_.interval_ms;typeof de=="number"&&de>0&&Pt(Ue,String(de),de+" ms"),z=!1}let X=(_.errors??[]).map(de=>typeof de=="string"?de:JSON.stringify(de)).filter(Boolean);De.hidden=!X.length,De.textContent=X.join(`
`),Le.hidden=nt.hidden=!_.enabled}catch{if(r.aborted)return;ze.className="badge",ze.textContent=d("stopped"),qe.textContent="",De.hidden=!0,Le.hidden=nt.hidden=!0}finally{ue=!1}}}let vt=tr("saveHotReload",async()=>{let _=rt(yt),j=rt(Je),X=rt(He),de=Number(Ue.value)||500;if(await A.request(e,{method:"PUT",signal:r,body:{hot_reload:_,hot_reload_watch:j,hot_reload_interval_ms:de}}),we)try{await A.request(e+"/hot-reload/config",{method:"POST",signal:r,body:{watch:j,watch_client:X,interval_ms:de}})}catch(V){if(!(V instanceof Me)||![404,409,502,503].includes(V.status))throw V}z=!1,await a.onInstanceUpdated?.(),Y(se("hotReloadSaved")),await Te()},"primary"),Le=U("reload",async()=>{await A.request(e+"/hot-reload/trigger",{method:"POST",signal:r,body:{}}),Y(d("reload")+" · "+d("done")),await Te()}),nt=tr("reloadClientNow",async()=>{await A.request(e+"/hot-reload/reload-client",{method:"POST",signal:r}),Y(se("reloadClientNow")+" · "+d("done")),await Te()});Le.hidden=nt.hidden=!0;let Ae=s("section","panel stack",s("h3","",se("hotReloadConfig")),L(ze,qe),Ke,s("div","toggle-row",yt,Je,He),ye(At("hotWatchInterval",Ue)),L(vt,Le,nt),De);function at(_){return _ instanceof Error&&_.message==="warm standby disabled"?d("standbyDisabled"):tt(_)}let Oe=0,Qe=0,Ye=!1,We=!1,wt=0,ot;async function Ze(){let _=++Qe;wt=Date.now();try{let j;try{let V=await A.request(e+"/replay/archives",{signal:r});if(_!==Qe)return;j=V.items,V.storage&&R(V.storage),V.config&&W(V.config)}catch(V){if(!(V instanceof Me)||![404,405].includes(V.status))throw V;let ce=await A.request(e+"/replays",{signal:r,wrap:"replays"});if(_!==Qe)return;j=Array.isArray(ce)?ce:ce.items}if(!Array.isArray(j))throw Error(d("missing"));let X=new Set(j.map(V=>String(V.id??V.round_id??V.filename??"").replace(/\.dmrec$/,""))),de=[...j];for(let V of S){let ce=String(V.id??V.filename??"").replace(/\.dmrec$/,"");ce&&!X.has(ce)&&(X.add(ce),de.push({...V,id:ce,recovered:!0,published:!1}))}M.replaceChildren(...de.map(V=>{let ce=String(V.id??V.round_id??V.filename??"").replace(/\.dmrec$/,""),_e=!!(V.recovered||ce.endsWith(".recovered")),Pe=Kr(t,V),xe=!_e&&V.published!==!1,_t=ir(nr(e+"/replay/archives/"+encodeURIComponent(ce)+"/file",A.token?{token:A.token}:void 0)),rn=xe?Pe.download:_t,xt=s("a","button",d("downloadReplay"));xt.href=rn,xt.download=V.filename||ce+".dmrec";let st=s("a","button",d("watchReplay"));st.href=xe?Pe.watch:_t;let rr="";if(xe||a.embedded&&parent!==window){let Ie=s("a","button",se("exportClipBtn"));if(a.embedded&&parent!==window)Ie.href=xe?Pe.watch:_t,Ie.onclick=Ne=>{Ne.preventDefault();let Mt=xe?Pe.download:new URL(_t,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Mt,assetBase:t,title:V.map_name||ce,export:!0},location.origin)};else{let Ne=new URL(Pe.watch);Ne.searchParams.set("export","1"),Ie.href=Ne.href,Ie.target="_blank",Ie.rel="noopener noreferrer"}rr=Ie}a.embedded&&parent!==window?st.onclick=Ie=>{Ie.preventDefault();let Ne=xe?Pe.download:new URL(_t,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Ne,assetBase:t,title:V.map_name||ce},location.origin)}:(st.target="_blank",st.rel="noopener noreferrer",xe||(st.hidden=!0)),xt.target="_blank",xt.rel="noopener noreferrer";let nn=c?U("remove",async()=>{if(!await Se(se("confirmDeleteReplay",{id:ce}),{title:"remove",danger:!0,signal:r}))return;let Ne=await A.request(e+"/replay/delete",{method:"POST",signal:r,body:{id:ce}});Ne.storage&&R(Ne.storage),S=S.filter(Mt=>String(Mt.id??Mt.filename??"").replace(/\.dmrec$/,"")!==ce),Y(se("replayDeleted",{id:ce})),await Ze()},"danger"):"";return L(N(ce),_e&&K(se("recoveredBadge"),"amber"),!xe&&!_e&&K(se("unpublishedBadge"),"amber"),V.admin_track&&K(se("adminTrackBadge"),""),D(zt(V)),st,rr,xt,xe&&U("copyReplay",()=>Xe(Pe.watch),"text-btn"),nn)})),de.length||M.append(D(d("none")))}catch(j){_===Qe&&!r.aborted&&M.replaceChildren(D(j instanceof Me&&j.status===404?d("unpublished"):at(j)))}}async function it(){let _=++Oe;We=!0;try{let j=await A.request(e+"/replay/status",{signal:r});if(_!==Oe)return;if(typeof j.recording!="boolean")throw Error(d("missing"));let X=j.recording;S=(j.recovered??[]).map(_e=>({..._e,id:String(_e.name??_e.id??"").replace(/\.dmrec$/,""),filename:_e.name??_e.filename,recovered:!0,published:!1})),u.className="badge "+(X?"ok":""),u.textContent=d(X?"recording":"idle");let de=j.ticks??j.total_ticks,V=j.bytes??j.bytes_written??j.size_bytes,ce=Sn(j.duration_ms);y.textContent=[de!=null?de+" ticks":ot!=null?d("roundTick",{n:ot}):"— ticks",ce,V==null?"— B":ve(V),j.chat_count?se("chatMessages",{n:j.chat_count}):"",j.stat_snapshots?se("statSnapshots",{n:j.stat_snapshots}):"",j.dropped&&d("replayDropped",{n:j.dropped})].filter(Boolean).join(" · "),E.hidden=!o,E.textContent=d(X?"stopReplay":"startReplay"),le.hidden=!X||!o,j.config&&W(j.config),j.storage&&R(j.storage)}catch(j){if(_!==Oe||r.aborted)return;u.className="muted",u.textContent=at(j),y.textContent="",E.hidden=le.hidden=!0}finally{_===Oe&&(We=!1)}}async function w(_,j){if(!Ye){Ye=fe.inert=!0,++Oe;try{let X=await A.request(e+"/"+_,{method:"POST",signal:r,body:j});j&&(g.value=""),(_==="replay/stop"||_==="replay/recover")&&ae(Ze),Y(X.message||d("roundQueued")),(_==="replay/start"||_==="replay/stop")&&await new Promise(de=>setTimeout(de,250))}catch(X){r.aborted||Y(at(X),!0)}finally{r.aborted||await it(),Ye=fe.inert=!1}}}let E=U("startReplay",()=>w(le.hidden?"replay/start":"replay/stop")),Q=U("recoverPartial",()=>w("replay/recover"));Q.hidden=!0;let me=U("addBookmark",()=>{if(g.value.trim())return w("replay/bookmark",{label:g.value.trim()});g.focus()});g.onkeydown=_=>{_.key==="Enter"&&!_.isComposing&&me.click()};let le=L(g,me);le.classList.add("bookmark"),E.hidden=le.hidden=!0,oe.hidden=!c,Ae.hidden=!l;let fe=re(L(D(d("standby")),m,f,p&&U("warmNext",()=>w("prewarm-next-round"),"primary")),L(D(d("liveReplay")),u,y,E,c&&Q,le)),he=re(ee("roundControls",fe,C,L(s("h4","",d("archives")),U("refresh",Ze,"text-btn")),M,oe),s("div",l?"rounds-grid":"stack",Ae,qt(e,r)));function Ce(_){let j=_?.raw_status,X=typeof j?.warm_standby=="object"&&j.warm_standby?j.warm_standby:void 0,de=j?.warm_standby_bytes??X?.bytes;ot=_?.tick;let V=$r(j);m.textContent=se(V)+(de?" · "+ve(de):""),m.className="badge "+(V==="warming"||V==="waitingVote"?"amber":/ready/i.test(V)?"ok":"");let ce={shuttle_escape:se("standbyReasonShuttle"),shuttle_map_voted:se("standbyReasonVoted"),round_end_countdown:se("standbyReasonCountdown"),map_changed:se("standbyReasonChanged"),manual:se("standbyReasonManual")},_e=[X?.map_name?`🗺 ${X.map_name}`:"",X?.reason?ce[X.reason]??X.reason:X?.mode==="round-end"&&V==="idle"?se("standbyRoundEndHint"):"",X?.build_ms&&/ready/i.test(V)?`${(X.build_ms/1e3).toFixed(1)}s`:"",X?.swaps_total?`×${X.swaps_total}`:"",X?.last_error?`⚠ ${X.last_error}`:""].filter(Boolean);f.textContent=_e.join(" · "),!Ye&&!We&&ae(it),Date.now()-wt>3e4&&ae(Ze),Date.now()-ie>5e3&&ae(Te)}return{card:he,update:Ce}}function Cn(e,t){let r=[...e],a=L(),i=te();function n(){a.replaceChildren(...r.map((o,c)=>{let l=$(o+" ×",()=>{r.splice(c,1),t([...r]),n()},"chip");return l.title=d("remove"),l}))}let p=()=>{let o=i.value.trim();o&&!r.includes(o)&&(r.push(o),t([...r])),i.value="",n()};return i.onkeydown=o=>{(o.key==="Enter"||o.key===",")&&(o.preventDefault(),p())},i.onblur=p,n(),re(a,s("div","row tag-entry",i,U("add",p)))}function tn(e,t,r,a,i){let n={},p=[],o=()=>{};function c(b,W="text"){let F=b.endsWith("_port"),oe=String(t[b]??""),z=b==="dme_path"||b==="worktree_dir",ie=z?Be(oe):oe,ue=F?ge(ie,1,65535):te(ie,W);return ue.required=["name","http_port","dme_path","bind_addr"].includes(b),n[b]=()=>F?ue.value?ue.valueAsNumber:null:z?Be(ue.value):ue.value,p.push(()=>{ue.value=ie}),J(b,b==="dme_path"?Ut(e,ue,"file",["dme"]):b==="worktree_dir"?Ut(e,ue,"folder"):ue)}function l(b,W,F=!1){let oe=!!(t[b]??F),z=ke(W??(b==="auto_restart"||b==="auto_start"?b:"flag_"+b),oe,()=>o()),ie=z.querySelector("input");return n[b]=()=>ie.checked,p.push(()=>{ie.checked=oe}),b==="auto_restart"&&t.external_managed?s("span","ext-flag-wrap",z,K(d("systemdManagedRestart",{unit:t.systemd_unit||"systemd"}),"ok")):z}function m(b){let W=[...t[b]],F=s("div"),oe=()=>{F.replaceChildren(Cn(W,z=>{W=z,o()}))};return oe(),n[b]=()=>W,p.push(()=>{W=[...t[b]],oe()}),J(b,F)}let f=pe(["legacy","pubkey","email","email-verify","sso"],t.auth_mode),u=pe([250,500,1e3,2e3,5e3].map(b=>[String(b),b+" ms"]),String(t.hot_reload_interval_ms??500)),y=Ht(t.extra_args.join(`
`));n.hot_reload_interval_ms=()=>Number(u.value)||500,p.push(()=>{f.value=t.auth_mode,f.dispatchEvent(new Event("change")),u.value=String(t.hot_reload_interval_ms??500),u.dispatchEvent(new Event("change")),y.value=t.extra_args.join(`
`)});let g=re();function M(b="",W=""){let F=te(b),oe=te(W);F.setAttribute("aria-label",d("key")),oe.setAttribute("aria-label",d("value"));let z=L(F,oe,U("remove",()=>{z.remove(),o()}));g.append(z)}function S(){g.replaceChildren(),Object.entries(t.extra_env).forEach(([b,W])=>M(b,W))}S(),p.push(S);let v=t.external_managed?s("div","info-callout",d("externalRuntimeNote",{unit:t.systemd_unit||"systemd"})):!1,O=ee("runtime",v,s("div","toggle-row",...["lenient","fast_init","hot_reload","hot_reload_watch","no_cache","auto_start","auto_restart"].map(b=>l(b))),s("div","toggle-row",l("replay_enabled","replayEnabled",!0),l("replay_publish","replayPublish",!0),l("replay_include_chat","replayIncludeChat",!0),l("replay_include_statpanel","replayIncludeStatpanel",!0)),ye(J("auth_mode",f),J("hotWatchInterval",u)),m("defines")),k=dt(d("advancedSettings"),!1,s("h4","",d("network")),ye(...["name","dme_path","worktree_dir","bind_addr","http_port","byond_native_port","byond_topic_port","public_url"].map(b=>c(b))),s("h4","",d("community")),ye(...["server_name","server_desc","server_region","hub_url","hub_public_key","admin_token"].map(b=>c(b,b==="admin_token"?"password":"text")),m("server_tags")),J("extra_args",y),s("h4","",d("extra_env")),g,U("add",()=>{M(),o()})),C=s("span","save-bar-label"),R=U("discardChanges",()=>{p.forEach(b=>b()),o()}),x=s("button","primary",d("save"));x.type="submit";let h=s("div","save-bar",C,L(R,x));h.hidden=!0;let T=s("form","stack settings-form",O,k,h);e.can("manage_git")||(T.hidden=!0);function P(){let b=Object.fromEntries(Object.entries(n).map(([W,F])=>[W,F()]));return b.auth_mode=f.value,b.extra_args=y.value.split(`
`).filter(Boolean),b.extra_env=Object.fromEntries(Array.from(g.children).map(W=>Array.from(W.querySelectorAll("input"),F=>F.value)).filter(([W])=>W)),b}let Z=P();function ne(){let b=P();if(!e.can("manage_instances"))for(let W of["admin_token","webhook_secret","extra_env","extra_args","worktree_dir"])delete b[W];for(let W of Object.keys(b))JSON.stringify(b[W])===JSON.stringify(Z[W])&&delete b[W];return b}let I=!1;function q(){let b=Object.keys(ne()).length;h.hidden=b===0,b>0&&C.replaceChildren(s("span","save-bar-dot"),d("unsavedCount",{n:b}))}o=q,T.addEventListener("input",q),T.addEventListener("change",q);async function H(){if(I||T.hidden||!T.reportValidity())return;let b=ne();if(!Object.keys(b).length){q();return}I=!0,x.disabled=R.disabled=!0;try{await A.request(r,{method:"PUT",body:b}),Z=P(),q(),await e.refresh(),Y(d("saved"))}catch(W){Y(W instanceof Error?W.message:String(W),!0)}finally{I=!1,x.disabled=R.disabled=!1}}return T.onsubmit=b=>{b.preventDefault(),H()},window.addEventListener("keydown",b=>{(b.ctrlKey||b.metaKey)&&b.key.toLowerCase()==="s"&&!T.hidden&&Object.keys(ne()).length&&(b.preventDefault(),H())},{signal:i}),a.append(T),e.can("read_configs")&&ae(()=>Rn(e,r,a,i)),{hasUnsaved:()=>!T.hidden&&Object.keys(ne()).length>0}}async function Rn(e,t,r,a){let i=await A.request(t+"/configs",{signal:a,wrap:"files"}),n=[...new Set([...Rt,...i.map(m=>m.path)])],p=pe(n.map(m=>[m,m])),o=re();r.append(ee("files",J("file",p),o));let c=0;async function l(){let m=++c,f=p.value;o.replaceChildren(D(d("loading")));let u=i.find(R=>R.path===f),y=!u||u.exists===!1?{raw:"",entries:[],format:f.endsWith(".json")?"json":"ss13_txt"}:await A.request(t+"/configs/file",{query:{path:f},wrap:"file",signal:a});if(m!==c||a.aborted)return;let g=y.raw,M="visual",S=re(),v=s("div"),O=te("","search");O.placeholder=d("search")+"…",O.style.maxWidth="260px";function k(){let R=O.value.trim().toLowerCase();for(let x of S.children){if(!(x instanceof HTMLElement))continue;let h=(x.dataset.cfgKey||x.textContent||"").toLowerCase();x.hidden=!!R&&!h.includes(R)}}O.oninput=k;function C(R){if(M=R,v.replaceChildren(Ct(["visual","raw"],M,C)),O.hidden=M==="raw",S.replaceChildren(),M==="raw"){let x=Ht(g);x.setAttribute("aria-label",d("raw")),x.style.minHeight="260px",x.oninput=()=>{g=x.value},S.append(x);return}if(y.format==="json"){let x;try{if(x=JSON.parse(g||"{}"),!x||typeof x!="object"||Array.isArray(x))throw Error()}catch{C("raw");return}for(let[h,T]of Object.entries(x)){let P=te(typeof T=="string"?T:JSON.stringify(T));P.oninput=()=>{try{x[h]=typeof T=="string"?P.value:JSON.parse(P.value),P.setCustomValidity(""),g=JSON.stringify(x,null,2)+`
`}catch{P.setCustomValidity(d("invalid"))}};let Z=J(h,P);Z.dataset.cfgKey=h,S.append(Z)}Object.keys(x).length?k():C("raw")}else{let x=g.split(`
`);for(let h=0;h<x.length;h++){let T=/^(\s*)([^#\s]\S*)(\s*)(.*)$/.exec(x[h]);if(!T)continue;let P=te(T[4]);P.oninput=()=>{x[h]=T[1]+T[2]+(P.value?(T[3]||" ")+P.value:""),g=x.join(`
`)};let Z=J(T[2],P);Z.dataset.cfgKey=T[2]+" "+T[4],S.append(Z)}S.children.length?k():C("raw")}}o.replaceChildren(L(v,O),S,...e.can("edit_configs")?[U("previewDiff",()=>{for(let T of S.querySelectorAll("input"))if(!T.reportValidity())return;let R=Dr(y.raw,g),x=s("pre","diff",...R.map(T=>s("div",T.kind,(T.kind==="add"?"+":T.kind==="remove"?"-":" ")+" "+T.text))),h=Ve("previewDiff",x,D(d("backupHint")),U("save",async()=>{let T=await A.request(t+"/configs/file",{method:"PUT",body:{path:f,raw:g},wrap:"result",signal:a});h.close(),Y(T.backup_path?d("backup",{path:T.backup_path}):d("saved")),u?u.exists=!0:i.push({path:f,exists:!0}),await l()},"primary"))},"primary")]:[]),C(M)}p.onchange=()=>ae(l),await l()}document.head.append(s("style","",sr));lt.tools={access:Rr,atelier:Vr,configuration:tn,developer:Qr,liveOps:Zr,roundControls:en,demoTransport:Sr};})();
