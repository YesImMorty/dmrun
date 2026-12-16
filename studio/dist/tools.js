"use strict";(()=>{var nt=document.currentScript,{action:G,api:w,area:Yt,badge:F,blankState:Kt,btn:q,buildApiUrl:Jt,buildAtelierImageUrl:Qt,copy:We,demoImage:Zt,el:p,field:J,form:gt,grid:pe,HttpError:ke,imports:Xt,input:re,modal:ot,mono:E,muted:C,numeric:me,panel:$,poll:at,row:S,run:X,scoped:bt,segment:er,select:ae,stack:W,t:d,toast:K,toggle:ye,withBridgeToken:tr}=nt.services;function he(e,t={}){return t.signal?.aborted?Promise.resolve(!1):new Promise(r=>{let o=!1,a=f=>{o||(o=!0,r(f))},n=p("button","",t.cancelLabel||d("cancel"));n.type="button",n.dataset.confirmCancel="true";let l=p("button",t.danger?"danger":"primary",t.confirmLabel||d("confirm"));l.type="button",l.dataset.confirmOk="true";let i=p("p","confirm-modal-msg",e),c=p("div","row confirm-modal-actions",n,l),s=ot(t.title||"confirm",i,c);s.classList.add("confirm-modal"),s.dataset.confirmModal="true";let u=()=>{a(!1),s.open&&s.close()};t.signal?.addEventListener("abort",u,{once:!0}),n.onclick=()=>{a(!1),s.close()},l.onclick=()=>{a(!0),s.close()},s.addEventListener("cancel",()=>a(!1),{once:!0}),s.addEventListener("close",()=>{t.signal?.removeEventListener("abort",u),a(!1)},{once:!0}),(t.danger?n:l).focus()})}var rr=`.pixel-board,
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
world.log << "[T.x],[T.y],[T.z]"`},Ot=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];var or=`brand|DMRun Studio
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
role_viewer|只读|Viewer`;var ar=["zh-Hans","zh-Hant","en","ja","ko","ru","es"];var Ae=Object.fromEntries(ar.map(e=>[e,Object.create(null)]));Ae.zh=Ae["zh-Hans"];for(let e of or.split(`
`)){let[t,r,o,a,...n]=e.split("|");Ae.zh[t]=r,Ae.en[t]=o||r,Ae["zh-Hant"][t]=a||r,ar.slice(3).forEach((l,i)=>Ae[l][t]=n[i]||Ae.en[t])}var Zr="zh-Hans";function De(e,t={}){return(Ae[Zr][e]??Ae.en[e]??e).replace(/\{(\w+)\}/g,(r,o)=>String(t[o]??r))}var Me=new Map,ir="icons/objects/maintenance_drone.dmi",sr="greyscale/configs/maintenance_drone.json",Xr="_maps/station/orbital.dmm";function lr(e,t=1,r=1){return{name:e,dirs:t,frames:r,delays:Array(r).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function Et(e,t){let r=document.createElement("canvas");return r.width=e,r.height=t,r}function ur(e,t,r,o,a,n){let l=r+(a%3===1?1:0),i=(c,s,u,f,m)=>{e.fillStyle=m,e.fillRect(t+c,l+s,u,f)};i(6,9,20,14,"#192735"),i(4,12,24,8,n[0]),i(8,7,16,16,n[0]),i(7,10,18,8,n[1]),i(9,11,14,5,"#153144"),i(10+o%3,12,4,2,n[2]),i(19,12,2,2,n[2]),i(5,21,6,4,"#52657b"),i(21,21,6,4,"#52657b"),i(7,25,2,1+a%3,n[2]),i(23,25,2,1+a%3,n[2]),i(13,18,6,2,"#334155"),i(18,4,2,4,"#8795a4"),i(17,3,3,2,n[2])}function cr(e,t,r,o,a=!1){let n=Et(t*o.dirs,r*o.frames),l=n.getContext("2d");if(a)for(let c=0;c<o.frames;c++)for(let s=0;s<o.dirs;s++)ur(l,s*t,c*r,s,c,["#c17825","#efd395","#5eead4"]);let i={path:e,width:t,height:r,cols:o.dirs,rows:o.frames,sheet_width:n.width,sheet_height:n.height,states:[o],png_base64:n.toDataURL().split(",")[1]};return Me.set(e,i),i}var Ct=[["space","#131e30"],["hallway","#527385"],["engineering","#ce9340"],["medical","#66afa7"],["bridge","#7589ab"]],$e=64,ze=40;function pr(e,t,r){return e<4||e>60||t<5||t>35?0:t>=18&&t<=21||e>=30&&e<=33?1:t<8||t>32||e%14<2?0:2+(Math.floor(e/14)+Math.floor(t/20)+r)%3}function dr(e,t,r){let o=pr(e,t,r),a=[{path:"/area/"+Ct[o][0],kind:"area",vars:[]},{path:o?"/turf/open/floor/plating":"/turf/open/space",kind:"turf",vars:[]}];return o&&e%7===0&&t%5===0&&a.push({path:"/obj/machinery/light",kind:"obj",vars:[{key:"dir",value:"2"}]}),o&&e%19===0&&t%11===0&&a.push({path:"/mob/living/silicon/robot",kind:"mob",vars:[]}),{x:e,y:t,z:r,key:"a"+o,prefabs:a}}function mr(e,t,r){!Me.size&&e.startsWith("dmi/")&&cr(ir,32,32,lr("hover",4,4),!0);let o=String(t.path??r.path??""),a=Number(t.z??1),n=String(t.q??"").toLowerCase(),l=i=>i.filter(c=>c.toLowerCase().includes(n)).map(c=>({path:c,name:c.split("/").pop(),size:Me.get(c)?.png_base64.length??2048}));switch(e){case"dmi/tree":return{files:l([...Me.keys()]),total:Me.size};case"dmi/meta":return structuredClone(Me.get(o));case"dmi/create":if(Me.has(o))throw Error(De("duplicate"));return cr(o,Number(r.width),Number(r.height),lr(String(r.initial_state),Number(r.dirs),Number(r.frames)));case"dmi/save":{let i=Me.get(o),c=structuredClone(r.states),s=c.reduce((g,M)=>g+M.frames*M.dirs,0),u=atob(String(r.png_base64).slice(0,32)),f=g=>[0,1,2,3].reduce((M,R)=>M*256+u.charCodeAt(g+R),0),m=f(16),v=f(20);return Me.set(o,{...i,states:c,cols:m/i.width,rows:v/i.height,sheet_width:m,sheet_height:v,png_base64:String(r.png_base64)}),{path:o,state_count:c.length,slots:s}}case"gags/list":return{configs:l([sr]),total:1};case"gags/config":return{path:sr,name:"maintenance_drone",states:["hover","alert"],color_slots:3,color_ids:[1,2,3],inferred_icon_path:ir,raw_config:{}};case"gags/render":{let i=Et(32,32),c=r.colors;return ur(i.getContext("2d"),0,0,Number(r.dir),r.icon_state==="alert"?1:0,c),{width:32,height:32,png_base64:i.toDataURL().split(",")[1],layers:c.map((s,u)=>({layer_type:"icon_state",icon_state:["body","shell","visor"][u],applied_color:s,blend_mode:"multiply",found:!0}))}}case"dmm/list":return{files:l([Xr]),total:1};case"dmm/summary":{let i=Et($e,ze),c=i.getContext("2d"),s=Ct.map(()=>0),u=0,f=0;for(let m=1;m<=ze;m++)for(let v=1;v<=$e;v++){let g=pr(v,m,a);s[g]++,c.fillStyle=Ct[g][1],c.fillRect(v-1,ze-m,1,1),g&&v%7===0&&m%5===0&&u++,g&&v%19===0&&m%11===0&&f++}return{width:$e,height:ze,z_levels:[1,2],z_level:a,areas:$e*ze,unique_areas:5,total_keys:5,turfs:$e*ze,objs:u,mobs:f,minimap_width:$e,minimap_height:ze,scale:1,minimap_png_base64:i.toDataURL().split(",")[1],legend:Ct.map(([m,v],g)=>({id:m,label:"/area/"+m,color:v,count:s[g]}))}}case"dmm/tile":return dr(Number(t.x),Number(t.y),a);case"dmm/search":{let i=[];for(let c of[1,2])for(let s=1;s<=ze;s++)for(let u=1;u<=$e;u++){let f=dr(u,s,c);for(let m of f.prefabs)m.path.includes(n)&&i.push({x:u,y:s,z:c,path:m.path,kind:m.kind,key:f.key})}return{matches:i.slice(0,200),total_matches:i.length,truncated:i.length>200}}default:throw Error(De("missing"))}}function br(e,t){return{id:e,name:t,repo_url:nr.nova.repo,branch:"master",dme_path:"tgstation.dme",worktree_dir:null,auto_pull_interval_mins:15,auto_deploy_mode:"round_end",webhook_secret:"preview-hook-"+e,http_port:8390,bind_addr:"127.0.0.1",byond_native_port:8392,byond_topic_port:8392,lenient:!0,fast_init:!0,no_cache:!1,hot_reload:!0,hot_reload_watch:!0,defines:["CBT"],auth_mode:"legacy",server_name:t,server_desc:"",server_region:"APAC",server_tags:["SS13"],public_url:"",hub_url:"",hub_public_key:"",admin_token:"",auto_restart:!0,extra_args:[],extra_env:{},test_merges:[],resolved_worktree_dir:"worktrees/"+e,webhook_path:"/api/v1/instances/"+e+"/webhook",runtime:{state:"stopped",git_commit:"8b27a4f",previous_commit:"a65d7bc",git_dirty:!1,pending_deploy:!1,crash_count:0}}}var ve=br("nova-sector","NovaSector");ve.runtime.state="running";ve.runtime.started_at_ms=Date.now()-724e4;ve.runtime.last_pull_at_ms=Date.now()-26e4;ve.runtime.deployment={phase:"active",last_success_ms:ve.runtime.started_at_ms,active_sha256:"abc4a1bdef",previous_sha256:"9c616ff240",rollback_count:0};ve.test_merges.push({pr_number:516,title:"Engineering shuttle lighting",enabled:!0,commit_sha:"2dc8a91",last_status:"merged",last_message:"Fast-forward"});var st=[ve],lt=new Map,Lt=new Set,yt={round_id:"42",map_name:"MetaStation",duration_ms:382e4,size_bytes:34078720,markers_count:3,kind:"visual",status:"final",path:"data/replays/42.dmrec"},yr={kind:"visual",status:"partial",round_id:"43",map_name:"Delta",size_bytes:131072,path:"data/replays/.pending/43.dmrec.partial"},Nt={...yr,status:"recovered",path:"data/replays/.recovered/43.recovered.dmrec",name:"43.recovered.dmrec",duration_ms:25e3},Rt=!1,fr=new Map([[ve.id,[{id:"1",captured_unix_ms:Date.now()-45e3,tick:139800,spike_ms:99,budget_ms:50,trigger_reason:"lag_spike",client_count:26}]]]),It=1;function en(e){let t=Math.floor((Date.now()-(e.runtime.started_at_ms??Date.now()))/1e3),r=e.runtime.state==="running";e.runtime.telemetry={raw_status:{next_round_standby:Lt.has(e.id)},online:r,ready:r,phase:r?"playing":"offline",players:r?26+Math.round(3*Math.sin(t/33)):0,tick:r?t*20:0,tick_lag_ms:r?+(12.5+2*Math.sin(t/8)).toFixed(2):0,uptime_secs:r?t:0,boot:1,world_name:e.name,sampled_at_ms:Date.now(),save_warnings:0,runtime_errors:0,round:r?{first_view_ms:870,fast_init:{ticks:42,overruns:1,max_ms:56,input_wait_ms:0},first:{ticks:1200,overruns:6,max_ms:62,input_wait_ms:26},second:{ticks:1200,overruns:0,max_ms:20,input_wait_ms:7},steady:{ticks:122500,overruns:0,max_ms:13.4,input_wait_ms:6.5}}:void 0}}var hr=new Map,tn=[`{
  "defines": ["CBT"],
  "hot_reload": true
}
`,`SERVERNAME NovaSector
ALLOW_WEBCLIENT
`,`VOTE_DELAY 60
`,`preview_admin = Host
`,`Welcome aboard NovaSector.
`];function rn(e,t){return t?Object.entries(JSON.parse(e)).map(([r,o],a)=>({line:a+1,key:r,value:typeof o=="string"?o:JSON.stringify(o),kind:typeof o,comment:""})):e.trimEnd().split(`
`).map((r,o)=>{let[a,...n]=r.split(/\s+/);return{line:o+1,key:a,value:n.join(" "),kind:a?a.startsWith("#")?"comment":"string":"blank",comment:r.slice(1)}})}var gr={enabled:!0,watch:!0,watch_client:!0,interval_ms:500,configured_interval_ms:500,watched_files:148,rsc_rev:12,skin_rev:3,client_rev:7,reload_count:6,failed_reload_count:0,last_reload_ms:18,last_changed_files:["code/modules/shuttle/engine.dm"],recompiled_procs:["/obj/machinery/shuttle/engine/process"],total_procs_reloaded:14,total_assets_reloaded:3,errors:[]},ct=new Map,nn={ticks:{count:120,mean_ms:12.8},phases_ms:{vm:71,gc:8,view:16,input:4,hot_reload:1},top_procs:[{name:"/datum/controller/master/Loop",calls:120,self_ms:520,total_ms:780,share_pct:54},{name:"/datum/controller/subsystem/atmos/fire",calls:60,self_ms:310,total_ms:385,share_pct:32}],top_natives:[{name:"view",calls:2160,total_ms:48,share_pct:62},{name:"get_dist",calls:5490,total_ms:16,share_pct:21}]},vr=(e,{method:t="GET",query:r={},body:o={}})=>{let a=o;if(e.startsWith("atelier/"))return mr(e.slice(8),r,a);if(e==="instances"){if(t==="POST"){let s=Object.assign(br("preview-"+ ++It,String(a.name)),a);return st.push(s),s}return st.forEach(en),structuredClone(st)}if(e.startsWith("dev/")){if(e==="dev/replays")return[yt,Rt?Nt:yr,{kind:"deterministic",status:"final",path:"audit.dmreplay",size_bytes:2048}];if(e==="dev/replays/verify")return{passed:!0,elapsed_ms:47,exit_code:0,stderr:"[demo] 40 checkpoints"};let s=String(r.instance??a.instance_id??ve.id);ct.has(s)||ct.set(s,{hot:structuredClone(gr),active:!1});let u=ct.get(s);if(e.endsWith("toolchain"))return Object.fromEntries(["dmrun-lsp","dmrun-dap","dmrun-pack","./dm","BYOND 516"].map(f=>[f,{available:!0}]));if(e.endsWith("hot-reload"))return t==="POST"&&(u.hot.reload_count++,u.hot.total_procs_reloaded++,u.hot.rsc_rev++),u.hot;if(e.endsWith("/start")&&(u.active=!0),e.endsWith("/stop")&&(u.active=!1),r.format==="chrome")return{traceEvents:[{ph:"X",name:"world.tick",pid:1,tid:1,ts:0,dur:12800}]};if(e.includes("/profile/"))return{...nn,active:u.active};if(e==="dev/repro"){let f=Object.values(it).indexOf(String(a.code).trim()),m=["42","Engineering","1,1,1"][f];return{ok:f>=0,matched:f>=0,byond_available:!0,dmrun_stdout:m??"",byond_stdout:m??"",dmrun_ms:7,byond_ms:42,error:f<0?De("sampleOnly"):void 0}}}let[,n,...l]=e.split("/"),i=l.join("/"),c=st.find(s=>s.id===decodeURIComponent(n));if(!c)throw Error(De("missing"));if(l[0]==="incidents"){let s=fr.get(n)??[];if(!l[1])return s.slice();if(l[1]==="capture"&&t==="POST")return s.unshift({id:String(++It),captured_unix_ms:Date.now(),tick:c.runtime.telemetry?.tick??0,spike_ms:99,budget_ms:50,trigger_reason:"manual",client_count:26}),fr.set(n,s),{ok:!0};let u=s.find(f=>f.id===l[1]);if(!u)throw Error(De("missing"));return{manifest:u,ticks:[{tick:u.tick-1,vm_ms:22,gc_ms:1,view_ms:9,input_ms:0},{tick:u.tick,vm_ms:71,gc_ms:8,view_ms:16,input_ms:4}],heap_summary:{total_objs:24910,live_lists:1506,gc_pending:47,gc_collecting:9,top_types:[["/turf/open/floor",10481],["/obj/item",3245]]},stacks_folded:`tick;vm;/mob/Life 52000
tick;vm;/datum/controller/subsystem/atmos/fire 19000`}}if(i==="replay/recover"&&t==="POST"){let s=!Rt&&c===ve;return s&&(Rt=!0),{recovered:s?[{name:Nt.name,incomplete:!0,discarded_tail_bytes:38}]:[],skipped:0,errors:[]}}if(i==="replays")return[yt];if(/^replay\/(archives|config|delete)$/.test(i)){let s=c._rc??={enabled:!0,record_hz:5,keyframe_secs:15,max_disk_mib:4096,max_rounds:50,publish_after_round_end:!0,include_chat:!0,include_statpanel:!0};i==="replay/config"&&t==="POST"&&Object.assign(s,a);let u={archive_count:1,archive_bytes:yt.size_bytes,pending_count:0,pending_bytes:0,total_bytes:yt.size_bytes,max_disk_mib:s.max_disk_mib,max_rounds:s.max_rounds,disk_available_bytes:336e9};return i==="replay/archives"?{items:[{...yt,published:s.publish_after_round_end}],storage:u,config:s}:i==="replay/delete"?{deleted:!0,id:a.id,storage:u}:{recording:lt.has(n),ticks:0,bytes:0,config:s,storage:u}}if(i.startsWith("hot-reload/")){let s=ct.get(n)??(ct.set(n,{hot:structuredClone(gr),active:!1}),ct.get(n));return i==="hot-reload/config"&&t==="POST"?Object.assign(s.hot,a):i==="hot-reload/trigger"?s.hot.reload_count++:i==="hot-reload/reload-client"&&s.hot.client_rev++,{...s.hot,enabled:c.hot_reload}}if(i==="prewarm-next-round"&&Lt.add(n),i==="replay/start"&&lt.set(n,Date.now()),i==="replay/stop"&&lt.delete(n),i==="replay/status"){let s=Math.floor((Date.now()-(lt.get(n)??Date.now()))/50);return{recording:lt.has(n),ticks:s,bytes:s*128,recovered:Rt&&c===ve?[Nt]:[]}}if(!i)return t==="DELETE"?st.splice(st.indexOf(c),1):t==="PUT"&&Object.assign(c,a),c;if(["start","restart","stop"].includes(i)){Lt.delete(n),lt.delete(n);let s=c.runtime.deployment;i==="start"&&s?.phase==="prepared_offline"&&(c.runtime.previous_commit=c.runtime.git_commit,c.runtime.git_commit=s.candidate_commit,c.runtime.deployment={...s,phase:"active",candidate_commit:void 0,last_success_ms:Date.now()}),c.runtime.state=i==="stop"?"stopped":"running",c.runtime.started_at_ms=Date.now(),c.runtime.pending_deploy=!1}else if(i==="deploy"&&c.runtime.state==="stopped"&&a.mode==="manual")c.runtime.deployment={rollback_count:0,...c.runtime.deployment,phase:"prepared_offline",blocked:void 0,candidate_commit:"f41d313"};else if(i==="deploy-round-end"||i==="cancel-deploy"){let s=i==="deploy-round-end";c.runtime.pending_deploy=s,c.runtime.deployment={rollback_count:0,...c.runtime.deployment,phase:s?"waiting":"cancelled",blocked:s?"players":void 0,candidate_commit:s?"f41d313":void 0}}else if(i==="git/sync"||i==="git/rollback"){let s=c.runtime,u=s.git_commit;return s.git_commit=i.endsWith("sync")?(++It*745693).toString(16).padStart(7,"0"):s.previous_commit,s.previous_commit=u,s.last_pull_at_ms=Date.now(),c.test_merges.filter(f=>f.enabled).forEach(f=>{f.last_status="merged",f.commit_sha=s.git_commit}),{commit:s.git_commit,previous_commit:u,branch:c.branch,changed_files:["code/world.dm"],message:De("done"),has_conflicts:!1}}else if(i.startsWith("test-merges")){let s=Number(l[1]??a.pr_number),u=c.test_merges.find(f=>f.pr_number===s);if(t==="DELETE"&&u)c.test_merges.splice(c.test_merges.indexOf(u),1);else if(t==="PATCH"&&u)Object.assign(u,a);else{if(u)throw Error(De("duplicate"));c.test_merges.push({pr_number:s,title:String(a.title??""),enabled:!0,last_status:"pending",last_message:""})}}else{if(i==="configs")return Ot.map(s=>({path:s,exists:!0}));if(i==="configs/file"){let s=String(r.path??a.path),u=n+"/"+s,f=s.endsWith(".json"),m=String(a.raw??hr.get(u)??tn[Ot.indexOf(s)]??""),v={path:s,raw:m,entries:rn(m,f),format:f?"json":"ss13_txt",size_bytes:new TextEncoder().encode(m).length,modified_ms:Date.now()};return t==="PUT"?(hr.set(u,m),{...v,backup_path:"backups/"+u+".bak"}):v}else if(i==="logs")return[{ts:Date.now(),stream:"stdout",line:"[world] NovaSector station initialized"},{ts:Date.now(),stream:"runtime.log",line:"[INFO] Round controller ready"}]}return c};var on={title:["权限、多令牌与审计日志","Access Tokens & Audit Log"],identity:["当前登录身份","Current Session Identity"],roleOwner:["服主 (Owner)","Owner"],roleOperator:["运维 / 副服主 (Operator)","Operator"],roleModerator:["管理 / 巡查 (Moderator)","Moderator"],roleDeveloper:["开发 / 美工 (Developer)","Developer"],roleViewer:["只读观察 (Viewer)","Viewer"],descOwner:["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。","Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],descOperator:["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。","Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],descModerator:["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。","Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],descDeveloper:["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。","Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],descViewer:["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。","Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],issueTitle:["签发新访问令牌","Issue New Access Token"],label:["令牌名称 / 成员备注","Token label / member"],labelPh:["例如：副服主-小明 / 巡查组-回放","e.g. Co-Host Alice / Mod Team"],role:["角色权限","Role"],expiry:["有效期","Expiration"],expNever:["永不过期","Never expires"],exp24h:["24 小时","24 hours"],exp7d:["7 天","7 days"],exp30d:["30 天","30 days"],exp90d:["90 天","90 days"],scope:["实例访问范围（不勾选 = 全部实例）","Instance scope (unchecked = all instances)"],allInstances:["全部实例","All instances"],issueBtn:["生成令牌","Generate Token"],secretTitle:["新令牌已生成（仅展示这一次，请立即复制保存）","Token Created (Shown Once — Copy Now)"],tokenSecret:["访问令牌 (Token)","Access Token"],directLogin:["网页一键直登链接","One-Click Web Login URL"],clientHint:["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。","Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],dismiss:["我已保存","Done"],tokensTitle:["已签发令牌列表","Issued Access Tokens"],emptyTokens:["尚未签发子令牌。当前仅使用主服主令牌（root）。","No scoped tokens issued yet. Only the master root token is active."],statusActive:["有效","Active"],statusRevoked:["已吊销","Revoked"],statusExpired:["已过期","Expired"],rotate:["轮换密钥","Rotate"],revoke:["吊销","Revoke"],restore:["恢复启用","Re-enable"],remove:["删除","Delete"],confirmRevoke:["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。","Revoke token '{label}' immediately? Existing sessions using it will be blocked."],confirmRotate:["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。","Rotate secret for '{label}'? The previous token will stop working immediately."],confirmDelete:["确定永久删除令牌记录「{label}」吗？","Permanently delete token record '{label}'?"],usageInfo:["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}","{n} uses · last IP: {ip} · last used: {at}"],neverUsed:["尚未使用","Never used"],expiresAt:["到期: {at}","Expires: {at}"],auditTitle:["操作审计日志","Audit Log"],auditEmpty:["暂无符合条件的审计记录。","No matching audit entries."],filterRole:["按角色筛选","Role"],filterInst:["按实例筛选","Instance"],filterQuery:["搜索操作 / 人员 / 路径","Search action / actor / path"],allRoles:["全部角色","All roles"],noAccess:["当前角色无权查看令牌或审计日志。","Your role does not have access to tokens or audit logs."],demoNote:["演示模式下权限管理为本地模拟预览。","Access control is read-only in demo mode."],copied:["已复制到剪贴板","Copied to clipboard"]};function j(e,t){let r=on[e];if(!r)return d(e,t);let a=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?a.replace(/\{(\w+)\}/g,(n,l)=>String(t[l]??n)):a}var _r=["owner","operator","moderator","developer","viewer"];function dt(e){switch(e){case"owner":return j("roleOwner");case"operator":return j("roleOperator");case"moderator":return j("roleModerator");case"developer":return j("roleDeveloper");case"viewer":return j("roleViewer");default:return e||"—"}}function jt(e){let t="desc"+e.slice(0,1).toUpperCase()+e.slice(1);return j(t)}function Tt(e){return e==="owner"||e==="operator"?"ok":e==="moderator"||e==="developer"?"amber":""}function Bt(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function wr(e){let t=e.can("manage_access"),r=e.can("view_audit"),o=W();e.root.append(o);let a=e.info.principal;if(a){let m=a.allowed_instances?.length?a.allowed_instances.join(", "):j("allInstances");o.append($("",S(p("h2","",j("identity")),F(dt(a.role),Tt(a.role)),E(a.label+" ("+a.token_id+")")),C(jt(a.role)),S(C(j("scope").split("（")[0]+":"),E(m))))}if(!t&&!r){o.append($("",C(j("noAccess"))));return}if(w.demo){o.append($("",C(j("demoNote"))));return}let n=p("div","access-reveal-wrap");n.hidden=!0,o.append(n);function l(m,v){let M=`${location.origin+location.pathname}?token=${encodeURIComponent(m)}`,R=re(m);R.readOnly=!0;let h=re(M);h.readOnly=!0,n.hidden=!1,n.replaceChildren(p("section","panel access-secret-card",S(p("strong","",j("secretTitle")),F(dt(v.role),Tt(v.role)),E(v.label)),J(j("tokenSecret"),S(R,G(d("copy"),()=>{We(m),K(j("copied"))},"primary"))),J(j("directLogin"),S(h,G(d("copy"),()=>{We(M),K(j("copied"))}))),C(j("clientHint")),S(G(j("dismiss"),()=>{n.hidden=!0,n.replaceChildren()})))),n.scrollIntoView({behavior:"smooth",block:"nearest"})}if(t){let m=re();m.placeholder=j("labelPh"),m.maxLength=80;let v=ae(_r.map(T=>[T,dt(T)]),"operator"),g=C(jt(v.value));v.onchange=()=>{g.textContent=jt(v.value)};let M=ae([["0",j("expNever")],["24",j("exp24h")],["168",j("exp7d")],["720",j("exp30d")],["2160",j("exp90d")]],"720"),R=new Set,h=S();for(let T of e.instances){let I=re("","checkbox");I.onchange=()=>{I.checked?R.add(T.id):R.delete(T.id)},h.append(p("label","check",I,`${T.name} (${T.id})`))}e.instances.length||h.append(C(j("allInstances")));let B=W(),A=G(j("issueBtn"),async()=>{let T=m.value.trim();if(!T){m.focus();return}let I=Number(M.value)||0,_=await w.request("access/tokens",{method:"POST",body:{label:T,role:v.value,allowed_instances:[...R],expires_in_hours:I>0?I:null},signal:e.signal});m.value="",l(_.token,_.record),K(d("done")),await O(),r&&await f()},"primary");o.append($("",p("h2","",j("issueTitle")),pe(p("label","field",p("span","",j("label")),m),p("label","field",p("span","",j("role")),v),p("label","field",p("span","",j("expiry")),M)),g,p("div","field",p("span","",j("scope")),h),S(A)),$("",S(p("h2","",j("tokensTitle")),q("refresh",O)),B));async function O(){let T=await w.request("access/tokens",{signal:e.signal});if(e.signal.aborted)return;let I=T.tokens??[];if(!I.length){B.replaceChildren(C(j("emptyTokens")));return}B.replaceChildren(...I.map(_=>{let Z=_.status==="active"?"statusActive":_.status==="revoked"?"statusRevoked":"statusExpired",N=_.status==="active"?"ok":_.status==="revoked"?"bad":"amber",ne=_.allowed_instances.length?_.allowed_instances.join(", "):j("allInstances"),H=_.use_count>0?j("usageInfo",{n:_.use_count,ip:_.last_used_ip||"—",at:Bt(_.last_used_at_ms)}):j("neverUsed"),P=_.expires_at_ms?j("expiresAt",{at:Bt(_.expires_at_ms)}):j("expNever"),x=G(j("rotate"),async()=>{if(!await he(j("confirmRotate",{label:_.label}),{signal:e.signal}))return;let oe=await w.request("access/tokens/"+encodeURIComponent(_.id)+"/rotate",{method:"POST",signal:e.signal});l(oe.token,oe.record),K(d("done")),await O(),r&&await f()}),D=_.revoked?G(j("restore"),async()=>{await w.request("access/tokens/"+encodeURIComponent(_.id),{method:"PATCH",body:{revoked:!1},signal:e.signal}),K(d("done")),await O(),r&&await f()}):G(j("revoke"),async()=>{await he(j("confirmRevoke",{label:_.label}),{danger:!0,signal:e.signal})&&(await w.request("access/tokens/"+encodeURIComponent(_.id)+"/revoke",{method:"POST",signal:e.signal}),K(d("done")),await O(),r&&await f())},"danger"),Y=G(j("remove"),async()=>{await he(j("confirmDelete",{label:_.label}),{danger:!0,signal:e.signal})&&(await w.request("access/tokens/"+encodeURIComponent(_.id),{method:"DELETE",signal:e.signal}),K(d("done")),await O(),r&&await f())},"text-btn");return p("div","record access-token-row",S(p("strong","",_.label),F(dt(_.role),Tt(_.role)),F(j(Z),N),E(_.token_prefix),E(ne)),C(`${H} · ${P}`),S(x,D,Y))}))}X(O)}let i=W(),c=ae([["",j("allRoles")],..._r.map(m=>[m,dt(m)])],""),s=ae([["",j("allInstances")],...e.instances.map(m=>[m.id,m.name])],""),u=re("","search");u.placeholder=j("filterQuery");async function f(){if(!r)return;let m=await w.request("access/audit",{query:{limit:150,role:c.value||void 0,instance:s.value||void 0,action:u.value.trim()||void 0},signal:e.signal});if(e.signal.aborted)return;let v=m.entries??[];if(!v.length){i.replaceChildren(C(j("auditEmpty")));return}i.replaceChildren(...v.map(g=>{let M=g.status>=500?"bad":g.status===403?"amber":g.status>=400?"bad":"ok";return p("div","audit-row",S(E(Bt(g.ts_ms)),F(String(g.status),M),F(dt(g.role),Tt(g.role)),p("strong","",g.actor_label),E(g.ip),E(`${g.method} ${g.action}`),g.instance_id&&F(g.instance_id)),C(g.path+(g.detail?` — ${g.detail}`:"")))}))}r&&(c.onchange=()=>X(f),s.onchange=()=>X(f),u.onkeydown=m=>{m.key==="Enter"&&X(f)},o.append($("",S(p("h2","",j("auditTitle")),q("refresh",f)),pe(p("label","field",p("span","",j("filterRole")),c),p("label","field",p("span","",j("filterInst")),s),p("label","field",p("span","",j("filterQuery")),u)),i)),X(f))}function ut(e){let t=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(t)&&!/^[a-z]:/i.test(t))return t;let r=t.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(r.startsWith("//")?"/":"")+r.replace(/\/{2,}/g,"/")}var an=[2],sn=[2,1,4,8],ln=[2,1,4,8,6,10,5,9];function At(e){return e===8?ln:e===4?sn:an}function kr(e,t,r,o){return e+o*t+r}function zt(e,t,r,o){return{x:e%t*r,y:Math.floor(e/t)*o,width:r,height:o}}function xr(e,t,r){let o=Array.from({length:e},(a,n)=>n);return r&&o.push(...o.slice(1,-1).reverse()),o.map(a=>({frame:a,ms:(t[a]>0?t[a]:1)*100}))}function qt(e,t,r,o,a,n){if(o<0||o>=t||a<0||a>=r)return 0;let l=a*t+o,i=e.slice(l*4,l*4+4);if(i.every((f,m)=>f===n[m]))return 0;let c=[l];e.set(n,l*4);let s=0;function u(f){i.every((m,v)=>m===e[f*4+v])&&(e.set(n,f*4),c.push(f))}for(;c.length;){let f=c.pop();s++,f%t&&u(f-1),f%t<t-1&&u(f+1),f>=t&&u(f-t),f<t*(r-1)&&u(f+t)}return s}function Sr(e,t,r,o){let a=[],n=Math.abs(r-e),l=-Math.abs(o-t),i=Math.sign(r-e),c=Math.sign(o-t),s=n+l;for(;;){if(a.push([e,t]),e===r&&t===o)return a;let u=s*2;u>=l&&(s+=l,e+=i),u<=n&&(s+=n,t+=c)}}var Pt=class{past=[];future=[];get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(t){this.past.push(t),this.past.length>30&&this.past.shift(),this.future=[]}undo(t){if(this.past.length)return this.future.push(t),this.past.pop()}redo(t){if(this.future.length)return this.past.push(t),this.future.pop()}};function Cr(e,t,r,o){let a=(n,l)=>Math.max(0,Math.min(l-1,Math.floor(n*l)));return{x:1+a(e,r),y:o-a(t,o)}}function Rr(e,t,r,o){return{left:100*(e-.5)/r,top:100*(o-t+.5)/o}}function Tr(e,t){let r=e?e.split(`
`):[],o=t?t.split(`
`):[],a=[],n=0,l=0,i=r.length,c=o.length;for(;n<i&&l<c&&r[n]===o[l];)a.push({kind:"same",text:r[n++]}),l++;for(;i>n&&c>l&&r[i-1]===o[c-1];)i--,c--;let s=i-n,u=c-l,f=u+1,m=n,v=l,g=s*u<=1e6?new Uint32Array((s+1)*f):null;if(g)for(let M=s-1;M>=0;M--)for(let R=u-1;R>=0;R--){let h=M*f+R;g[h]=r[m+M]===o[v+R]?1+g[h+f+1]:Math.max(g[h+1],g[h+f])}for(;n<i||l<c;){let M=(n-m)*f+l-v;n<i&&l<c&&r[n]===o[l]?(a.push({kind:"same",text:r[n++]}),l++):n<i&&(l===c||!g||g[M+f]>=g[M+1])?a.push({kind:"remove",text:r[n++]}):a.push({kind:"add",text:o[l++]})}for(;n<r.length;n++)a.push({kind:"same",text:r[n]});return a}function Ht(e,t,r){let{x:o,y:a,width:n,height:l}=zt(r,e.cols,e.width,e.height),i=new Uint8ClampedArray(n*l*4);for(let c=0;c<l;c++){let s=((a+c)*t.width+o)*4;i.set(t.data.subarray(s,s+n*4),c*n*4)}return{data:i,width:n,height:l}}function Dt(e,t,r,o){let{x:a,y:n,width:l,height:i}=zt(r,e.cols,e.width,e.height);for(let c=0;c<i;c++)t.data.set(o.data.subarray(c*l*4,(c+1)*l*4),((n+c)*t.width+a)*4)}function Pr(e,t,r,o){let a=0,n=r.map(u=>{let f=a;return a+=u.dirs*u.frames,{...u,first_slot:f}}),l=Math.min(Math.max(1,e.cols),a),i=Math.ceil(a/l),c={...e,states:n,cols:l,rows:i,sheet_width:l*e.width,sheet_height:i*e.height},s={width:c.sheet_width,height:c.sheet_height,data:new Uint8ClampedArray(c.sheet_width*c.sheet_height*4)};return c.states.forEach((u,f)=>{let m=e.states[f];if(m)for(let v=0;v<u.frames;v++)for(let g=0;g<Math.min(m.dirs,u.dirs);g++){let M=v+ +(o?.state===f&&v>=o.frame);M<m.frames&&Dt(c,s,u.first_slot+v*u.dirs+g,Ht(e,t,m.first_slot+M*m.dirs+g))}}),{sheet:c,pixels:s}}function pt(e,t){let r=p("canvas");return r.width=e,r.height=t,r.getContext("2d").imageSmoothingEnabled=!1,r}function qe(e,t){let r=e.getContext("2d"),o=r.createImageData(t.width,t.height);o.data.set(t.data),r.putImageData(o,0,0)}function cn(e){let t=r=>parseInt(e.slice(r,r+2),16);return[t(1),t(3),t(5),255]}function Ar(e,t,r=3){return"#"+Array.from(e.subarray(t,t+r),o=>o.toString(16).padStart(2,"0")).join("")}var Dr=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],Ut=new Map;function Mr(e,t){let r=re("icons/new.dmi"),o=re("idle"),a=me(32,1,512),n=me(32,1,512),l=ae(["1","4","8"]),i=me(1,1,128);r.required=a.required=n.required=i.required=!0,r.pattern=".+\\.[dD][mM][iI]";let c=ot("newDmi",gt("create",[J("path",r),J("stateName",o),pe(J("width",a),J("height",n),J("dirs",l),J("frames",i))],async()=>{if(a.valueAsNumber*n.valueAsNumber*Number(l.value)*i.valueAsNumber>16777216)throw Error(d("invalid"));let s=ut(r.value);if((await w.request("atelier/dmi/tree",{query:{q:s,limit:500},wrap:"files",signal:t})).some(f=>ut(f.path).toLowerCase()===s.toLowerCase()))throw Error(d("duplicate"));await w.request("atelier/dmi/create",{method:"POST",signal:t,body:{path:s,width:a.valueAsNumber,height:n.valueAsNumber,initial_state:o.value,dirs:Number(l.value),frames:i.valueAsNumber}}),c.close(),await e(s)}))}async function dn(e,t){let r=await w.request("atelier/dmi/meta",{query:{path:e},signal:t,wrap:"meta"}),o=new Image;o.src=w.demo?Zt(e):Qt(e,w.token),await o.decode(),t.throwIfAborted();let a=pt(o.naturalWidth,o.naturalHeight),n=a.getContext("2d");return n.drawImage(o,0,0),{sheet:r,pixels:n.getImageData(0,0,a.width,a.height),history:new Pt,state:0,frame:0,dir:0,dirty:!1}}async function Or(e,t,r,o){let a=(w.demo?"demo:":"live:")+r,n=Ut.get(a)??await dn(r,o);o.throwIfAborted();let{width:l,height:i}=n.sheet,c=()=>n.sheet.states[n.state],s=(y=n.frame)=>kr(c().first_slot,c().dirs,n.dir,y),u=(y=n.frame)=>Ht(n.sheet,n.pixels,s(y)),f=()=>{n.dirty=!0,Ut.set(a,n),m.textContent=r+" *"},m=E(r),v=S(),g=S(),M=W(),R=p("div","frames"),h=pt(l,i),B=p("div","pixel-layers"),A=p("div","pixel-board"),O=pt(l,i),T=pt(l,i),I=p("div","pixel-grid"),_=E("—"),Z=W(),N=W(),ne=new Map,H=re(Dr[0],"color"),P=me(8,1,24);P.type="range",P.setAttribute("aria-label",d("zoom"));let x=E("8×"),D=()=>c(),Y="pencil",oe=!1,ue=!1,_e=!0,xe=!0,we=0,Je=0,Oe=0,le;h.tabIndex=0,h.setAttribute("aria-label",d("editor")),O.setAttribute("aria-label",d("animation"));function Qe(y=!1){return{state:n.state,dir:n.dir,frame:n.frame,cell:y?{...n.pixels,width:n.pixels.width,height:n.pixels.height,data:n.pixels.data.slice()}:u(),sheet:y?structuredClone(n.sheet):void 0}}function Ee(y=!1){n.history.push(Qe(y)),f()}function Se(y){let k=y?n.history.redoTarget:n.history.undoTarget;if(!k)return;k.sheet||(n.state=k.state,n.frame=k.frame,n.dir=k.dir);let V=Qe(!!k.sheet),ee=y?n.history.redo(V):n.history.undo(V);n.state=ee.state,n.frame=ee.frame,n.dir=ee.dir,ee.sheet?(n.sheet=ee.sheet,n.pixels=ee.cell):Dt(n.sheet,n.pixels,s(),ee.cell),f(),ge()}function Ze(y){Y=y;for(let[k,V]of ne)V.classList.toggle("selected",k===Y),V.setAttribute("aria-pressed",String(k===Y))}for(let y of["pencil","eraser","fill","dropper"]){let k=q(y,()=>Ze(y));g.append(k),ne.set(y,k)}let Xe=ye("mirror",!1,y=>{oe=y});Ze(Y),g.append(Xe,q("undo",()=>Se(!1)),q("redo",()=>Se(!0)));function He(){let y=Number(P.value);B.style.width=l*y+"px",B.style.height=i*y+"px",I.style.backgroundSize=y+"px "+y+"px",I.hidden=!_e||y<3,x.textContent=y+"×"}P.oninput=He;let Ce=255;H.oninput=()=>{Ce=255},B.append(T,h,I),A.append(B);function Ne(y=!1){if(qe(h,u()),T.hidden=!ue||D().frames<2,T.hidden||qe(T,u((n.frame+D().frames-1)%D().frames)),y){let k=R.children[n.frame]?.querySelector("canvas");k&&qe(k,u())}else for(let[k,V]of Array.from(R.querySelectorAll("canvas")).entries())qe(V,u(k));xe||qe(O,u())}function Ue(){if(clearTimeout(Je),o.aborted)return;if(!xe){qe(O,u());return}let y=xr(D().frames,D().delays,D().rewind),k=y[we%y.length];qe(O,u(k.frame)),Je=window.setTimeout(()=>{if(we=(we+1)%y.length,!we&&++Oe>=D().loop_count&&D().loop_count>0){xe=!1,Ie.textContent=d("play");return}Ue()},k.ms)}let Ie=q("stopPlay",()=>{xe=!xe,Oe=0,Ie.textContent=d(xe?"stopPlay":"play"),Ue()});o.addEventListener("abort",()=>clearTimeout(Je),{once:!0});function Re(y,k){Ee(!0),Object.assign(n,Pr(n.sheet,n.pixels,y,k)),n.dir=Math.min(n.dir,D().dirs-1),n.frame=Math.min(n.frame,D().frames-1),ge()}function kt(){let y=re(),k=ae(["1","4","8"]),V=ot("newState",gt("add",[J("stateName",y),J("dirs",k)],()=>{if(n.sheet.states.some(ee=>ee.name===y.value))throw Error(d("duplicate"));Re([...n.sheet.states,Kt(y.value,Number(k.value))]),n.state=n.sheet.states.length-1,n.dir=n.frame=0,ge(),V.close()}))}function ge(){v.replaceChildren(...n.sheet.states.map((te,se)=>{let ce=(te.name||d("blankState"))+" · "+te.dirs+"×"+te.frames,b=G(ce,()=>{n.state=se,n.frame=n.dir=0,ge()},se===n.state?"selected":"");return b.title=ce,b}),q("newState",kt));let y=ae(["1","4","8"],String(D().dirs)),k=me(D().delays[n.frame]??1,.01);k.step="any",y.onchange=()=>{let te=structuredClone(n.sheet.states);te[n.state].dirs=Number(y.value),Re(te)},k.onchange=()=>{!k.value||!k.reportValidity()||(Ee(!0),D().delays[n.frame]=k.valueAsNumber,Ue())};let V={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};M.replaceChildren(J("dirs",y),S(...At(D().dirs).map((te,se)=>G(V[te]+" "+te,()=>{n.dir=se,ge()},se===n.dir?"selected":"")))),R.replaceChildren(...Array.from({length:D().frames},(te,se)=>{let ce=G("",()=>{n.frame=se,ge()},se===n.frame?"selected":""),b=pt(l,i);return ce.title=d("frame",{n:se+1}),ce.setAttribute("aria-label",ce.title),ce.append(b,E(se+1)),ce}));let ee=q("delFrame",()=>{let te=structuredClone(n.sheet.states),se=te[n.state];se.frames--,se.delays.splice(n.frame,1),Re(te,{state:n.state,frame:n.frame})});ee.disabled=D().frames===1,N.replaceChildren(J("delay",k),ye("rewind",D().rewind,te=>{Ee(!0),D().rewind=te,we=0,Ue()}),S(q("addFrame",()=>{let te=structuredClone(n.sheet.states);te[n.state].frames++,te[n.state].delays.push(1),Re(te)}),ee)),we=n.frame,Oe=0,Ne(),Ue(),He()}function Le(y){let k=h.getBoundingClientRect();return{x:Math.min(l-1,Math.max(0,Math.floor((y.clientX-k.left)*l/k.width))),y:Math.min(i-1,Math.max(0,Math.floor((y.clientY-k.top)*i/k.height)))}}function je(y,k,V){_.textContent="("+k+", "+V+")  "+Ar(y.data,(V*l+k)*4,4).toUpperCase()}function Ve(y,k){if(!le)return;let{cell:V}=le,[ee,te,se]=cn(H.value),ce=Y==="eraser"?[0,0,0,0]:[ee,te,se,Ce];if(Y==="fill")qt(V.data,l,i,y,k,ce),oe&&qt(V.data,l,i,l-1-y,k,ce);else for(let[b,L]of Sr(le.x,le.y,y,k))V.data.set(ce,(L*l+b)*4),oe&&V.data.set(ce,(L*l+l-1-b)*4);le.x=y,le.y=k,Dt(n.sheet,n.pixels,s(),V),Ne(!0),je(V,y,k)}h.onpointerdown=y=>{if(y.button!==0||le)return;let{x:k,y:V}=Le(y),ee=u();if(h.focus(),je(ee,k,V),Y==="dropper"){H.value=Ar(ee.data,(V*l+k)*4),Ce=ee.data[(V*l+k)*4+3];return}Ee(),h.setPointerCapture(y.pointerId),le={id:y.pointerId,x:k,y:V,cell:ee},Ve(k,V)},h.onpointermove=y=>{let{x:k,y:V}=Le(y);le?.id===y.pointerId&&Y!=="fill"?Ve(k,V):je(le?.cell??u(),k,V)},h.onlostpointercapture=()=>{le=void 0},h.onpointerup=y=>{h.hasPointerCapture(y.pointerId)&&h.releasePointerCapture(y.pointerId)},window.addEventListener("keydown",y=>{if(document.querySelector("dialog[open]")||y.target instanceof Element&&y.target.closest("input,textarea,select,[contenteditable]"))return;let k=y.key.toLowerCase();if(y.ctrlKey||y.metaKey){(k==="z"||k==="y")&&(y.preventDefault(),Se(k==="y"||y.shiftKey));return}let V={b:"pencil",e:"eraser",g:"fill",i:"dropper"};V[k]&&Ze(V[k]),k==="m"&&Xe.querySelector("input").click()},{signal:o}),Z.append(O,Ie,R,N);let et=e.instances.filter(y=>y.runtime.state==="running"),Ge=ae(et.map(y=>[y.id,y.name]));async function tt(y){let k=pt(n.pixels.width,n.pixels.height);qe(k,n.pixels);let V={path:r,width:l,height:i,states:n.sheet.states,png_base64:k.toDataURL("image/png").split(",")[1],...y&&{live_push_target:Ge.value}},ee=n.history.undoTarget,te=Ge.value,se=Ge.selectedOptions[0]?.text,ce=await w.request("atelier/dmi/save",{method:"POST",body:V,signal:o,wrap:"result"});if(n.history.undoTarget===ee&&(Ut.delete(a),n.dirty=!1,m.textContent=r),K(d("saved")+" · "+r),y)try{ce.live_push||await w.request("dev/hot-reload",{method:"POST",body:{instance_id:te,paths:[r]},signal:o}),K(d("pushSent",{name:se}))}catch(b){throw Error(d("partialPush",{error:String(b)}))}}let Be=q("push",()=>tt(!0));Be.disabled=!et.length;let ht=S(...Dr.map(y=>{let k=G("",()=>{H.value=y,Ce=255},"swatch");return k.style.backgroundColor=y,k.title=d("color")+" "+y,k.setAttribute("aria-label",k.title),k})),Fe=$("states",v);e.root.querySelector(".rail")?.append(Fe),o.addEventListener("abort",()=>Fe.remove(),{once:!0}),t.append(m,p("div","pixel-layout",$("editor",g,A,S(J("zoom",P),x,ye("grid",!0,y=>{_e=y,He()}),ye("onion",!1,y=>{ue=y,Ne()})),S(J("color",H),ht),_),$("animation",M,Z)),S(q("saveDmi",()=>tt(!1),"primary"),J("selectInstance",Ge),Be)),n.dirty&&(m.textContent+=" *"),ge()}var Er=(e,t)=>Math.max(1,Math.min(t,e));function Nr(e,t,r,o,a,n){let l=Math.min(a,35),i=Math.min(n,23);return{path:e,z:o,width:l,height:i,x:Er(t-Math.floor(l/2),a-l+1),y:Er(r-Math.floor(i/2),n-i+1)}}async function Ir(e,t,r,o){let a=await w.request("atelier/gags/config",{query:{path:r},wrap:"config",signal:o}),n=ae(a.states.map(A=>[A,A||d("blankState")])),l=ae(At(8).map(A=>String(A))),i=ae(["4","8","12"].map(A=>[A,A+"×"]),"8"),c=re(a.inferred_icon_path??""),s=me(0),u=p("img","pixel-image"),f=W(),m=C("");u.alt=d("preview");let v=p("div","gags-stage",u),g=32,M=0;function R(){u.style.width=g*Number(i.value)+"px"}let h=Array.from({length:a.color_slots},(A,O)=>re(["#d19345","#f5d6a0","#65e6d3","#7099ba"][O%4],"color"));async function B(){let A=++M,O=await w.request("atelier/gags/render",{method:"POST",signal:o,wrap:"result",body:{config_path:r,icon_state:n.value,dir:Number(l.value),frame:s.valueAsNumber||0,icon_path:c.value||void 0,colors:h.map(T=>T.value)}});A!==M||o.aborted||(g=O.width,u.src="data:image/png;base64,"+O.png_base64,R(),m.textContent=O.missing_icon??"",f.replaceChildren(...O.layers.map(T=>S(F(d(T.found?"detected":"missing"),T.found?"ok":"bad"),E(T.layer_type),E(T.icon_state),E(T.blend_mode),E(T.applied_color)))))}for(let A of[n,l,c,s,...h])A.onchange=()=>X(B);i.onchange=R,t.append(E(r),p("div","inspector-grid",$("palette",J("path",c),pe(J("states",n),J("dirs",l),J("frames",s),J("zoom",i)),S(...h.map((A,O)=>J(d("color")+" "+(a.color_ids[O]??O+1),A))),q("random",async()=>{for(let A of h)A.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await B()})),$("preview",v,m)),$("layers",f)),await B()}async function Lr(e,t,r,o,a){let n=ae(["1"]),l=ae(["1","2","4","8"].map(P=>[P,P+"×"])),i=W(),c=E(""),s=W(C(d("tileHint"))),u=p("div","hit-list"),f=re("","search"),m=p("img","map-image"),v=p("div","map-pins"),g=p("div","map-sheet",m,v),M=p("div","map-viewport",g);m.draggable=!1,m.alt=d("dmm"),M.tabIndex=0;let R,h,B=[],A=0,O=0;function T(P,x,D,Y){let oe=Rr(P,x,R.width,R.height),ue=G("",()=>_(P,x),"pin"+(Y?" focus":""));return ue.style.left=oe.left+"%",ue.style.top=oe.top+"%",ue.title=D,ue.setAttribute("aria-label",D),ue}function I(){if(!R)return;let P=Number(n.value);v.replaceChildren(...B.filter(x=>x.z===P).map(x=>T(x.x,x.y,x.path+" ("+[x.x,x.y,x.z].join(",")+")",!1))),h?.z===P&&v.append(T(h.x,h.y,d("tile")+" "+[h.x,h.y,P].join(","),!0))}async function _(P,x,D=Number(n.value)){let Y=++O;if(D!==Number(n.value)&&(n.value=String(D),await Z(D)),Y!==O||o.aborted)return;h={x:P,y:x,z:D},I();let oe=await w.request("atelier/dmm/tile",{query:{path:r,x:P,y:x,z:D},signal:o,wrap:"tile"});Y!==O||o.aborted||s.replaceChildren(E("("+[P,x,D].join(", ")+") · "+(oe.key??"—")),...oe.prefabs.map(ue=>p("div","record",S(F(d(ue.kind)),E(ue.path)),...(ue.vars??[]).map(_e=>E(_e.key+" = "+_e.value)))))}async function Z(P){let x=++A,D=await w.request("atelier/dmm/summary",{query:{path:r,z:P},wrap:"summary",signal:o});x!==A||o.aborted||(R=D,n.replaceChildren(...R.z_levels.map(Y=>new Option(String(Y),String(Y)))),n.value=String(R.z_level),m.src="data:image/png;base64,"+R.minimap_png_base64,c.textContent=R.width+" × "+R.height+" · Z "+R.z_level,i.replaceChildren(...R.legend.map(Y=>{let oe=p("i","legend-color");return oe.style.backgroundColor=Y.color,S(oe,E(Y.label),F(String(Y.count)))})),I())}n.onchange=()=>{O++,h=void 0,s.replaceChildren(C(d("tileHint"))),X(()=>Z(Number(n.value)))},l.onchange=()=>{g.style.width=Number(l.value)*100+"%"};let N;g.onpointerdown=P=>{P.button!==0||P.target.closest("button")||!R||(g.setPointerCapture(P.pointerId),N={x:P.clientX,y:P.clientY,left:M.scrollLeft,top:M.scrollTop,moved:!1})},g.onpointermove=P=>{if(!N)return;let x=P.clientX-N.x,D=P.clientY-N.y;Math.hypot(x,D)>4&&(N.moved=!0),N.moved&&(M.scrollLeft=N.left-x,M.scrollTop=N.top-D)},g.onpointerup=P=>{if(!N)return;let x=N.moved;if(N=void 0,!x){let D=g.getBoundingClientRect(),Y=Cr((P.clientX-D.left)/D.width,(P.clientY-D.top)/D.height,R.width,R.height);X(()=>_(Y.x,Y.y))}},g.onpointercancel=()=>{N=void 0},M.onkeydown=P=>{if(!R||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(P.key))return;P.preventDefault();let x=(h?.x??1)+ +(P.key==="ArrowRight")-+(P.key==="ArrowLeft"),D=(h?.y??1)+ +(P.key==="ArrowUp")-+(P.key==="ArrowDown");X(()=>_(Math.max(1,Math.min(R.width,x)),Math.max(1,Math.min(R.height,D))))};let ne=C(""),H=gt("search",[J("mapSearch",f)],async()=>{if(!f.value.trim()){B=[],u.replaceChildren(),ne.textContent="",I();return}let P=await w.request("atelier/dmm/search",{query:{path:r,q:f.value,limit:200},signal:o,wrap:"result"});B=P.matches,ne.textContent=d("hits",{n:P.total_matches})+(P.truncated?" · "+B.length:""),I(),u.replaceChildren(...B.map(x=>G("("+[x.x,x.y,x.z].join(", ")+") "+x.path,async()=>{await _(x.x,x.y,x.z),v.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});t.append(E(r),$("dmm",S(J("level",n),J("zoom",l),c,!w.demo&&q("editRegion",()=>{R&&a(Nr(r,h?.x??Math.ceil(R.width/2),h?.y??Math.ceil(R.height/2),R.z_level,R.width,R.height))},"primary")),M),pe($("tile",s),$("legend",i)),$("mapSearch",H,ne,u)),await Z(1)}var Vt;async function jr(e,t,r){Vt??=new Promise((a,n)=>{let l=document.createElement("script");l.services=nt.services,l.src=nt.services.withBridgeToken("./world.js"),l.onload=l.onerror=()=>{l.remove(),l.mount?a(l.mount):(Vt=void 0,n(Error(d("error"))))},document.head.append(l)});let o=C(d("loading"));e.replaceChildren(o);try{let a=await Vt;t.aborted||a(e,t,r)}finally{o.remove()}}var Gt="world",Br={};function zr(e){e.initialTool&&(Gt=e.initialTool);let t=p("div",e.embedded?"embed-subtabs":""),r=p("div","atelier-layout"),o=p("div","atelier-top row",!e.embedded&&p("h1","",d("atelier")),t);e.root.append(o,r);let a=bt(e.signal);function n(l,i){a.abort(),a=bt(e.signal),Gt=l;let c=a.signal;if(t.replaceChildren(er(["world","dmm","dmi","gags"],l,n)),r.className=l==="world"?"world-root":"atelier-layout",l==="world"){X(()=>jr(r,c,i));return}let s=p("aside","rail stack"),u=p("div","atelier-editor stack"),f=W(),m=re("","search");r.replaceChildren(s,u),s.append(p("h3","",d("paths")),J("search",m),f);let v=bt(a.signal),g=0,M="",R=0;function h(A){v.abort(),v=bt(a.signal),u.replaceChildren(),M=Br[l]=A;for(let O of f.querySelectorAll("button"))O.classList.toggle("current",O.dataset.path===A);X(()=>l==="dmm"?Lr(e,u,A,v.signal,O=>n("world",O)):(l==="dmi"?Or:Ir)(e,u,A,v.signal))}async function B(){let A=++g,O=l==="dmi"?"dmi/tree":l+"/list",T=await w.request("atelier/"+O,{query:{q:ut(m.value),limit:500},wrap:l==="gags"?"configs":"files",signal:c});if(!(A!==g||c.aborted)){for(let I of T)I.path=ut(I.path);if(f.replaceChildren(...T.map(I=>{let _=q(I.name,()=>h(I.path),"file-choice");return _.title=I.path,_.dataset.path=I.path,_.classList.toggle("current",I.path===M),_})),!T.length){f.append(C(d("noAssets")));return}M||h(T.find(I=>I.path===Br[l])?.path??T[0].path)}}l==="dmi"&&s.append(q("newDmi",()=>Mr(async A=>{m.value="",await B(),h(A)},a.signal))),m.oninput=()=>{clearTimeout(R),g++,R=window.setTimeout(()=>X(B),150)},a.signal.addEventListener("abort",()=>clearTimeout(R),{once:!0}),X(B)}n(Gt)}function qr(e){return e.status==="partial"?[".dmrec.partial","amber"]:e.status==="recovered"?[".recovered.dmrec","ok"]:[e.kind==="visual"?".dmrec":".dmreplay",""]}function Hr(e=""){let t=new Map;for(let r of e.split(`
`)){let o=r.trimEnd(),a=o.lastIndexOf(" ");if(a<1)continue;let n=o.slice(0,a).split(";"),l=n.at(-1).trim();if(!l||l==="(vm_overhead)"||n[0]==="tick"&&n.length<=2)continue;let i=Number(o.slice(a+1));i>0&&Number.isFinite(i)&&t.set(l,(t.get(l)??0)+i)}return[...t].sort((r,o)=>o[1]-r[1]).slice(0,8)}function Ur(e){let t=e?.next_round_standby??e?.warm_standby??e?.warmStandby??e?.prewarm_next_round??e?.next_round??e?.warm_standby_state,r=typeof t=="object"&&t?t.state??t.status??t.ready:t;return typeof r=="number"?["idle","warming","snapshotReady","liveReady"][r]??"missing":r===!0?"ready":r===!1?"idle":r||"missing"}function fe(e){if(e==null)return"—";if(e<1024)return e+" B";let t=e<1048576?1:e<1073741824?2:3;return(e/1024**t).toFixed(1)+[""," KiB"," MiB"," GiB"][t]}function vt(e){let t=Math.floor((e.duration_ms??0)/1e3),r=e.duration_ms==null?"":Math.floor(t/60)+":"+String(t%60).padStart(2,"0");return[e.map_name||e.header?.map_name||e.world_name||e.header?.world_name,r,fe(e.size_bytes??e.byte_len)].filter(Boolean).join(" · ")}function Vr(e,t){let r=encodeURIComponent(t.id??t.round_id??t.filename??""),o=new URL(e).origin;function a(n,l){if(n)try{let i=new URL(n,e);if(i.origin===o&&!i.username&&!i.password&&/^https?:$/.test(i.protocol))return i.href}catch{}return new URL(l,e).href}return{download:a(t.download_url||(t.path?.startsWith("/api/replays/")?t.path:void 0),"/api/replays/"+r+"/file"),watch:a(t.watch_url,"/?replay="+r)}}function Ft(e){let t=0,r=p("div","phase-bar"),o=S();return Object.entries(e??{}).forEach(([a,n],l)=>{let i=typeof n=="number"?n:n.total_ms,c=p("i","phase-"+l),s=a+" "+i+" ms";t+=i,c.style.flex=String(i),c.title=s,r.append(c),o.append(p("span","phase-label phase-"+l,s))}),{total:t,bar:r,labels:o}}function Ye(e){return e instanceof ke&&e.status===404?d("unsupportedRound"):e instanceof Error?e.message:d("error")}var mt=e=>+e.toFixed(3);function un(e){let{ticks:t,heap_summary:r}=e,o=W(),a=W();if(t?.length){let c=function(){let s=t[i.valueAsNumber],{bar:u,labels:f}=Ft({VM:mt(s.vm_ms),GC:mt(s.gc_ms),View:mt(s.view_ms),Input:mt(s.input_ms)}),m=d("roundTick",{n:s.tick});i.setAttribute("aria-valuetext",m),a.replaceChildren(S(F(m),f),u)};var l=c;let i=re("","range");i.setAttribute("aria-label",d("tickHistory")),i.min="0",i.max=String(t.length-1),i.value=i.max,i.oninput=c,c(),o.append(a),t.length>1&&o.append(p("label","tick-history",C(d("tickHistory")),i))}else o.append(C(d("missing")));let n=Hr(e.stacks_folded);return W(o,p("h4","",d("hotProcedures")+" · stacks.folded"),n.length?p("div","hot-procs",...n.map(([i,c])=>S(E(i),C(c/1e3+" ms")))):C(d("emptyStacks")),p("h4","",d("heapSummary")),r?S(F(d("objectsCount",{n:r.total_objs})),F(d("listsCount",{n:r.live_lists})),C(d("gcQueue",{pending:r.gc_pending,active:r.gc_collecting}))):C(d("missing")),r?.top_types?.length?S(...r.top_types.slice(0,5).map(([i,c])=>E(i+" × "+c))):null)}function Mt(e,t){let r=e+"/incidents",o=p("div","replay-list",C(d("loading"))),a=W();a.setAttribute("aria-live","polite");let n=0,l=0,i="",c="";function s(m){let v=new Date(m.captured_unix_ms).toLocaleString(),g=G("",async()=>{let R=++n;if(o.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),c===m.id){c="",a.replaceChildren();return}c=m.id,g.setAttribute("aria-expanded","true"),a.replaceChildren(C(d("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(m.id))throw Error(d("invalid"));let h=await w.request(r+"/"+m.id,{signal:t,wrap:"incident"});R===n&&a.replaceChildren(un(h))}catch(h){!t.aborted&&R===n&&a.replaceChildren(C(h instanceof ke&&h.status===404?d("incidentGone"):Ye(h)))}},"incident");g.setAttribute("aria-expanded",String(c===m.id));let M=F(mt(m.spike_ms)+" / "+mt(m.budget_ms)+" ms",m.spike_ms>m.budget_ms?"amber":"");return M.title=d("spikeBudget"),g.append(E(v),E(d("roundTick",{n:m.tick})),M,p("span","",m.trigger_reason),C(d("clientsCount",{n:m.client_count}))),g}async function u(){let m=++l;try{let v=await w.request(r,{signal:t,wrap:"incidents"});if(m!==l)return;if(!Array.isArray(v))throw Error(d("missing"));f.hidden=!1;let g=v.map(M=>M.id).join(",")||"empty";if(i===g)return;c&&!v.some(M=>M.id===c)&&(++n,c="",a.replaceChildren()),v.sort((M,R)=>R.captured_unix_ms-M.captured_unix_ms),o.replaceChildren(...v.map(s)),v.length||o.append(C(d("none"))),i=g}catch(v){if(m!==l||t.aborted)return;i="",f.hidden=v instanceof ke&&v.status===404,o.replaceChildren(C(Ye(v)))}}let f=q("captureBlackbox",async()=>{try{await w.request(r+"/capture",{signal:t,method:"POST"}),K(d("roundQueued")),await new Promise(m=>setTimeout(m,500)),t.aborted||await u()}catch(m){t.aborted||K(m instanceof ke&&m.status===503?d("captureUnavailable"):Ye(m),!0)}},"primary");return X(u),at(t,15e3,async()=>{f.hidden||await u()}),$("blackbox",S(f,q("refresh",u,"text-btn")),o,a)}function Gr(e){let{total:t,bar:r,labels:o}=Ft(e.phases_ms),a=typeof e.ticks=="object"?e.ticks.count:e.ticks,n=W(E((a??0)+" ticks · "+t.toFixed(2)+" ms"),r,o);for(let[l,i]of[["top_procs",e.top_procs],["top_natives",e.top_natives]]){n.append(p("h4","mono",d(l)));for(let c of[...i??[]].sort((s,u)=>u.share_pct-s.share_pct)){let s=p("i");s.style.width=Math.max(0,Math.min(100,c.share_pct))+"%",n.append(p("div","flame",s,S(E(c.name),C(d("calls",{n:c.calls})+" · "+(c.self_ms??c.total_ms)+" ms · "+c.share_pct+"%"))))}}return n}function pn(e){let t=ae(Object.keys(it)),r=Yt(it.arithmetic),o=W();t.onchange=()=>{r.value=it[t.value]};async function a(){let n=await w.request("dev/repro",{method:"POST",body:{code:r.value,vs_byond:!0,ticks:2},wrap:"result",allowFailure:!0,signal:e}),l=n.dmrun_stdout??n.dmrun_log??"",i=n.byond_stdout??n.byond_log??"",c=Tr(l,i),s=(f,m,v)=>W(S(E(f),C((m??"—")+" ms")),p("pre","diff",...c.filter(g=>g.kind!==v).map(g=>p("div",g.kind,g.text||" ")))),u=n.matched??n.match;o.replaceChildren(F(d(n.byond_available===!1?"missing":u?"matched":"mismatch"),u?"ok":"bad"),pe(s("DMRun",n.dmrun_ms,"add"),s("BYOND 516",n.byond_ms,"remove")));for(let f of[n.error,n.dmrun_stderr,n.byond_stderr])f&&o.append(p("pre","diagnostic",f))}return w.demo&&X(a),$("lab",J("preset",t),J("code",r),q("compare",a,"primary"),o)}async function mn(e,t){let r=await w.request("dev/toolchain",{signal:t,wrap:"toolchain"});for(let[o,a]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"],["BYOND 516","byond"]]){let n=r[a]??r[o],l=Array.isArray(n)?n.length>0:n?.available,i=F(d(l?"detected":"missing"),l?"ok":""),c=S(E(o),i);e.append(c),c.title=Array.isArray(n)?n.join(`
`):n?.path??n?.version??""}}function fn(e,t,r){let o=p("div","replay-list"),a=W();a.setAttribute("role","status");let n=q("recoverPartial",async()=>{a.replaceChildren(C(d("loading")));try{let u=await w.request(t+"/replay/recover",{method:"POST",signal:e}),{recovered:f,skipped:m,errors:v}=u;a.replaceChildren(F(d("recoveryResult",{n:f.length,skip:m,errors:v.length}),v.length||m?"amber":"ok"),...f.map(g=>S(E(g.name),g.incomplete&&C(d("lostTail",{size:fe(g.discarded_tail_bytes)})))),...v.map(g=>p("span","bad mono",g.name+" · "+g.error))),await s()}catch(u){e.aborted||a.replaceChildren(p("span","bad",Ye(u)))}},"primary"),l=r?S(n,C(d("recoverTarget",{name:r}))):C(d("recoverOffline"));l.hidden=!0;function i(u){let f=u.kind==="visual",m=[f?vt(u):fe(u.size_bytes)];u.markers_count!=null&&m.push(d(u.markers_count===1?"oneMarker":"markers",{n:u.markers_count}));let[v,g]=qr(u),M=S(F(v,g),E(u.path),C(m.join(" · "))),R=W();return R.setAttribute("role","status"),u.error&&R.append(C(u.error)),f||M.append(q("verifyReplay",async()=>{R.replaceChildren(F(d("verifyingReplay"),"amber"));try{let h=await w.request("dev/replays/verify",{method:"POST",body:{path:u.path},signal:e,allowFailure:!0}),B=h.timed_out?"verifyTimeout":h.passed?"verifyPass":"verifyFail";R.replaceChildren(S(F(d(B),h.passed?"ok":"bad"),E(h.elapsed_ms+" ms · "+d("exitCode",{n:h.exit_code}))));let A=[h.stdout,h.stderr].filter(Boolean).join(`
`);A&&R.append(p("pre","",A))}catch(h){e.aborted||R.replaceChildren(p("span","bad",String(h)))}})),p("div","detail",M,R)}let c=0;async function s(){let u=++c;l.hidden=!0,o.replaceChildren(C(d("loading")));try{let f=await w.request("dev/replays",{signal:e,wrap:"replays"});if(u!==c)return;l.hidden=!f.some(m=>m.status==="partial"),o.replaceChildren(...f.map(i)),f.length||o.append(C(d("none")))}catch(f){!e.aborted&&u===c&&o.replaceChildren(C(String(f)))}}return X(s),$("replays",l,a,o,q("refresh",s))}function Fr(e){let{signal:t}=e,r=ae(e.instances.map(i=>[i.id,i.name]),e.selected);r.onchange=()=>e.navigate("developer",r.value),e.embedded?e.root.append(S(J("selectInstance",r))):e.root.append(S(p("h1","",d("developer")),J("selectInstance",r)));let o=p("div","dev-grid"),a=W(),n="instances/"+encodeURIComponent(e.selected);if(e.root.append(o),!e.selected)o.append($("newInstance",C(d("emptyFleet")),Xt(e)));else{let i={instance:e.selected,instance_id:e.selected},c={instance_id:e.selected},s=W(),u=W(),f=F(d("waiting")),m=!1;async function v(){let h=await w.request("dev/hot-reload",{signal:t,query:i,wrap:"status"}),B=p("div","stat-grid");for(let A of["watched_files","reload_count","failed_reload_count","rsc_rev","skin_rev","client_rev","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])B.append(p("div","stat",C(d(A)),E(h[A])));s.replaceChildren(S(F(d(h.enabled?"enabled":"disabled"),"ok"),C(d("watch")+" · "+d(h.watch?"enabled":"disabled"))),B);for(let[A,O]of[["changes",h.last_changed_files],["procs",h.recompiled_procs],["errors",h.errors]])s.append(p("div","detail",C(d(A)),p("pre","",O?.length?O.map(T=>typeof T=="string"?T:JSON.stringify(T)).join(`
`):d("none"))))}async function g(){let h=await w.request("dev/profile/status",{signal:t,query:i,wrap:"status"});f.textContent=d(h.active?"sampling":"idle"),h.phases_ms&&!u.childElementCount&&u.append(Gr(h))}let M=h=>w.request("dev/profile/stop",{method:"POST",query:{format:h},body:c,signal:t,wrap:h==="json"?"summary":"trace"});o.append($("hot",s,q("reload",async()=>{await w.request("dev/hot-reload",{method:"POST",body:c,signal:t}),await v(),K(d("reload")+" · "+d("done"))},"primary")),$("profile",f,S(q("sample",async()=>{await w.request("dev/profile/start",{method:"POST",body:{...c,max_ticks:600,max_seconds:60},signal:t}),await g()}),q("analyze",async()=>{let h=await M("json");u.replaceChildren(Gr(h)),await g()}),q("trace",async()=>{let h=await M("chrome"),B=URL.createObjectURL(new Blob([JSON.stringify(h)],{type:"application/json"})),A=p("a");A.href=B,A.download="dmrun-trace.json",A.click(),setTimeout(()=>URL.revokeObjectURL(B),1e3),await g()})),u));async function R(){if(!m){m=!0;try{let h=await Promise.allSettled([v(),g()]);!t.aborted&&h[0].status==="rejected"&&s.replaceChildren(C(String(h[0].reason))),!t.aborted&&h[1].status==="rejected"&&(f.textContent=d("missing"))}finally{m=!1}}}X(R),at(t,5e3,R)}let l=e.instances.find(i=>i.id===e.selected&&i.runtime.state==="running");l&&o.append(Mt(n,t)),o.append(fn(t,n,l?.name),pn(t),$("tools",a,q("vscode",()=>We(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),X(()=>mn(a,t))}var hn={playersTitle:["在线玩家实时列表","Live Online Players"],playersEmpty:["当前暂无在线玩家（或服务器尚未就绪）。","No players currently online (or server not ready)."],playersSearch:["搜索 ckey / 角色名 / 类型…","Search ckey / mob / type…"],playersCount:["{n} 人在线","{n} online"],inspectMob:["查看变量 (VV)","Inspect VV"],quickTitle:["快捷回合与世界管理","Quick Round & World Controls"],reboot:["优雅重启回合","Graceful Reboot"],rebootConfirm:["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。","Trigger graceful world reboot (/admin/reboot)? The current round will restart."],armUpgrade:["武装回合末热升级","Arm Round-End Upgrade"],armConfirm:["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。","Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],prewarmNext:["立即预热下一局","Prewarm Next Round"],captureIncident:["立即捕获性能事故包","Capture Incident"],snapshotName:["快照名称（可选）","Snapshot name (optional)"],snapshotSave:["保存世界快照","Save Snapshot"],snapshotRestore:["恢复世界快照","Restore Snapshot"],snapshotRestoreConfirm:["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。","Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],profilerTitle:["实时性能分析器 (Profiler)","Live Performance Profiler"],profTicks:["采样 Tick 数","Max ticks"],profSecs:["采样秒数","Max seconds"],profStart:["开始采样","Start Profiling"],profStop:["停止并查看热点","Stop & Inspect"],profChrome:["停止并导出 Chrome Trace","Stop & Export Chrome Trace"],profIdle:["未在采样","Idle"],profActive:["采样中…","Profiling…"],vvTitle:["实时变量检查器 (View Variables)","Live View Variables (VV)"],vvTileBtn:["查看格内对象","Inspect Tile"],vvObjBtn:["查看对象 ID","Inspect Object"],vvFilter:["筛选变量名 / 值…","Filter var name / value…"],vvSave:["修改","Set"],vvConfirm:["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？","Set var {key} on object #{id} to {val}?"],vvSaved:["已更新变量 {key}","Updated var {key}"],vvEmpty:["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。","Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],backupsTitle:["配置文件历史备份与回滚","Config Backup History & Restore"],backupsEmpty:["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。","No config backups yet (automatic backups are created on every config save)."],preview:["预览","Preview"],restore:["一键恢复","Restore"],restoreConfirm:["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。","Restore {target} from backup {name}? Current config will be backed up first."],restored:["已恢复 {path}","Restored {path}"],unavailable:["服务器未响应或接口未就绪：{msg}","Server unavailable or endpoint not ready: {msg}"]};function U(e,t){let r=hn[e];if(!r)return d(e,t);let a=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?a.replace(/\{(\w+)\}/g,(n,l)=>String(t[l]??n)):a}function gn(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Wr(e){if(Array.isArray(e))return e;if(e&&typeof e=="object"){let t=e;if(Array.isArray(t.clients))return t.clients;if(Array.isArray(t.players))return t.players;if(t.data&&typeof t.data=="object")return Wr(t.data)}return[]}function $r(e,t,r,o){let a=W(),n=e.can("view_players"),l=e.can("operate_instance"),i=e.can("capture_incidents"),c=e.can("use_profiler"),s=e.can("inspect_vv"),u=e.can("edit_vv"),f=e.can("read_configs"),m=e.can("edit_configs"),v;if(n){let T=function(){let _=B.value.trim().toLowerCase(),Z=_?O.filter(N=>[N.ckey,N.key,N.mob_name,N.mob_type].some(ne=>String(ne??"").toLowerCase().includes(_))):O;if(h.textContent=U("playersCount",{n:O.length}),!Z.length){A.replaceChildren(C(U("playersEmpty")));return}A.replaceChildren(...Z.map(N=>{let ne=typeof N.mob_id=="number"?N.mob_id:Number(N.mob_id??0),H=N.x!=null&&N.y!=null?`(${N.x}, ${N.y}, ${N.z??1})`:"";return p("div","record live-player-row",S(p("strong","",String(N.key||N.ckey||"—")),N.ckey&&N.key&&N.ckey!==N.key?E(String(N.ckey)):"",N.mob_name?F(String(N.mob_name)):"",H?E(H):"",s&&ne>0?G(U("inspectMob"),()=>v?.(ne),"text-btn"):""),N.mob_type?C(String(N.mob_type)):"")}))};var g=T;let h=F("0","ok"),B=re("","search");B.placeholder=U("playersSearch");let A=W(),O=[];async function I(){try{let _=await w.request(r+"/players",{signal:o});if(o.aborted)return;O=Wr(_),T()}catch(_){if(o.aborted)return;h.textContent="—",A.replaceChildren(C(U("unavailable",{msg:_ instanceof Error?_.message:String(_)})))}}B.oninput=T,a.append($("",S(p("h2","",U("playersTitle")),h,q("refresh",I)),B,A)),X(I),at(o,8e3,I)}if(l||i){let h=S();l&&h.append(G(U("reboot"),async()=>{await he(U("rebootConfirm"),{danger:!0,signal:o})&&(await w.request(r+"/reboot",{method:"POST",signal:o}),K(d("done")))},"danger"),G(U("armUpgrade"),async()=>{await he(U("armConfirm"),{signal:o})&&(await w.request(r+"/arm-upgrade",{method:"POST",signal:o}),K(d("done")))},"primary"),G(U("prewarmNext"),async()=>{await w.request(r+"/prewarm-next-round",{method:"POST",signal:o}),K(d("done"))})),i&&h.append(G(U("captureIncident"),async()=>{await w.request(r+"/incidents/capture",{method:"POST",signal:o}),K(d("done"))}));let B=re("manual");B.placeholder=U("snapshotName");let A=l?S(B,G(U("snapshotSave"),async()=>{await w.request(r+"/snapshot/save",{method:"POST",body:{name:B.value.trim()||"manual"},signal:o}),K(d("done"))}),G(U("snapshotRestore"),async()=>{let O=B.value.trim()||"manual";await he(U("snapshotRestoreConfirm",{name:O}),{danger:!0,signal:o})&&(await w.request(r+"/snapshot/restore",{method:"POST",body:{name:O},signal:o}),K(d("done")))},"danger")):"";a.append($("",p("h2","",U("quickTitle")),h,A))}if(c){let I=function(_){let Z=[];if(_.ticks&&typeof _.ticks=="object"&&Z.push(E(`Ticks: ${_.ticks.count} · Mean: ${Number(_.ticks.mean_ms??0).toFixed(2)} ms`)),_.phases_ms&&typeof _.phases_ms=="object"){let N=Object.entries(_.phases_ms).map(([ne,H])=>{let P=typeof H=="number"?H:H.total_ms,x=typeof H=="object"&&H.pct!=null?` (${H.pct.toFixed(1)}%)`:"";return F(`${ne}: ${Number(P??0).toFixed(1)}ms${x}`)});Z.push(S(...N))}if(_.top_procs?.length)for(let N of _.top_procs.slice(0,20))Z.push(p("div","vv-row",E(N.name),E(`${N.calls}× · ${Number(N.total_ms??0).toFixed(2)} ms (${Number(N.share_pct??0).toFixed(1)}%)`)));O.replaceChildren(...Z.length?Z:[C(d("done"))])};var M=I;let h=F(U("profIdle")),B=me(200,1,1e4),A=me(15,1,300),O=W();async function T(){try{let _=await w.request(r+"/profile/status",{signal:o});if(o.aborted)return;h.textContent=U(_.active?"profActive":"profIdle"),h.className="badge "+(_.active?"amber":"ok")}catch{h.textContent="—"}}a.append($("",S(p("h2","",U("profilerTitle")),h,q("refresh",T)),pe(p("label","field",p("span","",U("profTicks")),B),p("label","field",p("span","",U("profSecs")),A)),S(G(U("profStart"),async()=>{await w.request(r+"/profile/start",{method:"POST",body:{max_ticks:B.valueAsNumber||200,max_seconds:A.valueAsNumber||15},signal:o}),K(d("done")),await T()},"primary"),G(U("profStop"),async()=>{let _=await w.request(r+"/profile/stop",{method:"POST",body:{format:"json"},signal:o});I(_),await T()}),G(U("profChrome"),async()=>{let _=await w.request(r+"/profile/stop",{method:"POST",body:{format:"chrome"},signal:o}),Z=typeof _=="string"?_:JSON.stringify(_),N=new Blob([Z],{type:"application/json"}),ne=URL.createObjectURL(N),H=p("a");H.href=ne,H.download=`${t.id}-profile-trace.json`,H.click(),setTimeout(()=>URL.revokeObjectURL(ne),5e3),K(d("done")),await T()})),O)),X(T)}if(s){let ne=function(){let H=T.value.trim().toLowerCase(),P=H?Z.filter(x=>x.key.toLowerCase().includes(H)||x.value.toLowerCase().includes(H)):Z;I.replaceChildren(p("div","row",p("strong","",N),E(`${P.length}/${Z.length}`)),...P.slice(0,120).map(x=>{if(!u)return p("div","vv-row",E(x.key),E(x.value));let D=re(x.value);return p("div","vv-row vv-row-edit",E(x.key),D,G(U("vvSave"),async()=>{await he(U("vvConfirm",{id:_,key:x.key,val:D.value}),{signal:o})&&(await w.request(r+"/vv/set",{method:"POST",body:{id:_,key:x.key,value:D.value},signal:o}),x.value=D.value,K(U("vvSaved",{key:x.key})))}))}))};var R=ne;let h=me(1,1,999),B=me(1,1,999),A=me(1,1,64),O=me("",1,999999999),T=re("","search");T.placeholder=U("vvFilter");let I=W(C(U("vvEmpty"))),_=0,Z=[],N="";v=async H=>{O.value=String(H),I.replaceChildren(C(d("loading")));let P=await w.request(r+"/vv/obj",{query:{id:H},signal:o});if(o.aborted)return;_=H;let x=P.obj&&typeof P.obj=="object"?P.obj:P;N=`#${H} ${String(x.type??x.path??"")} ${String(x.name??"")}`.trim();let D=x.vars;Array.isArray(D)?Z=D.map(Y=>{if(Array.isArray(Y))return{key:String(Y[0]??""),value:String(Y[1]??"")};let oe=Y;return{key:String(oe.key??oe.name??""),value:String(oe.value??"")}}):D&&typeof D=="object"?Z=Object.entries(D).map(([Y,oe])=>({key:Y,value:typeof oe=="string"?oe:JSON.stringify(oe)})):Z=[],ne(),I.scrollIntoView({behavior:"smooth",block:"nearest"})},T.oninput=()=>{_>0&&ne()},a.append($("",p("h2","",U("vvTitle")),S(p("label","field",p("span","","X"),h),p("label","field",p("span","","Y"),B),p("label","field",p("span","","Z"),A),G(U("vvTileBtn"),async()=>{I.replaceChildren(C(d("loading")));let H=await w.request(r+"/vv/tile",{query:{x:h.valueAsNumber||1,y:B.valueAsNumber||1,z:A.valueAsNumber||1},signal:o});if(o.aborted)return;let P=[];for(let x of["turf","area"])H[x]&&typeof H[x]=="object"&&P.push(H[x]);for(let x of["contents","atoms","objs","mobs","items"])if(Array.isArray(H[x]))for(let D of H[x])P.push(D);if(!P.length){I.replaceChildren(E(JSON.stringify(H,null,2)));return}I.replaceChildren(...P.map(x=>{let D=Number(x.id??x.ref_id??0);return p("div","record",S(E(`#${D}`),p("strong","",String(x.name??"")),E(String(x.type??x.path??"")),D>0?G(U("vvObjBtn"),()=>v?.(D),"text-btn"):""))}))})),S(p("label","field",p("span","","Object ID"),O),G(U("vvObjBtn"),()=>{if(O.valueAsNumber>0)return v?.(O.valueAsNumber)},"primary"),T),I))}if(f){let h=W(C(d("loading")));async function B(){let A=await w.request(r+"/configs/backups",{signal:o});if(o.aborted)return;let O=A.backups??[];if(!O.length){h.replaceChildren(C(U("backupsEmpty")));return}h.replaceChildren(...O.slice(0,40).map(T=>p("div","record",S(p("strong","",T.target_path||T.name),E(fe(T.size_bytes)),C(gn(T.modified_ms))),S(E(T.name),G(U("preview"),async()=>{let I=await w.request(r+"/configs/backups/read",{query:{name:T.name},signal:o}),_=p("pre","diff",I.raw),Z=ot(I.target_path||T.name,_,q("cancel",()=>Z.close()))}),m?G(U("restore"),async()=>{let I=T.target_path||T.name;if(!await he(U("restoreConfirm",{name:T.name,target:I}),{danger:!0,signal:o}))return;let _=await w.request(r+"/configs/backups/restore",{method:"POST",body:{name:T.name},signal:o});K(U("restored",{path:_.path||I})),await B()},"primary"):""))))}a.append($("",S(p("h2","",U("backupsTitle")),q("refresh",B)),h)),X(B)}return a}var bn={replaySettings:["整局回放配置","Full-round replay settings"],replayHz:["采样频率","Sample rate"],replayKeyframeSecs:["关键帧间隔","Keyframe interval"],replayMaxDisk:["磁盘配额","Disk quota"],replayMaxRounds:["最大保留回合数","Max archived rounds"],saveReplayConfig:["保存并实时生效","Save & apply live"],replayConfigSaved:["回放配置已保存并实时生效","Replay settings saved & applied"],replayStorage:["回放存储占用","Replay storage usage"],storageSummary:["已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}"],storageSummaryNoQuota:["已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}"],chatMessages:["{n} 条聊天","{n} chat"],statSnapshots:["{n} 次状态栏","{n} stats"],deleteReplay:["删除回放","Delete replay"],confirmDeleteReplay:["确定永久删除回放存档 {id} 吗？","Permanently delete replay archive {id}?"],replayDeleted:["已删除回放 {id}","Deleted replay {id}"],unpublishedBadge:["未公开","Private"],adminTrackBadge:["管理轨","Admin"],unlimited:["不限制","Unlimited"],hotReloadConfig:["热更新配置（服主台）","Hot-reload configuration"],hotWatchAuto:["自动监听文件变更","Auto-watch source files"],hotWatchClient:["监听网页前端资源","Watch web client assets"],saveHotReload:["保存热更新配置","Save & apply hot-reload"],hotReloadSaved:["热更新配置已保存并实时生效","Hot-reload configuration updated"],reloadClientNow:["热刷新网页客户端","Reload web client"],hotReloadDisabledHint:["实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。","Hot reload was disabled at boot; enable it and restart to activate live reload."]};function ie(e,t){let r=bn[e];if(!r)return d(e,t);let a=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?a.replace(/\{(\w+)\}/g,(n,l)=>String(t[l]??n)):a}function _t(e,t){return p("label","field",p("span","",ie(e)),t)}function Yr(e,t,r){let o=re("","checkbox");return o.checked=t,o.onchange=()=>r?.(o.checked),p("label","check",o,ie(e))}function Wt(e,t,r=""){return G(ie(e),t,r)}function wt(e,t,r){[...e.options].some(o=>o.value===t)||e.add(new Option(r,t)),e.value=t,e.dispatchEvent(new Event("change",{bubbles:!1}))}function ft(e,t){let r=e.querySelector("input");r&&(r.checked=t)}function Ke(e){return!!e.querySelector("input")?.checked}function yn(e){if(!e||e<1e3)return"";let t=Math.floor(e/1e3),r=Math.floor(t/3600),o=Math.floor(t%3600/60),a=t%60;return r>0?`${r}:${String(o).padStart(2,"0")}:${String(a).padStart(2,"0")}`:`${o}:${String(a).padStart(2,"0")}`}function Kr(e,t,r,o={}){let a=o.instance,n=o.can??(()=>!0),l=n("operate_instance"),i=n("operate_replays"),c=n("manage_replays"),s=n("manage_hot_reload"),u=F(""),f=F(d("waiting")),m=E(""),v=re();v.placeholder=d("bookmarkName"),v.setAttribute("aria-label",v.placeholder),v.maxLength=120;let g=p("div","replay-list",C(d("loading"))),M=p("div","replay-list");M.hidden=!0;let R=p("div","storage-fill");R.style.width="0%";let h=C(d("waiting")),B=E(""),A=p("div","storage-meter",S(p("strong","",ie("replayStorage")),B),p("div","storage-bar",R),h);A.hidden=!0;function O(b){if(!b){A.hidden=!0;return}A.hidden=!1,B.textContent=b.dir||"data/replays";let L=b.max_disk_mib>0?b.max_disk_mib*1024*1024:0,z=L>0?Math.min(100,Math.round(b.total_bytes/L*100)):0;R.style.width=(L>0?Math.max(z,b.total_bytes>0?2:0):0)+"%",R.className="storage-fill"+(z>=90?" full":z>=70?" warn":"");let Q=b.disk_available_bytes!=null?fe(b.disk_available_bytes):"—",de=b.pending_bytes>0?fe(b.pending_bytes):"0 B";h.textContent=L>0?ie("storageSummary",{used:fe(b.total_bytes),quota:fe(L),archives:b.archive_count,pending:de,free:Q}):ie("storageSummaryNoQuota",{used:fe(b.total_bytes),archives:b.archive_count,pending:de,free:Q}),k.hidden=b.pending_count===0}let T=!1,I=()=>{T=!0},_=ye("replayEnabled",a?.replay_enabled??!0,I),Z=ye("replayPublish",a?.replay_publish??!0,I),N=ye("replayIncludeChat",a?.replay_include_chat??!0,I),ne=ye("replayIncludeStatpanel",a?.replay_include_statpanel??!0,I),H=ae([["1","1 Hz"],["2","2 Hz"],["5","5 Hz"],["10","10 Hz"]],String(a?.replay_record_hz??2)),P=ae([["15","15 s"],["30","30 s"],["60","60 s"],["120","120 s"]],String(a?.replay_keyframe_secs??60)),x=ae([["1024","1 GiB"],["2048","2 GiB"],["4096","4 GiB"],["8192","8 GiB"],["16384","16 GiB"],["0",ie("unlimited")]],String(a?.replay_max_disk_mib??4096)),D=ae([["10","10"],["30","30"],["50","50"],["100","100"],["0",ie("unlimited")]],String(a?.replay_max_rounds??50));for(let b of[H,P,x,D])b.addEventListener("change",I);function Y(b){!b||T||(ft(_,b.enabled),ft(Z,b.publish_after_round_end),ft(N,b.include_chat),ft(ne,b.include_statpanel),wt(H,String(b.record_hz),b.record_hz+" Hz"),wt(P,String(b.keyframe_secs),b.keyframe_secs+" s"),wt(x,String(b.max_disk_mib),b.max_disk_mib===0?ie("unlimited"):fe(b.max_disk_mib*1024*1024)),wt(D,String(b.max_rounds),b.max_rounds===0?ie("unlimited"):String(b.max_rounds)),T=!1)}let oe=Wt("saveReplayConfig",async()=>{let b=Ke(_),L=Ke(Z),z=Ke(N),Q=Ke(ne),de=Number(H.value)||5,be=Number(P.value)||15,Te=Number(x.value)||0,xt=Number(D.value)||0;await w.request(e,{method:"PUT",signal:r,body:{replay_enabled:b,replay_publish:L,replay_include_chat:z,replay_include_statpanel:Q,replay_record_hz:de,replay_keyframe_secs:be,replay_max_disk_mib:Te,replay_max_rounds:xt}});try{await w.request(e+"/replay/config",{method:"POST",signal:r,body:{enabled:b,publish_after_round_end:L,include_chat:z,include_statpanel:Q,record_hz:de,keyframe_secs:be,max_disk_mib:Te,max_rounds:xt,apply_now:!0}})}catch(Pe){if(!(Pe instanceof ke)||![404,409,502,503].includes(Pe.status))throw Pe}T=!1,await o.onInstanceUpdated?.(),K(ie("replayConfigSaved")),await Promise.allSettled([ht(),Be()])},"primary"),ue=W(p("h4","",ie("replaySettings")),p("div","toggle-row",_,Z,N,ne),pe(_t("replayHz",H),_t("replayKeyframeSecs",P),_t("replayMaxDisk",x),_t("replayMaxRounds",D)),S(oe)),_e=!1,xe=0,we=!1,Je=!!(a?.hot_reload??!0),Oe=()=>{_e=!0},le=F(d("waiting")),Qe=E(""),Ee=C(ie("hotReloadDisabledHint"));Ee.hidden=!0;let Se=p("pre","diagnostic");Se.hidden=!0;let Ze=ye("flag_hot_reload",a?.hot_reload??!0,Oe),Xe=Yr("hotWatchAuto",a?.hot_reload_watch??!0,Oe),He=Yr("hotWatchClient",!0,Oe),Ce=ae([["250","250 ms"],["500","500 ms"],["1000","1000 ms"],["2000","2000 ms"],["5000","5000 ms"]],String(a?.hot_reload_interval_ms??500));Ce.addEventListener("change",Oe);async function Ne(){if(!(we||r.aborted)){we=!0,xe=Date.now();try{let b=await w.request(e+"/hot-reload/status",{signal:r});if(r.aborted)return;Je=!!b.enabled,le.className="badge "+(b.enabled?b.watch?"ok":"amber":""),le.textContent=b.enabled?d("enabled")+" · "+d("watch")+" "+d(b.watch?"enabled":"disabled"):d("disabled"),Ee.hidden=b.enabled;let L=Array.isArray(b.watched_files)?b.watched_files.length:b.watched_files??0;if(Qe.textContent=[d("watched_files")+" "+L,d("reload_count")+" "+(b.reload_count??0),b.failed_reload_count?d("failed_reload_count")+" "+b.failed_reload_count:"",b.last_reload_ms!=null?d("last_reload_ms")+" "+b.last_reload_ms+" ms":"","rsc#"+(b.rsc_rev??0)+" · client#"+(b.client_rev??0)].filter(Boolean).join(" · "),!_e&&b.enabled){ft(Xe,!!b.watch),typeof b.watch_client=="boolean"&&ft(He,b.watch_client);let Q=b.configured_interval_ms??b.interval_ms;typeof Q=="number"&&Q>0&&wt(Ce,String(Q),Q+" ms"),_e=!1}let z=(b.errors??[]).map(Q=>typeof Q=="string"?Q:JSON.stringify(Q)).filter(Boolean);Se.hidden=!z.length,Se.textContent=z.join(`
`),Ie.hidden=Re.hidden=!b.enabled}catch{if(r.aborted)return;le.className="badge",le.textContent=d("stopped"),Qe.textContent="",Se.hidden=!0,Ie.hidden=Re.hidden=!0}finally{we=!1}}}let Ue=Wt("saveHotReload",async()=>{let b=Ke(Ze),L=Ke(Xe),z=Ke(He),Q=Number(Ce.value)||500;if(await w.request(e,{method:"PUT",signal:r,body:{hot_reload:b,hot_reload_watch:L,hot_reload_interval_ms:Q}}),Je)try{await w.request(e+"/hot-reload/config",{method:"POST",signal:r,body:{watch:L,watch_client:z,interval_ms:Q}})}catch(de){if(!(de instanceof ke)||![404,409,502,503].includes(de.status))throw de}_e=!1,await o.onInstanceUpdated?.(),K(ie("hotReloadSaved")),await Ne()},"primary"),Ie=q("reload",async()=>{await w.request(e+"/hot-reload/trigger",{method:"POST",signal:r,body:{}}),K(d("reload")+" · "+d("done")),await Ne()}),Re=Wt("reloadClientNow",async()=>{await w.request(e+"/hot-reload/reload-client",{method:"POST",signal:r}),K(ie("reloadClientNow")+" · "+d("done")),await Ne()});Ie.hidden=Re.hidden=!0;let kt=p("section","panel stack",p("h3","",ie("hotReloadConfig")),S(le,Qe),Ee,p("div","toggle-row",Ze,Xe,He),pe(_t("hotWatchInterval",Ce)),S(Ue,Ie,Re),Se);function ge(b){return b instanceof Error&&b.message==="warm standby disabled"?d("standbyDisabled"):Ye(b)}let Le=0,je=0,Ve=!1,et=!1,Ge=0,tt;async function Be(){let b=++je;Ge=Date.now();try{let L;try{let z=await w.request(e+"/replay/archives",{signal:r});if(b!==je)return;L=z.items,z.storage&&O(z.storage),z.config&&Y(z.config)}catch(z){if(!(z instanceof ke)||![404,405].includes(z.status))throw z;let Q=await w.request(e+"/replays",{signal:r,wrap:"replays"});if(b!==je)return;L=Array.isArray(Q)?Q:Q.items}if(!Array.isArray(L))throw Error(d("missing"));g.replaceChildren(...L.map(z=>{let Q=String(z.id??z.round_id??z.filename??"").replace(/\.dmrec$/,""),de=Vr(t,z),be=z.published!==!1,Te=tr(Jt(e+"/replay/archives/"+encodeURIComponent(Q)+"/file",w.token?{token:w.token}:void 0)),xt=be?de.download:Te,Pe=p("a","button",d("downloadReplay"));Pe.href=xt,Pe.download=z.filename||Q+".dmrec";let rt=p("a","button",d("watchReplay"));rt.href=be?de.watch:Te,o.embedded&&parent!==window?rt.onclick=$t=>{$t.preventDefault();let St=be?de.download:new URL(Te,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:St,assetBase:t,title:z.map_name||Q},location.origin)}:(rt.target="_blank",rt.rel="noopener noreferrer",be||(rt.hidden=!0)),Pe.target="_blank",Pe.rel="noopener noreferrer";let Jr=c?q("remove",async()=>{if(!await he(ie("confirmDeleteReplay",{id:Q}),{title:"remove",danger:!0,signal:r}))return;let St=await w.request(e+"/replay/delete",{method:"POST",signal:r,body:{id:Q}});St.storage&&O(St.storage),K(ie("replayDeleted",{id:Q})),await Be()},"danger"):"";return S(E(z.round_id??z.id??z.filename),!be&&F(ie("unpublishedBadge"),"amber"),z.admin_track&&F(ie("adminTrackBadge"),""),C(vt(z)),rt,Pe,be&&q("copyReplay",()=>We(de.watch),"text-btn"),Jr)})),L.length||g.append(C(d("none")))}catch(L){b===je&&!r.aborted&&g.replaceChildren(C(L instanceof ke&&L.status===404?d("unpublished"):ge(L)))}}async function ht(){let b=++Le;et=!0;try{let L=await w.request(e+"/replay/status",{signal:r});if(b!==Le)return;if(typeof L.recording!="boolean")throw Error(d("missing"));let z=L.recording;M.hidden=!L.recovered?.length,M.replaceChildren(...(L.recovered??[]).map(Te=>S(F(".recovered.dmrec","ok"),E(Te.name),C(vt(Te))))),f.className="badge "+(z?"ok":""),f.textContent=d(z?"recording":"idle");let Q=L.ticks??L.total_ticks,de=L.bytes??L.bytes_written??L.size_bytes,be=yn(L.duration_ms);m.textContent=[Q!=null?Q+" ticks":tt!=null?d("roundTick",{n:tt}):"— ticks",be,de==null?"— B":fe(de),L.chat_count?ie("chatMessages",{n:L.chat_count}):"",L.stat_snapshots?ie("statSnapshots",{n:L.stat_snapshots}):"",L.dropped&&d("replayDropped",{n:L.dropped})].filter(Boolean).join(" · "),y.hidden=!i,y.textContent=d(z?"stopReplay":"startReplay"),ee.hidden=!z||!i,L.config&&Y(L.config),L.storage&&O(L.storage)}catch(L){if(b!==Le||r.aborted)return;M.hidden=!0,f.className="muted",f.textContent=ge(L),m.textContent="",y.hidden=ee.hidden=!0}finally{b===Le&&(et=!1)}}async function Fe(b,L){if(!Ve){Ve=te.inert=!0,++Le;try{let z=await w.request(e+"/"+b,{method:"POST",signal:r,body:L});L&&(v.value=""),(b==="replay/stop"||b==="replay/recover")&&X(Be),K(z.message||d("roundQueued")),(b==="replay/start"||b==="replay/stop")&&await new Promise(Q=>setTimeout(Q,250))}catch(z){r.aborted||K(ge(z),!0)}finally{r.aborted||await ht(),Ve=te.inert=!1}}}let y=q("startReplay",()=>Fe(ee.hidden?"replay/start":"replay/stop")),k=q("recoverPartial",()=>Fe("replay/recover"));k.hidden=!0;let V=q("addBookmark",()=>{if(v.value.trim())return Fe("replay/bookmark",{label:v.value.trim()});v.focus()});v.onkeydown=b=>{b.key==="Enter"&&!b.isComposing&&V.click()};let ee=S(v,V);ee.classList.add("bookmark"),y.hidden=ee.hidden=!0,ue.hidden=!c,kt.hidden=!s;let te=W(S(C(d("standby")),u,l&&q("warmNext",()=>Fe("prewarm-next-round"),"primary")),S(C(d("liveReplay")),f,m,y,c&&k,ee)),se=W($("roundControls",te,A,ue,S(p("h4","",d("archives")),q("refresh",Be,"text-btn")),M,g),kt,Mt(e,r));function ce(b){let L=b?.raw_status?.warm_standby_bytes;tt=b?.tick;let z=Ur(b?.raw_status);u.textContent=d(z)+(L?" · "+fe(L):""),u.className="badge "+(z==="warming"?"amber":/ready/i.test(z)?"ok":""),!Ve&&!et&&X(ht),Date.now()-Ge>3e4&&X(Be),Date.now()-xe>5e3&&X(Ne)}return{card:se,update:ce}}document.head.append(p("style","",rr));nt.tools={access:wr,atelier:zr,developer:Fr,liveOps:$r,roundControls:Kr,demoTransport:vr};})();
