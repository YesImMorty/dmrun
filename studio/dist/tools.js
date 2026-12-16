"use strict";(()=>{var nt=document.currentScript,{action:W,api:k,area:Kt,badge:G,blankState:Jt,btn:q,buildApiUrl:Qt,buildAtelierImageUrl:Zt,copy:$e,demoImage:Xt,el:p,field:Q,form:yt,grid:ue,HttpError:Se,imports:er,input:re,modal:at,mono:E,muted:S,numeric:pe,panel:K,poll:ot,row:C,run:X,scoped:vt,segment:tr,select:oe,stack:F,t:u,toast:J,toggle:_e,withBridgeToken:rr}=nt.services;function ge(e,r={}){return r.signal?.aborted?Promise.resolve(!1):new Promise(t=>{let a=!1,o=f=>{a||(a=!0,t(f))},n=p("button","",r.cancelLabel||u("cancel"));n.type="button",n.dataset.confirmCancel="true";let c=p("button",r.danger?"danger":"primary",r.confirmLabel||u("confirm"));c.type="button",c.dataset.confirmOk="true";let i=p("p","confirm-modal-msg",e),l=p("div","row confirm-modal-actions",n,c),s=at(r.title||"confirm",i,l);s.classList.add("confirm-modal"),s.dataset.confirmModal="true";let d=()=>{o(!1),s.open&&s.close()};r.signal?.addEventListener("abort",d,{once:!0}),n.onclick=()=>{o(!1),s.close()},c.onclick=()=>{o(!0),s.close()},s.addEventListener("cancel",()=>o(!1),{once:!0}),s.addEventListener("close",()=>{r.signal?.removeEventListener("abort",d),o(!1)},{once:!0}),(r.danger?n:c).focus()})}var nr=`.pixel-board,
.gags-stage {
  background-color: var(--s2);
  background-image: repeating-conic-gradient(var(--bd) 0 25%,transparent 0 50%);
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
.pixel-layers {
  position: relative;
  isolation: isolate;
  outline: 1px solid var(--bs);
}
.pixel-layers canvas,
.pixel-grid {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}
.pixel-layers canvas:first-child {
  opacity: .3;
  pointer-events: none;
}
.pixel-layers canvas {
  touch-action: none;
  cursor: crosshair;
}
.pixel-grid {
  pointer-events: none;
  background-image: linear-gradient(to right,#8695a64d 1px,transparent 1px),linear-gradient(to
    bottom,#8695a64d 1px,transparent 1px);
}
.pixel-image,
.map-image {
  image-rendering: pixelated;
}
.pixel-layout .stack > canvas {
  align-self: center;
  width: min(144px,100%);
  height: auto;
  background: var(--s2);
  border: 1px solid var(--bd);
  border-radius: 6px;
}
.frames {
  display: flex;
  gap: 4px;
  overflow-x: auto;
}
.frames button {
  flex-direction: column;
  padding: 4px;
  min-width: 44px;
}
.frames canvas {
  width: 32px;
}
.frames .mono {
  font-size: 10px;
}
.swatch {
  width: 21px;
  height: 21px;
  padding: 0;
  min-height: 0;
  border-radius: 4px;
}
.gags-stage .pixel-image {
  display: block;
  max-width: none;
}
.map-viewport {
  overflow: auto;
  max-height: 58vh;
  background: var(--bg);
  border: 1px solid var(--bd);
}
.map-sheet {
  width: 100%;
  position: relative;
  cursor: crosshair;
  touch-action: none;
}
.map-image {
  display: block;
  width: 100%;
}
.map-pins {
  position: absolute;
  inset: 0;
  pointer-events: none;
}
.pin {
  position: absolute;
  transform: translate(-50%,-50%);
  width: 8px;
  height: 8px;
  min-height: 0;
  border-radius: 50%;
  padding: 0;
  background: var(--ac);
  border: 1px solid #042428;
  pointer-events: auto;
}
.pin.focus {
  width: 14px;
  height: 14px;
  background: transparent;
  border: 2px solid white;
  box-shadow: 0 0 0 1px black;
}
.legend-color {
  width: 12px;
  height: 12px;
  border-radius: 2px;
}

.replay-list {
  display: grid;
  gap: 10px;
  max-height: 18rem;
  overflow: auto;
  overflow-wrap: anywhere;
}
.bookmark {
  flex: 1 1 19rem;
  max-width: 26rem;
}
.bookmark input {
  flex: 1 1 9rem;
}
.replay-list > .row {
  background: var(--s2);
  border-radius: 6px;
  padding: 8px 12px;
}
.replay-list .muted {
  margin-inline-end: auto;
}
.replay-list pre {
  max-height: 10rem;
  overflow: auto;
  white-space: pre-wrap;
}
.dev-grid > .panel:has(.replay-list) {
  grid-column: 1 / -1;
}
.incident {
  flex-wrap: wrap;
  justify-content: flex-start;
  gap: 8px 14px;
  padding: 9px 12px;
  text-align: start;
}
.incident[aria-expanded=true] {
  background: var(--as);
  border-color: var(--ac);
}
.incident .muted {
  margin: 0 0 0 auto;
}
.tick-history {
  display: flex;
  align-items: center;
  gap: 12px;
}
.tick-history input {
  min-width: 0;
  flex: 1;
}
.panel > .stack:empty {
  display: none;
}
.hot-procs > .row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  padding: 4px 0;
  border-bottom: 1px solid var(--bd);
}
.storage-meter {
  display: grid;
  gap: 6px;
  padding: 10px 12px;
  border-radius: 6px;
  background: var(--s2);
  border: 1px solid var(--bd);
}
.storage-bar {
  height: 8px;
  border-radius: 999px;
  background: var(--bg);
  border: 1px solid var(--bd);
  overflow: hidden;
}
.storage-fill {
  height: 100%;
  background: var(--tl);
  transition: width .2s ease;
}
.storage-fill.warn {
  background: var(--ac);
}
.storage-fill.full {
  background: var(--red);
}
.toggle-row {
  display: flex;
  flex-wrap: wrap;
  gap: 10px 18px;
  align-items: center;
}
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
  border-radius: 6px;
  background: var(--s2);
  border: 1px solid var(--bd);
}
.vv-row {
  display: grid;
  grid-template-columns: minmax(140px, 240px) minmax(0, 1fr);
  gap: 8px;
  align-items: center;
  padding: 5px 8px;
  border-radius: 4px;
  background: var(--s2);
  border: 1px solid var(--bd);
}
.vv-row-edit {
  grid-template-columns: minmax(130px, 210px) minmax(0, 1fr) auto;
}
`;var ar={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var it={arithmetic:"world.log << 6 * 7",list:`var/list/deck = list("Bridge", "Engineering")
world.log << deck[2]`,coords:`var/turf/T = locate(1, 1, 1)
world.log << "[T.x],[T.y],[T.z]"`},Et=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];var or=`brand|DMRun Studio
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
developerDesc|热重载、性能剖析与 BYOND 差异测试|Hot reload, profiling and BYOND comparisons|熱重載、性能剖析与 BYOND 差異测试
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
lab|BYOND 516 差异实验室|BYOND 516 diff lab|BYOND 516 差異實驗室|BYOND 比較|BYOND 비교|BYOND тест|Lab BYOND
code|DM 代码|DM code
preset|示例|Preset
arithmetic|算术|Arithmetic
list|列表|Lists
coords|坐标|Coordinates|坐標
compare|对比运行|Run comparison
matched|输出一致|Match
mismatch|输出有差异|Difference|输出有差異
tools|IDE 工具链|IDE toolchain
vscode|复制 VS Code 配置|Copy VS Code settings|復制 VS Code 配置
sampleOnly|演示模式支持内置示例。|The offline runner supports the built-in examples.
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
studioRestarting|正在重启 Studio，稍后自动重连…|Restarting Studio, reconnecting shortly…|正在重啟 Studio，稍後自動重連…`;var ir=["zh-Hans","zh-Hant","en","ja","ko","ru","es"];var De=Object.fromEntries(ir.map(e=>[e,Object.create(null)]));De.zh=De["zh-Hans"];for(let e of or.split(`
`)){let[r,t,a,o,...n]=e.split("|");De.zh[r]=t,De.en[r]=a||t,De["zh-Hant"][r]=o||t,ir.slice(3).forEach((c,i)=>De[c][r]=n[i]||De.en[r])}var Xr="zh-Hans";function Me(e,r={}){return(De[Xr][e]??De.en[e]??e).replace(/\{(\w+)\}/g,(t,a)=>String(r[a]??t))}var Oe=new Map,sr="icons/objects/maintenance_drone.dmi",lr="greyscale/configs/maintenance_drone.json",en="_maps/station/orbital.dmm";function cr(e,r=1,t=1){return{name:e,dirs:r,frames:t,delays:Array(t).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function Nt(e,r){let t=document.createElement("canvas");return t.width=e,t.height=r,t}function pr(e,r,t,a,o,n){let c=t+(o%3===1?1:0),i=(l,s,d,f,m)=>{e.fillStyle=m,e.fillRect(r+l,c+s,d,f)};i(6,9,20,14,"#192735"),i(4,12,24,8,n[0]),i(8,7,16,16,n[0]),i(7,10,18,8,n[1]),i(9,11,14,5,"#153144"),i(10+a%3,12,4,2,n[2]),i(19,12,2,2,n[2]),i(5,21,6,4,"#52657b"),i(21,21,6,4,"#52657b"),i(7,25,2,1+o%3,n[2]),i(23,25,2,1+o%3,n[2]),i(13,18,6,2,"#334155"),i(18,4,2,4,"#8795a4"),i(17,3,3,2,n[2])}function dr(e,r,t,a,o=!1){let n=Nt(r*a.dirs,t*a.frames),c=n.getContext("2d");if(o)for(let l=0;l<a.frames;l++)for(let s=0;s<a.dirs;s++)pr(c,s*r,l*t,s,l,["#c17825","#efd395","#5eead4"]);let i={path:e,width:r,height:t,cols:a.dirs,rows:a.frames,sheet_width:n.width,sheet_height:n.height,states:[a],png_base64:n.toDataURL().split(",")[1]};return Oe.set(e,i),i}var Rt=[["space","#131e30"],["hallway","#527385"],["engineering","#ce9340"],["medical","#66afa7"],["bridge","#7589ab"]],Ye=64,ze=40;function mr(e,r,t){return e<4||e>60||r<5||r>35?0:r>=18&&r<=21||e>=30&&e<=33?1:r<8||r>32||e%14<2?0:2+(Math.floor(e/14)+Math.floor(r/20)+t)%3}function ur(e,r,t){let a=mr(e,r,t),o=[{path:"/area/"+Rt[a][0],kind:"area",vars:[]},{path:a?"/turf/open/floor/plating":"/turf/open/space",kind:"turf",vars:[]}];return a&&e%7===0&&r%5===0&&o.push({path:"/obj/machinery/light",kind:"obj",vars:[{key:"dir",value:"2"}]}),a&&e%19===0&&r%11===0&&o.push({path:"/mob/living/silicon/robot",kind:"mob",vars:[]}),{x:e,y:r,z:t,key:"a"+a,prefabs:o}}function fr(e,r,t){!Oe.size&&e.startsWith("dmi/")&&dr(sr,32,32,cr("hover",4,4),!0);let a=String(r.path??t.path??""),o=Number(r.z??1),n=String(r.q??"").toLowerCase(),c=i=>i.filter(l=>l.toLowerCase().includes(n)).map(l=>({path:l,name:l.split("/").pop(),size:Oe.get(l)?.png_base64.length??2048}));switch(e){case"dmi/tree":return{files:c([...Oe.keys()]),total:Oe.size};case"dmi/meta":return structuredClone(Oe.get(a));case"dmi/create":if(Oe.has(a))throw Error(Me("duplicate"));return dr(a,Number(t.width),Number(t.height),cr(String(t.initial_state),Number(t.dirs),Number(t.frames)));case"dmi/save":{let i=Oe.get(a),l=structuredClone(t.states),s=l.reduce((g,M)=>g+M.frames*M.dirs,0),d=atob(String(t.png_base64).slice(0,32)),f=g=>[0,1,2,3].reduce((M,R)=>M*256+d.charCodeAt(g+R),0),m=f(16),v=f(20);return Oe.set(a,{...i,states:l,cols:m/i.width,rows:v/i.height,sheet_width:m,sheet_height:v,png_base64:String(t.png_base64)}),{path:a,state_count:l.length,slots:s}}case"gags/list":return{configs:c([lr]),total:1};case"gags/config":return{path:lr,name:"maintenance_drone",states:["hover","alert"],color_slots:3,color_ids:[1,2,3],inferred_icon_path:sr,raw_config:{}};case"gags/render":{let i=Nt(32,32),l=t.colors;return pr(i.getContext("2d"),0,0,Number(t.dir),t.icon_state==="alert"?1:0,l),{width:32,height:32,png_base64:i.toDataURL().split(",")[1],layers:l.map((s,d)=>({layer_type:"icon_state",icon_state:["body","shell","visor"][d],applied_color:s,blend_mode:"multiply",found:!0}))}}case"dmm/list":return{files:c([en]),total:1};case"dmm/summary":{let i=Nt(Ye,ze),l=i.getContext("2d"),s=Rt.map(()=>0),d=0,f=0;for(let m=1;m<=ze;m++)for(let v=1;v<=Ye;v++){let g=mr(v,m,o);s[g]++,l.fillStyle=Rt[g][1],l.fillRect(v-1,ze-m,1,1),g&&v%7===0&&m%5===0&&d++,g&&v%19===0&&m%11===0&&f++}return{width:Ye,height:ze,z_levels:[1,2],z_level:o,areas:Ye*ze,unique_areas:5,total_keys:5,turfs:Ye*ze,objs:d,mobs:f,minimap_width:Ye,minimap_height:ze,scale:1,minimap_png_base64:i.toDataURL().split(",")[1],legend:Rt.map(([m,v],g)=>({id:m,label:"/area/"+m,color:v,count:s[g]}))}}case"dmm/tile":return ur(Number(r.x),Number(r.y),o);case"dmm/search":{let i=[];for(let l of[1,2])for(let s=1;s<=ze;s++)for(let d=1;d<=Ye;d++){let f=ur(d,s,l);for(let m of f.prefabs)m.path.includes(n)&&i.push({x:d,y:s,z:l,path:m.path,kind:m.kind,key:f.key})}return{matches:i.slice(0,200),total_matches:i.length,truncated:i.length>200}}default:throw Error(Me("missing"))}}function yr(e,r){return{id:e,name:r,repo_url:ar.nova.repo,branch:"master",dme_path:"tgstation.dme",worktree_dir:null,auto_pull_interval_mins:15,auto_deploy_mode:"round_end",webhook_secret:"preview-hook-"+e,http_port:8390,bind_addr:"127.0.0.1",byond_native_port:8392,byond_topic_port:8392,lenient:!0,fast_init:!0,no_cache:!1,hot_reload:!0,hot_reload_watch:!0,defines:["CBT"],auth_mode:"legacy",server_name:r,server_desc:"",server_region:"APAC",server_tags:["SS13"],public_url:"",hub_url:"",hub_public_key:"",admin_token:"",auto_restart:!0,extra_args:[],extra_env:{},test_merges:[],resolved_worktree_dir:"worktrees/"+e,webhook_path:"/api/v1/instances/"+e+"/webhook",runtime:{state:"stopped",git_commit:"8b27a4f",previous_commit:"a65d7bc",git_dirty:!1,pending_deploy:!1,crash_count:0}}}var we=yr("nova-sector","NovaSector");we.runtime.state="running";we.runtime.started_at_ms=Date.now()-724e4;we.runtime.last_pull_at_ms=Date.now()-26e4;we.runtime.deployment={phase:"active",last_success_ms:we.runtime.started_at_ms,active_sha256:"abc4a1bdef",previous_sha256:"9c616ff240",rollback_count:0};we.test_merges.push({pr_number:516,title:"Engineering shuttle lighting",enabled:!0,commit_sha:"2dc8a91",last_status:"merged",last_message:"Fast-forward"});var st=[we],lt=new Map,jt=new Set,_t={round_id:"42",map_name:"MetaStation",duration_ms:382e4,size_bytes:34078720,markers_count:3,kind:"visual",status:"final",path:"data/replays/42.dmrec"},vr={kind:"visual",status:"partial",round_id:"43",map_name:"Delta",size_bytes:131072,path:"data/replays/.pending/43.dmrec.partial"},Lt={...vr,status:"recovered",path:"data/replays/.recovered/43.recovered.dmrec",name:"43.recovered.dmrec",duration_ms:25e3},Tt=!1,hr=new Map([[we.id,[{id:"1",captured_unix_ms:Date.now()-45e3,tick:139800,spike_ms:99,budget_ms:50,trigger_reason:"lag_spike",client_count:26}]]]),It=1;function tn(e){let r=Math.floor((Date.now()-(e.runtime.started_at_ms??Date.now()))/1e3),t=e.runtime.state==="running";e.runtime.telemetry={raw_status:{next_round_standby:jt.has(e.id)},online:t,ready:t,phase:t?"playing":"offline",players:t?26+Math.round(3*Math.sin(r/33)):0,tick:t?r*20:0,tick_lag_ms:t?+(12.5+2*Math.sin(r/8)).toFixed(2):0,uptime_secs:t?r:0,boot:1,world_name:e.name,sampled_at_ms:Date.now(),save_warnings:0,runtime_errors:0,round:t?{first_view_ms:870,fast_init:{ticks:42,overruns:1,max_ms:56,input_wait_ms:0},first:{ticks:1200,overruns:6,max_ms:62,input_wait_ms:26},second:{ticks:1200,overruns:0,max_ms:20,input_wait_ms:7},steady:{ticks:122500,overruns:0,max_ms:13.4,input_wait_ms:6.5}}:void 0}}var gr=new Map,rn=[`{
  "defines": ["CBT"],
  "hot_reload": true
}
`,`SERVERNAME NovaSector
ALLOW_WEBCLIENT
`,`VOTE_DELAY 60
`,`preview_admin = Host
`,`Welcome aboard NovaSector.
`];function nn(e,r){return r?Object.entries(JSON.parse(e)).map(([t,a],o)=>({line:o+1,key:t,value:typeof a=="string"?a:JSON.stringify(a),kind:typeof a,comment:""})):e.trimEnd().split(`
`).map((t,a)=>{let[o,...n]=t.split(/\s+/);return{line:a+1,key:o,value:n.join(" "),kind:o?o.startsWith("#")?"comment":"string":"blank",comment:t.slice(1)}})}var br={enabled:!0,watch:!0,watch_client:!0,interval_ms:500,configured_interval_ms:500,watched_files:148,rsc_rev:12,skin_rev:3,client_rev:7,reload_count:6,failed_reload_count:0,last_reload_ms:18,last_changed_files:["code/modules/shuttle/engine.dm"],recompiled_procs:["/obj/machinery/shuttle/engine/process"],total_procs_reloaded:14,total_assets_reloaded:3,errors:[]},ct=new Map,an={ticks:{count:120,mean_ms:12.8},phases_ms:{vm:71,gc:8,view:16,input:4,hot_reload:1},top_procs:[{name:"/datum/controller/master/Loop",calls:120,self_ms:520,total_ms:780,share_pct:54},{name:"/datum/controller/subsystem/atmos/fire",calls:60,self_ms:310,total_ms:385,share_pct:32}],top_natives:[{name:"view",calls:2160,total_ms:48,share_pct:62},{name:"get_dist",calls:5490,total_ms:16,share_pct:21}]},_r=(e,{method:r="GET",query:t={},body:a={}})=>{let o=a;if(e.startsWith("atelier/"))return fr(e.slice(8),t,o);if(e==="instances"){if(r==="POST"){let s=Object.assign(yr("preview-"+ ++It,String(o.name)),o);return st.push(s),s}return st.forEach(tn),structuredClone(st)}if(e.startsWith("dev/")){if(e==="dev/replays")return[_t,Tt?Lt:vr,{kind:"deterministic",status:"final",path:"audit.dmreplay",size_bytes:2048}];if(e==="dev/replays/verify")return{passed:!0,elapsed_ms:47,exit_code:0,stderr:"[demo] 40 checkpoints"};let s=String(t.instance??o.instance_id??we.id);ct.has(s)||ct.set(s,{hot:structuredClone(br),active:!1});let d=ct.get(s);if(e.endsWith("toolchain"))return Object.fromEntries(["dmrun-lsp","dmrun-dap","dmrun-pack","./dm","BYOND 516"].map(f=>[f,{available:!0}]));if(e.endsWith("hot-reload"))return r==="POST"&&(d.hot.reload_count++,d.hot.total_procs_reloaded++,d.hot.rsc_rev++),d.hot;if(e.endsWith("/start")&&(d.active=!0),e.endsWith("/stop")&&(d.active=!1),t.format==="chrome")return{traceEvents:[{ph:"X",name:"world.tick",pid:1,tid:1,ts:0,dur:12800}]};if(e.includes("/profile/"))return{...an,active:d.active};if(e==="dev/repro"){let f=Object.values(it).indexOf(String(o.code).trim()),m=["42","Engineering","1,1,1"][f];return{ok:f>=0,matched:f>=0,byond_available:!0,dmrun_stdout:m??"",byond_stdout:m??"",dmrun_ms:7,byond_ms:42,error:f<0?Me("sampleOnly"):void 0}}}let[,n,...c]=e.split("/"),i=c.join("/"),l=st.find(s=>s.id===decodeURIComponent(n));if(!l)throw Error(Me("missing"));if(c[0]==="incidents"){let s=hr.get(n)??[];if(!c[1])return s.slice();if(c[1]==="capture"&&r==="POST")return s.unshift({id:String(++It),captured_unix_ms:Date.now(),tick:l.runtime.telemetry?.tick??0,spike_ms:99,budget_ms:50,trigger_reason:"manual",client_count:26}),hr.set(n,s),{ok:!0};let d=s.find(f=>f.id===c[1]);if(!d)throw Error(Me("missing"));return{manifest:d,ticks:[{tick:d.tick-1,vm_ms:22,gc_ms:1,view_ms:9,input_ms:0},{tick:d.tick,vm_ms:71,gc_ms:8,view_ms:16,input_ms:4}],heap_summary:{total_objs:24910,live_lists:1506,gc_pending:47,gc_collecting:9,top_types:[["/turf/open/floor",10481],["/obj/item",3245]]},stacks_folded:`tick;vm;/mob/Life 52000
tick;vm;/datum/controller/subsystem/atmos/fire 19000`}}if(i==="replay/recover"&&r==="POST"){let s=!Tt&&l===we;return s&&(Tt=!0),{recovered:s?[{name:Lt.name,incomplete:!0,discarded_tail_bytes:38}]:[],skipped:0,errors:[]}}if(i==="replays")return[_t];if(/^replay\/(archives|config|delete)$/.test(i)){let s=l._rc??={enabled:!0,record_hz:5,keyframe_secs:15,max_disk_mib:4096,max_rounds:50,publish_after_round_end:!0,include_chat:!0,include_statpanel:!0};i==="replay/config"&&r==="POST"&&Object.assign(s,o);let d={archive_count:1,archive_bytes:_t.size_bytes,pending_count:0,pending_bytes:0,total_bytes:_t.size_bytes,max_disk_mib:s.max_disk_mib,max_rounds:s.max_rounds,disk_available_bytes:336e9};return i==="replay/archives"?{items:[{..._t,published:s.publish_after_round_end}],storage:d,config:s}:i==="replay/delete"?{deleted:!0,id:o.id,storage:d}:{recording:lt.has(n),ticks:0,bytes:0,config:s,storage:d}}if(i.startsWith("hot-reload/")){let s=ct.get(n)??(ct.set(n,{hot:structuredClone(br),active:!1}),ct.get(n));return i==="hot-reload/config"&&r==="POST"?Object.assign(s.hot,o):i==="hot-reload/trigger"?s.hot.reload_count++:i==="hot-reload/reload-client"&&s.hot.client_rev++,{...s.hot,enabled:l.hot_reload}}if(i==="prewarm-next-round"&&jt.add(n),i==="replay/start"&&lt.set(n,Date.now()),i==="replay/stop"&&lt.delete(n),i==="replay/status"){let s=Math.floor((Date.now()-(lt.get(n)??Date.now()))/50);return{recording:lt.has(n),ticks:s,bytes:s*128,recovered:Tt&&l===we?[Lt]:[]}}if(!i)return r==="DELETE"?st.splice(st.indexOf(l),1):r==="PUT"&&Object.assign(l,o),l;if(["start","restart","stop"].includes(i)){jt.delete(n),lt.delete(n);let s=l.runtime.deployment;i==="start"&&s?.phase==="prepared_offline"&&(l.runtime.previous_commit=l.runtime.git_commit,l.runtime.git_commit=s.candidate_commit,l.runtime.deployment={...s,phase:"active",candidate_commit:void 0,last_success_ms:Date.now()}),l.runtime.state=i==="stop"?"stopped":"running",l.runtime.started_at_ms=Date.now(),l.runtime.pending_deploy=!1}else if(i==="deploy"&&l.runtime.state==="stopped"&&o.mode==="manual")l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:"prepared_offline",blocked:void 0,candidate_commit:"f41d313"};else if(i==="deploy-round-end"||i==="cancel-deploy"){let s=i==="deploy-round-end";l.runtime.pending_deploy=s,l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:s?"waiting":"cancelled",blocked:s?"players":void 0,candidate_commit:s?"f41d313":void 0}}else if(i==="git/sync"||i==="git/rollback"){let s=l.runtime,d=s.git_commit;return s.git_commit=i.endsWith("sync")?(++It*745693).toString(16).padStart(7,"0"):s.previous_commit,s.previous_commit=d,s.last_pull_at_ms=Date.now(),l.test_merges.filter(f=>f.enabled).forEach(f=>{f.last_status="merged",f.commit_sha=s.git_commit}),{commit:s.git_commit,previous_commit:d,branch:l.branch,changed_files:["code/world.dm"],message:Me("done"),has_conflicts:!1}}else if(i.startsWith("test-merges")){let s=Number(c[1]??o.pr_number),d=l.test_merges.find(f=>f.pr_number===s);if(r==="DELETE"&&d)l.test_merges.splice(l.test_merges.indexOf(d),1);else if(r==="PATCH"&&d)Object.assign(d,o);else{if(d)throw Error(Me("duplicate"));l.test_merges.push({pr_number:s,title:String(o.title??""),enabled:!0,last_status:"pending",last_message:""})}}else{if(i==="configs")return Et.map(s=>({path:s,exists:!0}));if(i==="configs/file"){let s=String(t.path??o.path),d=n+"/"+s,f=s.endsWith(".json"),m=String(o.raw??gr.get(d)??rn[Et.indexOf(s)]??""),v={path:s,raw:m,entries:nn(m,f),format:f?"json":"ss13_txt",size_bytes:new TextEncoder().encode(m).length,modified_ms:Date.now()};return r==="PUT"?(gr.set(d,m),{...v,backup_path:"backups/"+d+".bak"}):v}else if(i==="logs")return[{ts:Date.now(),stream:"stdout",line:"[world] NovaSector station initialized"},{ts:Date.now(),stream:"runtime.log",line:"[INFO] Round controller ready"}]}return l};var on={title:["权限、多令牌与审计日志","Access Tokens & Audit Log"],identity:["当前登录身份","Current Session Identity"],roleOwner:["服主 (Owner)","Owner"],roleOperator:["运维 / 副服主 (Operator)","Operator"],roleModerator:["管理 / 巡查 (Moderator)","Moderator"],roleDeveloper:["开发 / 美工 (Developer)","Developer"],roleViewer:["只读观察 (Viewer)","Viewer"],descOwner:["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。","Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],descOperator:["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。","Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],descModerator:["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。","Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],descDeveloper:["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。","Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],descViewer:["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。","Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],issueTitle:["签发新访问令牌","Issue New Access Token"],label:["令牌名称 / 成员备注","Token label / member"],labelPh:["例如：副服主-小明 / 巡查组-回放","e.g. Co-Host Alice / Mod Team"],role:["角色权限","Role"],expiry:["有效期","Expiration"],expNever:["永不过期","Never expires"],exp24h:["24 小时","24 hours"],exp7d:["7 天","7 days"],exp30d:["30 天","30 days"],exp90d:["90 天","90 days"],scope:["实例访问范围（不勾选 = 全部实例）","Instance scope (unchecked = all instances)"],allInstances:["全部实例","All instances"],issueBtn:["生成令牌","Generate Token"],secretTitle:["新令牌已生成（仅展示这一次，请立即复制保存）","Token Created (Shown Once — Copy Now)"],tokenSecret:["访问令牌 (Token)","Access Token"],directLogin:["网页一键直登链接","One-Click Web Login URL"],clientHint:["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。","Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],dismiss:["我已保存","Done"],tokensTitle:["已签发令牌列表","Issued Access Tokens"],emptyTokens:["尚未签发子令牌。当前仅使用主服主令牌（root）。","No scoped tokens issued yet. Only the master root token is active."],statusActive:["有效","Active"],statusRevoked:["已吊销","Revoked"],statusExpired:["已过期","Expired"],rotate:["轮换密钥","Rotate"],revoke:["吊销","Revoke"],restore:["恢复启用","Re-enable"],remove:["删除","Delete"],confirmRevoke:["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。","Revoke token '{label}' immediately? Existing sessions using it will be blocked."],confirmRotate:["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。","Rotate secret for '{label}'? The previous token will stop working immediately."],confirmDelete:["确定永久删除令牌记录「{label}」吗？","Permanently delete token record '{label}'?"],usageInfo:["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}","{n} uses · last IP: {ip} · last used: {at}"],neverUsed:["尚未使用","Never used"],expiresAt:["到期: {at}","Expires: {at}"],auditTitle:["操作审计日志","Audit Log"],auditEmpty:["暂无符合条件的审计记录。","No matching audit entries."],filterRole:["按角色筛选","Role"],filterInst:["按实例筛选","Instance"],filterQuery:["搜索操作 / 人员 / 路径","Search action / actor / path"],allRoles:["全部角色","All roles"],noAccess:["当前角色无权查看令牌或审计日志。","Your role does not have access to tokens or audit logs."],demoNote:["演示模式下权限管理为本地模拟预览。","Access control is read-only in demo mode."],copied:["已复制到剪贴板","Copied to clipboard"]};function B(e,r){let t=on[e];if(!t)return u(e,r);let o=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?t[0]:t[1];return r?o.replace(/\{(\w+)\}/g,(n,c)=>String(r[c]??n)):o}var wr=["owner","operator","moderator","developer","viewer"];function dt(e){switch(e){case"owner":return B("roleOwner");case"operator":return B("roleOperator");case"moderator":return B("roleModerator");case"developer":return B("roleDeveloper");case"viewer":return B("roleViewer");default:return e||"—"}}function Bt(e){let r="desc"+e.slice(0,1).toUpperCase()+e.slice(1);return B(r)}function At(e){return e==="owner"||e==="operator"?"ok":e==="moderator"||e==="developer"?"amber":""}function zt(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function kr(e){let r=e.can("manage_access"),t=e.can("view_audit"),a=F();e.root.append(a);let o=e.info.principal;if(o){let m=o.allowed_instances?.length?o.allowed_instances.join(", "):B("allInstances");a.append(K("",C(p("h2","",B("identity")),G(dt(o.role),At(o.role)),E(o.label+" ("+o.token_id+")")),S(Bt(o.role)),C(S(B("scope").split("（")[0]+":"),E(m))))}if(!r&&!t){a.append(K("",S(B("noAccess"))));return}if(k.demo){a.append(K("",S(B("demoNote"))));return}let n=p("div","access-reveal-wrap");n.hidden=!0,a.append(n);function c(m,v){let M=`${location.origin+location.pathname}?token=${encodeURIComponent(m)}`,R=re(m);R.readOnly=!0;let h=re(M);h.readOnly=!0,n.hidden=!1,n.replaceChildren(p("section","panel access-secret-card",C(p("strong","",B("secretTitle")),G(dt(v.role),At(v.role)),E(v.label)),Q(B("tokenSecret"),C(R,W(u("copy"),()=>{$e(m),J(B("copied"))},"primary"))),Q(B("directLogin"),C(h,W(u("copy"),()=>{$e(M),J(B("copied"))}))),S(B("clientHint")),C(W(B("dismiss"),()=>{n.hidden=!0,n.replaceChildren()})))),n.scrollIntoView({behavior:"smooth",block:"nearest"})}if(r){let m=re();m.placeholder=B("labelPh"),m.maxLength=80;let v=oe(wr.map(T=>[T,dt(T)]),"operator"),g=S(Bt(v.value));v.onchange=()=>{g.textContent=Bt(v.value)};let M=oe([["0",B("expNever")],["24",B("exp24h")],["168",B("exp7d")],["720",B("exp30d")],["2160",B("exp90d")]],"720"),R=new Set,h=C();for(let T of e.instances){let I=re("","checkbox");I.onchange=()=>{I.checked?R.add(T.id):R.delete(T.id)},h.append(p("label","check",I,`${T.name} (${T.id})`))}e.instances.length||h.append(S(B("allInstances")));let z=F(),D=W(B("issueBtn"),async()=>{let T=m.value.trim();if(!T){m.focus();return}let I=Number(M.value)||0,_=await k.request("access/tokens",{method:"POST",body:{label:T,role:v.value,allowed_instances:[...R],expires_in_hours:I>0?I:null},signal:e.signal});m.value="",c(_.token,_.record),J(u("done")),await O(),t&&await f()},"primary");a.append(K("",p("h2","",B("issueTitle")),ue(p("label","field",p("span","",B("label")),m),p("label","field",p("span","",B("role")),v),p("label","field",p("span","",B("expiry")),M)),g,p("div","field",p("span","",B("scope")),h),C(D)),K("",C(p("h2","",B("tokensTitle")),q("refresh",O)),z));async function O(){let T=await k.request("access/tokens",{signal:e.signal});if(e.signal.aborted)return;let I=T.tokens??[];if(!I.length){z.replaceChildren(S(B("emptyTokens")));return}z.replaceChildren(...I.map(_=>{let Z=_.status==="active"?"statusActive":_.status==="revoked"?"statusRevoked":"statusExpired",N=_.status==="active"?"ok":_.status==="revoked"?"bad":"amber",ne=_.allowed_instances.length?_.allowed_instances.join(", "):B("allInstances"),H=_.use_count>0?B("usageInfo",{n:_.use_count,ip:_.last_used_ip||"—",at:zt(_.last_used_at_ms)}):B("neverUsed"),A=_.expires_at_ms?B("expiresAt",{at:zt(_.expires_at_ms)}):B("expNever"),x=W(B("rotate"),async()=>{if(!await ge(B("confirmRotate",{label:_.label}),{signal:e.signal}))return;let ae=await k.request("access/tokens/"+encodeURIComponent(_.id)+"/rotate",{method:"POST",signal:e.signal});c(ae.token,ae.record),J(u("done")),await O(),t&&await f()}),P=_.revoked?W(B("restore"),async()=>{await k.request("access/tokens/"+encodeURIComponent(_.id),{method:"PATCH",body:{revoked:!1},signal:e.signal}),J(u("done")),await O(),t&&await f()}):W(B("revoke"),async()=>{await ge(B("confirmRevoke",{label:_.label}),{danger:!0,signal:e.signal})&&(await k.request("access/tokens/"+encodeURIComponent(_.id)+"/revoke",{method:"POST",signal:e.signal}),J(u("done")),await O(),t&&await f())},"danger"),$=W(B("remove"),async()=>{await ge(B("confirmDelete",{label:_.label}),{danger:!0,signal:e.signal})&&(await k.request("access/tokens/"+encodeURIComponent(_.id),{method:"DELETE",signal:e.signal}),J(u("done")),await O(),t&&await f())},"text-btn");return p("div","record access-token-row",C(p("strong","",_.label),G(dt(_.role),At(_.role)),G(B(Z),N),E(_.token_prefix),E(ne)),S(`${H} · ${A}`),C(x,P,$))}))}X(O)}let i=F(),l=oe([["",B("allRoles")],...wr.map(m=>[m,dt(m)])],""),s=oe([["",B("allInstances")],...e.instances.map(m=>[m.id,m.name])],""),d=re("","search");d.placeholder=B("filterQuery");async function f(){if(!t)return;let m=await k.request("access/audit",{query:{limit:150,role:l.value||void 0,instance:s.value||void 0,action:d.value.trim()||void 0},signal:e.signal});if(e.signal.aborted)return;let v=m.entries??[];if(!v.length){i.replaceChildren(S(B("auditEmpty")));return}i.replaceChildren(...v.map(g=>{let M=g.status>=500?"bad":g.status===403?"amber":g.status>=400?"bad":"ok";return p("div","audit-row",C(E(zt(g.ts_ms)),G(String(g.status),M),G(dt(g.role),At(g.role)),p("strong","",g.actor_label),E(g.ip),E(`${g.method} ${g.action}`),g.instance_id&&G(g.instance_id)),S(g.path+(g.detail?` — ${g.detail}`:"")))}))}t&&(l.onchange=()=>X(f),s.onchange=()=>X(f),d.onkeydown=m=>{m.key==="Enter"&&X(f)},a.append(K("",C(p("h2","",B("auditTitle")),q("refresh",f)),ue(p("label","field",p("span","",B("filterRole")),l),p("label","field",p("span","",B("filterInst")),s),p("label","field",p("span","",B("filterQuery")),d)),i)),X(f))}function ut(e){let r=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(r)&&!/^[a-z]:/i.test(r))return r;let t=r.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(t.startsWith("//")?"/":"")+t.replace(/\/{2,}/g,"/")}var sn=[2],ln=[2,1,4,8],cn=[2,1,4,8,6,10,5,9];function Dt(e){return e===8?cn:e===4?ln:sn}function xr(e,r,t,a){return e+a*r+t}function qt(e,r,t,a){return{x:e%r*t,y:Math.floor(e/r)*a,width:t,height:a}}function Sr(e,r,t){let a=Array.from({length:e},(o,n)=>n);return t&&a.push(...a.slice(1,-1).reverse()),a.map(o=>({frame:o,ms:(r[o]>0?r[o]:1)*100}))}function Ht(e,r,t,a,o,n){if(a<0||a>=r||o<0||o>=t)return 0;let c=o*r+a,i=e.slice(c*4,c*4+4);if(i.every((f,m)=>f===n[m]))return 0;let l=[c];e.set(n,c*4);let s=0;function d(f){i.every((m,v)=>m===e[f*4+v])&&(e.set(n,f*4),l.push(f))}for(;l.length;){let f=l.pop();s++,f%r&&d(f-1),f%r<r-1&&d(f+1),f>=r&&d(f-r),f<r*(t-1)&&d(f+r)}return s}function Cr(e,r,t,a){let o=[],n=Math.abs(t-e),c=-Math.abs(a-r),i=Math.sign(t-e),l=Math.sign(a-r),s=n+c;for(;;){if(o.push([e,r]),e===t&&r===a)return o;let d=s*2;d>=c&&(s+=c,e+=i),d<=n&&(s+=n,r+=l)}}var Pt=class{past=[];future=[];get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(r){this.past.push(r),this.past.length>30&&this.past.shift(),this.future=[]}undo(r){if(this.past.length)return this.future.push(r),this.past.pop()}redo(r){if(this.future.length)return this.past.push(r),this.future.pop()}};function Rr(e,r,t,a){let o=(n,c)=>Math.max(0,Math.min(c-1,Math.floor(n*c)));return{x:1+o(e,t),y:a-o(r,a)}}function Tr(e,r,t,a){return{left:100*(e-.5)/t,top:100*(a-r+.5)/a}}function Ar(e,r){let t=e?e.split(`
`):[],a=r?r.split(`
`):[],o=[],n=0,c=0,i=t.length,l=a.length;for(;n<i&&c<l&&t[n]===a[c];)o.push({kind:"same",text:t[n++]}),c++;for(;i>n&&l>c&&t[i-1]===a[l-1];)i--,l--;let s=i-n,d=l-c,f=d+1,m=n,v=c,g=s*d<=1e6?new Uint32Array((s+1)*f):null;if(g)for(let M=s-1;M>=0;M--)for(let R=d-1;R>=0;R--){let h=M*f+R;g[h]=t[m+M]===a[v+R]?1+g[h+f+1]:Math.max(g[h+1],g[h+f])}for(;n<i||c<l;){let M=(n-m)*f+c-v;n<i&&c<l&&t[n]===a[c]?(o.push({kind:"same",text:t[n++]}),c++):n<i&&(c===l||!g||g[M+f]>=g[M+1])?o.push({kind:"remove",text:t[n++]}):o.push({kind:"add",text:a[c++]})}for(;n<t.length;n++)o.push({kind:"same",text:t[n]});return o}function Ut(e,r,t){let{x:a,y:o,width:n,height:c}=qt(t,e.cols,e.width,e.height),i=new Uint8ClampedArray(n*c*4);for(let l=0;l<c;l++){let s=((o+l)*r.width+a)*4;i.set(r.data.subarray(s,s+n*4),l*n*4)}return{data:i,width:n,height:c}}function Mt(e,r,t,a){let{x:o,y:n,width:c,height:i}=qt(t,e.cols,e.width,e.height);for(let l=0;l<i;l++)r.data.set(a.data.subarray(l*c*4,(l+1)*c*4),((n+l)*r.width+o)*4)}function Pr(e,r,t,a){let o=0,n=t.map(d=>{let f=o;return o+=d.dirs*d.frames,{...d,first_slot:f}}),c=Math.min(Math.max(1,e.cols),o),i=Math.ceil(o/c),l={...e,states:n,cols:c,rows:i,sheet_width:c*e.width,sheet_height:i*e.height},s={width:l.sheet_width,height:l.sheet_height,data:new Uint8ClampedArray(l.sheet_width*l.sheet_height*4)};return l.states.forEach((d,f)=>{let m=e.states[f];if(m)for(let v=0;v<d.frames;v++)for(let g=0;g<Math.min(m.dirs,d.dirs);g++){let M=v+ +(a?.state===f&&v>=a.frame);M<m.frames&&Mt(l,s,d.first_slot+v*d.dirs+g,Ut(e,r,m.first_slot+M*m.dirs+g))}}),{sheet:l,pixels:s}}function pt(e,r){let t=p("canvas");return t.width=e,t.height=r,t.getContext("2d").imageSmoothingEnabled=!1,t}function qe(e,r){let t=e.getContext("2d"),a=t.createImageData(r.width,r.height);a.data.set(r.data),t.putImageData(a,0,0)}function dn(e){let r=t=>parseInt(e.slice(t,t+2),16);return[r(1),r(3),r(5),255]}function Dr(e,r,t=3){return"#"+Array.from(e.subarray(r,r+t),a=>a.toString(16).padStart(2,"0")).join("")}var Mr=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],Vt=new Map;function Or(e,r){let t=re("icons/new.dmi"),a=re("idle"),o=pe(32,1,512),n=pe(32,1,512),c=oe(["1","4","8"]),i=pe(1,1,128);t.required=o.required=n.required=i.required=!0,t.pattern=".+\\.[dD][mM][iI]";let l=at("newDmi",yt("create",[Q("path",t),Q("stateName",a),ue(Q("width",o),Q("height",n),Q("dirs",c),Q("frames",i))],async()=>{if(o.valueAsNumber*n.valueAsNumber*Number(c.value)*i.valueAsNumber>16777216)throw Error(u("invalid"));let s=ut(t.value);if((await k.request("atelier/dmi/tree",{query:{q:s,limit:500},wrap:"files",signal:r})).some(f=>ut(f.path).toLowerCase()===s.toLowerCase()))throw Error(u("duplicate"));await k.request("atelier/dmi/create",{method:"POST",signal:r,body:{path:s,width:o.valueAsNumber,height:n.valueAsNumber,initial_state:a.value,dirs:Number(c.value),frames:i.valueAsNumber}}),l.close(),await e(s)}))}async function un(e,r){let t=await k.request("atelier/dmi/meta",{query:{path:e},signal:r,wrap:"meta"}),a=new Image;a.src=k.demo?Xt(e):Zt(e,k.token),await a.decode(),r.throwIfAborted();let o=pt(a.naturalWidth,a.naturalHeight),n=o.getContext("2d");return n.drawImage(a,0,0),{sheet:t,pixels:n.getImageData(0,0,o.width,o.height),history:new Pt,state:0,frame:0,dir:0,dirty:!1}}async function Er(e,r,t,a){let o=(k.demo?"demo:":"live:")+t,n=Vt.get(o)??await un(t,a);a.throwIfAborted();let{width:c,height:i}=n.sheet,l=()=>n.sheet.states[n.state],s=(b=n.frame)=>xr(l().first_slot,l().dirs,n.dir,b),d=(b=n.frame)=>Ut(n.sheet,n.pixels,s(b)),f=()=>{n.dirty=!0,Vt.set(o,n),m.textContent=t+" *"},m=E(t),v=C(),g=C(),M=F(),R=p("div","frames"),h=pt(c,i),z=p("div","pixel-layers"),D=p("div","pixel-board"),O=pt(c,i),T=pt(c,i),I=p("div","pixel-grid"),_=E("—"),Z=F(),N=F(),ne=new Map,H=re(Mr[0],"color"),A=pe(8,1,24);A.type="range",A.setAttribute("aria-label",u("zoom"));let x=E("8×"),P=()=>l(),$="pencil",ae=!1,fe=!1,Ee=!0,be=!0,Ce=0,He=0,Qe=0,de;h.tabIndex=0,h.setAttribute("aria-label",u("editor")),O.setAttribute("aria-label",u("animation"));function Ne(b=!1){return{state:n.state,dir:n.dir,frame:n.frame,cell:b?{...n.pixels,width:n.pixels.width,height:n.pixels.height,data:n.pixels.data.slice()}:d(),sheet:b?structuredClone(n.sheet):void 0}}function Le(b=!1){n.history.push(Ne(b)),f()}function Ue(b){let w=b?n.history.redoTarget:n.history.undoTarget;if(!w)return;w.sheet||(n.state=w.state,n.frame=w.frame,n.dir=w.dir);let V=Ne(!!w.sheet),ie=b?n.history.redo(V):n.history.undo(V);n.state=ie.state,n.frame=ie.frame,n.dir=ie.dir,ie.sheet?(n.sheet=ie.sheet,n.pixels=ie.cell):Mt(n.sheet,n.pixels,s(),ie.cell),f(),xe()}function Re(b){$=b;for(let[w,V]of ne)V.classList.toggle("selected",w===$),V.setAttribute("aria-pressed",String(w===$))}for(let b of["pencil","eraser","fill","dropper"]){let w=q(b,()=>Re(b));g.append(w),ne.set(b,w)}let ht=_e("mirror",!1,b=>{ae=b});Re($),g.append(ht,q("undo",()=>Ue(!1)),q("redo",()=>Ue(!0)));function Ve(){let b=Number(A.value);z.style.width=c*b+"px",z.style.height=i*b+"px",I.style.backgroundSize=b+"px "+b+"px",I.hidden=!Ee||b<3,x.textContent=b+"×"}A.oninput=Ve;let Ie=255;H.oninput=()=>{Ie=255},z.append(T,h,I),D.append(z);function je(b=!1){if(qe(h,d()),T.hidden=!fe||P().frames<2,T.hidden||qe(T,d((n.frame+P().frames-1)%P().frames)),b){let w=R.children[n.frame]?.querySelector("canvas");w&&qe(w,d())}else for(let[w,V]of Array.from(R.querySelectorAll("canvas")).entries())qe(V,d(w));be||qe(O,d())}function ke(){if(clearTimeout(He),a.aborted)return;if(!be){qe(O,d());return}let b=Sr(P().frames,P().delays,P().rewind),w=b[Ce%b.length];qe(O,d(w.frame)),He=window.setTimeout(()=>{if(Ce=(Ce+1)%b.length,!Ce&&++Qe>=P().loop_count&&P().loop_count>0){be=!1,gt.textContent=u("play");return}ke()},w.ms)}let gt=q("stopPlay",()=>{be=!be,Qe=0,gt.textContent=u(be?"stopPlay":"play"),ke()});a.addEventListener("abort",()=>clearTimeout(He),{once:!0});function Te(b,w){Le(!0),Object.assign(n,Pr(n.sheet,n.pixels,b,w)),n.dir=Math.min(n.dir,P().dirs-1),n.frame=Math.min(n.frame,P().frames-1),xe()}function Ze(){let b=re(),w=oe(["1","4","8"]),V=at("newState",yt("add",[Q("stateName",b),Q("dirs",w)],()=>{if(n.sheet.states.some(ie=>ie.name===b.value))throw Error(u("duplicate"));Te([...n.sheet.states,Jt(b.value,Number(w.value))]),n.state=n.sheet.states.length-1,n.dir=n.frame=0,xe(),V.close()}))}function xe(){v.replaceChildren(...n.sheet.states.map((ee,le)=>{let ce=(ee.name||u("blankState"))+" · "+ee.dirs+"×"+ee.frames,ye=W(ce,()=>{n.state=le,n.frame=n.dir=0,xe()},le===n.state?"selected":"");return ye.title=ce,ye}),q("newState",Ze));let b=oe(["1","4","8"],String(P().dirs)),w=pe(P().delays[n.frame]??1,.01);w.step="any",b.onchange=()=>{let ee=structuredClone(n.sheet.states);ee[n.state].dirs=Number(b.value),Te(ee)},w.onchange=()=>{!w.value||!w.reportValidity()||(Le(!0),P().delays[n.frame]=w.valueAsNumber,ke())};let V={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};M.replaceChildren(Q("dirs",b),C(...Dt(P().dirs).map((ee,le)=>W(V[ee]+" "+ee,()=>{n.dir=le,xe()},le===n.dir?"selected":"")))),R.replaceChildren(...Array.from({length:P().frames},(ee,le)=>{let ce=W("",()=>{n.frame=le,xe()},le===n.frame?"selected":""),ye=pt(c,i);return ce.title=u("frame",{n:le+1}),ce.setAttribute("aria-label",ce.title),ce.append(ye,E(le+1)),ce}));let ie=q("delFrame",()=>{let ee=structuredClone(n.sheet.states),le=ee[n.state];le.frames--,le.delays.splice(n.frame,1),Te(ee,{state:n.state,frame:n.frame})});ie.disabled=P().frames===1,N.replaceChildren(Q("delay",w),_e("rewind",P().rewind,ee=>{Le(!0),P().rewind=ee,Ce=0,ke()}),C(q("addFrame",()=>{let ee=structuredClone(n.sheet.states);ee[n.state].frames++,ee[n.state].delays.push(1),Te(ee)}),ie)),Ce=n.frame,Qe=0,je(),ke(),Ve()}function Xe(b){let w=h.getBoundingClientRect();return{x:Math.min(c-1,Math.max(0,Math.floor((b.clientX-w.left)*c/w.width))),y:Math.min(i-1,Math.max(0,Math.floor((b.clientY-w.top)*i/w.height)))}}function Ae(b,w,V){_.textContent="("+w+", "+V+")  "+Dr(b.data,(V*c+w)*4,4).toUpperCase()}function We(b,w){if(!de)return;let{cell:V}=de,[ie,ee,le]=dn(H.value),ce=$==="eraser"?[0,0,0,0]:[ie,ee,le,Ie];if($==="fill")Ht(V.data,c,i,b,w,ce),ae&&Ht(V.data,c,i,c-1-b,w,ce);else for(let[ye,y]of Cr(de.x,de.y,b,w))V.data.set(ce,(y*c+ye)*4),ae&&V.data.set(ce,(y*c+c-1-ye)*4);de.x=b,de.y=w,Mt(n.sheet,n.pixels,s(),V),je(!0),Ae(V,b,w)}h.onpointerdown=b=>{if(b.button!==0||de)return;let{x:w,y:V}=Xe(b),ie=d();if(h.focus(),Ae(ie,w,V),$==="dropper"){H.value=Dr(ie.data,(V*c+w)*4),Ie=ie.data[(V*c+w)*4+3];return}Le(),h.setPointerCapture(b.pointerId),de={id:b.pointerId,x:w,y:V,cell:ie},We(w,V)},h.onpointermove=b=>{let{x:w,y:V}=Xe(b);de?.id===b.pointerId&&$!=="fill"?We(w,V):Ae(de?.cell??d(),w,V)},h.onlostpointercapture=()=>{de=void 0},h.onpointerup=b=>{h.hasPointerCapture(b.pointerId)&&h.releasePointerCapture(b.pointerId)},window.addEventListener("keydown",b=>{if(document.querySelector("dialog[open]")||b.target instanceof Element&&b.target.closest("input,textarea,select,[contenteditable]"))return;let w=b.key.toLowerCase();if(b.ctrlKey||b.metaKey){(w==="z"||w==="y")&&(b.preventDefault(),Ue(w==="y"||b.shiftKey));return}let V={b:"pencil",e:"eraser",g:"fill",i:"dropper"};V[w]&&Re(V[w]),w==="m"&&ht.querySelector("input").click()},{signal:a}),Z.append(O,gt,R,N);let Ge=e.instances.filter(b=>b.runtime.state==="running"),Be=oe(Ge.map(b=>[b.id,b.name]));async function bt(b){let w=pt(n.pixels.width,n.pixels.height);qe(w,n.pixels);let V={path:t,width:c,height:i,states:n.sheet.states,png_base64:w.toDataURL("image/png").split(",")[1],...b&&{live_push_target:Be.value}},ie=n.history.undoTarget,ee=Be.value,le=Be.selectedOptions[0]?.text,ce=await k.request("atelier/dmi/save",{method:"POST",body:V,signal:a,wrap:"result"});if(n.history.undoTarget===ie&&(Vt.delete(o),n.dirty=!1,m.textContent=t),J(u("saved")+" · "+t),b)try{ce.live_push||await k.request("dev/hot-reload",{method:"POST",body:{instance_id:ee,paths:[t]},signal:a}),J(u("pushSent",{name:le}))}catch(ye){throw Error(u("partialPush",{error:String(ye)}))}}let et=q("push",()=>bt(!0));et.disabled=!Ge.length;let Fe=C(...Mr.map(b=>{let w=W("",()=>{H.value=b,Ie=255},"swatch");return w.style.backgroundColor=b,w.title=u("color")+" "+b,w.setAttribute("aria-label",w.title),w})),tt=K("states",v);e.root.querySelector(".rail")?.append(tt),a.addEventListener("abort",()=>tt.remove(),{once:!0}),r.append(m,p("div","pixel-layout",K("editor",g,D,C(Q("zoom",A),x,_e("grid",!0,b=>{Ee=b,Ve()}),_e("onion",!1,b=>{fe=b,je()})),C(Q("color",H),Fe),_),K("animation",M,Z)),C(q("saveDmi",()=>bt(!1),"primary"),Q("selectInstance",Be),et)),n.dirty&&(m.textContent+=" *"),xe()}var Nr=(e,r)=>Math.max(1,Math.min(r,e));function Lr(e,r,t,a,o,n){let c=Math.min(o,35),i=Math.min(n,23);return{path:e,z:a,width:c,height:i,x:Nr(r-Math.floor(c/2),o-c+1),y:Nr(t-Math.floor(i/2),n-i+1)}}async function Ir(e,r,t,a){let o=await k.request("atelier/gags/config",{query:{path:t},wrap:"config",signal:a}),n=oe(o.states.map(D=>[D,D||u("blankState")])),c=oe(Dt(8).map(D=>String(D))),i=oe(["4","8","12"].map(D=>[D,D+"×"]),"8"),l=re(o.inferred_icon_path??""),s=pe(0),d=p("img","pixel-image"),f=F(),m=S("");d.alt=u("preview");let v=p("div","gags-stage",d),g=32,M=0;function R(){d.style.width=g*Number(i.value)+"px"}let h=Array.from({length:o.color_slots},(D,O)=>re(["#d19345","#f5d6a0","#65e6d3","#7099ba"][O%4],"color"));async function z(){let D=++M,O=await k.request("atelier/gags/render",{method:"POST",signal:a,wrap:"result",body:{config_path:t,icon_state:n.value,dir:Number(c.value),frame:s.valueAsNumber||0,icon_path:l.value||void 0,colors:h.map(T=>T.value)}});D!==M||a.aborted||(g=O.width,d.src="data:image/png;base64,"+O.png_base64,R(),m.textContent=O.missing_icon??"",f.replaceChildren(...O.layers.map(T=>C(G(u(T.found?"detected":"missing"),T.found?"ok":"bad"),E(T.layer_type),E(T.icon_state),E(T.blend_mode),E(T.applied_color)))))}for(let D of[n,c,l,s,...h])D.onchange=()=>X(z);i.onchange=R,r.append(E(t),p("div","inspector-grid",K("palette",Q("path",l),ue(Q("states",n),Q("dirs",c),Q("frames",s),Q("zoom",i)),C(...h.map((D,O)=>Q(u("color")+" "+(o.color_ids[O]??O+1),D))),q("random",async()=>{for(let D of h)D.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await z()})),K("preview",v,m)),K("layers",f)),await z()}async function jr(e,r,t,a,o){let n=oe(["1"]),c=oe(["1","2","4","8"].map(A=>[A,A+"×"])),i=F(),l=E(""),s=F(S(u("tileHint"))),d=p("div","hit-list"),f=re("","search"),m=p("img","map-image"),v=p("div","map-pins"),g=p("div","map-sheet",m,v),M=p("div","map-viewport",g);m.draggable=!1,m.alt=u("dmm"),M.tabIndex=0;let R,h,z=[],D=0,O=0;function T(A,x,P,$){let ae=Tr(A,x,R.width,R.height),fe=W("",()=>_(A,x),"pin"+($?" focus":""));return fe.style.left=ae.left+"%",fe.style.top=ae.top+"%",fe.title=P,fe.setAttribute("aria-label",P),fe}function I(){if(!R)return;let A=Number(n.value);v.replaceChildren(...z.filter(x=>x.z===A).map(x=>T(x.x,x.y,x.path+" ("+[x.x,x.y,x.z].join(",")+")",!1))),h?.z===A&&v.append(T(h.x,h.y,u("tile")+" "+[h.x,h.y,A].join(","),!0))}async function _(A,x,P=Number(n.value)){let $=++O;if(P!==Number(n.value)&&(n.value=String(P),await Z(P)),$!==O||a.aborted)return;h={x:A,y:x,z:P},I();let ae=await k.request("atelier/dmm/tile",{query:{path:t,x:A,y:x,z:P},signal:a,wrap:"tile"});$!==O||a.aborted||s.replaceChildren(E("("+[A,x,P].join(", ")+") · "+(ae.key??"—")),...ae.prefabs.map(fe=>p("div","record",C(G(u(fe.kind)),E(fe.path)),...(fe.vars??[]).map(Ee=>E(Ee.key+" = "+Ee.value)))))}async function Z(A){let x=++D,P=await k.request("atelier/dmm/summary",{query:{path:t,z:A},wrap:"summary",signal:a});x!==D||a.aborted||(R=P,n.replaceChildren(...R.z_levels.map($=>new Option(String($),String($)))),n.value=String(R.z_level),m.src="data:image/png;base64,"+R.minimap_png_base64,l.textContent=R.width+" × "+R.height+" · Z "+R.z_level,i.replaceChildren(...R.legend.map($=>{let ae=p("i","legend-color");return ae.style.backgroundColor=$.color,C(ae,E($.label),G(String($.count)))})),I())}n.onchange=()=>{O++,h=void 0,s.replaceChildren(S(u("tileHint"))),X(()=>Z(Number(n.value)))},c.onchange=()=>{g.style.width=Number(c.value)*100+"%"};let N;g.onpointerdown=A=>{A.button!==0||A.target.closest("button")||!R||(g.setPointerCapture(A.pointerId),N={x:A.clientX,y:A.clientY,left:M.scrollLeft,top:M.scrollTop,moved:!1})},g.onpointermove=A=>{if(!N)return;let x=A.clientX-N.x,P=A.clientY-N.y;Math.hypot(x,P)>4&&(N.moved=!0),N.moved&&(M.scrollLeft=N.left-x,M.scrollTop=N.top-P)},g.onpointerup=A=>{if(!N)return;let x=N.moved;if(N=void 0,!x){let P=g.getBoundingClientRect(),$=Rr((A.clientX-P.left)/P.width,(A.clientY-P.top)/P.height,R.width,R.height);X(()=>_($.x,$.y))}},g.onpointercancel=()=>{N=void 0},M.onkeydown=A=>{if(!R||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(A.key))return;A.preventDefault();let x=(h?.x??1)+ +(A.key==="ArrowRight")-+(A.key==="ArrowLeft"),P=(h?.y??1)+ +(A.key==="ArrowUp")-+(A.key==="ArrowDown");X(()=>_(Math.max(1,Math.min(R.width,x)),Math.max(1,Math.min(R.height,P))))};let ne=S(""),H=yt("search",[Q("mapSearch",f)],async()=>{if(!f.value.trim()){z=[],d.replaceChildren(),ne.textContent="",I();return}let A=await k.request("atelier/dmm/search",{query:{path:t,q:f.value,limit:200},signal:a,wrap:"result"});z=A.matches,ne.textContent=u("hits",{n:A.total_matches})+(A.truncated?" · "+z.length:""),I(),d.replaceChildren(...z.map(x=>W("("+[x.x,x.y,x.z].join(", ")+") "+x.path,async()=>{await _(x.x,x.y,x.z),v.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});r.append(E(t),K("dmm",C(Q("level",n),Q("zoom",c),l,!k.demo&&q("editRegion",()=>{R&&o(Lr(t,h?.x??Math.ceil(R.width/2),h?.y??Math.ceil(R.height/2),R.z_level,R.width,R.height))},"primary")),M),ue(K("tile",s),K("legend",i)),K("mapSearch",H,ne,d)),await Z(1)}var Wt;async function Br(e,r,t){Wt??=new Promise((o,n)=>{let c=document.createElement("script");c.services=nt.services;let i="?v=f65a601091";c.src=nt.services.withBridgeToken(`./world.js${i}`),c.onload=c.onerror=()=>{c.remove(),c.mount?o(c.mount):(Wt=void 0,n(Error(u("error"))))},document.head.append(c)});let a=S(u("loading"));e.replaceChildren(a);try{let o=await Wt;r.aborted||o(e,r,t)}finally{a.remove()}}var Gt="world",zr={};function qr(e){e.initialTool&&(Gt=e.initialTool);let r=p("div",e.embedded?"embed-subtabs":""),t=p("div","atelier-layout"),a=p("div","atelier-top row",!e.embedded&&p("h1","",u("atelier")),r);e.root.append(a,t);let o=vt(e.signal);function n(c,i){o.abort(),o=vt(e.signal),Gt=c;let l=o.signal;if(r.replaceChildren(tr(["world","dmm","dmi","gags"],c,n)),t.className=c==="world"?"world-root":"atelier-layout",c==="world"){X(()=>Br(t,l,i));return}let s=p("aside","rail stack"),d=p("div","atelier-editor stack"),f=F(),m=re("","search");t.replaceChildren(s,d),s.append(p("h3","",u("paths")),Q("search",m),f);let v=vt(o.signal),g=0,M="",R=0;function h(D){v.abort(),v=vt(o.signal),d.replaceChildren(),M=zr[c]=D;for(let O of f.querySelectorAll("button"))O.classList.toggle("current",O.dataset.path===D);X(()=>c==="dmm"?jr(e,d,D,v.signal,O=>n("world",O)):(c==="dmi"?Er:Ir)(e,d,D,v.signal))}async function z(){let D=++g,O=c==="dmi"?"dmi/tree":c+"/list",T=await k.request("atelier/"+O,{query:{q:ut(m.value),limit:500},wrap:c==="gags"?"configs":"files",signal:l});if(!(D!==g||l.aborted)){for(let I of T)I.path=ut(I.path);if(f.replaceChildren(...T.map(I=>{let _=q(I.name,()=>h(I.path),"file-choice");return _.title=I.path,_.dataset.path=I.path,_.classList.toggle("current",I.path===M),_})),!T.length){f.append(S(u("noAssets")));return}M||h(T.find(I=>I.path===zr[c])?.path??T[0].path)}}c==="dmi"&&s.append(q("newDmi",()=>Or(async D=>{m.value="",await z(),h(D)},o.signal))),m.oninput=()=>{clearTimeout(R),g++,R=window.setTimeout(()=>X(z),150)},o.signal.addEventListener("abort",()=>clearTimeout(R),{once:!0}),X(z)}n(Gt)}function Hr(e){return e.status==="partial"?[".dmrec.partial","amber"]:e.status==="recovered"?[".recovered.dmrec","ok"]:[e.kind==="visual"?".dmrec":".dmreplay",""]}function Ur(e=""){let r=new Map;for(let t of e.split(`
`)){let a=t.trimEnd(),o=a.lastIndexOf(" ");if(o<1)continue;let n=a.slice(0,o).split(";"),c=n.at(-1).trim();if(!c||c==="(vm_overhead)"||n[0]==="tick"&&n.length<=2)continue;let i=Number(a.slice(o+1));i>0&&Number.isFinite(i)&&r.set(c,(r.get(c)??0)+i)}return[...r].sort((t,a)=>a[1]-t[1]).slice(0,8)}function Vr(e){let r=e?.next_round_standby??e?.warm_standby??e?.warmStandby??e?.prewarm_next_round??e?.next_round??e?.warm_standby_state,t=typeof r=="object"&&r?r.state??r.status??r.ready:r;return typeof t=="number"?["idle","warming","snapshotReady","liveReady","waitingVote"][t]??"missing":t==="waiting_vote"?"waitingVote":t==="snapshot"?"snapshotReady":t==="ready"?"liveReady":t===!0?"ready":t===!1?"idle":t||"missing"}function me(e){if(e==null)return"—";if(e<1024)return e+" B";let r=e<1048576?1:e<1073741824?2:3;return(e/1024**r).toFixed(1)+[""," KiB"," MiB"," GiB"][r]}function wt(e){let r=Math.floor((e.duration_ms??0)/1e3),t=e.duration_ms==null?"":Math.floor(r/60)+":"+String(r%60).padStart(2,"0");return[e.map_name||e.header?.map_name||e.world_name||e.header?.world_name,t,me(e.size_bytes??e.byte_len)].filter(Boolean).join(" · ")}function Wr(e,r){let t=encodeURIComponent(r.id??r.round_id??r.filename??""),a=new URL(e);a.pathname.endsWith("/")||(a.pathname+="/");let o=a.href,n=a.origin;function c(i,l){if(i)try{let s=i.startsWith("/")&&!i.startsWith("//")&&a.pathname!=="/"&&!i.startsWith(a.pathname)?i.slice(1):i,d=new URL(s,o);if(d.origin===n&&!d.username&&!d.password&&/^https?:$/.test(d.protocol))return d.href}catch{}return new URL(l,o).href}return{download:c(r.download_url||(r.path?.startsWith("/api/replays/")?r.path:void 0),"api/replays/"+t+"/file"),watch:c(r.watch_url,"?replay="+t)}}function Ft(e){let r=0,t=p("div","phase-bar"),a=C();return Object.entries(e??{}).forEach(([o,n],c)=>{let i=typeof n=="number"?n:n.total_ms,l=p("i","phase-"+c),s=o+" "+i+" ms";r+=i,l.style.flex=String(i),l.title=s,t.append(l),a.append(p("span","phase-label phase-"+c,s))}),{total:r,bar:t,labels:a}}function Ke(e){return e instanceof Se&&e.status===404?u("unsupportedRound"):e instanceof Error?e.message:u("error")}var mt=e=>+e.toFixed(3);function pn(e){let{ticks:r,heap_summary:t}=e,a=F(),o=F();if(r?.length){let l=function(){let s=r[i.valueAsNumber],{bar:d,labels:f}=Ft({VM:mt(s.vm_ms),GC:mt(s.gc_ms),View:mt(s.view_ms),Input:mt(s.input_ms)}),m=u("roundTick",{n:s.tick});i.setAttribute("aria-valuetext",m),o.replaceChildren(C(G(m),f),d)};var c=l;let i=re("","range");i.setAttribute("aria-label",u("tickHistory")),i.min="0",i.max=String(r.length-1),i.value=i.max,i.oninput=l,l(),a.append(o),r.length>1&&a.append(p("label","tick-history",S(u("tickHistory")),i))}else a.append(S(u("missing")));let n=Ur(e.stacks_folded);return F(a,p("h4","",u("hotProcedures")+" · stacks.folded"),n.length?p("div","hot-procs",...n.map(([i,l])=>C(E(i),S(l/1e3+" ms")))):S(u("emptyStacks")),p("h4","",u("heapSummary")),t?C(G(u("objectsCount",{n:t.total_objs})),G(u("listsCount",{n:t.live_lists})),S(u("gcQueue",{pending:t.gc_pending,active:t.gc_collecting}))):S(u("missing")),t?.top_types?.length?C(...t.top_types.slice(0,5).map(([i,l])=>E(i+" × "+l))):null)}function Ot(e,r){let t=e+"/incidents",a=p("div","replay-list",S(u("loading"))),o=F();o.setAttribute("aria-live","polite");let n=0,c=0,i="",l="";function s(m){let v=new Date(m.captured_unix_ms).toLocaleString(),g=W("",async()=>{let R=++n;if(a.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),l===m.id){l="",o.replaceChildren();return}l=m.id,g.setAttribute("aria-expanded","true"),o.replaceChildren(S(u("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(m.id))throw Error(u("invalid"));let h=await k.request(t+"/"+m.id,{signal:r,wrap:"incident"});R===n&&o.replaceChildren(pn(h))}catch(h){!r.aborted&&R===n&&o.replaceChildren(S(h instanceof Se&&h.status===404?u("incidentGone"):Ke(h)))}},"incident");g.setAttribute("aria-expanded",String(l===m.id));let M=G(mt(m.spike_ms)+" / "+mt(m.budget_ms)+" ms",m.spike_ms>m.budget_ms?"amber":"");return M.title=u("spikeBudget"),g.append(E(v),E(u("roundTick",{n:m.tick})),M,p("span","",m.trigger_reason),S(u("clientsCount",{n:m.client_count}))),g}async function d(){let m=++c;try{let v=await k.request(t,{signal:r,wrap:"incidents"});if(m!==c)return;if(!Array.isArray(v))throw Error(u("missing"));f.hidden=!1;let g=v.map(M=>M.id).join(",")||"empty";if(i===g)return;l&&!v.some(M=>M.id===l)&&(++n,l="",o.replaceChildren()),v.sort((M,R)=>R.captured_unix_ms-M.captured_unix_ms),a.replaceChildren(...v.map(s)),v.length||a.append(S(u("none"))),i=g}catch(v){if(m!==c||r.aborted)return;i="",f.hidden=v instanceof Se&&v.status===404,a.replaceChildren(S(Ke(v)))}}let f=q("captureBlackbox",async()=>{try{await k.request(t+"/capture",{signal:r,method:"POST"}),J(u("roundQueued")),await new Promise(m=>setTimeout(m,500)),r.aborted||await d()}catch(m){r.aborted||J(m instanceof Se&&m.status===503?u("captureUnavailable"):Ke(m),!0)}},"primary");return X(d),ot(r,15e3,async()=>{f.hidden||await d()}),K("blackbox",C(f,q("refresh",d,"text-btn")),a,o)}function Gr(e){let{total:r,bar:t,labels:a}=Ft(e.phases_ms),o=typeof e.ticks=="object"?e.ticks.count:e.ticks,n=F(E((o??0)+" ticks · "+r.toFixed(2)+" ms"),t,a);for(let[c,i]of[["top_procs",e.top_procs],["top_natives",e.top_natives]]){n.append(p("h4","mono",u(c)));for(let l of[...i??[]].sort((s,d)=>d.share_pct-s.share_pct)){let s=p("i");s.style.width=Math.max(0,Math.min(100,l.share_pct))+"%",n.append(p("div","flame",s,C(E(l.name),S(u("calls",{n:l.calls})+" · "+(l.self_ms??l.total_ms)+" ms · "+l.share_pct+"%"))))}}return n}function mn(e){let r=oe(Object.keys(it)),t=Kt(it.arithmetic),a=F();r.onchange=()=>{t.value=it[r.value]};async function o(){let n=await k.request("dev/repro",{method:"POST",body:{code:t.value,vs_byond:!0,ticks:2},wrap:"result",allowFailure:!0,signal:e}),c=n.dmrun_stdout??n.dmrun_log??"",i=n.byond_stdout??n.byond_log??"",l=Ar(c,i),s=(f,m,v)=>F(C(E(f),S((m??"—")+" ms")),p("pre","diff",...l.filter(g=>g.kind!==v).map(g=>p("div",g.kind,g.text||" ")))),d=n.matched??n.match;a.replaceChildren(G(u(n.byond_available===!1?"missing":d?"matched":"mismatch"),d?"ok":"bad"),ue(s("DMRun",n.dmrun_ms,"add"),s("BYOND 516",n.byond_ms,"remove")));for(let f of[n.error,n.dmrun_stderr,n.byond_stderr])f&&a.append(p("pre","diagnostic",f))}return k.demo&&X(o),K("lab",Q("preset",r),Q("code",t),q("compare",o,"primary"),a)}async function fn(e,r){let t=await k.request("dev/toolchain",{signal:r,wrap:"toolchain"});for(let[a,o]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"],["BYOND 516","byond"]]){let n=t[o]??t[a],c=Array.isArray(n)?n.length>0:n?.available,i=G(u(c?"detected":"missing"),c?"ok":""),l=C(E(a),i);e.append(l),l.title=Array.isArray(n)?n.join(`
`):n?.path??n?.version??""}}function hn(e,r,t){let a=p("div","replay-list"),o=F();o.setAttribute("role","status");let n=q("recoverPartial",async()=>{o.replaceChildren(S(u("loading")));try{let d=await k.request(r+"/replay/recover",{method:"POST",signal:e}),{recovered:f,skipped:m,errors:v}=d;o.replaceChildren(G(u("recoveryResult",{n:f.length,skip:m,errors:v.length}),v.length||m?"amber":"ok"),...f.map(g=>C(E(g.name),g.incomplete&&S(u("lostTail",{size:me(g.discarded_tail_bytes)})))),...v.map(g=>p("span","bad mono",g.name+" · "+g.error))),await s()}catch(d){e.aborted||o.replaceChildren(p("span","bad",Ke(d)))}},"primary"),c=t?C(n,S(u("recoverTarget",{name:t}))):S(u("recoverOffline"));c.hidden=!0;function i(d){let f=d.kind==="visual",m=[f?wt(d):me(d.size_bytes)];d.markers_count!=null&&m.push(u(d.markers_count===1?"oneMarker":"markers",{n:d.markers_count}));let[v,g]=Hr(d),M=C(G(v,g),E(d.path),S(m.join(" · "))),R=F();return R.setAttribute("role","status"),d.error&&R.append(S(d.error)),f||M.append(q("verifyReplay",async()=>{R.replaceChildren(G(u("verifyingReplay"),"amber"));try{let h=await k.request("dev/replays/verify",{method:"POST",body:{path:d.path},signal:e,allowFailure:!0}),z=h.timed_out?"verifyTimeout":h.passed?"verifyPass":"verifyFail";R.replaceChildren(C(G(u(z),h.passed?"ok":"bad"),E(h.elapsed_ms+" ms · "+u("exitCode",{n:h.exit_code}))));let D=[h.stdout,h.stderr].filter(Boolean).join(`
`);D&&R.append(p("pre","",D))}catch(h){e.aborted||R.replaceChildren(p("span","bad",String(h)))}})),p("div","detail",M,R)}let l=0;async function s(){let d=++l;c.hidden=!0,a.replaceChildren(S(u("loading")));try{let f=await k.request("dev/replays",{signal:e,wrap:"replays"});if(d!==l)return;c.hidden=!f.some(m=>m.status==="partial"),a.replaceChildren(...f.map(i)),f.length||a.append(S(u("none")))}catch(f){!e.aborted&&d===l&&a.replaceChildren(S(String(f)))}}return X(s),K("replays",c,o,a,q("refresh",s))}function Fr(e){let{signal:r}=e,t=oe(e.instances.map(i=>[i.id,i.name]),e.selected);t.onchange=()=>e.navigate("developer",t.value),e.embedded?e.root.append(C(Q("selectInstance",t))):e.root.append(C(p("h1","",u("developer")),Q("selectInstance",t)));let a=p("div","dev-grid"),o=F(),n="instances/"+encodeURIComponent(e.selected);if(e.root.append(a),!e.selected)a.append(K("newInstance",S(u("emptyFleet")),er(e)));else{let i={instance:e.selected,instance_id:e.selected},l={instance_id:e.selected},s=F(),d=F(),f=G(u("waiting")),m=!1;async function v(){let h=await k.request("dev/hot-reload",{signal:r,query:i,wrap:"status"}),z=p("div","stat-grid");for(let D of["watched_files","reload_count","failed_reload_count","rsc_rev","skin_rev","client_rev","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])z.append(p("div","stat",S(u(D)),E(h[D])));s.replaceChildren(C(G(u(h.enabled?"enabled":"disabled"),"ok"),S(u("watch")+" · "+u(h.watch?"enabled":"disabled"))),z);for(let[D,O]of[["changes",h.last_changed_files],["procs",h.recompiled_procs],["errors",h.errors]])s.append(p("div","detail",S(u(D)),p("pre","",O?.length?O.map(T=>typeof T=="string"?T:JSON.stringify(T)).join(`
`):u("none"))))}async function g(){let h=await k.request("dev/profile/status",{signal:r,query:i,wrap:"status"});f.textContent=u(h.active?"sampling":"idle"),h.phases_ms&&!d.childElementCount&&d.append(Gr(h))}let M=h=>k.request("dev/profile/stop",{method:"POST",query:{format:h},body:l,signal:r,wrap:h==="json"?"summary":"trace"});a.append(K("hot",s,q("reload",async()=>{await k.request("dev/hot-reload",{method:"POST",body:l,signal:r}),await v(),J(u("reload")+" · "+u("done"))},"primary")),K("profile",f,C(q("sample",async()=>{await k.request("dev/profile/start",{method:"POST",body:{...l,max_ticks:600,max_seconds:60},signal:r}),await g()}),q("analyze",async()=>{let h=await M("json");d.replaceChildren(Gr(h)),await g()}),q("trace",async()=>{let h=await M("chrome"),z=URL.createObjectURL(new Blob([JSON.stringify(h)],{type:"application/json"})),D=p("a");D.href=z,D.download="dmrun-trace.json",D.click(),setTimeout(()=>URL.revokeObjectURL(z),1e3),await g()})),d));async function R(){if(!m){m=!0;try{let h=await Promise.allSettled([v(),g()]);!r.aborted&&h[0].status==="rejected"&&s.replaceChildren(S(String(h[0].reason))),!r.aborted&&h[1].status==="rejected"&&(f.textContent=u("missing"))}finally{m=!1}}}X(R),ot(r,5e3,R)}let c=e.instances.find(i=>i.id===e.selected&&i.runtime.state==="running");c&&a.append(Ot(n,r)),a.append(hn(r,n,c?.name),mn(r),K("tools",o,q("vscode",()=>$e(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),X(()=>fn(o,r))}var gn={playersTitle:["在线玩家实时列表","Live Online Players"],playersEmpty:["当前暂无在线玩家（或服务器尚未就绪）。","No players currently online (or server not ready)."],playersSearch:["搜索 ckey / 角色名 / 类型…","Search ckey / mob / type…"],playersCount:["{n} 人在线","{n} online"],inspectMob:["查看变量 (VV)","Inspect VV"],quickTitle:["快捷回合与世界管理","Quick Round & World Controls"],reboot:["优雅重启回合","Graceful Reboot"],rebootConfirm:["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。","Trigger graceful world reboot (/admin/reboot)? The current round will restart."],armUpgrade:["武装回合末热升级","Arm Round-End Upgrade"],armConfirm:["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。","Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],prewarmNext:["立即预热下一局","Prewarm Next Round"],captureIncident:["立即捕获性能事故包","Capture Incident"],snapshotName:["快照名称（可选）","Snapshot name (optional)"],snapshotSave:["保存世界快照","Save Snapshot"],snapshotRestore:["恢复世界快照","Restore Snapshot"],snapshotRestoreConfirm:["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。","Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],profilerTitle:["实时性能分析器 (Profiler)","Live Performance Profiler"],profTicks:["采样 Tick 数","Max ticks"],profSecs:["采样秒数","Max seconds"],profStart:["开始采样","Start Profiling"],profStop:["停止并查看热点","Stop & Inspect"],profChrome:["停止并导出 Chrome Trace","Stop & Export Chrome Trace"],profIdle:["未在采样","Idle"],profActive:["采样中…","Profiling…"],vvTitle:["实时变量检查器 (View Variables)","Live View Variables (VV)"],vvTileBtn:["查看格内对象","Inspect Tile"],vvObjBtn:["查看对象 ID","Inspect Object"],vvFilter:["筛选变量名 / 值…","Filter var name / value…"],vvSave:["修改","Set"],vvConfirm:["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？","Set var {key} on object #{id} to {val}?"],vvSaved:["已更新变量 {key}","Updated var {key}"],vvEmpty:["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。","Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],backupsTitle:["配置文件历史备份与回滚","Config Backup History & Restore"],backupsEmpty:["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。","No config backups yet (automatic backups are created on every config save)."],preview:["预览","Preview"],restore:["一键恢复","Restore"],restoreConfirm:["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。","Restore {target} from backup {name}? Current config will be backed up first."],restored:["已恢复 {path}","Restored {path}"],unavailable:["服务器未响应或接口未就绪：{msg}","Server unavailable or endpoint not ready: {msg}"]};function U(e,r){let t=gn[e];if(!t)return u(e,r);let o=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?t[0]:t[1];return r?o.replace(/\{(\w+)\}/g,(n,c)=>String(r[c]??n)):o}function bn(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function $r(e){if(Array.isArray(e))return e;if(e&&typeof e=="object"){let r=e;if(Array.isArray(r.clients))return r.clients;if(Array.isArray(r.players))return r.players;if(r.data&&typeof r.data=="object")return $r(r.data)}return[]}function Yr(e,r,t,a){let o=F(),n=e.can("view_players"),c=e.can("operate_instance"),i=e.can("capture_incidents"),l=e.can("use_profiler"),s=e.can("inspect_vv"),d=e.can("edit_vv"),f=e.can("read_configs"),m=e.can("edit_configs"),v;if(n){let T=function(){let _=z.value.trim().toLowerCase(),Z=_?O.filter(N=>[N.ckey,N.key,N.mob_name,N.mob_type].some(ne=>String(ne??"").toLowerCase().includes(_))):O;if(h.textContent=U("playersCount",{n:O.length}),!Z.length){D.replaceChildren(S(U("playersEmpty")));return}D.replaceChildren(...Z.map(N=>{let ne=typeof N.mob_id=="number"?N.mob_id:Number(N.mob_id??0),H=N.x!=null&&N.y!=null?`(${N.x}, ${N.y}, ${N.z??1})`:"";return p("div","record live-player-row",C(p("strong","",String(N.key||N.ckey||"—")),N.ckey&&N.key&&N.ckey!==N.key?E(String(N.ckey)):"",N.mob_name?G(String(N.mob_name)):"",H?E(H):"",s&&ne>0?W(U("inspectMob"),()=>v?.(ne),"text-btn"):""),N.mob_type?S(String(N.mob_type)):"")}))};var g=T;let h=G("0","ok"),z=re("","search");z.placeholder=U("playersSearch");let D=F(),O=[];async function I(){try{let _=await k.request(t+"/players",{signal:a});if(a.aborted)return;O=$r(_),T()}catch(_){if(a.aborted)return;h.textContent="—",D.replaceChildren(S(U("unavailable",{msg:_ instanceof Error?_.message:String(_)})))}}z.oninput=T,o.append(K("",C(p("h2","",U("playersTitle")),h,q("refresh",I)),z,D)),X(I),ot(a,8e3,I)}if(c||i){let h=C();c&&h.append(W(U("reboot"),async()=>{await ge(U("rebootConfirm"),{danger:!0,signal:a})&&(await k.request(t+"/reboot",{method:"POST",signal:a}),J(u("done")))},"danger"),W(U("armUpgrade"),async()=>{await ge(U("armConfirm"),{signal:a})&&(await k.request(t+"/arm-upgrade",{method:"POST",signal:a}),J(u("done")))},"primary"),W(U("prewarmNext"),async()=>{await k.request(t+"/prewarm-next-round",{method:"POST",signal:a}),J(u("done"))})),i&&h.append(W(U("captureIncident"),async()=>{await k.request(t+"/incidents/capture",{method:"POST",signal:a}),J(u("done"))}));let z=re("manual");z.placeholder=U("snapshotName");let D=c?C(z,W(U("snapshotSave"),async()=>{await k.request(t+"/snapshot/save",{method:"POST",body:{name:z.value.trim()||"manual"},signal:a}),J(u("done"))}),W(U("snapshotRestore"),async()=>{let O=z.value.trim()||"manual";await ge(U("snapshotRestoreConfirm",{name:O}),{danger:!0,signal:a})&&(await k.request(t+"/snapshot/restore",{method:"POST",body:{name:O},signal:a}),J(u("done")))},"danger")):"";o.append(K("",p("h2","",U("quickTitle")),h,D))}if(l){let I=function(_){let Z=[];if(_.ticks&&typeof _.ticks=="object"&&Z.push(E(`Ticks: ${_.ticks.count} · Mean: ${Number(_.ticks.mean_ms??0).toFixed(2)} ms`)),_.phases_ms&&typeof _.phases_ms=="object"){let N=Object.entries(_.phases_ms).map(([ne,H])=>{let A=typeof H=="number"?H:H.total_ms,x=typeof H=="object"&&H.pct!=null?` (${H.pct.toFixed(1)}%)`:"";return G(`${ne}: ${Number(A??0).toFixed(1)}ms${x}`)});Z.push(C(...N))}if(_.top_procs?.length)for(let N of _.top_procs.slice(0,20))Z.push(p("div","vv-row",E(N.name),E(`${N.calls}× · ${Number(N.total_ms??0).toFixed(2)} ms (${Number(N.share_pct??0).toFixed(1)}%)`)));O.replaceChildren(...Z.length?Z:[S(u("done"))])};var M=I;let h=G(U("profIdle")),z=pe(200,1,1e4),D=pe(15,1,300),O=F();async function T(){try{let _=await k.request(t+"/profile/status",{signal:a});if(a.aborted)return;h.textContent=U(_.active?"profActive":"profIdle"),h.className="badge "+(_.active?"amber":"ok")}catch{h.textContent="—"}}o.append(K("",C(p("h2","",U("profilerTitle")),h,q("refresh",T)),ue(p("label","field",p("span","",U("profTicks")),z),p("label","field",p("span","",U("profSecs")),D)),C(W(U("profStart"),async()=>{await k.request(t+"/profile/start",{method:"POST",body:{max_ticks:z.valueAsNumber||200,max_seconds:D.valueAsNumber||15},signal:a}),J(u("done")),await T()},"primary"),W(U("profStop"),async()=>{let _=await k.request(t+"/profile/stop",{method:"POST",body:{format:"json"},signal:a});I(_),await T()}),W(U("profChrome"),async()=>{let _=await k.request(t+"/profile/stop",{method:"POST",body:{format:"chrome"},signal:a}),Z=typeof _=="string"?_:JSON.stringify(_),N=new Blob([Z],{type:"application/json"}),ne=URL.createObjectURL(N),H=p("a");H.href=ne,H.download=`${r.id}-profile-trace.json`,H.click(),setTimeout(()=>URL.revokeObjectURL(ne),5e3),J(u("done")),await T()})),O)),X(T)}if(s){let ne=function(){let H=T.value.trim().toLowerCase(),A=H?Z.filter(x=>x.key.toLowerCase().includes(H)||x.value.toLowerCase().includes(H)):Z;I.replaceChildren(p("div","row",p("strong","",N),E(`${A.length}/${Z.length}`)),...A.slice(0,120).map(x=>{if(!d)return p("div","vv-row",E(x.key),E(x.value));let P=re(x.value);return p("div","vv-row vv-row-edit",E(x.key),P,W(U("vvSave"),async()=>{await ge(U("vvConfirm",{id:_,key:x.key,val:P.value}),{signal:a})&&(await k.request(t+"/vv/set",{method:"POST",body:{id:_,key:x.key,value:P.value},signal:a}),x.value=P.value,J(U("vvSaved",{key:x.key})))}))}))};var R=ne;let h=pe(1,1,999),z=pe(1,1,999),D=pe(1,1,64),O=pe("",1,999999999),T=re("","search");T.placeholder=U("vvFilter");let I=F(S(U("vvEmpty"))),_=0,Z=[],N="";v=async H=>{O.value=String(H),I.replaceChildren(S(u("loading")));let A=await k.request(t+"/vv/obj",{query:{id:H},signal:a});if(a.aborted)return;_=H;let x=A.obj&&typeof A.obj=="object"?A.obj:A;N=`#${H} ${String(x.type??x.path??"")} ${String(x.name??"")}`.trim();let P=x.vars;Array.isArray(P)?Z=P.map($=>{if(Array.isArray($))return{key:String($[0]??""),value:String($[1]??"")};let ae=$;return{key:String(ae.key??ae.name??""),value:String(ae.value??"")}}):P&&typeof P=="object"?Z=Object.entries(P).map(([$,ae])=>({key:$,value:typeof ae=="string"?ae:JSON.stringify(ae)})):Z=[],ne(),I.scrollIntoView({behavior:"smooth",block:"nearest"})},T.oninput=()=>{_>0&&ne()},o.append(K("",p("h2","",U("vvTitle")),C(p("label","field",p("span","","X"),h),p("label","field",p("span","","Y"),z),p("label","field",p("span","","Z"),D),W(U("vvTileBtn"),async()=>{I.replaceChildren(S(u("loading")));let H=await k.request(t+"/vv/tile",{query:{x:h.valueAsNumber||1,y:z.valueAsNumber||1,z:D.valueAsNumber||1},signal:a});if(a.aborted)return;let A=[];for(let x of["turf","area"])H[x]&&typeof H[x]=="object"&&A.push(H[x]);for(let x of["contents","atoms","objs","mobs","items"])if(Array.isArray(H[x]))for(let P of H[x])A.push(P);if(!A.length){I.replaceChildren(E(JSON.stringify(H,null,2)));return}I.replaceChildren(...A.map(x=>{let P=Number(x.id??x.ref_id??0);return p("div","record",C(E(`#${P}`),p("strong","",String(x.name??"")),E(String(x.type??x.path??"")),P>0?W(U("vvObjBtn"),()=>v?.(P),"text-btn"):""))}))})),C(p("label","field",p("span","","Object ID"),O),W(U("vvObjBtn"),()=>{if(O.valueAsNumber>0)return v?.(O.valueAsNumber)},"primary"),T),I))}if(f){let h=F(S(u("loading")));async function z(){let D=await k.request(t+"/configs/backups",{signal:a});if(a.aborted)return;let O=D.backups??[];if(!O.length){h.replaceChildren(S(U("backupsEmpty")));return}h.replaceChildren(...O.slice(0,40).map(T=>p("div","record",C(p("strong","",T.target_path||T.name),E(me(T.size_bytes)),S(bn(T.modified_ms))),C(E(T.name),W(U("preview"),async()=>{let I=await k.request(t+"/configs/backups/read",{query:{name:T.name},signal:a}),_=p("pre","diff",I.raw),Z=at(I.target_path||T.name,_,q("cancel",()=>Z.close()))}),m?W(U("restore"),async()=>{let I=T.target_path||T.name;if(!await ge(U("restoreConfirm",{name:T.name,target:I}),{danger:!0,signal:a}))return;let _=await k.request(t+"/configs/backups/restore",{method:"POST",body:{name:T.name},signal:a});J(U("restored",{path:_.path||I})),await z()},"primary"):""))))}o.append(K("",C(p("h2","",U("backupsTitle")),q("refresh",z)),h)),X(z)}return o}var yn={replaySettings:["整局回放配置","Full-round replay settings"],replayHz:["采样频率","Sample rate"],replayKeyframeSecs:["关键帧间隔","Keyframe interval"],replayMaxDisk:["磁盘配额","Disk quota"],replayMaxRounds:["最大保留回合数","Max archived rounds"],saveReplayConfig:["保存并实时生效","Save & apply live"],replayConfigSaved:["回放配置已保存并实时生效","Replay settings saved & applied"],replayStorage:["回放存储占用","Replay storage usage"],storageSummary:["已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}"],storageSummaryNoQuota:["已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}"],chatMessages:["{n} 条聊天","{n} chat"],statSnapshots:["{n} 次状态栏","{n} stats"],deleteReplay:["删除回放","Delete replay"],confirmDeleteReplay:["确定永久删除回放存档 {id} 吗？","Permanently delete replay archive {id}?"],replayDeleted:["已删除回放 {id}","Deleted replay {id}"],unpublishedBadge:["未公开","Private"],adminTrackBadge:["管理轨","Admin"],unlimited:["不限制","Unlimited"],hotReloadConfig:["热更新配置（服主台）","Hot-reload configuration"],hotWatchAuto:["自动监听文件变更","Auto-watch source files"],hotWatchClient:["监听网页前端资源","Watch web client assets"],saveHotReload:["保存热更新配置","Save & apply hot-reload"],hotReloadSaved:["热更新配置已保存并实时生效","Hot-reload configuration updated"],reloadClientNow:["热刷新网页客户端","Reload web client"],hotReloadDisabledHint:["实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。","Hot reload was disabled at boot; enable it and restart to activate live reload."],waitingVote:["等待地图投票…","Waiting for map vote…"],standbyRoundEndHint:["穿梭机返航 / 回合结束自动预热","Auto-prewarms on shuttle / round-end"],standbyReasonShuttle:["穿梭机返航触发","Shuttle departure"],standbyReasonVoted:["投票选图完成触发","Map vote finalized"],standbyReasonCountdown:["回合结束倒计时触发","Round-end countdown"],standbyReasonChanged:["地图变更自动重预热","Re-warming after map change"],standbyReasonManual:["手动触发","Manual"]};function te(e,r){let t=yn[e];if(!t)return u(e,r);let o=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?t[0]:t[1];return r?o.replace(/\{(\w+)\}/g,(n,c)=>String(r[c]??n)):o}function kt(e,r){return p("label","field",p("span","",te(e)),r)}function Kr(e,r,t){let a=re("","checkbox");return a.checked=r,a.onchange=()=>t?.(a.checked),p("label","check",a,te(e))}function $t(e,r,t=""){return W(te(e),r,t)}function xt(e,r,t){[...e.options].some(a=>a.value===r)||e.add(new Option(t,r)),e.value=r,e.dispatchEvent(new Event("change",{bubbles:!1}))}function ft(e,r){let t=e.querySelector("input");t&&(t.checked=r)}function Je(e){return!!e.querySelector("input")?.checked}function vn(e){if(!e||e<1e3)return"";let r=Math.floor(e/1e3),t=Math.floor(r/3600),a=Math.floor(r%3600/60),o=r%60;return t>0?`${t}:${String(a).padStart(2,"0")}:${String(o).padStart(2,"0")}`:`${a}:${String(o).padStart(2,"0")}`}function Jr(e,r,t,a={}){let o=a.instance,n=a.can??(()=>!0),c=n("operate_instance"),i=n("operate_replays"),l=n("manage_replays"),s=n("manage_hot_reload"),d=G(""),f=S(""),m=G(u("waiting")),v=E(""),g=re();g.placeholder=u("bookmarkName"),g.setAttribute("aria-label",g.placeholder),g.maxLength=120;let M=p("div","replay-list",S(u("loading"))),R=p("div","replay-list");R.hidden=!0;let h=p("div","storage-fill");h.style.width="0%";let z=S(u("waiting")),D=E(""),O=p("div","storage-meter",C(p("strong","",te("replayStorage")),D),p("div","storage-bar",h),z);O.hidden=!0;function T(y){if(!y){O.hidden=!0;return}O.hidden=!1,D.textContent=y.dir||"data/replays";let j=y.max_disk_mib>0?y.max_disk_mib*1024*1024:0,L=j>0?Math.min(100,Math.round(y.total_bytes/j*100)):0;h.style.width=(j>0?Math.max(L,y.total_bytes>0?2:0):0)+"%",h.className="storage-fill"+(L>=90?" full":L>=70?" warn":"");let Y=y.disk_available_bytes!=null?me(y.disk_available_bytes):"—",se=y.pending_bytes>0?me(y.pending_bytes):"0 B";z.textContent=j>0?te("storageSummary",{used:me(y.total_bytes),quota:me(j),archives:y.archive_count,pending:se,free:Y}):te("storageSummaryNoQuota",{used:me(y.total_bytes),archives:y.archive_count,pending:se,free:Y}),V.hidden=y.pending_count===0}let I=!1,_=()=>{I=!0},Z=_e("replayEnabled",o?.replay_enabled??!0,_),N=_e("replayPublish",o?.replay_publish??!0,_),ne=_e("replayIncludeChat",o?.replay_include_chat??!0,_),H=_e("replayIncludeStatpanel",o?.replay_include_statpanel??!0,_),A=oe([["1","1 Hz"],["2","2 Hz"],["5","5 Hz"],["10","10 Hz"]],String(o?.replay_record_hz??2)),x=oe([["15","15 s"],["30","30 s"],["60","60 s"],["120","120 s"]],String(o?.replay_keyframe_secs??60)),P=oe([["1024","1 GiB"],["2048","2 GiB"],["4096","4 GiB"],["8192","8 GiB"],["16384","16 GiB"],["0",te("unlimited")]],String(o?.replay_max_disk_mib??4096)),$=oe([["10","10"],["30","30"],["50","50"],["100","100"],["0",te("unlimited")]],String(o?.replay_max_rounds??50));for(let y of[A,x,P,$])y.addEventListener("change",_);function ae(y){!y||I||(ft(Z,y.enabled),ft(N,y.publish_after_round_end),ft(ne,y.include_chat),ft(H,y.include_statpanel),xt(A,String(y.record_hz),y.record_hz+" Hz"),xt(x,String(y.keyframe_secs),y.keyframe_secs+" s"),xt(P,String(y.max_disk_mib),y.max_disk_mib===0?te("unlimited"):me(y.max_disk_mib*1024*1024)),xt($,String(y.max_rounds),y.max_rounds===0?te("unlimited"):String(y.max_rounds)),I=!1)}let fe=$t("saveReplayConfig",async()=>{let y=Je(Z),j=Je(N),L=Je(ne),Y=Je(H),se=Number(A.value)||5,he=Number(x.value)||15,ve=Number(P.value)||0,St=Number($.value)||0;await k.request(e,{method:"PUT",signal:t,body:{replay_enabled:y,replay_publish:j,replay_include_chat:L,replay_include_statpanel:Y,replay_record_hz:se,replay_keyframe_secs:he,replay_max_disk_mib:ve,replay_max_rounds:St}});try{await k.request(e+"/replay/config",{method:"POST",signal:t,body:{enabled:y,publish_after_round_end:j,include_chat:L,include_statpanel:Y,record_hz:se,keyframe_secs:he,max_disk_mib:ve,max_rounds:St,apply_now:!0}})}catch(Pe){if(!(Pe instanceof Se)||![404,409,502,503].includes(Pe.status))throw Pe}I=!1,await a.onInstanceUpdated?.(),J(te("replayConfigSaved")),await Promise.allSettled([tt(),Fe()])},"primary"),Ee=F(p("h4","",te("replaySettings")),p("div","toggle-row",Z,N,ne,H),ue(kt("replayHz",A),kt("replayKeyframeSecs",x),kt("replayMaxDisk",P),kt("replayMaxRounds",$)),C(fe)),be=!1,Ce=0,He=!1,Qe=!!(o?.hot_reload??!0),de=()=>{be=!0},Ne=G(u("waiting")),Le=E(""),Ue=S(te("hotReloadDisabledHint"));Ue.hidden=!0;let Re=p("pre","diagnostic");Re.hidden=!0;let ht=_e("flag_hot_reload",o?.hot_reload??!0,de),Ve=Kr("hotWatchAuto",o?.hot_reload_watch??!0,de),Ie=Kr("hotWatchClient",!0,de),je=oe([["250","250 ms"],["500","500 ms"],["1000","1000 ms"],["2000","2000 ms"],["5000","5000 ms"]],String(o?.hot_reload_interval_ms??500));je.addEventListener("change",de);async function ke(){if(!(He||t.aborted)){He=!0,Ce=Date.now();try{let y=await k.request(e+"/hot-reload/status",{signal:t});if(t.aborted)return;Qe=!!y.enabled,Ne.className="badge "+(y.enabled?y.watch?"ok":"amber":""),Ne.textContent=y.enabled?u("enabled")+" · "+u("watch")+" "+u(y.watch?"enabled":"disabled"):u("disabled"),Ue.hidden=y.enabled;let j=Array.isArray(y.watched_files)?y.watched_files.length:y.watched_files??0;if(Le.textContent=[u("watched_files")+" "+j,u("reload_count")+" "+(y.reload_count??0),y.failed_reload_count?u("failed_reload_count")+" "+y.failed_reload_count:"",y.last_reload_ms!=null?u("last_reload_ms")+" "+y.last_reload_ms+" ms":"","rsc#"+(y.rsc_rev??0)+" · client#"+(y.client_rev??0)].filter(Boolean).join(" · "),!be&&y.enabled){ft(Ve,!!y.watch),typeof y.watch_client=="boolean"&&ft(Ie,y.watch_client);let Y=y.configured_interval_ms??y.interval_ms;typeof Y=="number"&&Y>0&&xt(je,String(Y),Y+" ms"),be=!1}let L=(y.errors??[]).map(Y=>typeof Y=="string"?Y:JSON.stringify(Y)).filter(Boolean);Re.hidden=!L.length,Re.textContent=L.join(`
`),Te.hidden=Ze.hidden=!y.enabled}catch{if(t.aborted)return;Ne.className="badge",Ne.textContent=u("stopped"),Le.textContent="",Re.hidden=!0,Te.hidden=Ze.hidden=!0}finally{He=!1}}}let gt=$t("saveHotReload",async()=>{let y=Je(ht),j=Je(Ve),L=Je(Ie),Y=Number(je.value)||500;if(await k.request(e,{method:"PUT",signal:t,body:{hot_reload:y,hot_reload_watch:j,hot_reload_interval_ms:Y}}),Qe)try{await k.request(e+"/hot-reload/config",{method:"POST",signal:t,body:{watch:j,watch_client:L,interval_ms:Y}})}catch(se){if(!(se instanceof Se)||![404,409,502,503].includes(se.status))throw se}be=!1,await a.onInstanceUpdated?.(),J(te("hotReloadSaved")),await ke()},"primary"),Te=q("reload",async()=>{await k.request(e+"/hot-reload/trigger",{method:"POST",signal:t,body:{}}),J(u("reload")+" · "+u("done")),await ke()}),Ze=$t("reloadClientNow",async()=>{await k.request(e+"/hot-reload/reload-client",{method:"POST",signal:t}),J(te("reloadClientNow")+" · "+u("done")),await ke()});Te.hidden=Ze.hidden=!0;let xe=p("section","panel stack",p("h3","",te("hotReloadConfig")),C(Ne,Le),Ue,p("div","toggle-row",ht,Ve,Ie),ue(kt("hotWatchInterval",je)),C(gt,Te,Ze),Re);function Xe(y){return y instanceof Error&&y.message==="warm standby disabled"?u("standbyDisabled"):Ke(y)}let Ae=0,We=0,Ge=!1,Be=!1,bt=0,et;async function Fe(){let y=++We;bt=Date.now();try{let j;try{let L=await k.request(e+"/replay/archives",{signal:t});if(y!==We)return;j=L.items,L.storage&&T(L.storage),L.config&&ae(L.config)}catch(L){if(!(L instanceof Se)||![404,405].includes(L.status))throw L;let Y=await k.request(e+"/replays",{signal:t,wrap:"replays"});if(y!==We)return;j=Array.isArray(Y)?Y:Y.items}if(!Array.isArray(j))throw Error(u("missing"));M.replaceChildren(...j.map(L=>{let Y=String(L.id??L.round_id??L.filename??"").replace(/\.dmrec$/,""),se=Wr(r,L),he=L.published!==!1,ve=rr(Qt(e+"/replay/archives/"+encodeURIComponent(Y)+"/file",k.token?{token:k.token}:void 0)),St=he?se.download:ve,Pe=p("a","button",u("downloadReplay"));Pe.href=St,Pe.download=L.filename||Y+".dmrec";let rt=p("a","button",u("watchReplay"));rt.href=he?se.watch:ve,a.embedded&&parent!==window?rt.onclick=Yt=>{Yt.preventDefault();let Ct=he?se.download:new URL(ve,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Ct,assetBase:r,title:L.map_name||Y},location.origin)}:(rt.target="_blank",rt.rel="noopener noreferrer",he||(rt.hidden=!0)),Pe.target="_blank",Pe.rel="noopener noreferrer";let Qr=l?q("remove",async()=>{if(!await ge(te("confirmDeleteReplay",{id:Y}),{title:"remove",danger:!0,signal:t}))return;let Ct=await k.request(e+"/replay/delete",{method:"POST",signal:t,body:{id:Y}});Ct.storage&&T(Ct.storage),J(te("replayDeleted",{id:Y})),await Fe()},"danger"):"";return C(E(L.round_id??L.id??L.filename),!he&&G(te("unpublishedBadge"),"amber"),L.admin_track&&G(te("adminTrackBadge"),""),S(wt(L)),rt,Pe,he&&q("copyReplay",()=>$e(se.watch),"text-btn"),Qr)})),j.length||M.append(S(u("none")))}catch(j){y===We&&!t.aborted&&M.replaceChildren(S(j instanceof Se&&j.status===404?u("unpublished"):Xe(j)))}}async function tt(){let y=++Ae;Be=!0;try{let j=await k.request(e+"/replay/status",{signal:t});if(y!==Ae)return;if(typeof j.recording!="boolean")throw Error(u("missing"));let L=j.recording;R.hidden=!j.recovered?.length,R.replaceChildren(...(j.recovered??[]).map(ve=>C(G(".recovered.dmrec","ok"),E(ve.name),S(wt(ve))))),m.className="badge "+(L?"ok":""),m.textContent=u(L?"recording":"idle");let Y=j.ticks??j.total_ticks,se=j.bytes??j.bytes_written??j.size_bytes,he=vn(j.duration_ms);v.textContent=[Y!=null?Y+" ticks":et!=null?u("roundTick",{n:et}):"— ticks",he,se==null?"— B":me(se),j.chat_count?te("chatMessages",{n:j.chat_count}):"",j.stat_snapshots?te("statSnapshots",{n:j.stat_snapshots}):"",j.dropped&&u("replayDropped",{n:j.dropped})].filter(Boolean).join(" · "),w.hidden=!i,w.textContent=u(L?"stopReplay":"startReplay"),ee.hidden=!L||!i,j.config&&ae(j.config),j.storage&&T(j.storage)}catch(j){if(y!==Ae||t.aborted)return;R.hidden=!0,m.className="muted",m.textContent=Xe(j),v.textContent="",w.hidden=ee.hidden=!0}finally{y===Ae&&(Be=!1)}}async function b(y,j){if(!Ge){Ge=le.inert=!0,++Ae;try{let L=await k.request(e+"/"+y,{method:"POST",signal:t,body:j});j&&(g.value=""),(y==="replay/stop"||y==="replay/recover")&&X(Fe),J(L.message||u("roundQueued")),(y==="replay/start"||y==="replay/stop")&&await new Promise(Y=>setTimeout(Y,250))}catch(L){t.aborted||J(Xe(L),!0)}finally{t.aborted||await tt(),Ge=le.inert=!1}}}let w=q("startReplay",()=>b(ee.hidden?"replay/start":"replay/stop")),V=q("recoverPartial",()=>b("replay/recover"));V.hidden=!0;let ie=q("addBookmark",()=>{if(g.value.trim())return b("replay/bookmark",{label:g.value.trim()});g.focus()});g.onkeydown=y=>{y.key==="Enter"&&!y.isComposing&&ie.click()};let ee=C(g,ie);ee.classList.add("bookmark"),w.hidden=ee.hidden=!0,Ee.hidden=!l,xe.hidden=!s;let le=F(C(S(u("standby")),d,f,c&&q("warmNext",()=>b("prewarm-next-round"),"primary")),C(S(u("liveReplay")),m,v,w,l&&V,ee)),ce=F(K("roundControls",le,O,Ee,C(p("h4","",u("archives")),q("refresh",Fe,"text-btn")),R,M),xe,Ot(e,t));function ye(y){let j=y?.raw_status,L=typeof j?.warm_standby=="object"&&j.warm_standby?j.warm_standby:void 0,Y=j?.warm_standby_bytes??L?.bytes;et=y?.tick;let se=Vr(j);d.textContent=te(se)+(Y?" · "+me(Y):""),d.className="badge "+(se==="warming"||se==="waitingVote"?"amber":/ready/i.test(se)?"ok":"");let he={shuttle_escape:te("standbyReasonShuttle"),shuttle_map_voted:te("standbyReasonVoted"),round_end_countdown:te("standbyReasonCountdown"),map_changed:te("standbyReasonChanged"),manual:te("standbyReasonManual")},ve=[L?.map_name?`🗺 ${L.map_name}`:"",L?.reason?he[L.reason]??L.reason:L?.mode==="round-end"&&se==="idle"?te("standbyRoundEndHint"):"",L?.build_ms&&/ready/i.test(se)?`${(L.build_ms/1e3).toFixed(1)}s`:"",L?.swaps_total?`×${L.swaps_total}`:"",L?.last_error?`⚠ ${L.last_error}`:""].filter(Boolean);f.textContent=ve.join(" · "),!Ge&&!Be&&X(tt),Date.now()-bt>3e4&&X(Fe),Date.now()-Ce>5e3&&X(ke)}return{card:ce,update:ye}}document.head.append(p("style","",nr));nt.tools={access:kr,atelier:qr,developer:Fr,liveOps:Yr,roundControls:Jr,demoTransport:_r};})();
