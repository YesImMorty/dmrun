"use strict";(()=>{var nt=document.currentScript,{action:V,api:k,area:Qt,badge:G,btn:q,buildApiUrl:Zt,buildAtelierImageUrl:Xt,copy:$e,el:p,field:Z,form:yt,grid:ue,HttpError:Se,imports:er,input:re,modal:at,mono:E,muted:S,numeric:pe,panel:J,poll:ot,row:C,run:X,scoped:vt,segment:Lt,select:oe,stack:F,t:c,toast:Q,toggle:_e,withBridgeToken:tr}=nt.services;function ge(e,n={}){return n.signal?.aborted?Promise.resolve(!1):new Promise(t=>{let a=!1,i=f=>{a||(a=!0,t(f))},r=p("button","",n.cancelLabel||c("cancel"));r.type="button",r.dataset.confirmCancel="true";let d=p("button",n.danger?"danger":"primary",n.confirmLabel||c("confirm"));d.type="button",d.dataset.confirmOk="true";let o=p("p","confirm-modal-msg",e),l=p("div","row confirm-modal-actions",r,d),s=at(n.title||"confirm",o,l);s.classList.add("confirm-modal"),s.dataset.confirmModal="true";let u=()=>{i(!1),s.open&&s.close()};n.signal?.addEventListener("abort",u,{once:!0}),r.onclick=()=>{i(!1),s.close()},d.onclick=()=>{i(!0),s.close()},s.addEventListener("cancel",()=>i(!1),{once:!0}),s.addEventListener("close",()=>{n.signal?.removeEventListener("abort",u),i(!1)},{once:!0}),(n.danger?r:d).focus()})}var rr=`.pixel-board,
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
`;var nr={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var it={arithmetic:"world.log << 6 * 7",list:`var/list/deck = list("Bridge", "Engineering")
world.log << deck[2]`,coords:`var/turf/T = locate(1, 1, 1)
world.log << "[T.x],[T.y],[T.z]"`},It=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];var ar=`brand|DMRun Studio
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
platformHistory|最近更新记录|Recent update events|最近更新紀錄`;var or=["zh-Hans","zh-Hant","en","ja","ko","ru","es"];var Pe=Object.fromEntries(or.map(e=>[e,Object.create(null)]));Pe.zh=Pe["zh-Hans"];for(let e of ar.split(`
`)){let[n,t,a,i,...r]=e.split("|");Pe.zh[n]=t,Pe.en[n]=a||t,Pe["zh-Hant"][n]=i||t,or.slice(3).forEach((d,o)=>Pe[d][n]=r[o]||Pe.en[n])}var Zr="zh-Hans";function Ee(e,n={}){return(Pe[Zr][e]??Pe.en[e]??e).replace(/\{(\w+)\}/g,(t,a)=>String(n[a]??t))}var Ce=new Map,ir="icons/objects/maintenance_drone.dmi",sr="greyscale/configs/maintenance_drone.json",Xr="_maps/station/orbital.dmm";function Tt(e,n=1,t=1){return{name:e,dirs:n,frames:t,delays:Array(t).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function jt(e,n){let t=document.createElement("canvas");return t.width=e,t.height=n,t}function cr(e,n,t,a,i,r){let d=t+(i%3===1?1:0),o=(l,s,u,f,m)=>{e.fillStyle=m,e.fillRect(n+l,d+s,u,f)};o(6,9,20,14,"#192735"),o(4,12,24,8,r[0]),o(8,7,16,16,r[0]),o(7,10,18,8,r[1]),o(9,11,14,5,"#153144"),o(10+a%3,12,4,2,r[2]),o(19,12,2,2,r[2]),o(5,21,6,4,"#52657b"),o(21,21,6,4,"#52657b"),o(7,25,2,1+i%3,r[2]),o(23,25,2,1+i%3,r[2]),o(13,18,6,2,"#334155"),o(18,4,2,4,"#8795a4"),o(17,3,3,2,r[2])}function lr(e,n,t,a,i=!1){let r=jt(n*a.dirs,t*a.frames),d=r.getContext("2d");if(i)for(let l=0;l<a.frames;l++)for(let s=0;s<a.dirs;s++)cr(d,s*n,l*t,s,l,["#c17825","#efd395","#5eead4"]);let o={path:e,width:n,height:t,cols:a.dirs,rows:a.frames,sheet_width:r.width,sheet_height:r.height,states:[a],png_base64:r.toDataURL().split(",")[1]};return Ce.set(e,o),o}function ur(e){return"data:image/png;base64,"+Ce.get(e).png_base64}var Rt=[["space","#131e30"],["hallway","#527385"],["engineering","#ce9340"],["medical","#66afa7"],["bridge","#7589ab"]],Ye=64,ze=40;function pr(e,n,t){return e<4||e>60||n<5||n>35?0:n>=18&&n<=21||e>=30&&e<=33?1:n<8||n>32||e%14<2?0:2+(Math.floor(e/14)+Math.floor(n/20)+t)%3}function dr(e,n,t){let a=pr(e,n,t),i=[{path:"/area/"+Rt[a][0],kind:"area",vars:[]},{path:a?"/turf/open/floor/plating":"/turf/open/space",kind:"turf",vars:[]}];return a&&e%7===0&&n%5===0&&i.push({path:"/obj/machinery/light",kind:"obj",vars:[{key:"dir",value:"2"}]}),a&&e%19===0&&n%11===0&&i.push({path:"/mob/living/silicon/robot",kind:"mob",vars:[]}),{x:e,y:n,z:t,key:"a"+a,prefabs:i}}function mr(e,n,t){!Ce.size&&e.startsWith("dmi/")&&lr(ir,32,32,Tt("hover",4,4),!0);let a=String(n.path??t.path??""),i=Number(n.z??1),r=String(n.q??"").toLowerCase(),d=o=>o.filter(l=>l.toLowerCase().includes(r)).map(l=>({path:l,name:l.split("/").pop(),size:Ce.get(l)?.png_base64.length??2048}));switch(e){case"dmi/tree":return{files:d([...Ce.keys()]),total:Ce.size};case"dmi/meta":return structuredClone(Ce.get(a));case"dmi/create":if(Ce.has(a))throw Error(Ee("duplicate"));return lr(a,Number(t.width),Number(t.height),Tt(String(t.initial_state),Number(t.dirs),Number(t.frames)));case"dmi/save":{let o=Ce.get(a),l=structuredClone(t.states),s=l.reduce((g,P)=>g+P.frames*P.dirs,0),u=atob(String(t.png_base64).slice(0,32)),f=g=>[0,1,2,3].reduce((P,R)=>P*256+u.charCodeAt(g+R),0),m=f(16),_=f(20);return Ce.set(a,{...o,states:l,cols:m/o.width,rows:_/o.height,sheet_width:m,sheet_height:_,png_base64:String(t.png_base64)}),{path:a,state_count:l.length,slots:s}}case"gags/list":return{configs:d([sr]),total:1};case"gags/config":return{path:sr,name:"maintenance_drone",states:["hover","alert"],color_slots:3,color_ids:[1,2,3],inferred_icon_path:ir,raw_config:{}};case"gags/render":{let o=jt(32,32),l=t.colors;return cr(o.getContext("2d"),0,0,Number(t.dir),t.icon_state==="alert"?1:0,l),{width:32,height:32,png_base64:o.toDataURL().split(",")[1],layers:l.map((s,u)=>({layer_type:"icon_state",icon_state:["body","shell","visor"][u],applied_color:s,blend_mode:"multiply",found:!0}))}}case"dmm/list":return{files:d([Xr]),total:1};case"dmm/summary":{let o=jt(Ye,ze),l=o.getContext("2d"),s=Rt.map(()=>0),u=0,f=0;for(let m=1;m<=ze;m++)for(let _=1;_<=Ye;_++){let g=pr(_,m,i);s[g]++,l.fillStyle=Rt[g][1],l.fillRect(_-1,ze-m,1,1),g&&_%7===0&&m%5===0&&u++,g&&_%19===0&&m%11===0&&f++}return{width:Ye,height:ze,z_levels:[1,2],z_level:i,areas:Ye*ze,unique_areas:5,total_keys:5,turfs:Ye*ze,objs:u,mobs:f,minimap_width:Ye,minimap_height:ze,scale:1,minimap_png_base64:o.toDataURL().split(",")[1],legend:Rt.map(([m,_],g)=>({id:m,label:"/area/"+m,color:_,count:s[g]}))}}case"dmm/tile":return dr(Number(n.x),Number(n.y),i);case"dmm/search":{let o=[];for(let l of[1,2])for(let s=1;s<=ze;s++)for(let u=1;u<=Ye;u++){let f=dr(u,s,l);for(let m of f.prefabs)m.path.includes(r)&&o.push({x:u,y:s,z:l,path:m.path,kind:m.kind,key:f.key})}return{matches:o.slice(0,200),total_matches:o.length,truncated:o.length>200}}default:throw Error(Ee("missing"))}}function br(e,n){return{id:e,name:n,repo_url:nr.nova.repo,branch:"master",dme_path:"tgstation.dme",worktree_dir:null,auto_pull_interval_mins:15,auto_deploy_mode:"round_end",webhook_secret:"preview-hook-"+e,http_port:8390,bind_addr:"127.0.0.1",byond_native_port:8392,byond_topic_port:8392,lenient:!0,fast_init:!0,no_cache:!1,hot_reload:!0,hot_reload_watch:!0,defines:["CBT"],auth_mode:"legacy",server_name:n,server_desc:"",server_region:"APAC",server_tags:["SS13"],public_url:"",hub_url:"",hub_public_key:"",admin_token:"",auto_restart:!0,extra_args:[],extra_env:{},test_merges:[],resolved_worktree_dir:"worktrees/"+e,webhook_path:"/api/v1/instances/"+e+"/webhook",runtime:{state:"stopped",git_commit:"8b27a4f",previous_commit:"a65d7bc",git_dirty:!1,pending_deploy:!1,crash_count:0}}}var we=br("nova-sector","NovaSector");we.runtime.state="running";we.runtime.started_at_ms=Date.now()-724e4;we.runtime.last_pull_at_ms=Date.now()-26e4;we.runtime.deployment={phase:"active",last_success_ms:we.runtime.started_at_ms,active_sha256:"abc4a1bdef",previous_sha256:"9c616ff240",rollback_count:0};we.test_merges.push({pr_number:516,title:"Engineering shuttle lighting",enabled:!0,commit_sha:"2dc8a91",last_status:"merged",last_message:"Fast-forward"});var st=[we],lt=new Map,qt=new Set,_t={round_id:"42",map_name:"MetaStation",duration_ms:382e4,size_bytes:34078720,markers_count:3,kind:"visual",status:"final",path:"data/replays/42.dmrec"},yr={kind:"visual",status:"partial",round_id:"43",map_name:"Delta",size_bytes:131072,path:"data/replays/.pending/43.dmrec.partial"},Bt={...yr,status:"recovered",path:"data/replays/.recovered/43.recovered.dmrec",name:"43.recovered.dmrec",duration_ms:25e3},At=!1,fr=new Map([[we.id,[{id:"1",captured_unix_ms:Date.now()-45e3,tick:139800,spike_ms:99,budget_ms:50,trigger_reason:"lag_spike",client_count:26}]]]),zt=1;function en(e){let n=Math.floor((Date.now()-(e.runtime.started_at_ms??Date.now()))/1e3),t=e.runtime.state==="running";e.runtime.telemetry={raw_status:{next_round_standby:qt.has(e.id)},online:t,ready:t,phase:t?"playing":"offline",players:t?26+Math.round(3*Math.sin(n/33)):0,tick:t?n*20:0,tick_lag_ms:t?+(12.5+2*Math.sin(n/8)).toFixed(2):0,uptime_secs:t?n:0,boot:1,world_name:e.name,sampled_at_ms:Date.now(),save_warnings:0,runtime_errors:0,round:t?{first_view_ms:870,fast_init:{ticks:42,overruns:1,max_ms:56,input_wait_ms:0},first:{ticks:1200,overruns:6,max_ms:62,input_wait_ms:26},second:{ticks:1200,overruns:0,max_ms:20,input_wait_ms:7},steady:{ticks:122500,overruns:0,max_ms:13.4,input_wait_ms:6.5}}:void 0}}var hr=new Map,tn=[`{
  "defines": ["CBT"],
  "hot_reload": true
}
`,`SERVERNAME NovaSector
ALLOW_WEBCLIENT
`,`VOTE_DELAY 60
`,`preview_admin = Host
`,`Welcome aboard NovaSector.
`];function rn(e,n){return n?Object.entries(JSON.parse(e)).map(([t,a],i)=>({line:i+1,key:t,value:typeof a=="string"?a:JSON.stringify(a),kind:typeof a,comment:""})):e.trimEnd().split(`
`).map((t,a)=>{let[i,...r]=t.split(/\s+/);return{line:a+1,key:i,value:r.join(" "),kind:i?i.startsWith("#")?"comment":"string":"blank",comment:t.slice(1)}})}var gr={enabled:!0,watch:!0,watch_client:!0,interval_ms:500,configured_interval_ms:500,watched_files:148,rsc_rev:12,skin_rev:3,client_rev:7,reload_count:6,failed_reload_count:0,last_reload_ms:18,last_changed_files:["code/modules/shuttle/engine.dm"],recompiled_procs:["/obj/machinery/shuttle/engine/process"],total_procs_reloaded:14,total_assets_reloaded:3,errors:[]},dt=new Map,nn={ticks:{count:120,mean_ms:12.8},phases_ms:{vm:71,gc:8,view:16,input:4,hot_reload:1},top_procs:[{name:"/datum/controller/master/Loop",calls:120,self_ms:520,total_ms:780,share_pct:54},{name:"/datum/controller/subsystem/atmos/fire",calls:60,self_ms:310,total_ms:385,share_pct:32}],top_natives:[{name:"view",calls:2160,total_ms:48,share_pct:62},{name:"get_dist",calls:5490,total_ms:16,share_pct:21}]},vr=(e,{method:n="GET",query:t={},body:a={}})=>{let i=a;if(e.startsWith("atelier/"))return mr(e.slice(8),t,i);if(e==="instances"){if(n==="POST"){let s=Object.assign(br("preview-"+ ++zt,String(i.name)),i);return st.push(s),s}return st.forEach(en),structuredClone(st)}if(e.startsWith("dev/")){if(e==="dev/replays")return[_t,At?Bt:yr,{kind:"deterministic",status:"final",path:"audit.dmreplay",size_bytes:2048}];if(e==="dev/replays/verify")return{passed:!0,elapsed_ms:47,exit_code:0,stderr:"[demo] 40 checkpoints"};let s=String(t.instance??i.instance_id??we.id);dt.has(s)||dt.set(s,{hot:structuredClone(gr),active:!1});let u=dt.get(s);if(e.endsWith("toolchain"))return Object.fromEntries(["dmrun-lsp","dmrun-dap","dmrun-pack","./dm","BYOND 516"].map(f=>[f,{available:!0}]));if(e.endsWith("hot-reload"))return n==="POST"&&(u.hot.reload_count++,u.hot.total_procs_reloaded++,u.hot.rsc_rev++),u.hot;if(e.endsWith("/start")&&(u.active=!0),e.endsWith("/stop")&&(u.active=!1),t.format==="chrome")return{traceEvents:[{ph:"X",name:"world.tick",pid:1,tid:1,ts:0,dur:12800}]};if(e.includes("/profile/"))return{...nn,active:u.active};if(e==="dev/repro"){let f=Object.values(it).indexOf(String(i.code).trim()),m=["42","Engineering","1,1,1"][f];return{ok:f>=0,matched:f>=0,byond_available:!0,dmrun_stdout:m??"",byond_stdout:m??"",dmrun_ms:7,byond_ms:42,error:f<0?Ee("sampleOnly"):void 0}}}let[,r,...d]=e.split("/"),o=d.join("/"),l=st.find(s=>s.id===decodeURIComponent(r));if(!l)throw Error(Ee("missing"));if(d[0]==="incidents"){let s=fr.get(r)??[];if(!d[1])return s.slice();if(d[1]==="capture"&&n==="POST")return s.unshift({id:String(++zt),captured_unix_ms:Date.now(),tick:l.runtime.telemetry?.tick??0,spike_ms:99,budget_ms:50,trigger_reason:"manual",client_count:26}),fr.set(r,s),{ok:!0};let u=s.find(f=>f.id===d[1]);if(!u)throw Error(Ee("missing"));return{manifest:u,ticks:[{tick:u.tick-1,vm_ms:22,gc_ms:1,view_ms:9,input_ms:0},{tick:u.tick,vm_ms:71,gc_ms:8,view_ms:16,input_ms:4}],heap_summary:{total_objs:24910,live_lists:1506,gc_pending:47,gc_collecting:9,top_types:[["/turf/open/floor",10481],["/obj/item",3245]]},stacks_folded:`tick;vm;/mob/Life 52000
tick;vm;/datum/controller/subsystem/atmos/fire 19000`}}if(o==="replay/recover"&&n==="POST"){let s=!At&&l===we;return s&&(At=!0),{recovered:s?[{name:Bt.name,incomplete:!0,discarded_tail_bytes:38}]:[],skipped:0,errors:[]}}if(o==="replays")return[_t];if(/^replay\/(archives|config|delete)$/.test(o)){let s=l._rc??={enabled:!0,record_hz:5,keyframe_secs:15,max_disk_mib:4096,max_rounds:50,publish_after_round_end:!0,include_chat:!0,include_statpanel:!0};o==="replay/config"&&n==="POST"&&Object.assign(s,i);let u={archive_count:1,archive_bytes:_t.size_bytes,pending_count:0,pending_bytes:0,total_bytes:_t.size_bytes,max_disk_mib:s.max_disk_mib,max_rounds:s.max_rounds,disk_available_bytes:336e9};return o==="replay/archives"?{items:[{..._t,published:s.publish_after_round_end}],storage:u,config:s}:o==="replay/delete"?{deleted:!0,id:i.id,storage:u}:{recording:lt.has(r),ticks:0,bytes:0,config:s,storage:u}}if(o.startsWith("hot-reload/")){let s=dt.get(r)??(dt.set(r,{hot:structuredClone(gr),active:!1}),dt.get(r));return o==="hot-reload/config"&&n==="POST"?Object.assign(s.hot,i):o==="hot-reload/trigger"?s.hot.reload_count++:o==="hot-reload/reload-client"&&s.hot.client_rev++,{...s.hot,enabled:l.hot_reload}}if(o==="prewarm-next-round"&&qt.add(r),o==="replay/start"&&lt.set(r,Date.now()),o==="replay/stop"&&lt.delete(r),o==="replay/status"){let s=Math.floor((Date.now()-(lt.get(r)??Date.now()))/50);return{recording:lt.has(r),ticks:s,bytes:s*128,recovered:At&&l===we?[Bt]:[]}}if(!o)return n==="DELETE"?st.splice(st.indexOf(l),1):n==="PUT"&&Object.assign(l,i),l;if(["start","restart","stop"].includes(o)){qt.delete(r),lt.delete(r);let s=l.runtime.deployment;o==="start"&&s?.phase==="prepared_offline"&&(l.runtime.previous_commit=l.runtime.git_commit,l.runtime.git_commit=s.candidate_commit,l.runtime.deployment={...s,phase:"active",candidate_commit:void 0,last_success_ms:Date.now()}),l.runtime.state=o==="stop"?"stopped":"running",l.runtime.started_at_ms=Date.now(),l.runtime.pending_deploy=!1}else if(o==="deploy"&&l.runtime.state==="stopped"&&i.mode==="manual")l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:"prepared_offline",blocked:void 0,candidate_commit:"f41d313"};else if(o==="deploy-round-end"||o==="cancel-deploy"){let s=o==="deploy-round-end";l.runtime.pending_deploy=s,l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:s?"waiting":"cancelled",blocked:s?"players":void 0,candidate_commit:s?"f41d313":void 0}}else if(o==="git/sync"||o==="git/rollback"){let s=l.runtime,u=s.git_commit;return s.git_commit=o.endsWith("sync")?(++zt*745693).toString(16).padStart(7,"0"):s.previous_commit,s.previous_commit=u,s.last_pull_at_ms=Date.now(),l.test_merges.filter(f=>f.enabled).forEach(f=>{f.last_status="merged",f.commit_sha=s.git_commit}),{commit:s.git_commit,previous_commit:u,branch:l.branch,changed_files:["code/world.dm"],message:Ee("done"),has_conflicts:!1}}else if(o.startsWith("test-merges")){let s=Number(d[1]??i.pr_number),u=l.test_merges.find(f=>f.pr_number===s);if(n==="DELETE"&&u)l.test_merges.splice(l.test_merges.indexOf(u),1);else if(n==="PATCH"&&u)Object.assign(u,i);else{if(u)throw Error(Ee("duplicate"));l.test_merges.push({pr_number:s,title:String(i.title??""),enabled:!0,last_status:"pending",last_message:""})}}else{if(o==="configs")return It.map(s=>({path:s,exists:!0}));if(o==="configs/file"){let s=String(t.path??i.path),u=r+"/"+s,f=s.endsWith(".json"),m=String(i.raw??hr.get(u)??tn[It.indexOf(s)]??""),_={path:s,raw:m,entries:rn(m,f),format:f?"json":"ss13_txt",size_bytes:new TextEncoder().encode(m).length,modified_ms:Date.now()};return n==="PUT"?(hr.set(u,m),{..._,backup_path:"backups/"+u+".bak"}):_}else if(o==="logs")return[{ts:Date.now(),stream:"stdout",line:"[world] NovaSector station initialized"},{ts:Date.now(),stream:"runtime.log",line:"[INFO] Round controller ready"}]}return l};var an={title:["权限、多令牌与审计日志","Access Tokens & Audit Log"],identity:["当前登录身份","Current Session Identity"],roleOwner:["服主 (Owner)","Owner"],roleOperator:["运维 / 副服主 (Operator)","Operator"],roleModerator:["管理 / 巡查 (Moderator)","Moderator"],roleDeveloper:["开发 / 美工 (Developer)","Developer"],roleViewer:["只读观察 (Viewer)","Viewer"],descOwner:["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。","Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],descOperator:["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。","Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],descModerator:["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。","Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],descDeveloper:["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。","Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],descViewer:["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。","Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],issueTitle:["签发新访问令牌","Issue New Access Token"],label:["令牌名称 / 成员备注","Token label / member"],labelPh:["例如：副服主-小明 / 巡查组-回放","e.g. Co-Host Alice / Mod Team"],role:["角色权限","Role"],expiry:["有效期","Expiration"],expNever:["永不过期","Never expires"],exp24h:["24 小时","24 hours"],exp7d:["7 天","7 days"],exp30d:["30 天","30 days"],exp90d:["90 天","90 days"],scope:["实例访问范围（不勾选 = 全部实例）","Instance scope (unchecked = all instances)"],allInstances:["全部实例","All instances"],issueBtn:["生成令牌","Generate Token"],secretTitle:["新令牌已生成（仅展示这一次，请立即复制保存）","Token Created (Shown Once — Copy Now)"],tokenSecret:["访问令牌 (Token)","Access Token"],directLogin:["网页一键直登链接","One-Click Web Login URL"],clientHint:["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。","Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],dismiss:["我已保存","Done"],tokensTitle:["已签发令牌列表","Issued Access Tokens"],emptyTokens:["尚未签发子令牌。当前仅使用主服主令牌（root）。","No scoped tokens issued yet. Only the master root token is active."],statusActive:["有效","Active"],statusRevoked:["已吊销","Revoked"],statusExpired:["已过期","Expired"],rotate:["轮换密钥","Rotate"],revoke:["吊销","Revoke"],restore:["恢复启用","Re-enable"],remove:["删除","Delete"],confirmRevoke:["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。","Revoke token '{label}' immediately? Existing sessions using it will be blocked."],confirmRotate:["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。","Rotate secret for '{label}'? The previous token will stop working immediately."],confirmDelete:["确定永久删除令牌记录「{label}」吗？","Permanently delete token record '{label}'?"],usageInfo:["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}","{n} uses · last IP: {ip} · last used: {at}"],neverUsed:["尚未使用","Never used"],expiresAt:["到期: {at}","Expires: {at}"],auditTitle:["操作审计日志","Audit Log"],auditEmpty:["暂无符合条件的审计记录。","No matching audit entries."],filterRole:["按角色筛选","Role"],filterInst:["按实例筛选","Instance"],filterQuery:["搜索操作 / 人员 / 路径","Search action / actor / path"],allRoles:["全部角色","All roles"],noAccess:["当前角色无权查看令牌或审计日志。","Your role does not have access to tokens or audit logs."],demoNote:["演示模式下权限管理为本地模拟预览。","Access control is read-only in demo mode."],copied:["已复制到剪贴板","Copied to clipboard"]};function j(e,n){let t=an[e];if(!t)return c(e,n);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?t[0]:t[1];return n?i.replace(/\{(\w+)\}/g,(r,d)=>String(n[d]??r)):i}var _r=["owner","operator","moderator","developer","viewer"];function ct(e){switch(e){case"owner":return j("roleOwner");case"operator":return j("roleOperator");case"moderator":return j("roleModerator");case"developer":return j("roleDeveloper");case"viewer":return j("roleViewer");default:return e||"—"}}function Ht(e){let n="desc"+e.slice(0,1).toUpperCase()+e.slice(1);return j(n)}function Dt(e){return e==="owner"||e==="operator"?"ok":e==="moderator"||e==="developer"?"amber":""}function Ut(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function wr(e){let n=e.can("manage_access"),t=e.can("view_audit"),a=F();e.root.append(a);let i=e.info.principal;if(i){let m=i.allowed_instances?.length?i.allowed_instances.join(", "):j("allInstances");a.append(J("",C(p("h2","",j("identity")),G(ct(i.role),Dt(i.role)),E(i.label+" ("+i.token_id+")")),S(Ht(i.role)),C(S(j("scope").split("（")[0]+":"),E(m))))}if(!n&&!t){a.append(J("",S(j("noAccess"))));return}if(k.demo){a.append(J("",S(j("demoNote"))));return}let r=p("div","access-reveal-wrap");r.hidden=!0,a.append(r);function d(m,_){let P=`${location.origin+location.pathname}?token=${encodeURIComponent(m)}`,R=re(m);R.readOnly=!0;let h=re(P);h.readOnly=!0,r.hidden=!1,r.replaceChildren(p("section","panel access-secret-card",C(p("strong","",j("secretTitle")),G(ct(_.role),Dt(_.role)),E(_.label)),Z(j("tokenSecret"),C(R,V(c("copy"),()=>{$e(m),Q(j("copied"))},"primary"))),Z(j("directLogin"),C(h,V(c("copy"),()=>{$e(P),Q(j("copied"))}))),S(j("clientHint")),C(V(j("dismiss"),()=>{r.hidden=!0,r.replaceChildren()})))),r.scrollIntoView({behavior:"smooth",block:"nearest"})}if(n){let m=re();m.placeholder=j("labelPh"),m.maxLength=80;let _=oe(_r.map(T=>[T,ct(T)]),"operator"),g=S(Ht(_.value));_.onchange=()=>{g.textContent=Ht(_.value)};let P=oe([["0",j("expNever")],["24",j("exp24h")],["168",j("exp7d")],["720",j("exp30d")],["2160",j("exp90d")]],"720"),R=new Set,h=C();for(let T of e.instances){let z=re("","checkbox");z.onchange=()=>{z.checked?R.add(T.id):R.delete(T.id)},h.append(p("label","check",z,`${T.name} (${T.id})`))}e.instances.length||h.append(S(j("allInstances")));let B=F(),O=V(j("issueBtn"),async()=>{let T=m.value.trim();if(!T){m.focus();return}let z=Number(P.value)||0,v=await k.request("access/tokens",{method:"POST",body:{label:T,role:_.value,allowed_instances:[...R],expires_in_hours:z>0?z:null},signal:e.signal});m.value="",d(v.token,v.record),Q(c("done")),await D(),t&&await f()},"primary");a.append(J("",p("h2","",j("issueTitle")),ue(p("label","field",p("span","",j("label")),m),p("label","field",p("span","",j("role")),_),p("label","field",p("span","",j("expiry")),P)),g,p("div","field",p("span","",j("scope")),h),C(O)),J("",C(p("h2","",j("tokensTitle")),q("refresh",D)),B));async function D(){let T=await k.request("access/tokens",{signal:e.signal});if(e.signal.aborted)return;let z=T.tokens??[];if(!z.length){B.replaceChildren(S(j("emptyTokens")));return}B.replaceChildren(...z.map(v=>{let $=v.status==="active"?"statusActive":v.status==="revoked"?"statusRevoked":"statusExpired",N=v.status==="active"?"ok":v.status==="revoked"?"bad":"amber",ne=v.allowed_instances.length?v.allowed_instances.join(", "):j("allInstances"),H=v.use_count>0?j("usageInfo",{n:v.use_count,ip:v.last_used_ip||"—",at:Ut(v.last_used_at_ms)}):j("neverUsed"),A=v.expires_at_ms?j("expiresAt",{at:Ut(v.expires_at_ms)}):j("expNever"),x=V(j("rotate"),async()=>{if(!await ge(j("confirmRotate",{label:v.label}),{signal:e.signal}))return;let ae=await k.request("access/tokens/"+encodeURIComponent(v.id)+"/rotate",{method:"POST",signal:e.signal});d(ae.token,ae.record),Q(c("done")),await D(),t&&await f()}),M=v.revoked?V(j("restore"),async()=>{await k.request("access/tokens/"+encodeURIComponent(v.id),{method:"PATCH",body:{revoked:!1},signal:e.signal}),Q(c("done")),await D(),t&&await f()}):V(j("revoke"),async()=>{await ge(j("confirmRevoke",{label:v.label}),{danger:!0,signal:e.signal})&&(await k.request("access/tokens/"+encodeURIComponent(v.id)+"/revoke",{method:"POST",signal:e.signal}),Q(c("done")),await D(),t&&await f())},"danger"),Y=V(j("remove"),async()=>{await ge(j("confirmDelete",{label:v.label}),{danger:!0,signal:e.signal})&&(await k.request("access/tokens/"+encodeURIComponent(v.id),{method:"DELETE",signal:e.signal}),Q(c("done")),await D(),t&&await f())},"text-btn");return p("div","record access-token-row",C(p("strong","",v.label),G(ct(v.role),Dt(v.role)),G(j($),N),E(v.token_prefix),E(ne)),S(`${H} · ${A}`),C(x,M,Y))}))}X(D)}let o=F(),l=oe([["",j("allRoles")],..._r.map(m=>[m,ct(m)])],""),s=oe([["",j("allInstances")],...e.instances.map(m=>[m.id,m.name])],""),u=re("","search");u.placeholder=j("filterQuery");async function f(){if(!t)return;let m=await k.request("access/audit",{query:{limit:150,role:l.value||void 0,instance:s.value||void 0,action:u.value.trim()||void 0},signal:e.signal});if(e.signal.aborted)return;let _=m.entries??[];if(!_.length){o.replaceChildren(S(j("auditEmpty")));return}o.replaceChildren(..._.map(g=>{let P=g.status>=500?"bad":g.status===403?"amber":g.status>=400?"bad":"ok";return p("div","audit-row",C(E(Ut(g.ts_ms)),G(String(g.status),P),G(ct(g.role),Dt(g.role)),p("strong","",g.actor_label),E(g.ip),E(`${g.method} ${g.action}`),g.instance_id&&G(g.instance_id)),S(g.path+(g.detail?` — ${g.detail}`:"")))}))}t&&(l.onchange=()=>X(f),s.onchange=()=>X(f),u.onkeydown=m=>{m.key==="Enter"&&X(f)},a.append(J("",C(p("h2","",j("auditTitle")),q("refresh",f)),ue(p("label","field",p("span","",j("filterRole")),l),p("label","field",p("span","",j("filterInst")),s),p("label","field",p("span","",j("filterQuery")),u)),o)),X(f))}function ut(e){let n=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(n)&&!/^[a-z]:/i.test(n))return n;let t=n.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(t.startsWith("//")?"/":"")+t.replace(/\/{2,}/g,"/")}var on=[2],sn=[2,1,4,8],ln=[2,1,4,8,6,10,5,9];function Pt(e){return e===8?ln:e===4?sn:on}function kr(e,n,t,a){return e+a*n+t}function Wt(e,n,t,a){return{x:e%n*t,y:Math.floor(e/n)*a,width:t,height:a}}function xr(e,n,t){let a=Array.from({length:e},(i,r)=>r);return t&&a.push(...a.slice(1,-1).reverse()),a.map(i=>({frame:i,ms:(n[i]>0?n[i]:1)*100}))}function Vt(e,n,t,a,i,r){if(a<0||a>=n||i<0||i>=t)return 0;let d=i*n+a,o=e.slice(d*4,d*4+4);if(o.every((f,m)=>f===r[m]))return 0;let l=[d];e.set(r,d*4);let s=0;function u(f){o.every((m,_)=>m===e[f*4+_])&&(e.set(r,f*4),l.push(f))}for(;l.length;){let f=l.pop();s++,f%n&&u(f-1),f%n<n-1&&u(f+1),f>=n&&u(f-n),f<n*(t-1)&&u(f+n)}return s}function Sr(e,n,t,a){let i=[],r=Math.abs(t-e),d=-Math.abs(a-n),o=Math.sign(t-e),l=Math.sign(a-n),s=r+d;for(;;){if(i.push([e,n]),e===t&&n===a)return i;let u=s*2;u>=d&&(s+=d,e+=o),u<=r&&(s+=r,n+=l)}}var Mt=class{past=[];future=[];get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(n){this.past.push(n),this.past.length>30&&this.past.shift(),this.future=[]}undo(n){if(this.past.length)return this.future.push(n),this.past.pop()}redo(n){if(this.future.length)return this.past.push(n),this.future.pop()}};function Cr(e,n,t,a){let i=(r,d)=>Math.max(0,Math.min(d-1,Math.floor(r*d)));return{x:1+i(e,t),y:a-i(n,a)}}function Rr(e,n,t,a){return{left:100*(e-.5)/t,top:100*(a-n+.5)/a}}function Tr(e,n){let t=e?e.split(`
`):[],a=n?n.split(`
`):[],i=[],r=0,d=0,o=t.length,l=a.length;for(;r<o&&d<l&&t[r]===a[d];)i.push({kind:"same",text:t[r++]}),d++;for(;o>r&&l>d&&t[o-1]===a[l-1];)o--,l--;let s=o-r,u=l-d,f=u+1,m=r,_=d,g=s*u<=1e6?new Uint32Array((s+1)*f):null;if(g)for(let P=s-1;P>=0;P--)for(let R=u-1;R>=0;R--){let h=P*f+R;g[h]=t[m+P]===a[_+R]?1+g[h+f+1]:Math.max(g[h+1],g[h+f])}for(;r<o||d<l;){let P=(r-m)*f+d-_;r<o&&d<l&&t[r]===a[d]?(i.push({kind:"same",text:t[r++]}),d++):r<o&&(d===l||!g||g[P+f]>=g[P+1])?i.push({kind:"remove",text:t[r++]}):i.push({kind:"add",text:a[d++]})}for(;r<t.length;r++)i.push({kind:"same",text:t[r]});return i}function Gt(e,n,t){let{x:a,y:i,width:r,height:d}=Wt(t,e.cols,e.width,e.height),o=new Uint8ClampedArray(r*d*4);for(let l=0;l<d;l++){let s=((i+l)*n.width+a)*4;o.set(n.data.subarray(s,s+r*4),l*r*4)}return{data:o,width:r,height:d}}function Et(e,n,t,a){let{x:i,y:r,width:d,height:o}=Wt(t,e.cols,e.width,e.height);for(let l=0;l<o;l++)n.data.set(a.data.subarray(l*d*4,(l+1)*d*4),((r+l)*n.width+i)*4)}function Ar(e,n,t,a){let i=0,r=t.map(u=>{let f=i;return i+=u.dirs*u.frames,{...u,first_slot:f}}),d=Math.min(Math.max(1,e.cols),i),o=Math.ceil(i/d),l={...e,states:r,cols:d,rows:o,sheet_width:d*e.width,sheet_height:o*e.height},s={width:l.sheet_width,height:l.sheet_height,data:new Uint8ClampedArray(l.sheet_width*l.sheet_height*4)};return l.states.forEach((u,f)=>{let m=e.states[f];if(m)for(let _=0;_<u.frames;_++)for(let g=0;g<Math.min(m.dirs,u.dirs);g++){let P=_+ +(a?.state===f&&_>=a.frame);P<m.frames&&Et(l,s,u.first_slot+_*u.dirs+g,Gt(e,n,m.first_slot+P*m.dirs+g))}}),{sheet:l,pixels:s}}function pt(e,n){let t=p("canvas");return t.width=e,t.height=n,t.getContext("2d").imageSmoothingEnabled=!1,t}function qe(e,n){let t=e.getContext("2d"),a=t.createImageData(n.width,n.height);a.data.set(n.data),t.putImageData(a,0,0)}function dn(e){let n=t=>parseInt(e.slice(t,t+2),16);return[n(1),n(3),n(5),255]}function Dr(e,n,t=3){return"#"+Array.from(e.subarray(n,n+t),a=>a.toString(16).padStart(2,"0")).join("")}var Mr=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],Ft=new Map;function Pr(e,n){let t=re("icons/new.dmi"),a=re("idle"),i=pe(32,1,512),r=pe(32,1,512),d=oe(["1","4","8"]),o=pe(1,1,128);t.required=i.required=r.required=o.required=!0,t.pattern=".+\\.[dD][mM][iI]";let l=at("newDmi",yt("create",[Z("path",t),Z("stateName",a),ue(Z("width",i),Z("height",r),Z("dirs",d),Z("frames",o))],async()=>{if(i.valueAsNumber*r.valueAsNumber*Number(d.value)*o.valueAsNumber>16777216)throw Error(c("invalid"));let s=ut(t.value);if((await k.request("atelier/dmi/tree",{query:{q:s,limit:500},wrap:"files",signal:n})).some(f=>ut(f.path).toLowerCase()===s.toLowerCase()))throw Error(c("duplicate"));await k.request("atelier/dmi/create",{method:"POST",signal:n,body:{path:s,width:i.valueAsNumber,height:r.valueAsNumber,initial_state:a.value,dirs:Number(d.value),frames:o.valueAsNumber}}),l.close(),await e(s)}))}async function cn(e,n){let t=await k.request("atelier/dmi/meta",{query:{path:e},signal:n,wrap:"meta"}),a=new Image;a.src=k.demo?ur(e):Xt(e,k.token),await a.decode(),n.throwIfAborted();let i=pt(a.naturalWidth,a.naturalHeight),r=i.getContext("2d");return r.drawImage(a,0,0),{sheet:t,pixels:r.getImageData(0,0,i.width,i.height),history:new Mt,state:0,frame:0,dir:0,dirty:!1}}async function Er(e,n,t,a){let i=(k.demo?"demo:":"live:")+t,r=Ft.get(i)??await cn(t,a);a.throwIfAborted();let{width:d,height:o}=r.sheet,l=()=>r.sheet.states[r.state],s=(b=r.frame)=>kr(l().first_slot,l().dirs,r.dir,b),u=(b=r.frame)=>Gt(r.sheet,r.pixels,s(b)),f=()=>{r.dirty=!0,Ft.set(i,r),m.textContent=t+" *"},m=E(t),_=C(),g=C(),P=F(),R=p("div","frames"),h=pt(d,o),B=p("div","pixel-layers"),O=p("div","pixel-board"),D=pt(d,o),T=pt(d,o),z=p("div","pixel-grid"),v=E("—"),$=F(),N=F(),ne=new Map,H=re(Mr[0],"color"),A=pe(8,1,24);A.type="range",A.setAttribute("aria-label",c("zoom"));let x=E("8×"),M=()=>l(),Y="pencil",ae=!1,fe=!1,Oe=!0,be=!0,Re=0,He=0,Qe=0,ce;h.tabIndex=0,h.setAttribute("aria-label",c("editor")),D.setAttribute("aria-label",c("animation"));function Ne(b=!1){return{state:r.state,dir:r.dir,frame:r.frame,cell:b?{...r.pixels,width:r.pixels.width,height:r.pixels.height,data:r.pixels.data.slice()}:u(),sheet:b?structuredClone(r.sheet):void 0}}function Le(b=!1){r.history.push(Ne(b)),f()}function Ue(b){let w=b?r.history.redoTarget:r.history.undoTarget;if(!w)return;w.sheet||(r.state=w.state,r.frame=w.frame,r.dir=w.dir);let W=Ne(!!w.sheet),ie=b?r.history.redo(W):r.history.undo(W);r.state=ie.state,r.frame=ie.frame,r.dir=ie.dir,ie.sheet?(r.sheet=ie.sheet,r.pixels=ie.cell):Et(r.sheet,r.pixels,s(),ie.cell),f(),xe()}function Te(b){Y=b;for(let[w,W]of ne)W.classList.toggle("selected",w===Y),W.setAttribute("aria-pressed",String(w===Y))}for(let b of["pencil","eraser","fill","dropper"]){let w=q(b,()=>Te(b));g.append(w),ne.set(b,w)}let ht=_e("mirror",!1,b=>{ae=b});Te(Y),g.append(ht,q("undo",()=>Ue(!1)),q("redo",()=>Ue(!0)));function We(){let b=Number(A.value);B.style.width=d*b+"px",B.style.height=o*b+"px",z.style.backgroundSize=b+"px "+b+"px",z.hidden=!Oe||b<3,x.textContent=b+"×"}A.oninput=We;let Ie=255;H.oninput=()=>{Ie=255},B.append(T,h,z),O.append(B);function je(b=!1){if(qe(h,u()),T.hidden=!fe||M().frames<2,T.hidden||qe(T,u((r.frame+M().frames-1)%M().frames)),b){let w=R.children[r.frame]?.querySelector("canvas");w&&qe(w,u())}else for(let[w,W]of Array.from(R.querySelectorAll("canvas")).entries())qe(W,u(w));be||qe(D,u())}function ke(){if(clearTimeout(He),a.aborted)return;if(!be){qe(D,u());return}let b=xr(M().frames,M().delays,M().rewind),w=b[Re%b.length];qe(D,u(w.frame)),He=window.setTimeout(()=>{if(Re=(Re+1)%b.length,!Re&&++Qe>=M().loop_count&&M().loop_count>0){be=!1,gt.textContent=c("play");return}ke()},w.ms)}let gt=q("stopPlay",()=>{be=!be,Qe=0,gt.textContent=c(be?"stopPlay":"play"),ke()});a.addEventListener("abort",()=>clearTimeout(He),{once:!0});function Ae(b,w){Le(!0),Object.assign(r,Ar(r.sheet,r.pixels,b,w)),r.dir=Math.min(r.dir,M().dirs-1),r.frame=Math.min(r.frame,M().frames-1),xe()}function Ze(){let b=re(),w=oe(["1","4","8"]),W=at("newState",yt("add",[Z("stateName",b),Z("dirs",w)],()=>{if(r.sheet.states.some(ie=>ie.name===b.value))throw Error(c("duplicate"));Ae([...r.sheet.states,Tt(b.value,Number(w.value))]),r.state=r.sheet.states.length-1,r.dir=r.frame=0,xe(),W.close()}))}function xe(){_.replaceChildren(...r.sheet.states.map((ee,le)=>{let de=(ee.name||c("blankState"))+" · "+ee.dirs+"×"+ee.frames,ye=V(de,()=>{r.state=le,r.frame=r.dir=0,xe()},le===r.state?"selected":"");return ye.title=de,ye}),q("newState",Ze));let b=oe(["1","4","8"],String(M().dirs)),w=pe(M().delays[r.frame]??1,.01);w.step="any",b.onchange=()=>{let ee=structuredClone(r.sheet.states);ee[r.state].dirs=Number(b.value),Ae(ee)},w.onchange=()=>{!w.value||!w.reportValidity()||(Le(!0),M().delays[r.frame]=w.valueAsNumber,ke())};let W={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};P.replaceChildren(Z("dirs",b),C(...Pt(M().dirs).map((ee,le)=>V(W[ee]+" "+ee,()=>{r.dir=le,xe()},le===r.dir?"selected":"")))),R.replaceChildren(...Array.from({length:M().frames},(ee,le)=>{let de=V("",()=>{r.frame=le,xe()},le===r.frame?"selected":""),ye=pt(d,o);return de.title=c("frame",{n:le+1}),de.setAttribute("aria-label",de.title),de.append(ye,E(le+1)),de}));let ie=q("delFrame",()=>{let ee=structuredClone(r.sheet.states),le=ee[r.state];le.frames--,le.delays.splice(r.frame,1),Ae(ee,{state:r.state,frame:r.frame})});ie.disabled=M().frames===1,N.replaceChildren(Z("delay",w),_e("rewind",M().rewind,ee=>{Le(!0),M().rewind=ee,Re=0,ke()}),C(q("addFrame",()=>{let ee=structuredClone(r.sheet.states);ee[r.state].frames++,ee[r.state].delays.push(1),Ae(ee)}),ie)),Re=r.frame,Qe=0,je(),ke(),We()}function Xe(b){let w=h.getBoundingClientRect();return{x:Math.min(d-1,Math.max(0,Math.floor((b.clientX-w.left)*d/w.width))),y:Math.min(o-1,Math.max(0,Math.floor((b.clientY-w.top)*o/w.height)))}}function De(b,w,W){v.textContent="("+w+", "+W+")  "+Dr(b.data,(W*d+w)*4,4).toUpperCase()}function Ve(b,w){if(!ce)return;let{cell:W}=ce,[ie,ee,le]=dn(H.value),de=Y==="eraser"?[0,0,0,0]:[ie,ee,le,Ie];if(Y==="fill")Vt(W.data,d,o,b,w,de),ae&&Vt(W.data,d,o,d-1-b,w,de);else for(let[ye,y]of Sr(ce.x,ce.y,b,w))W.data.set(de,(y*d+ye)*4),ae&&W.data.set(de,(y*d+d-1-ye)*4);ce.x=b,ce.y=w,Et(r.sheet,r.pixels,s(),W),je(!0),De(W,b,w)}h.onpointerdown=b=>{if(b.button!==0||ce)return;let{x:w,y:W}=Xe(b),ie=u();if(h.focus(),De(ie,w,W),Y==="dropper"){H.value=Dr(ie.data,(W*d+w)*4),Ie=ie.data[(W*d+w)*4+3];return}Le(),h.setPointerCapture(b.pointerId),ce={id:b.pointerId,x:w,y:W,cell:ie},Ve(w,W)},h.onpointermove=b=>{let{x:w,y:W}=Xe(b);ce?.id===b.pointerId&&Y!=="fill"?Ve(w,W):De(ce?.cell??u(),w,W)},h.onlostpointercapture=()=>{ce=void 0},h.onpointerup=b=>{h.hasPointerCapture(b.pointerId)&&h.releasePointerCapture(b.pointerId)},window.addEventListener("keydown",b=>{if(document.querySelector("dialog[open]")||b.target instanceof Element&&b.target.closest("input,textarea,select,[contenteditable]"))return;let w=b.key.toLowerCase();if(b.ctrlKey||b.metaKey){(w==="z"||w==="y")&&(b.preventDefault(),Ue(w==="y"||b.shiftKey));return}let W={b:"pencil",e:"eraser",g:"fill",i:"dropper"};W[w]&&Te(W[w]),w==="m"&&ht.querySelector("input").click()},{signal:a}),$.append(D,gt,R,N);let Ge=e.instances.filter(b=>b.runtime.state==="running"),Be=oe(Ge.map(b=>[b.id,b.name]));async function bt(b){let w=pt(r.pixels.width,r.pixels.height);qe(w,r.pixels);let W={path:t,width:d,height:o,states:r.sheet.states,png_base64:w.toDataURL("image/png").split(",")[1],...b&&{live_push_target:Be.value}},ie=r.history.undoTarget,ee=Be.value,le=Be.selectedOptions[0]?.text,de=await k.request("atelier/dmi/save",{method:"POST",body:W,signal:a,wrap:"result"});if(r.history.undoTarget===ie&&(Ft.delete(i),r.dirty=!1,m.textContent=t),Q(c("saved")+" · "+t),b)try{de.live_push||await k.request("dev/hot-reload",{method:"POST",body:{instance_id:ee,paths:[t]},signal:a}),Q(c("pushSent",{name:le}))}catch(ye){throw Error(c("partialPush",{error:String(ye)}))}}let et=q("push",()=>bt(!0));et.disabled=!Ge.length;let Fe=C(...Mr.map(b=>{let w=V("",()=>{H.value=b,Ie=255},"swatch");return w.style.backgroundColor=b,w.title=c("color")+" "+b,w.setAttribute("aria-label",w.title),w})),tt=J("states",_);e.root.querySelector(".rail")?.append(tt),a.addEventListener("abort",()=>tt.remove(),{once:!0}),n.append(m,p("div","pixel-layout",J("editor",g,O,C(Z("zoom",A),x,_e("grid",!0,b=>{Oe=b,We()}),_e("onion",!1,b=>{fe=b,je()})),C(Z("color",H),Fe),v),J("animation",P,$)),C(q("saveDmi",()=>bt(!1),"primary"),Z("selectInstance",Be),et)),r.dirty&&(m.textContent+=" *"),xe()}var Or=(e,n)=>Math.max(1,Math.min(n,e));function Nr(e,n,t,a,i,r){let d=Math.min(i,35),o=Math.min(r,23);return{path:e,z:a,width:d,height:o,x:Or(n-Math.floor(d/2),i-d+1),y:Or(t-Math.floor(o/2),r-o+1)}}async function Lr(e,n,t,a){let i=await k.request("atelier/gags/config",{query:{path:t},wrap:"config",signal:a}),r=oe(i.states.map(O=>[O,O||c("blankState")])),d=oe(Pt(8).map(O=>String(O))),o=oe(["4","8","12"].map(O=>[O,O+"×"]),"8"),l=re(i.inferred_icon_path??""),s=pe(0),u=p("img","pixel-image"),f=F(),m=S("");u.alt=c("preview");let _=p("div","gags-stage",u),g=32,P=0;function R(){u.style.width=g*Number(o.value)+"px"}let h=Array.from({length:i.color_slots},(O,D)=>re(["#d19345","#f5d6a0","#65e6d3","#7099ba"][D%4],"color"));async function B(){let O=++P,D=await k.request("atelier/gags/render",{method:"POST",signal:a,wrap:"result",body:{config_path:t,icon_state:r.value,dir:Number(d.value),frame:s.valueAsNumber||0,icon_path:l.value||void 0,colors:h.map(T=>T.value)}});O!==P||a.aborted||(g=D.width,u.src="data:image/png;base64,"+D.png_base64,R(),m.textContent=D.missing_icon??"",f.replaceChildren(...D.layers.map(T=>C(G(c(T.found?"detected":"missing"),T.found?"ok":"bad"),E(T.layer_type),E(T.icon_state),E(T.blend_mode),E(T.applied_color)))))}for(let O of[r,d,l,s,...h])O.onchange=()=>X(B);o.onchange=R,n.append(E(t),p("div","inspector-grid",J("palette",Z("path",l),ue(Z("states",r),Z("dirs",d),Z("frames",s),Z("zoom",o)),C(...h.map((O,D)=>Z(c("color")+" "+(i.color_ids[D]??D+1),O))),q("random",async()=>{for(let O of h)O.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await B()})),J("preview",_,m)),J("layers",f)),await B()}async function Ir(e,n,t,a,i){let r=oe(["1"]),d=oe(["1","2","4","8"].map(A=>[A,A+"×"])),o=F(),l=E(""),s=F(S(c("tileHint"))),u=p("div","hit-list"),f=re("","search"),m=p("img","map-image"),_=p("div","map-pins"),g=p("div","map-sheet",m,_),P=p("div","map-viewport",g);m.draggable=!1,m.alt=c("dmm"),P.tabIndex=0;let R,h,B=[],O=0,D=0;function T(A,x,M,Y){let ae=Rr(A,x,R.width,R.height),fe=V("",()=>v(A,x),"pin"+(Y?" focus":""));return fe.style.left=ae.left+"%",fe.style.top=ae.top+"%",fe.title=M,fe.setAttribute("aria-label",M),fe}function z(){if(!R)return;let A=Number(r.value);_.replaceChildren(...B.filter(x=>x.z===A).map(x=>T(x.x,x.y,x.path+" ("+[x.x,x.y,x.z].join(",")+")",!1))),h?.z===A&&_.append(T(h.x,h.y,c("tile")+" "+[h.x,h.y,A].join(","),!0))}async function v(A,x,M=Number(r.value)){let Y=++D;if(M!==Number(r.value)&&(r.value=String(M),await $(M)),Y!==D||a.aborted)return;h={x:A,y:x,z:M},z();let ae=await k.request("atelier/dmm/tile",{query:{path:t,x:A,y:x,z:M},signal:a,wrap:"tile"});Y!==D||a.aborted||s.replaceChildren(E("("+[A,x,M].join(", ")+") · "+(ae.key??"—")),...ae.prefabs.map(fe=>p("div","record",C(G(c(fe.kind)),E(fe.path)),...(fe.vars??[]).map(Oe=>E(Oe.key+" = "+Oe.value)))))}async function $(A){let x=++O,M=await k.request("atelier/dmm/summary",{query:{path:t,z:A},wrap:"summary",signal:a});x!==O||a.aborted||(R=M,r.replaceChildren(...R.z_levels.map(Y=>new Option(String(Y),String(Y)))),r.value=String(R.z_level),m.src="data:image/png;base64,"+R.minimap_png_base64,l.textContent=R.width+" × "+R.height+" · Z "+R.z_level,o.replaceChildren(...R.legend.map(Y=>{let ae=p("i","legend-color");return ae.style.backgroundColor=Y.color,C(ae,E(Y.label),G(String(Y.count)))})),z())}r.onchange=()=>{D++,h=void 0,s.replaceChildren(S(c("tileHint"))),X(()=>$(Number(r.value)))},d.onchange=()=>{g.style.width=Number(d.value)*100+"%"};let N;g.onpointerdown=A=>{A.button!==0||A.target.closest("button")||!R||(g.setPointerCapture(A.pointerId),N={x:A.clientX,y:A.clientY,left:P.scrollLeft,top:P.scrollTop,moved:!1})},g.onpointermove=A=>{if(!N)return;let x=A.clientX-N.x,M=A.clientY-N.y;Math.hypot(x,M)>4&&(N.moved=!0),N.moved&&(P.scrollLeft=N.left-x,P.scrollTop=N.top-M)},g.onpointerup=A=>{if(!N)return;let x=N.moved;if(N=void 0,!x){let M=g.getBoundingClientRect(),Y=Cr((A.clientX-M.left)/M.width,(A.clientY-M.top)/M.height,R.width,R.height);X(()=>v(Y.x,Y.y))}},g.onpointercancel=()=>{N=void 0},P.onkeydown=A=>{if(!R||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(A.key))return;A.preventDefault();let x=(h?.x??1)+ +(A.key==="ArrowRight")-+(A.key==="ArrowLeft"),M=(h?.y??1)+ +(A.key==="ArrowUp")-+(A.key==="ArrowDown");X(()=>v(Math.max(1,Math.min(R.width,x)),Math.max(1,Math.min(R.height,M))))};let ne=S(""),H=yt("search",[Z("mapSearch",f)],async()=>{if(!f.value.trim()){B=[],u.replaceChildren(),ne.textContent="",z();return}let A=await k.request("atelier/dmm/search",{query:{path:t,q:f.value,limit:200},signal:a,wrap:"result"});B=A.matches,ne.textContent=c("hits",{n:A.total_matches})+(A.truncated?" · "+B.length:""),z(),u.replaceChildren(...B.map(x=>V("("+[x.x,x.y,x.z].join(", ")+") "+x.path,async()=>{await v(x.x,x.y,x.z),_.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});n.append(E(t),J("dmm",C(Z("level",r),Z("zoom",d),l,!k.demo&&q("editRegion",()=>{R&&i(Nr(t,h?.x??Math.ceil(R.width/2),h?.y??Math.ceil(R.height/2),R.z_level,R.width,R.height))},"primary")),P),ue(J("tile",s),J("legend",o)),J("mapSearch",H,ne,u)),await $(1)}var $t;async function jr(e,n,t){$t??=new Promise((i,r)=>{let d=document.createElement("script");d.services=nt.services;let o="?v=e98b5c510b";d.src=nt.services.withBridgeToken(`./world.js${o}`),d.onload=d.onerror=()=>{d.remove(),d.mount?i(d.mount):($t=void 0,r(Error(c("error"))))},document.head.append(d)});let a=S(c("loading"));e.replaceChildren(a);try{let i=await $t;n.aborted||i(e,n,t)}finally{a.remove()}}var Ot="world",Br={};function zr(e){e.initialTool&&(Ot=e.initialTool);let n=p("div",e.embedded?"embed-subtabs":""),t=p("div","atelier-layout"),a=e.embedded?null:p("h1","",c("atelier")),i=p("div","atelier-top row",a,n);e.root.append(i,t);let r=vt(e.signal);window.addEventListener("dmrun-studio-lang-changed",()=>{a&&(a.textContent=c("atelier")),n.replaceChildren(Lt(["world","dmm","dmi","gags"],Ot,d))},{signal:e.signal});function d(o,l){r.abort(),r=vt(e.signal),Ot=o;let s=r.signal;if(n.replaceChildren(Lt(["world","dmm","dmi","gags"],o,d)),t.className=o==="world"?"world-root":"atelier-layout",o==="world"){X(()=>jr(t,s,l));return}let u=p("aside","rail stack"),f=p("div","atelier-editor stack"),m=F(),_=re("","search");t.replaceChildren(u,f),u.append(p("h3","",c("paths")),Z("search",_),m);let g=vt(r.signal),P=0,R="",h=0;function B(D){g.abort(),g=vt(r.signal),f.replaceChildren(),R=Br[o]=D;for(let T of m.querySelectorAll("button"))T.classList.toggle("current",T.dataset.path===D);X(()=>o==="dmm"?Ir(e,f,D,g.signal,T=>d("world",T)):(o==="dmi"?Er:Lr)(e,f,D,g.signal))}async function O(){let D=++P,T=o==="dmi"?"dmi/tree":o+"/list",z=await k.request("atelier/"+T,{query:{q:ut(_.value),limit:500},wrap:o==="gags"?"configs":"files",signal:s});if(!(D!==P||s.aborted)){for(let v of z)v.path=ut(v.path);if(m.replaceChildren(...z.map(v=>{let $=q(v.name,()=>B(v.path),"file-choice");return $.title=v.path,$.dataset.path=v.path,$.classList.toggle("current",v.path===R),$})),!z.length){m.append(S(c("noAssets")));return}R||B(z.find(v=>v.path===Br[o])?.path??z[0].path)}}o==="dmi"&&u.append(q("newDmi",()=>Pr(async D=>{_.value="",await O(),B(D)},r.signal))),_.oninput=()=>{clearTimeout(h),P++,h=window.setTimeout(()=>X(O),150)},r.signal.addEventListener("abort",()=>clearTimeout(h),{once:!0}),X(O)}d(Ot)}function qr(e){return e.status==="partial"?[".dmrec.partial","amber"]:e.status==="recovered"?[".recovered.dmrec","ok"]:[e.kind==="visual"?".dmrec":".dmreplay",""]}function Hr(e=""){let n=new Map;for(let t of e.split(`
`)){let a=t.trimEnd(),i=a.lastIndexOf(" ");if(i<1)continue;let r=a.slice(0,i).split(";"),d=r.at(-1).trim();if(!d||d==="(vm_overhead)"||r[0]==="tick"&&r.length<=2)continue;let o=Number(a.slice(i+1));o>0&&Number.isFinite(o)&&n.set(d,(n.get(d)??0)+o)}return[...n].sort((t,a)=>a[1]-t[1]).slice(0,8)}function Ur(e){let n=e?.next_round_standby??e?.warm_standby??e?.warmStandby??e?.prewarm_next_round??e?.next_round??e?.warm_standby_state,t=typeof n=="object"&&n?n.state??n.status??n.ready:n;return typeof t=="number"?["idle","warming","snapshotReady","liveReady","waitingVote"][t]??"missing":t==="waiting_vote"?"waitingVote":t==="snapshot"?"snapshotReady":t==="ready"?"liveReady":t===!0?"ready":t===!1?"idle":t||"missing"}function me(e){if(e==null)return"—";if(e<1024)return e+" B";let n=e<1048576?1:e<1073741824?2:3;return(e/1024**n).toFixed(1)+[""," KiB"," MiB"," GiB"][n]}function wt(e){let n=Math.floor((e.duration_ms??0)/1e3),t=e.duration_ms==null?"":Math.floor(n/60)+":"+String(n%60).padStart(2,"0");return[e.map_name||e.header?.map_name||e.world_name||e.header?.world_name,t,me(e.size_bytes??e.byte_len)].filter(Boolean).join(" · ")}function Wr(e,n){let t=encodeURIComponent(n.id??n.round_id??n.filename??""),a=new URL(e);a.pathname.endsWith("/")||(a.pathname+="/");let i=a.href,r=a.origin;function d(o,l){if(o)try{let s=o.startsWith("/")&&!o.startsWith("//")&&a.pathname!=="/"&&!o.startsWith(a.pathname)?o.slice(1):o,u=new URL(s,i);if(u.origin===r&&!u.username&&!u.password&&/^https?:$/.test(u.protocol))return u.href}catch{}return new URL(l,i).href}return{download:d(n.download_url||(n.path?.startsWith("/api/replays/")?n.path:void 0),"api/replays/"+t+"/file"),watch:d(n.watch_url,"?replay="+t)}}function Yt(e){let n=0,t=p("div","phase-bar"),a=C();return Object.entries(e??{}).forEach(([i,r],d)=>{let o=typeof r=="number"?r:r.total_ms,l=p("i","phase-"+d),s=i+" "+o+" ms";n+=o,l.style.flex=String(o),l.title=s,t.append(l),a.append(p("span","phase-label phase-"+d,s))}),{total:n,bar:t,labels:a}}function Ke(e){return e instanceof Se&&e.status===404?c("unsupportedRound"):e instanceof Error?e.message:c("error")}var mt=e=>+e.toFixed(3);function un(e){let{ticks:n,heap_summary:t}=e,a=F(),i=F();if(n?.length){let l=function(){let s=n[o.valueAsNumber],{bar:u,labels:f}=Yt({VM:mt(s.vm_ms),GC:mt(s.gc_ms),View:mt(s.view_ms),Input:mt(s.input_ms)}),m=c("roundTick",{n:s.tick});o.setAttribute("aria-valuetext",m),i.replaceChildren(C(G(m),f),u)};var d=l;let o=re("","range");o.setAttribute("aria-label",c("tickHistory")),o.min="0",o.max=String(n.length-1),o.value=o.max,o.oninput=l,l(),a.append(i),n.length>1&&a.append(p("label","tick-history",S(c("tickHistory")),o))}else a.append(S(c("missing")));let r=Hr(e.stacks_folded);return F(a,p("h4","",c("hotProcedures")+" · stacks.folded"),r.length?p("div","hot-procs",...r.map(([o,l])=>C(E(o),S(l/1e3+" ms")))):S(c("emptyStacks")),p("h4","",c("heapSummary")),t?C(G(c("objectsCount",{n:t.total_objs})),G(c("listsCount",{n:t.live_lists})),S(c("gcQueue",{pending:t.gc_pending,active:t.gc_collecting}))):S(c("missing")),t?.top_types?.length?C(...t.top_types.slice(0,5).map(([o,l])=>E(o+" × "+l))):null)}function Nt(e,n){let t=e+"/incidents",a=p("div","replay-list",S(c("loading"))),i=F();i.setAttribute("aria-live","polite");let r=0,d=0,o="",l="";function s(m){let _=new Date(m.captured_unix_ms).toLocaleString(),g=V("",async()=>{let R=++r;if(a.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),l===m.id){l="",i.replaceChildren();return}l=m.id,g.setAttribute("aria-expanded","true"),i.replaceChildren(S(c("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(m.id))throw Error(c("invalid"));let h=await k.request(t+"/"+m.id,{signal:n,wrap:"incident"});R===r&&i.replaceChildren(un(h))}catch(h){!n.aborted&&R===r&&i.replaceChildren(S(h instanceof Se&&h.status===404?c("incidentGone"):Ke(h)))}},"incident");g.setAttribute("aria-expanded",String(l===m.id));let P=G(mt(m.spike_ms)+" / "+mt(m.budget_ms)+" ms",m.spike_ms>m.budget_ms?"amber":"");return P.title=c("spikeBudget"),g.append(E(_),E(c("roundTick",{n:m.tick})),P,p("span","",m.trigger_reason),S(c("clientsCount",{n:m.client_count}))),g}async function u(){let m=++d;try{let _=await k.request(t,{signal:n,wrap:"incidents"});if(m!==d)return;if(!Array.isArray(_))throw Error(c("missing"));f.hidden=!1;let g=_.map(P=>P.id).join(",")||"empty";if(o===g)return;l&&!_.some(P=>P.id===l)&&(++r,l="",i.replaceChildren()),_.sort((P,R)=>R.captured_unix_ms-P.captured_unix_ms),a.replaceChildren(..._.map(s)),_.length||a.append(S(c("none"))),o=g}catch(_){if(m!==d||n.aborted)return;o="",f.hidden=_ instanceof Se&&_.status===404,a.replaceChildren(S(Ke(_)))}}let f=q("captureBlackbox",async()=>{try{await k.request(t+"/capture",{signal:n,method:"POST"}),Q(c("roundQueued")),await new Promise(m=>setTimeout(m,500)),n.aborted||await u()}catch(m){n.aborted||Q(m instanceof Se&&m.status===503?c("captureUnavailable"):Ke(m),!0)}},"primary");return X(u),ot(n,15e3,async()=>{f.hidden||await u()}),J("blackbox",C(f,q("refresh",u,"text-btn")),a,i)}function Vr(e){let{total:n,bar:t,labels:a}=Yt(e.phases_ms),i=typeof e.ticks=="object"?e.ticks.count:e.ticks,r=F(E((i??0)+" ticks · "+n.toFixed(2)+" ms"),t,a);for(let[d,o]of[["top_procs",e.top_procs],["top_natives",e.top_natives]]){r.append(p("h4","mono",c(d)));for(let l of[...o??[]].sort((s,u)=>u.share_pct-s.share_pct)){let s=p("i");s.style.width=Math.max(0,Math.min(100,l.share_pct))+"%",r.append(p("div","flame",s,C(E(l.name),S(c("calls",{n:l.calls})+" · "+(l.self_ms??l.total_ms)+" ms · "+l.share_pct+"%"))))}}return r}function pn(e){let n=oe(Object.keys(it)),t=Qt(it.arithmetic),a=F();n.onchange=()=>{t.value=it[n.value]};async function i(){let r=await k.request("dev/repro",{method:"POST",body:{code:t.value,vs_byond:!0,ticks:2},wrap:"result",allowFailure:!0,signal:e}),d=r.dmrun_stdout??r.dmrun_log??"",o=r.byond_stdout??r.byond_log??"",l=Tr(d,o),s=(f,m,_)=>F(C(E(f),S((m??"—")+" ms")),p("pre","diff",...l.filter(g=>g.kind!==_).map(g=>p("div",g.kind,g.text||" ")))),u=r.matched??r.match;a.replaceChildren(G(c(r.byond_available===!1?"missing":u?"matched":"mismatch"),u?"ok":"bad"),ue(s("DMRun",r.dmrun_ms,"add"),s("BYOND 516",r.byond_ms,"remove")));for(let f of[r.error,r.dmrun_stderr,r.byond_stderr])f&&a.append(p("pre","diagnostic",f))}return k.demo&&X(i),J("lab",Z("preset",n),Z("code",t),q("compare",i,"primary"),a)}async function mn(e,n){let t=await k.request("dev/toolchain",{signal:n,wrap:"toolchain"});for(let[a,i]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"],["BYOND 516","byond"]]){let r=t[i]??t[a],d=Array.isArray(r)?r.length>0:r?.available,o=G(c(d?"detected":"missing"),d?"ok":""),l=C(E(a),o);e.append(l),l.title=Array.isArray(r)?r.join(`
`):r?.path??r?.version??""}}function fn(e,n,t){let a=p("div","replay-list"),i=F();i.setAttribute("role","status");let r=q("recoverPartial",async()=>{i.replaceChildren(S(c("loading")));try{let u=await k.request(n+"/replay/recover",{method:"POST",signal:e}),{recovered:f,skipped:m,errors:_}=u;i.replaceChildren(G(c("recoveryResult",{n:f.length,skip:m,errors:_.length}),_.length||m?"amber":"ok"),...f.map(g=>C(E(g.name),g.incomplete&&S(c("lostTail",{size:me(g.discarded_tail_bytes)})))),..._.map(g=>p("span","bad mono",g.name+" · "+g.error))),await s()}catch(u){e.aborted||i.replaceChildren(p("span","bad",Ke(u)))}},"primary"),d=t?C(r,S(c("recoverTarget",{name:t}))):S(c("recoverOffline"));d.hidden=!0;function o(u){let f=u.kind==="visual",m=[f?wt(u):me(u.size_bytes)];u.markers_count!=null&&m.push(c(u.markers_count===1?"oneMarker":"markers",{n:u.markers_count}));let[_,g]=qr(u),P=C(G(_,g),E(u.path),S(m.join(" · "))),R=F();return R.setAttribute("role","status"),u.error&&R.append(S(u.error)),f||P.append(q("verifyReplay",async()=>{R.replaceChildren(G(c("verifyingReplay"),"amber"));try{let h=await k.request("dev/replays/verify",{method:"POST",body:{path:u.path},signal:e,allowFailure:!0}),B=h.timed_out?"verifyTimeout":h.passed?"verifyPass":"verifyFail";R.replaceChildren(C(G(c(B),h.passed?"ok":"bad"),E(h.elapsed_ms+" ms · "+c("exitCode",{n:h.exit_code}))));let O=[h.stdout,h.stderr].filter(Boolean).join(`
`);O&&R.append(p("pre","",O))}catch(h){e.aborted||R.replaceChildren(p("span","bad",String(h)))}})),p("div","detail",P,R)}let l=0;async function s(){let u=++l;d.hidden=!0,a.replaceChildren(S(c("loading")));try{let f=await k.request("dev/replays",{signal:e,wrap:"replays"});if(u!==l)return;d.hidden=!f.some(m=>m.status==="partial"),a.replaceChildren(...f.map(o)),f.length||a.append(S(c("none")))}catch(f){!e.aborted&&u===l&&a.replaceChildren(S(String(f)))}}return X(s),J("replays",d,i,a,q("refresh",s))}function Gr(e){let{signal:n}=e,t=oe(e.instances.map(o=>[o.id,o.name]),e.selected);t.onchange=()=>e.navigate("developer",t.value),e.embedded?e.root.append(C(Z("selectInstance",t))):e.root.append(C(p("h1","",c("developer")),Z("selectInstance",t)));let a=p("div","dev-grid"),i=F(),r="instances/"+encodeURIComponent(e.selected);if(e.root.append(a),!e.selected)a.append(J("newInstance",S(c("emptyFleet")),er(e)));else{let o={instance:e.selected,instance_id:e.selected},l={instance_id:e.selected},s=F(),u=F(),f=G(c("waiting")),m=!1;async function _(){let h=await k.request("dev/hot-reload",{signal:n,query:o,wrap:"status"}),B=p("div","stat-grid");for(let O of["watched_files","reload_count","failed_reload_count","rsc_rev","skin_rev","client_rev","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])B.append(p("div","stat",S(c(O)),E(h[O])));s.replaceChildren(C(G(c(h.enabled?"enabled":"disabled"),"ok"),S(c("watch")+" · "+c(h.watch?"enabled":"disabled"))),B);for(let[O,D]of[["changes",h.last_changed_files],["procs",h.recompiled_procs],["errors",h.errors]])s.append(p("div","detail",S(c(O)),p("pre","",D?.length?D.map(T=>typeof T=="string"?T:JSON.stringify(T)).join(`
`):c("none"))))}async function g(){let h=await k.request("dev/profile/status",{signal:n,query:o,wrap:"status"});f.textContent=c(h.active?"sampling":"idle"),h.phases_ms&&!u.childElementCount&&u.append(Vr(h))}let P=h=>k.request("dev/profile/stop",{method:"POST",query:{format:h},body:l,signal:n,wrap:h==="json"?"summary":"trace"});a.append(J("hot",s,q("reload",async()=>{await k.request("dev/hot-reload",{method:"POST",body:l,signal:n}),await _(),Q(c("reload")+" · "+c("done"))},"primary")),J("profile",f,C(q("sample",async()=>{await k.request("dev/profile/start",{method:"POST",body:{...l,max_ticks:600,max_seconds:60},signal:n}),await g()}),q("analyze",async()=>{let h=await P("json");u.replaceChildren(Vr(h)),await g()}),q("trace",async()=>{let h=await P("chrome"),B=URL.createObjectURL(new Blob([JSON.stringify(h)],{type:"application/json"})),O=p("a");O.href=B,O.download="dmrun-trace.json",O.click(),setTimeout(()=>URL.revokeObjectURL(B),1e3),await g()})),u));async function R(){if(!m){m=!0;try{let h=await Promise.allSettled([_(),g()]);!n.aborted&&h[0].status==="rejected"&&s.replaceChildren(S(String(h[0].reason))),!n.aborted&&h[1].status==="rejected"&&(f.textContent=c("missing"))}finally{m=!1}}}X(R),ot(n,5e3,R)}let d=e.instances.find(o=>o.id===e.selected&&o.runtime.state==="running");d&&a.append(Nt(r,n)),a.append(fn(n,r,d?.name),pn(n),J("tools",i,q("vscode",()=>$e(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),X(()=>mn(i,n))}var hn={playersTitle:["在线玩家实时列表","Live Online Players"],playersEmpty:["当前暂无在线玩家（或服务器尚未就绪）。","No players currently online (or server not ready)."],playersSearch:["搜索 ckey / 角色名 / 类型…","Search ckey / mob / type…"],playersCount:["{n} 人在线","{n} online"],inspectMob:["查看变量 (VV)","Inspect VV"],quickTitle:["快捷回合与世界管理","Quick Round & World Controls"],reboot:["优雅重启回合","Graceful Reboot"],rebootConfirm:["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。","Trigger graceful world reboot (/admin/reboot)? The current round will restart."],armUpgrade:["武装回合末热升级","Arm Round-End Upgrade"],armConfirm:["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。","Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],prewarmNext:["立即预热下一局","Prewarm Next Round"],captureIncident:["立即捕获性能事故包","Capture Incident"],snapshotName:["快照名称（可选）","Snapshot name (optional)"],snapshotSave:["保存世界快照","Save Snapshot"],snapshotRestore:["恢复世界快照","Restore Snapshot"],snapshotRestoreConfirm:["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。","Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],profilerTitle:["实时性能分析器 (Profiler)","Live Performance Profiler"],profTicks:["采样 Tick 数","Max ticks"],profSecs:["采样秒数","Max seconds"],profStart:["开始采样","Start Profiling"],profStop:["停止并查看热点","Stop & Inspect"],profChrome:["停止并导出 Chrome Trace","Stop & Export Chrome Trace"],profIdle:["未在采样","Idle"],profActive:["采样中…","Profiling…"],vvTitle:["实时变量检查器 (View Variables)","Live View Variables (VV)"],vvTileBtn:["查看格内对象","Inspect Tile"],vvObjBtn:["查看对象 ID","Inspect Object"],vvFilter:["筛选变量名 / 值…","Filter var name / value…"],vvSave:["修改","Set"],vvConfirm:["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？","Set var {key} on object #{id} to {val}?"],vvSaved:["已更新变量 {key}","Updated var {key}"],vvEmpty:["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。","Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],backupsTitle:["配置文件历史备份与回滚","Config Backup History & Restore"],backupsEmpty:["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。","No config backups yet (automatic backups are created on every config save)."],preview:["预览","Preview"],restore:["一键恢复","Restore"],restoreConfirm:["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。","Restore {target} from backup {name}? Current config will be backed up first."],restored:["已恢复 {path}","Restored {path}"],unavailable:["服务器未响应或接口未就绪：{msg}","Server unavailable or endpoint not ready: {msg}"]};function U(e,n){let t=hn[e];if(!t)return c(e,n);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?t[0]:t[1];return n?i.replace(/\{(\w+)\}/g,(r,d)=>String(n[d]??r)):i}function gn(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Fr(e){if(Array.isArray(e))return e;if(e&&typeof e=="object"){let n=e;if(Array.isArray(n.clients))return n.clients;if(Array.isArray(n.players))return n.players;if(n.data&&typeof n.data=="object")return Fr(n.data)}return[]}function $r(e,n,t,a){let i=F(),r=e.can("view_players"),d=e.can("operate_instance"),o=e.can("capture_incidents"),l=e.can("use_profiler"),s=e.can("inspect_vv"),u=e.can("edit_vv"),f=e.can("read_configs"),m=e.can("edit_configs"),_;if(r){let T=function(){let v=B.value.trim().toLowerCase(),$=v?D.filter(N=>[N.ckey,N.key,N.mob_name,N.mob_type].some(ne=>String(ne??"").toLowerCase().includes(v))):D;if(h.textContent=U("playersCount",{n:D.length}),!$.length){O.replaceChildren(S(U("playersEmpty")));return}O.replaceChildren(...$.map(N=>{let ne=typeof N.mob_id=="number"?N.mob_id:Number(N.mob_id??0),H=N.x!=null&&N.y!=null?`(${N.x}, ${N.y}, ${N.z??1})`:"";return p("div","record live-player-row",C(p("strong","",String(N.key||N.ckey||"—")),N.ckey&&N.key&&N.ckey!==N.key?E(String(N.ckey)):"",N.mob_name?G(String(N.mob_name)):"",H?E(H):"",s&&ne>0?V(U("inspectMob"),()=>_?.(ne),"text-btn"):""),N.mob_type?S(String(N.mob_type)):"")}))};var g=T;let h=G("0","ok"),B=re("","search");B.placeholder=U("playersSearch");let O=F(),D=[];async function z(){try{let v=await k.request(t+"/players",{signal:a});if(a.aborted)return;D=Fr(v),T()}catch(v){if(a.aborted)return;h.textContent="—",O.replaceChildren(S(U("unavailable",{msg:v instanceof Error?v.message:String(v)})))}}B.oninput=T,i.append(J("",C(p("h2","",U("playersTitle")),h,q("refresh",z)),B,O)),X(z),ot(a,8e3,z)}if(d||o){let h=C();d&&h.append(V(U("reboot"),async()=>{await ge(U("rebootConfirm"),{danger:!0,signal:a})&&(await k.request(t+"/reboot",{method:"POST",signal:a}),Q(c("done")))},"danger"),V(U("armUpgrade"),async()=>{await ge(U("armConfirm"),{signal:a})&&(await k.request(t+"/arm-upgrade",{method:"POST",signal:a}),Q(c("done")))},"primary"),V(U("prewarmNext"),async()=>{await k.request(t+"/prewarm-next-round",{method:"POST",signal:a}),Q(c("done"))})),o&&h.append(V(U("captureIncident"),async()=>{await k.request(t+"/incidents/capture",{method:"POST",signal:a}),Q(c("done"))}));let B=re("manual");B.placeholder=U("snapshotName");let O=d?C(B,V(U("snapshotSave"),async()=>{await k.request(t+"/snapshot/save",{method:"POST",body:{name:B.value.trim()||"manual"},signal:a}),Q(c("done"))}),V(U("snapshotRestore"),async()=>{let D=B.value.trim()||"manual";await ge(U("snapshotRestoreConfirm",{name:D}),{danger:!0,signal:a})&&(await k.request(t+"/snapshot/restore",{method:"POST",body:{name:D},signal:a}),Q(c("done")))},"danger")):"";i.append(J("",p("h2","",U("quickTitle")),h,O))}if(l){let z=function(v){let $=[];if(v.ticks&&typeof v.ticks=="object"&&$.push(E(`Ticks: ${v.ticks.count} · Mean: ${Number(v.ticks.mean_ms??0).toFixed(2)} ms`)),v.phases_ms&&typeof v.phases_ms=="object"){let N=Object.entries(v.phases_ms).map(([ne,H])=>{let A=typeof H=="number"?H:H.total_ms,x=typeof H=="object"&&H.pct!=null?` (${H.pct.toFixed(1)}%)`:"";return G(`${ne}: ${Number(A??0).toFixed(1)}ms${x}`)});$.push(C(...N))}if(v.top_procs?.length)for(let N of v.top_procs.slice(0,20))$.push(p("div","vv-row",E(N.name),E(`${N.calls}× · ${Number(N.total_ms??0).toFixed(2)} ms (${Number(N.share_pct??0).toFixed(1)}%)`)));D.replaceChildren(...$.length?$:[S(c("done"))])};var P=z;let h=G(U("profIdle")),B=pe(200,1,1e4),O=pe(15,1,300),D=F();async function T(){try{let v=await k.request(t+"/profile/status",{signal:a});if(a.aborted)return;h.textContent=U(v.active?"profActive":"profIdle"),h.className="badge "+(v.active?"amber":"ok")}catch{h.textContent="—"}}i.append(J("",C(p("h2","",U("profilerTitle")),h,q("refresh",T)),ue(p("label","field",p("span","",U("profTicks")),B),p("label","field",p("span","",U("profSecs")),O)),C(V(U("profStart"),async()=>{await k.request(t+"/profile/start",{method:"POST",body:{max_ticks:B.valueAsNumber||200,max_seconds:O.valueAsNumber||15},signal:a}),Q(c("done")),await T()},"primary"),V(U("profStop"),async()=>{let v=await k.request(t+"/profile/stop",{method:"POST",body:{format:"json"},signal:a});z(v),await T()}),V(U("profChrome"),async()=>{let v=await k.request(t+"/profile/stop",{method:"POST",body:{format:"chrome"},signal:a}),$=typeof v=="string"?v:JSON.stringify(v),N=new Blob([$],{type:"application/json"}),ne=URL.createObjectURL(N),H=p("a");H.href=ne,H.download=`${n.id}-profile-trace.json`,H.click(),setTimeout(()=>URL.revokeObjectURL(ne),5e3),Q(c("done")),await T()})),D)),X(T)}if(s){let ne=function(){let H=T.value.trim().toLowerCase(),A=H?$.filter(x=>x.key.toLowerCase().includes(H)||x.value.toLowerCase().includes(H)):$;z.replaceChildren(p("div","row",p("strong","",N),E(`${A.length}/${$.length}`)),...A.slice(0,120).map(x=>{if(!u)return p("div","vv-row",E(x.key),E(x.value));let M=re(x.value);return p("div","vv-row vv-row-edit",E(x.key),M,V(U("vvSave"),async()=>{await ge(U("vvConfirm",{id:v,key:x.key,val:M.value}),{signal:a})&&(await k.request(t+"/vv/set",{method:"POST",body:{id:v,key:x.key,value:M.value},signal:a}),x.value=M.value,Q(U("vvSaved",{key:x.key})))}))}))};var R=ne;let h=pe(1,1,999),B=pe(1,1,999),O=pe(1,1,64),D=pe("",1,999999999),T=re("","search");T.placeholder=U("vvFilter");let z=F(S(U("vvEmpty"))),v=0,$=[],N="";_=async H=>{D.value=String(H),z.replaceChildren(S(c("loading")));let A=await k.request(t+"/vv/obj",{query:{id:H},signal:a});if(a.aborted)return;v=H;let x=A.obj&&typeof A.obj=="object"?A.obj:A;N=`#${H} ${String(x.type??x.path??"")} ${String(x.name??"")}`.trim();let M=x.vars;Array.isArray(M)?$=M.map(Y=>{if(Array.isArray(Y))return{key:String(Y[0]??""),value:String(Y[1]??"")};let ae=Y;return{key:String(ae.key??ae.name??""),value:String(ae.value??"")}}):M&&typeof M=="object"?$=Object.entries(M).map(([Y,ae])=>({key:Y,value:typeof ae=="string"?ae:JSON.stringify(ae)})):$=[],ne(),z.scrollIntoView({behavior:"smooth",block:"nearest"})},T.oninput=()=>{v>0&&ne()},i.append(J("",p("h2","",U("vvTitle")),C(p("label","field",p("span","","X"),h),p("label","field",p("span","","Y"),B),p("label","field",p("span","","Z"),O),V(U("vvTileBtn"),async()=>{z.replaceChildren(S(c("loading")));let H=await k.request(t+"/vv/tile",{query:{x:h.valueAsNumber||1,y:B.valueAsNumber||1,z:O.valueAsNumber||1},signal:a});if(a.aborted)return;let A=[];for(let x of["turf","area"])H[x]&&typeof H[x]=="object"&&A.push(H[x]);for(let x of["contents","atoms","objs","mobs","items"])if(Array.isArray(H[x]))for(let M of H[x])A.push(M);if(!A.length){z.replaceChildren(E(JSON.stringify(H,null,2)));return}z.replaceChildren(...A.map(x=>{let M=Number(x.id??x.ref_id??0);return p("div","record",C(E(`#${M}`),p("strong","",String(x.name??"")),E(String(x.type??x.path??"")),M>0?V(U("vvObjBtn"),()=>_?.(M),"text-btn"):""))}))})),C(p("label","field",p("span","","Object ID"),D),V(U("vvObjBtn"),()=>{if(D.valueAsNumber>0)return _?.(D.valueAsNumber)},"primary"),T),z))}if(f){let h=F(S(c("loading")));async function B(){let O=await k.request(t+"/configs/backups",{signal:a});if(a.aborted)return;let D=O.backups??[];if(!D.length){h.replaceChildren(S(U("backupsEmpty")));return}h.replaceChildren(...D.slice(0,40).map(T=>p("div","record",C(p("strong","",T.target_path||T.name),E(me(T.size_bytes)),S(gn(T.modified_ms))),C(E(T.name),V(U("preview"),async()=>{let z=await k.request(t+"/configs/backups/read",{query:{name:T.name},signal:a}),v=p("pre","diff",z.raw),$=at(z.target_path||T.name,v,q("cancel",()=>$.close()))}),m?V(U("restore"),async()=>{let z=T.target_path||T.name;if(!await ge(U("restoreConfirm",{name:T.name,target:z}),{danger:!0,signal:a}))return;let v=await k.request(t+"/configs/backups/restore",{method:"POST",body:{name:T.name},signal:a});Q(U("restored",{path:v.path||z})),await B()},"primary"):""))))}i.append(J("",C(p("h2","",U("backupsTitle")),q("refresh",B)),h)),X(B)}return i}var bn={replaySettings:["整局回放配置","Full-round replay settings"],replayHz:["采样频率","Sample rate"],replayKeyframeSecs:["关键帧间隔","Keyframe interval"],replayMaxDisk:["磁盘配额","Disk quota"],replayMaxRounds:["最大保留回合数","Max archived rounds"],saveReplayConfig:["保存并实时生效","Save & apply live"],replayConfigSaved:["回放配置已保存并实时生效","Replay settings saved & applied"],replayStorage:["回放存储占用","Replay storage usage"],storageSummary:["已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}"],storageSummaryNoQuota:["已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}"],chatMessages:["{n} 条聊天","{n} chat"],statSnapshots:["{n} 次状态栏","{n} stats"],deleteReplay:["删除回放","Delete replay"],confirmDeleteReplay:["确定永久删除回放存档 {id} 吗？","Permanently delete replay archive {id}?"],replayDeleted:["已删除回放 {id}","Deleted replay {id}"],unpublishedBadge:["未公开","Private"],adminTrackBadge:["管理轨","Admin"],unlimited:["不限制","Unlimited"],hotReloadConfig:["热更新配置（服主台）","Hot-reload configuration"],hotWatchAuto:["自动监听文件变更","Auto-watch source files"],hotWatchClient:["监听网页前端资源","Watch web client assets"],saveHotReload:["保存热更新配置","Save & apply hot-reload"],hotReloadSaved:["热更新配置已保存并实时生效","Hot-reload configuration updated"],reloadClientNow:["热刷新网页客户端","Reload web client"],hotReloadDisabledHint:["实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。","Hot reload was disabled at boot; enable it and restart to activate live reload."],waitingVote:["等待地图投票…","Waiting for map vote…"],standbyRoundEndHint:["穿梭机返航 / 回合结束自动预热","Auto-prewarms on shuttle / round-end"],standbyReasonShuttle:["穿梭机返航触发","Shuttle departure"],standbyReasonVoted:["投票选图完成触发","Map vote finalized"],standbyReasonCountdown:["回合结束倒计时触发","Round-end countdown"],standbyReasonChanged:["地图变更自动重预热","Re-warming after map change"],standbyReasonManual:["手动触发","Manual"]};function te(e,n){let t=bn[e];if(!t)return c(e,n);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?t[0]:t[1];return n?i.replace(/\{(\w+)\}/g,(r,d)=>String(n[d]??r)):i}function kt(e,n){return p("label","field",p("span","",te(e)),n)}function Yr(e,n,t){let a=re("","checkbox");return a.checked=n,a.onchange=()=>t?.(a.checked),p("label","check",a,te(e))}function Kt(e,n,t=""){return V(te(e),n,t)}function xt(e,n,t){[...e.options].some(a=>a.value===n)||e.add(new Option(t,n)),e.value=n,e.dispatchEvent(new Event("change",{bubbles:!1}))}function ft(e,n){let t=e.querySelector("input");t&&(t.checked=n)}function Je(e){return!!e.querySelector("input")?.checked}function yn(e){if(!e||e<1e3)return"";let n=Math.floor(e/1e3),t=Math.floor(n/3600),a=Math.floor(n%3600/60),i=n%60;return t>0?`${t}:${String(a).padStart(2,"0")}:${String(i).padStart(2,"0")}`:`${a}:${String(i).padStart(2,"0")}`}function Kr(e,n,t,a={}){let i=a.instance,r=a.can??(()=>!0),d=r("operate_instance"),o=r("operate_replays"),l=r("manage_replays"),s=r("manage_hot_reload"),u=G(""),f=S(""),m=G(c("waiting")),_=E(""),g=re();g.placeholder=c("bookmarkName"),g.setAttribute("aria-label",g.placeholder),g.maxLength=120;let P=p("div","replay-list",S(c("loading"))),R=p("div","replay-list");R.hidden=!0;let h=p("div","storage-fill");h.style.width="0%";let B=S(c("waiting")),O=E(""),D=p("div","storage-meter",C(p("strong","",te("replayStorage")),O),p("div","storage-bar",h),B);D.hidden=!0;function T(y){if(!y){D.hidden=!0;return}D.hidden=!1,O.textContent=y.dir||"data/replays";let I=y.max_disk_mib>0?y.max_disk_mib*1024*1024:0,L=I>0?Math.min(100,Math.round(y.total_bytes/I*100)):0;h.style.width=(I>0?Math.max(L,y.total_bytes>0?2:0):0)+"%",h.className="storage-fill"+(L>=90?" full":L>=70?" warn":"");let K=y.disk_available_bytes!=null?me(y.disk_available_bytes):"—",se=y.pending_bytes>0?me(y.pending_bytes):"0 B";B.textContent=I>0?te("storageSummary",{used:me(y.total_bytes),quota:me(I),archives:y.archive_count,pending:se,free:K}):te("storageSummaryNoQuota",{used:me(y.total_bytes),archives:y.archive_count,pending:se,free:K}),W.hidden=y.pending_count===0}let z=!1,v=()=>{z=!0},$=_e("replayEnabled",i?.replay_enabled??!0,v),N=_e("replayPublish",i?.replay_publish??!0,v),ne=_e("replayIncludeChat",i?.replay_include_chat??!0,v),H=_e("replayIncludeStatpanel",i?.replay_include_statpanel??!0,v),A=oe([["1","1 Hz"],["2","2 Hz"],["5","5 Hz"],["10","10 Hz"]],String(i?.replay_record_hz??2)),x=oe([["15","15 s"],["30","30 s"],["60","60 s"],["120","120 s"]],String(i?.replay_keyframe_secs??60)),M=oe([["1024","1 GiB"],["2048","2 GiB"],["4096","4 GiB"],["8192","8 GiB"],["16384","16 GiB"],["0",te("unlimited")]],String(i?.replay_max_disk_mib??4096)),Y=oe([["10","10"],["30","30"],["50","50"],["100","100"],["0",te("unlimited")]],String(i?.replay_max_rounds??50));for(let y of[A,x,M,Y])y.addEventListener("change",v);function ae(y){!y||z||(ft($,y.enabled),ft(N,y.publish_after_round_end),ft(ne,y.include_chat),ft(H,y.include_statpanel),xt(A,String(y.record_hz),y.record_hz+" Hz"),xt(x,String(y.keyframe_secs),y.keyframe_secs+" s"),xt(M,String(y.max_disk_mib),y.max_disk_mib===0?te("unlimited"):me(y.max_disk_mib*1024*1024)),xt(Y,String(y.max_rounds),y.max_rounds===0?te("unlimited"):String(y.max_rounds)),z=!1)}let fe=Kt("saveReplayConfig",async()=>{let y=Je($),I=Je(N),L=Je(ne),K=Je(H),se=Number(A.value)||5,he=Number(x.value)||15,ve=Number(M.value)||0,St=Number(Y.value)||0;await k.request(e,{method:"PUT",signal:t,body:{replay_enabled:y,replay_publish:I,replay_include_chat:L,replay_include_statpanel:K,replay_record_hz:se,replay_keyframe_secs:he,replay_max_disk_mib:ve,replay_max_rounds:St}});try{await k.request(e+"/replay/config",{method:"POST",signal:t,body:{enabled:y,publish_after_round_end:I,include_chat:L,include_statpanel:K,record_hz:se,keyframe_secs:he,max_disk_mib:ve,max_rounds:St,apply_now:!0}})}catch(Me){if(!(Me instanceof Se)||![404,409,502,503].includes(Me.status))throw Me}z=!1,await a.onInstanceUpdated?.(),Q(te("replayConfigSaved")),await Promise.allSettled([tt(),Fe()])},"primary"),Oe=F(p("h4","",te("replaySettings")),p("div","toggle-row",$,N,ne,H),ue(kt("replayHz",A),kt("replayKeyframeSecs",x),kt("replayMaxDisk",M),kt("replayMaxRounds",Y)),C(fe)),be=!1,Re=0,He=!1,Qe=!!(i?.hot_reload??!0),ce=()=>{be=!0},Ne=G(c("waiting")),Le=E(""),Ue=S(te("hotReloadDisabledHint"));Ue.hidden=!0;let Te=p("pre","diagnostic");Te.hidden=!0;let ht=_e("flag_hot_reload",i?.hot_reload??!0,ce),We=Yr("hotWatchAuto",i?.hot_reload_watch??!0,ce),Ie=Yr("hotWatchClient",!0,ce),je=oe([["250","250 ms"],["500","500 ms"],["1000","1000 ms"],["2000","2000 ms"],["5000","5000 ms"]],String(i?.hot_reload_interval_ms??500));je.addEventListener("change",ce);async function ke(){if(!(He||t.aborted)){He=!0,Re=Date.now();try{let y=await k.request(e+"/hot-reload/status",{signal:t});if(t.aborted)return;Qe=!!y.enabled,Ne.className="badge "+(y.enabled?y.watch?"ok":"amber":""),Ne.textContent=y.enabled?c("enabled")+" · "+c("watch")+" "+c(y.watch?"enabled":"disabled"):c("disabled"),Ue.hidden=y.enabled;let I=Array.isArray(y.watched_files)?y.watched_files.length:y.watched_files??0;if(Le.textContent=[c("watched_files")+" "+I,c("reload_count")+" "+(y.reload_count??0),y.failed_reload_count?c("failed_reload_count")+" "+y.failed_reload_count:"",y.last_reload_ms!=null?c("last_reload_ms")+" "+y.last_reload_ms+" ms":"","rsc#"+(y.rsc_rev??0)+" · client#"+(y.client_rev??0)].filter(Boolean).join(" · "),!be&&y.enabled){ft(We,!!y.watch),typeof y.watch_client=="boolean"&&ft(Ie,y.watch_client);let K=y.configured_interval_ms??y.interval_ms;typeof K=="number"&&K>0&&xt(je,String(K),K+" ms"),be=!1}let L=(y.errors??[]).map(K=>typeof K=="string"?K:JSON.stringify(K)).filter(Boolean);Te.hidden=!L.length,Te.textContent=L.join(`
`),Ae.hidden=Ze.hidden=!y.enabled}catch{if(t.aborted)return;Ne.className="badge",Ne.textContent=c("stopped"),Le.textContent="",Te.hidden=!0,Ae.hidden=Ze.hidden=!0}finally{He=!1}}}let gt=Kt("saveHotReload",async()=>{let y=Je(ht),I=Je(We),L=Je(Ie),K=Number(je.value)||500;if(await k.request(e,{method:"PUT",signal:t,body:{hot_reload:y,hot_reload_watch:I,hot_reload_interval_ms:K}}),Qe)try{await k.request(e+"/hot-reload/config",{method:"POST",signal:t,body:{watch:I,watch_client:L,interval_ms:K}})}catch(se){if(!(se instanceof Se)||![404,409,502,503].includes(se.status))throw se}be=!1,await a.onInstanceUpdated?.(),Q(te("hotReloadSaved")),await ke()},"primary"),Ae=q("reload",async()=>{await k.request(e+"/hot-reload/trigger",{method:"POST",signal:t,body:{}}),Q(c("reload")+" · "+c("done")),await ke()}),Ze=Kt("reloadClientNow",async()=>{await k.request(e+"/hot-reload/reload-client",{method:"POST",signal:t}),Q(te("reloadClientNow")+" · "+c("done")),await ke()});Ae.hidden=Ze.hidden=!0;let xe=p("section","panel stack",p("h3","",te("hotReloadConfig")),C(Ne,Le),Ue,p("div","toggle-row",ht,We,Ie),ue(kt("hotWatchInterval",je)),C(gt,Ae,Ze),Te);function Xe(y){return y instanceof Error&&y.message==="warm standby disabled"?c("standbyDisabled"):Ke(y)}let De=0,Ve=0,Ge=!1,Be=!1,bt=0,et;async function Fe(){let y=++Ve;bt=Date.now();try{let I;try{let L=await k.request(e+"/replay/archives",{signal:t});if(y!==Ve)return;I=L.items,L.storage&&T(L.storage),L.config&&ae(L.config)}catch(L){if(!(L instanceof Se)||![404,405].includes(L.status))throw L;let K=await k.request(e+"/replays",{signal:t,wrap:"replays"});if(y!==Ve)return;I=Array.isArray(K)?K:K.items}if(!Array.isArray(I))throw Error(c("missing"));P.replaceChildren(...I.map(L=>{let K=String(L.id??L.round_id??L.filename??"").replace(/\.dmrec$/,""),se=Wr(n,L),he=L.published!==!1,ve=tr(Zt(e+"/replay/archives/"+encodeURIComponent(K)+"/file",k.token?{token:k.token}:void 0)),St=he?se.download:ve,Me=p("a","button",c("downloadReplay"));Me.href=St,Me.download=L.filename||K+".dmrec";let rt=p("a","button",c("watchReplay"));rt.href=he?se.watch:ve,a.embedded&&parent!==window?rt.onclick=Jt=>{Jt.preventDefault();let Ct=he?se.download:new URL(ve,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Ct,assetBase:n,title:L.map_name||K},location.origin)}:(rt.target="_blank",rt.rel="noopener noreferrer",he||(rt.hidden=!0)),Me.target="_blank",Me.rel="noopener noreferrer";let Jr=l?q("remove",async()=>{if(!await ge(te("confirmDeleteReplay",{id:K}),{title:"remove",danger:!0,signal:t}))return;let Ct=await k.request(e+"/replay/delete",{method:"POST",signal:t,body:{id:K}});Ct.storage&&T(Ct.storage),Q(te("replayDeleted",{id:K})),await Fe()},"danger"):"";return C(E(L.round_id??L.id??L.filename),!he&&G(te("unpublishedBadge"),"amber"),L.admin_track&&G(te("adminTrackBadge"),""),S(wt(L)),rt,Me,he&&q("copyReplay",()=>$e(se.watch),"text-btn"),Jr)})),I.length||P.append(S(c("none")))}catch(I){y===Ve&&!t.aborted&&P.replaceChildren(S(I instanceof Se&&I.status===404?c("unpublished"):Xe(I)))}}async function tt(){let y=++De;Be=!0;try{let I=await k.request(e+"/replay/status",{signal:t});if(y!==De)return;if(typeof I.recording!="boolean")throw Error(c("missing"));let L=I.recording;R.hidden=!I.recovered?.length,R.replaceChildren(...(I.recovered??[]).map(ve=>C(G(".recovered.dmrec","ok"),E(ve.name),S(wt(ve))))),m.className="badge "+(L?"ok":""),m.textContent=c(L?"recording":"idle");let K=I.ticks??I.total_ticks,se=I.bytes??I.bytes_written??I.size_bytes,he=yn(I.duration_ms);_.textContent=[K!=null?K+" ticks":et!=null?c("roundTick",{n:et}):"— ticks",he,se==null?"— B":me(se),I.chat_count?te("chatMessages",{n:I.chat_count}):"",I.stat_snapshots?te("statSnapshots",{n:I.stat_snapshots}):"",I.dropped&&c("replayDropped",{n:I.dropped})].filter(Boolean).join(" · "),w.hidden=!o,w.textContent=c(L?"stopReplay":"startReplay"),ee.hidden=!L||!o,I.config&&ae(I.config),I.storage&&T(I.storage)}catch(I){if(y!==De||t.aborted)return;R.hidden=!0,m.className="muted",m.textContent=Xe(I),_.textContent="",w.hidden=ee.hidden=!0}finally{y===De&&(Be=!1)}}async function b(y,I){if(!Ge){Ge=le.inert=!0,++De;try{let L=await k.request(e+"/"+y,{method:"POST",signal:t,body:I});I&&(g.value=""),(y==="replay/stop"||y==="replay/recover")&&X(Fe),Q(L.message||c("roundQueued")),(y==="replay/start"||y==="replay/stop")&&await new Promise(K=>setTimeout(K,250))}catch(L){t.aborted||Q(Xe(L),!0)}finally{t.aborted||await tt(),Ge=le.inert=!1}}}let w=q("startReplay",()=>b(ee.hidden?"replay/start":"replay/stop")),W=q("recoverPartial",()=>b("replay/recover"));W.hidden=!0;let ie=q("addBookmark",()=>{if(g.value.trim())return b("replay/bookmark",{label:g.value.trim()});g.focus()});g.onkeydown=y=>{y.key==="Enter"&&!y.isComposing&&ie.click()};let ee=C(g,ie);ee.classList.add("bookmark"),w.hidden=ee.hidden=!0,Oe.hidden=!l,xe.hidden=!s;let le=F(C(S(c("standby")),u,f,d&&q("warmNext",()=>b("prewarm-next-round"),"primary")),C(S(c("liveReplay")),m,_,w,l&&W,ee)),de=F(J("roundControls",le,D,Oe,C(p("h4","",c("archives")),q("refresh",Fe,"text-btn")),R,P),xe,Nt(e,t));function ye(y){let I=y?.raw_status,L=typeof I?.warm_standby=="object"&&I.warm_standby?I.warm_standby:void 0,K=I?.warm_standby_bytes??L?.bytes;et=y?.tick;let se=Ur(I);u.textContent=te(se)+(K?" · "+me(K):""),u.className="badge "+(se==="warming"||se==="waitingVote"?"amber":/ready/i.test(se)?"ok":"");let he={shuttle_escape:te("standbyReasonShuttle"),shuttle_map_voted:te("standbyReasonVoted"),round_end_countdown:te("standbyReasonCountdown"),map_changed:te("standbyReasonChanged"),manual:te("standbyReasonManual")},ve=[L?.map_name?`🗺 ${L.map_name}`:"",L?.reason?he[L.reason]??L.reason:L?.mode==="round-end"&&se==="idle"?te("standbyRoundEndHint"):"",L?.build_ms&&/ready/i.test(se)?`${(L.build_ms/1e3).toFixed(1)}s`:"",L?.swaps_total?`×${L.swaps_total}`:"",L?.last_error?`⚠ ${L.last_error}`:""].filter(Boolean);f.textContent=ve.join(" · "),!Ge&&!Be&&X(tt),Date.now()-bt>3e4&&X(Fe),Date.now()-Re>5e3&&X(ke)}return{card:de,update:ye}}document.head.append(p("style","",rr));nt.tools={access:wr,atelier:zr,developer:Gr,liveOps:$r,roundControls:Kr,demoTransport:vr};})();
