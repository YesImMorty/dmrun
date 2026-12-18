"use strict";(()=>{var Rn=Object.defineProperty;var Dn=(e,t)=>{for(var n in t)Rn(e,n,{get:t[n],enumerable:!0})};function we(e){let t=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(t)&&!/^[a-z]:/i.test(t))return t;let n=t.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(n.startsWith("//")?"/":"")+n.replace(/\/{2,}/g,"/")}var Xt=`brand|DMRun Studio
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
platformHistory|最近更新记录|Recent update events|最近更新紀錄`;var vt=["zh-Hans","zh-Hant","en","ja","ko","ru","es"],en={"zh-Hans":"简体中文","zh-Hant":"繁體中文",en:"English",ja:"日本語",ko:"한국어",ru:"Русский",es:"Español"};function Nt(e,t="zh-Hans"){let n=(e??"").trim().toLowerCase().replace(/_/g,"-");if(/^zh-(?:hant|tw|hk|mo)/.test(n))return"zh-Hant";if(/^zh/.test(n))return"zh-Hans";for(let[r,a]of[[/^en/,"en"],[/^(?:ja|jp)/,"ja"],[/^(?:ko|kr)/,"ko"],[/^ru/,"ru"],[/^es/,"es"]])if(r.test(n))return a;return t}var Me=Object.fromEntries(vt.map(e=>[e,Object.create(null)]));Me.zh=Me["zh-Hans"];for(let e of Xt.split(`
`)){let[t,n,r,a,...s]=e.split("|");Me.zh[t]=n,Me.en[t]=r||n,Me["zh-Hant"][t]=a||n,vt.slice(3).forEach((d,u)=>Me[d][t]=s[u]||Me.en[t])}var _e="zh-Hans";function yt(e){_e=Nt(e)}function o(e,t={}){return(Me[_e][e]??Me.en[e]??e).replace(/\{(\w+)\}/g,(n,r)=>String(t[r]??n))}function rt(e,t={}){let[n,r]=e.split("?"),a=new URLSearchParams(r);for(let[d,u]of Object.entries(t))u!==void 0&&a.set(d,String(u));let s=a.toString();return(n.startsWith("/api/v1/")?n:"/api/v1/"+n.replace(/^\/+/,""))+(s?"?"+s:"")}function We(e,t=b.bridgeToken){if(!t||e.includes("dmrun_tok="))return e;let[n,r]=e.split("#");return n+(n.includes("?")?"&":"?")+"dmrun_tok="+encodeURIComponent(t)+(r!==void 0?"#"+r:"")}function tn(e,t=""){return rt("instances/"+encodeURIComponent(e)+"/logs/stream",{token:t||void 0,dmrun_tok:b.bridgeToken||void 0})}function nn(e,t=""){return rt("atelier/dmi/image",{path:we(e),token:t||void 0,dmrun_tok:b.bridgeToken||void 0})}var ke=class extends Error{status;detail;constructor(t,n,r){super(r?`${n}: ${r}`:n),this.status=t,this.detail=r}},b={session:0,token:"",bridgeToken:"",demo:void 0,onUnauthorized:()=>{},worldDraft:void 0,async request(e,t={}){let{method:n="GET",query:r,body:a,signal:s,wrap:d}=t,u=this.session;s?.throwIfAborted();let m;if(this.demo)m=this.demo(e,t);else{let i=await fetch(rt(e,r),{method:n,signal:s,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...a&&{"Content-Type":"application/json"},...this.token&&{Authorization:"Bearer "+this.token},...this.bridgeToken&&{"X-DMRun-Token":this.bridgeToken}},body:a?JSON.stringify(a):void 0});if(s?.throwIfAborted(),u!==b.session)throw new DOMException("Stale session","AbortError");i.status===401&&this.onUnauthorized();let v=await i.text();if(s?.throwIfAborted(),u!==b.session)throw new DOMException("Stale session","AbortError");try{m=v?JSON.parse(v):{}}catch{throw new ke(i.status,i.ok?o("error"):"HTTP "+i.status)}if(!i.ok||m?.ok===!1&&!t.allowFailure){let k=String(m?.error??m?.message??"HTTP "+i.status),y=typeof m?.detail=="string"&&m.detail.trim()?m.detail.trim():void 0;throw new ke(i.status,k,y)}}let p=m?.data??m;return d&&p&&typeof p=="object"&&d in p?p[d]:p}};var Ee={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var Ut={};Dn(Ut,{action:()=>Q,area:()=>kt,badge:()=>q,btn:()=>L,copy:()=>Ct,el:()=>c,enhanceSelect:()=>it,field:()=>V,form:()=>Le,grid:()=>Ce,iconButton:()=>St,input:()=>z,installCustomSelectObserver:()=>_t,modal:()=>Se,mono:()=>G,muted:()=>R,numeric:()=>qe,panel:()=>he,poll:()=>Re,report:()=>at,row:()=>U,run:()=>ye,scoped:()=>Ye,segment:()=>st,select:()=>pe,stack:()=>se,svg:()=>Ie,toast:()=>te,toggle:()=>Pe});var wt="http://www.w3.org/2000/svg",$e="dm-cselect-native",It="dm-cselect-trigger",On="dm-cselect-menu",Nn=["flex","width","minWidth","maxWidth"],In=["disabled","hidden","class","title","aria-label","aria-labelledby","aria-describedby","style","lang","id","multiple","size","data-native-select","label","selected"],Pn=0,Pt=new WeakSet,ot=new WeakMap,Ke=new WeakMap,rn=new WeakMap;function an(e){return!!e&&e.nodeType===1}function Hn(e){return an(e)&&e.tagName==="SELECT"}function Bt(e){return!!(!e||e.tagName!=="SELECT"||typeof e.options>"u"||e.multiple||Number(e.size)>1||e.dataset?.nativeSelect==="true")}function Bn(e){let n=e.ownerDocument?.defaultView?.HTMLSelectElement?.prototype??Object.getPrototypeOf(e);if(!n)return{};let r=rn.get(n);if(r)return r;let a=Object.getOwnPropertyDescriptor(n,"value"),s=Object.getOwnPropertyDescriptor(n,"selectedIndex"),d={valueDesc:a,indexDesc:s};if(rn.set(n,d),a?.get&&a?.set)try{Object.defineProperty(n,"value",{configurable:!0,enumerable:a.enumerable??!0,get(){return a.get.call(this)},set(u){a.set.call(this,u);let m=ot.get(this);m&&(m.syncLabel(),m.isOpen()&&m.syncMenuSelection())}})}catch{}if(s?.get&&s?.set)try{Object.defineProperty(n,"selectedIndex",{configurable:!0,enumerable:s.enumerable??!0,get(){return s.get.call(this)},set(u){s.set.call(this,u);let m=ot.get(this);m&&(m.syncLabel(),m.isOpen()&&m.syncMenuSelection())}})}catch{}return d}function Un(e){let t=e.createElementNS(wt,"svg");t.setAttribute("viewBox","0 0 12 12"),t.setAttribute("width","12"),t.setAttribute("height","12"),t.setAttribute("fill","none"),t.setAttribute("stroke","currentColor"),t.setAttribute("stroke-width","1.65"),t.setAttribute("stroke-linecap","round"),t.setAttribute("stroke-linejoin","round"),t.setAttribute("aria-hidden","true");let n=e.createElementNS(wt,"path");return n.setAttribute("d","M2.5 4.25 6 7.75 9.5 4.25"),t.appendChild(n),t}function Wn(e){let t=e.createElementNS(wt,"svg");t.setAttribute("viewBox","0 0 14 14"),t.setAttribute("width","13"),t.setAttribute("height","13"),t.setAttribute("fill","none"),t.setAttribute("stroke","currentColor"),t.setAttribute("stroke-width","2"),t.setAttribute("stroke-linecap","round"),t.setAttribute("stroke-linejoin","round"),t.setAttribute("aria-hidden","true");let n=e.createElementNS(wt,"path");return n.setAttribute("d","M2.5 7.4 5.5 10.4 11.5 3.8"),t.appendChild(n),t}function Ht(e){return e?(e.label||e.textContent||"").trim():""}function qn(e){let t=e.ownerDocument??document,n=t.defaultView??(typeof window<"u"?window:null),a=`dm-cselect-menu-${++Pn}`,{valueDesc:s,indexDesc:d}=Bn(e),u=()=>d?.get?Number(d.get.call(e)):e.selectedIndex,m=()=>s?.get?String(s.get.call(e)):e.value,p=(l,_)=>{let A=u(),D=m();return s?.set?s.set.call(e,l.value):e.value=l.value,u()!==_&&(d?.set?d.set.call(e,_):e.selectedIndex=_),u()!==A||m()!==D},i=t.createElement("button");i.type="button",i.className=It,i.setAttribute("aria-haspopup","listbox"),i.setAttribute("aria-expanded","false");let v=t.createElement("span");v.className="dm-cselect-label";let k=t.createElement("span");k.className="dm-cselect-caret",k.setAttribute("aria-hidden","true"),k.appendChild(Un(t)),i.append(v,k);let y=!1,g=null,C=null,h=[],f=-1,S=null,M=null,T=!1,F=!1,E=!1,I="",X,be=()=>{I="",X!==void 0&&(clearTimeout(X),X=void 0)},ce=()=>{let l=u();if(l>=0&&l<e.options.length)return e.options[l]??null;let _=m();for(let A=0;A<e.options.length;A++){let D=e.options[A];if(D&&D.value===_)return D}return e.options[0]??null},re=()=>{let l=ce();v.textContent=Ht(l);let _=l?.getAttribute("lang");_?v.setAttribute("lang",_):v.removeAttribute("lang")},xe=()=>{let l=[It];e.classList&&e.classList.forEach(A=>{A&&A!==$e&&A!==It&&l.push(A)});let _=l.join(" ");i.className!==_&&(i.className=_),i.disabled=!!e.disabled,i.hidden=!!e.hidden,i.title=e.title||"",e.id?i.dataset.selectId=e.id:delete i.dataset.selectId;for(let A of["aria-label","aria-labelledby","aria-describedby"]){let D=e.getAttribute(A);D!==null?i.setAttribute(A,D):i.removeAttribute(A)}for(let A of Nn){let D=e.style?.[A]??"";i.style[A]!==D&&(i.style[A]=D)}y&&(i.disabled||i.hidden)&&w(!1)},Y=()=>{if(!F){F=!0;try{e.classList.contains($e)||e.classList.add($e),e.tabIndex!==-1&&(e.tabIndex=-1),e.getAttribute("aria-hidden")!=="true"&&e.setAttribute("aria-hidden","true")}finally{F=!1}}},le=()=>{if(!y||!g)return;let l=u();for(let _=0;_<h.length;_++){let A=h[_],D=A.index===l;A.button.setAttribute("aria-selected",String(D)),A.button.classList.toggle("is-selected",D)}},oe=(l,_=!0)=>{if(l<0||l>=h.length){f>=0&&f<h.length&&h[f].button.classList.remove("is-active"),f=-1,i.removeAttribute("aria-activedescendant");return}f>=0&&f<h.length&&f!==l&&h[f].button.classList.remove("is-active"),f=l;let A=h[l];A.button.classList.add("is-active"),i.setAttribute("aria-activedescendant",A.button.id),_&&typeof A.button.scrollIntoView=="function"&&A.button.scrollIntoView({block:"nearest"})},W=(l,_)=>{let A=h.length;if(A===0)return-1;let D=l;for(;D>=0&&D<A;){if(!h[D].disabled)return D;D+=_}return-1},B=()=>W(0,1),H=()=>W(h.length-1,-1),$=(l,_=!0)=>{if(l.disabled)return;let A=p(l.option,l.index);if(re(),w(_),A){let D=n?.Event??Event;e.dispatchEvent(new D("input",{bubbles:!0})),e.dispatchEvent(new D("change",{bubbles:!0}))}},ie=()=>{if(!g)return;g.replaceChildren(),h=[];let l=u(),_=0,A=(D,P,K)=>{if(P.hidden)return;let ae=!!(K||P.disabled),N=Ht(P),J=P.index,j=t.createElement("button");j.type="button",j.id=`${a}-opt-${_++}`,j.className="dm-cselect-option",j.setAttribute("role","option"),j.dataset.value=P.value;let de=J===l;j.setAttribute("aria-selected",String(de)),de&&j.classList.add("is-selected"),j.tabIndex=-1,ae&&(j.disabled=!0,j.setAttribute("aria-disabled","true")),P.title&&(j.title=P.title);let ue=P.getAttribute("lang");ue&&j.setAttribute("lang",ue);let Ae=t.createElement("span");Ae.className="dm-cselect-option-label",Ae.textContent=N;let ve=t.createElement("span");ve.className="dm-cselect-check",ve.setAttribute("aria-hidden","true"),ve.appendChild(Wn(t)),j.append(Ae,ve);let Zt=h.length,nt={option:P,button:j,index:J,disabled:ae,label:N};h.push(nt),j.addEventListener("pointerenter",()=>{ae||oe(Zt,!1)}),j.addEventListener("pointerdown",Ue=>{Ue.preventDefault()}),j.addEventListener("click",Ue=>{Ue.preventDefault(),Ue.stopPropagation(),$(nt,!0)}),D.appendChild(j)};for(let D=0;D<e.children.length;D++){let P=e.children[D];if(P)if(P.tagName==="OPTGROUP"){let K=P;if(K.hidden)continue;let ae=t.createElement("div");if(ae.className="dm-cselect-group",ae.setAttribute("role","presentation"),K.label){let N=t.createElement("div");N.className="dm-cselect-group-label",N.setAttribute("role","presentation"),N.textContent=K.label,ae.appendChild(N)}for(let N=0;N<K.children.length;N++){let J=K.children[N];J&&J.tagName==="OPTION"&&A(ae,J,!!K.disabled)}ae.childElementCount>0&&g.appendChild(ae)}else P.tagName==="OPTION"&&A(g,P,!1)}},x=()=>{if(!g||!y)return;let l=i.getBoundingClientRect(),_=n?.innerWidth||t.documentElement.clientWidth||1024,A=n?.innerHeight||t.documentElement.clientHeight||768;if(l.bottom<0||l.top>A||l.width===0&&l.height===0){w(!1);return}let D=4,P=8,K=260,ae=Math.min(Math.max(l.width,120),Math.max(120,_-P*2));g.style.minWidth=`${Math.round(ae)}px`,g.style.maxWidth=`${Math.max(120,_-P*2)}px`,g.style.maxHeight=`${K}px`,g.style.left="0px",g.style.top="0px";let N=g.getBoundingClientRect(),J=Math.min(Math.max(N.width||ae,ae),Math.max(120,_-P*2)),j=Math.min(Math.max(g.scrollHeight+2,N.height||0),K),de=l.left;de+J>_-P&&(de=_-P-J),de=Math.max(P,de);let ue=A-l.bottom-D-P,Ae=l.top-D-P,ve=ue<j&&Ae>ue,nt=Math.max(72,Math.min(K,Math.floor(ve?Ae:ue)));g.style.maxHeight=`${nt}px`,g.dataset.placement=ve?"top":"bottom";let Ue=Math.min(j,nt),Ot=ve?l.top-D-Ue:l.bottom+D;Ot=Math.max(P,Math.min(A-P-Ue,Ot));let ht=Math.round(de),bt=Math.round(Ot);if(g.style.left=`${ht}px`,g.style.top=`${bt}px`,C===t.body)return;let ze=g.getBoundingClientRect();Number.isFinite(ze.left)&&Number.isFinite(ze.top)&&(Math.abs(ze.left-ht)>1||Math.abs(ze.top-bt)>1)&&(g.style.left=`${Math.round(ht-(ze.left-ht))}px`,g.style.top=`${Math.round(bt-(ze.top-bt))}px`)},w=(l=!1)=>{y&&(y=!1,be(),Ke.get(t)===gt&&Ke.delete(t),S?.abort(),S=null,g&&(g.remove(),g=null),C=null,h=[],f=-1,i.setAttribute("aria-expanded","false"),i.removeAttribute("aria-controls"),i.removeAttribute("aria-activedescendant"),l&&i.isConnected&&!i.disabled&&!i.hidden&&i.focus({preventScroll:!0}))},O=(l="selected")=>{if(i.disabled||i.hidden||!i.isConnected)return;let _=Ke.get(t);if(_&&_!==gt&&_.close(!1),y){x();return}g=t.createElement("div"),g.id=a,g.className=On,g.setAttribute("role","listbox");let A=i.getAttribute("aria-label");A&&g.setAttribute("aria-label",A);let D=i.getAttribute("aria-labelledby");if(D&&g.setAttribute("aria-labelledby",D),ie(),h.length===0){g=null;return}if(C=e.closest("dialog[open]")??t.body,!C){g=null;return}if(y=!0,Ke.set(t,gt),g.style.visibility="hidden",C.appendChild(g),i.setAttribute("aria-expanded","true"),i.setAttribute("aria-controls",a),x(),!y||!g)return;g.style.visibility="";let P=u(),K=-1;l==="first"?K=B():l==="last"?K=H():(K=h.findIndex(de=>de.index===P&&!de.disabled),K<0&&(K=B())),oe(K,!0);let ae=n?.AbortController??AbortController;S=new ae;let{signal:N}=S;t.addEventListener("pointerdown",de=>{let ue=de.target;if(!ue||g?.contains(ue)||i===ue||i.contains(ue))return;let Ae=e.labels;if(Ae){for(let ve=0;ve<Ae.length;ve++)if(Ae[ve]?.contains(ue))return}w(!1)},{capture:!0,signal:N}),n?.addEventListener("blur",()=>w(!1),{signal:N});let J,j=()=>{J!==void 0||!n||(J=n.requestAnimationFrame(()=>{J=void 0,x()}))};N.addEventListener("abort",()=>{J!==void 0&&n?.cancelAnimationFrame(J)},{once:!0}),n?.addEventListener("resize",j,{passive:!0,signal:N}),t.addEventListener("scroll",de=>{let ue=de.target;ue&&g&&(ue===g||g.contains(ue))||j()},{capture:!0,passive:!0,signal:N}),C.tagName==="DIALOG"&&C.addEventListener("cancel",de=>{y&&(de.preventDefault(),w(!0))},{signal:N})},ee=l=>{let _=l.toLowerCase();I+=_,X!==void 0&&clearTimeout(X),X=setTimeout(()=>{I="",X=void 0},650);let A=I.length>1&&[...I].every(N=>N===_),D=A?_:I,P=y?h.map((N,J)=>({pos:J,label:N.label.toLowerCase(),disabled:N.disabled})):Array.from(e.options).filter(N=>!N.hidden).map(N=>({pos:N.index,label:Ht(N).toLowerCase(),disabled:!!(N.disabled||N.parentElement?.tagName==="OPTGROUP"&&N.parentElement.disabled)}));if(P.length===0)return-1;let K=y?f:P.findIndex(N=>N.pos===u()),ae=A||D.length===1?(K+1)%P.length:Math.max(0,K);for(let N=0;N<P.length;N++){let J=P[(ae+N)%P.length];if(!J.disabled&&J.label.startsWith(D))return J.pos}return-1},ge=l=>{if(y&&!(l.isComposing||l.keyCode===229)){if(l.key==="Escape"){l.preventDefault(),l.stopImmediatePropagation(),w(!0);return}if(l.key==="Tab"){w(!1);return}if(l.key==="ArrowDown"){l.preventDefault(),l.stopPropagation();let _=f<0?B():W(f+1,1);_>=0&&oe(_,!0);return}if(l.key==="ArrowUp"){l.preventDefault(),l.stopPropagation();let _=f<0?H():W(f-1,-1);_>=0&&oe(_,!0);return}if(l.key==="Home"||l.key==="PageUp"){l.preventDefault(),l.stopPropagation();let _=B();_>=0&&oe(_,!0);return}if(l.key==="End"||l.key==="PageDown"){l.preventDefault(),l.stopPropagation();let _=H();_>=0&&oe(_,!0);return}if(l.key==="Enter"||l.key===" "&&I===""){l.preventDefault(),l.stopPropagation(),f>=0&&f<h.length?$(h[f],!0):w(!0);return}if(l.key.length===1&&!l.ctrlKey&&!l.metaKey&&!l.altKey){l.preventDefault(),l.stopPropagation();let _=ee(l.key);_>=0&&oe(_,!0)}}};i.addEventListener("pointerdown",()=>{E=!0,queueMicrotask(()=>{E=!1})}),i.addEventListener("click",l=>{l.preventDefault(),l.stopPropagation(),!i.disabled&&(i.focus({preventScroll:!0}),y?w(!0):O("selected"))}),i.addEventListener("keydown",l=>{if(!y&&!(l.isComposing||l.keyCode===229)&&!i.disabled){if(l.key==="ArrowDown"){l.preventDefault(),l.stopPropagation(),O("selected");return}if(l.key==="ArrowUp"){l.preventDefault(),l.stopPropagation(),O("selected");return}if(l.key==="Home"){l.preventDefault(),l.stopPropagation(),O("first");return}if(l.key==="End"){l.preventDefault(),l.stopPropagation(),O("last");return}if(l.key==="Enter"||l.key===" "&&I===""){l.preventDefault(),l.stopPropagation(),O("selected");return}if(l.key.length===1&&!l.ctrlKey&&!l.metaKey&&!l.altKey){l.preventDefault(),l.stopPropagation();let _=ee(l.key);if(_>=0&&_<e.options.length){let A=e.options[_];if(A&&!A.disabled){let D=p(A,_);if(re(),D){let P=n?.Event??Event;e.dispatchEvent(new P("input",{bubbles:!0})),e.dispatchEvent(new P("change",{bubbles:!0}))}}}}}}),e.addEventListener("click",l=>{e.classList.contains($e)&&(E||(l.preventDefault(),l.stopPropagation(),!(i.disabled||!i.isConnected)&&(i.focus({preventScroll:!0}),y?w(!0):O("selected"))))}),e.addEventListener("focus",()=>{e.classList.contains($e)&&i.isConnected&&!i.disabled&&!i.hidden&&i.focus({preventScroll:!0})}),e.addEventListener("change",()=>{re(),le()}),e.addEventListener("input",()=>{re(),le()});let Te=n?.MutationObserver??(typeof MutationObserver<"u"?MutationObserver:void 0),ft=()=>{if(Bt(e)){Dt();return}if(Y(),xe(),re(),y)if(ie(),h.length===0)w(!1);else{x();let l=u(),_=h.findIndex(A=>A.index===l&&!A.disabled);oe(_>=0?_:B(),!1)}};Te&&(M=new Te(()=>{F||ft()}));let Mn=()=>{T||!M||(T=!0,M.observe(e,{childList:!0,subtree:!0,characterData:!0,attributes:!0,attributeFilter:In}))},Qt=()=>{!T||!M||(T=!1,M.disconnect?.())},En=()=>{if(Bt(e)){Dt();return}let l=e.parentNode;if(!l){re();return}Y(),xe(),re(),e.nextSibling!==i&&l.insertBefore(i,e.nextSibling),Mn()},Ln=()=>{w(!1),Qt(),i.remove()},Dt=()=>{w(!1),Qt(),i.remove(),F=!0;try{e.classList.remove($e),e.tabIndex===-1&&e.removeAttribute("tabindex"),e.getAttribute("aria-hidden")==="true"&&e.removeAttribute("aria-hidden")}finally{F=!1}},gt={select:e,trigger:i,labelEl:v,isOpen:()=>y,mount:En,unmount:Ln,demote:Dt,syncAll:ft,syncLabel:re,syncMenuSelection:le,open:O,close:w,handleOpenKeydown:ge};return gt}function it(e){if(!e||e.tagName!=="SELECT")return;let t=ot.get(e);if(Bt(e)){t?.demote();return}let n=t??qn(e);t||ot.set(e,n),n.mount()}function on(e,t){if(an(e)){if(Hn(e)){t.add(e);return}if(typeof e.querySelectorAll=="function"){let n=e.querySelectorAll("select");for(let r=0;r<n.length;r++){let a=n[r];a&&a.tagName==="SELECT"&&t.add(a)}}}}function _t(e=typeof document<"u"?document:void 0){if(!e||!e.documentElement)return()=>{};if(Pt.has(e))return()=>{};Pt.add(e);let t=e.defaultView??(typeof window<"u"?window:null);if(typeof e.querySelectorAll=="function"){let s=e.querySelectorAll("select");for(let d=0;d<s.length;d++)it(s[d])}let n=s=>{let d=Ke.get(e);d&&d.handleOpenKeydown(s)};t?.addEventListener("keydown",n,{capture:!0});let r=t?.MutationObserver??(typeof MutationObserver<"u"?MutationObserver:void 0),a=null;return r&&(a=new r(s=>{let d=new Set,u=new Set;for(let m=0;m<s.length;m++){let p=s[m];if(p){for(let i=0;i<p.addedNodes.length;i++)on(p.addedNodes[i],d);for(let i=0;i<p.removedNodes.length;i++)on(p.removedNodes[i],u)}}for(let m of u)m.isConnected||ot.get(m)?.unmount();for(let m of d)m.isConnected&&it(m)}),a.observe(e.documentElement,{childList:!0,subtree:!0})),()=>{a?.disconnect?.(),t?.removeEventListener("keydown",n,{capture:!0}),Ke.get(e)?.close(!1),Pt.delete(e)}}function c(e,t="",...n){let r=document.createElement(e);t&&(r.className=t);for(let a of n)a!=null&&a!==!1&&r.append(a instanceof Node?a:String(a));return r}function Ie(e,t,...n){let r=document.createElementNS("http://www.w3.org/2000/svg",e);for(let a in t)r.setAttribute(a,t[a]);return r.append(...n),r}var U=(...e)=>c("div","row",...e),se=(...e)=>c("div","stack",...e),G=e=>c("span","mono",String(e??"—")),R=e=>c("small","muted",e),q=(e,t="")=>c("span","badge "+t,e),he=(e,...t)=>c("section","panel stack",c("h3","",o(e)),...t);function te(e,t=!1){let n=c("div","toast "+(t?"bad":""),e);n.setAttribute("role",t?"alert":"status"),document.getElementById("toasts")?.append(n),setTimeout(()=>n.remove(),5500)}function at(e){e instanceof DOMException&&e.name==="AbortError"||te(e instanceof Error?e.message:String(e),!0)}function ye(e){Promise.resolve().then(e).catch(at)}function Q(e,t,n=""){let r=c("button",n,e);return r.type="button",r.onclick=async()=>{if(!r.disabled){r.disabled=!0;try{await t()}catch(a){at(a)}finally{r.disabled=!1}}},r}var L=(e,t,n="")=>Q(o(e),t,n);function z(e="",t="text"){let n=c("input");return n.type=t,n.value=e,n}function qe(e,t=0,n){let r=z(String(e),"number");return r.min=String(t),n!==void 0&&(r.max=String(n)),r}function kt(e){let t=c("textarea","mono");return t.value=e,t.spellcheck=!1,t}function pe(e,t){let n=c("select");for(let r of e){let[a,s]=typeof r=="string"?[r,o(r)]:r;n.add(new Option(s,a))}return t!==void 0&&(n.value=t),it(n),n}function V(e,t){return c("label","field",c("span","",o(e)),t)}function Pe(e,t,n){let r=z("","checkbox");return r.checked=t,r.onchange=()=>n?.(r.checked),c("label","check",r,o(e))}function Se(e,...t){let n=c("dialog","dialog"),r=c("h2","",o(e));return r.id="dialog-"+ ++Vn,n.setAttribute("aria-labelledby",r.id),n.append(c("div","dialog-head",r,St("×","close",()=>n.close())),...t.filter(a=>a instanceof Node||typeof a=="string")),n.onclose=()=>n.remove(),document.body.append(n),n.showModal(),n}var Vn=0;function St(e,t,n){let r=Q(e,n,"icon");return r.title=o(t),r.setAttribute("aria-label",o(t)),r}async function Ct(e,t){if(navigator.clipboard?.writeText)await navigator.clipboard.writeText(e);else{let n=c("textarea");n.value=e;let r=document.activeElement;n.readOnly=!0,n.style.cssText="position:fixed;inset:0;opacity:0;pointer-events:none",(t??r?.closest("dialog[open]")??document.body).append(n);try{if(n.focus({preventScroll:!0}),n.select(),document.activeElement!==n||n.selectionStart!==0||n.selectionEnd!==n.value.length||!document.execCommand("copy"))throw Error(o("error"))}finally{n.remove(),r instanceof HTMLElement&&r.focus({preventScroll:!0})}}te(o("copied"))}function Le(e,t,n){let r=c("button","primary",o(e));r.type="submit";let a=c("form","stack",...t,c("div","actions",r));return a.onsubmit=async s=>{if(s.preventDefault(),!r.disabled){r.disabled=!0;try{await n()}catch(d){at(d)}finally{r.disabled=!1}}},a}function st(e,t,n){return c("div","segments",...e.map(r=>{let a=L(r,()=>n(r),t===r?"selected":"");return a.setAttribute("aria-pressed",String(r===t)),a}))}var Ce=(...e)=>c("div","form-grid",...e);function Re(e,t,n){if(e.aborted)return;let r=!1,a=setInterval(async()=>{if(!(r||document.hidden)){r=!0;try{await n()}catch(s){at(s)}finally{r=!1}}},t);e.addEventListener("abort",()=>clearInterval(a),{once:!0})}function Ye(e){let t=new AbortController,n=()=>t.abort();return e.aborted?n():e.addEventListener("abort",n,{once:!0,signal:t.signal}),t}function Ve(e){return e.state==="orphaned"||e.deployment?.phase==="interrupted"||e.deployment?.blocked==="rollback_blocked"}function Fe(e,t=Date.now()){let n=e.telemetry;if(Ve(e)||!n||n.online!==!0||!Number.isSafeInteger(n.sampled_at_ms)||n.sampled_at_ms<=0)return;let r=t-n.sampled_at_ms;if(!(!Number.isSafeInteger(n.players)||n.players<0||r>15e3||r<-3e4))return n}function xt(e){if(!e||!Number.isFinite(e))return"—";let t=new Date(e);return t.toDateString()===new Date().toDateString()?t.toLocaleTimeString(_e):t.toLocaleString(_e,{dateStyle:"short",timeStyle:"short"})}function Wt(e,t,n){let r=c("div","revision",R(o(e)),G(t?.slice(0,9)),n&&R("SHA-256 · "+n.slice(0,10)));return r.title=[t,n].filter(Boolean).join(`
`),r}function sn(e,t){let n=t.runtime,r=n.deployment,a=Fe(n),s=(a?.save_warnings??0)>0,d=Ve(n),u=r?.phase==="waiting"?"pendingDeploy":r?.phase,m=s?"volatile_saves":!a&&r?.phase==="waiting"&&["players","confirming","handshake"].includes(r.blocked??"")?"probe_missing":r?.blocked,p=c("div","revisions",Wt("currentVer",n.git_commit,r?.active_sha256),Wt("candidateVer",r?.candidate_commit,r?.candidate_sha256),Wt("previousVer",n.previous_commit,r?.previous_sha256)),i=U(c("h3","",o("release")),u&&q(o(u),/failed|interrupted/.test(u)?"bad":m?"amber":"ok"),m&&c("span",s?"bad":"muted",o(m==="players"?"occupied":/^(busy|changed|expired)$/.test(m)?"drain_deferred":m==="probe_missing"?"outdated":m))),v=n.next_pull_at_ms??(n.last_pull_at_ms&&t.auto_pull_interval_mins?n.last_pull_at_ms+t.auto_pull_interval_mins*6e4:void 0);if(e.replaceChildren(i,p,c("div","release-foot",R(o("lastOK")+" · "+xt(r?.last_success_ms)),R(o("lastPull")+" · "+xt(n.last_pull_at_ms)),!!t.auto_pull_interval_mins&&R(o("nextPull")+" · "+xt(v)))),d||u==="prepared_offline"){let C=c("div","release-guidance",o(d?"reviewGuide":"preparedGuide"));C.setAttribute("role","status"),e.append(C),!d&&t.no_cache&&e.append(R(o("noCacheNotice")))}if(!a){n.state==="running"&&!d&&m!=="probe_missing"&&e.append(q(o("outdated"),"amber"));return}let k=a.round,y=U(q(o("players")+" · "+a.players,"ok"),q(o("saveWarnings")+" · "+(a.save_warnings??"—"),s?"bad":""),q(o("errorsSinceBoot")+" · "+(a.runtime_errors??"—"),a.runtime_errors?"amber":""),R(o("sampleAt")+" · "+xt(a.sampled_at_ms)));if(e.append(y),!k)return;let g=c("div","round-windows");for(let C of["fast_init","first","second","steady"]){let h=k[C],f=C==="first"?"0–60 s":C==="second"?"60–120 s":o(C),S=h?.ticks>0&&[h.ticks,h.overruns,h.max_ms,h.input_wait_ms].every(Number.isFinite)?h.ticks:0,M=c("meter");M.max=S||1,M.value=S?h.overruns:0,M.setAttribute("aria-label",f+" · "+o("overBudget")),g.append(c("div","window"+(M.value?" slow":""),c("strong","",f),G(S?h.overruns+" / "+S:"—"),M,R(o("slowest")+" · "+(S?h.max_ms.toFixed(1)+" ms":"—")),R(o("maxInput")+" · "+(S?h.input_wait_ms.toFixed(1)+" ms":"—"))))}e.append(U(c("h3","",o("roundHealth")),R(o("overBudget")+" / Tick"),k.first_view_ms>0&&R(o("firstView")+" · "+Math.round(k.first_view_ms)+" ms")),g)}var Fn=["operator","developer","atelier"];function qt(e,t){let n=Q("",t,"fleet-card"),r=Fe(e.runtime);return n.append(c("span","dot "+(e.runtime.state==="running"&&r?.ready!==!1&&r?"live":"")),se(c("strong","",e.name),Ve(e.runtime)&&q(o("interrupted"),"amber"),G(e.branch+" · "+(e.runtime.git_commit?.slice(0,7)??"—")+" · :"+e.http_port)),c("span","fleet-count",G(r?.players),R(o("players")))),n}function dt(e){return se(...Object.keys(Ee).map((t,n)=>{let r=Q("",()=>e.create(t),"template");return r.append(c("span","template-icon",["⌘","◇","+"][n]),se(c("strong","",o(t)),G(Ee[t].repo.replace("https://github.com/","").replace(".git","")||o("templateDesc"))),c("span","arrow","↗")),r}))}function cn(e){let t=[G(""),G("")];function n(i){let v=i.filter(y=>y.runtime.state==="running"),k=i.some(y=>Ve(y.runtime)||y.runtime.state==="deploying");t[0].textContent=k?"—":String(v.length).padStart(2,"0"),t[1].textContent=k||v.some(y=>!Fe(y.runtime))?"—":String(v.reduce((y,g)=>y+Fe(g.runtime).players,0)).padStart(2,"0")}n(e.instances);let r=q(o(b.demo?"demo":"health"),b.demo?"amber":"ok");r.title=[o(b.demo?"demo":"health"),e.info.version,e.info.workspace_root].filter(Boolean).join(" · ");let a=c("section","hero",c("div","hero-content",r,c("h1","",o("hero")),c("p","",o("deck")),e.can("manage_instances")&&Q("＋ "+o("newServer"),()=>e.create(),"primary"),c("div","hero-stats",...["runningCount","players"].map((i,v)=>U(c("b","",t[v]),c("span","",o(i))))))),s=Fn.filter(i=>i==="developer"?e.can("use_developer"):i==="atelier"?e.can("use_atelier"):!0),d=c("div","persona-grid",...s.map(i=>{let v=Q("",()=>e.navigate(i),"persona"),k=c("img");return k.src=We("./assets/persona-"+i+".svg"),k.alt="",v.append(k,c("div","persona-copy",U(c("h3","",o(i)),c("span","arrow","↗")),R(o(i+"Desc")))),v})),u=c("section","overview-panel",U(c("h2","",o("fleet")),L("openFleet",()=>e.navigate("operator"),"text-btn")),se()),m=u.lastElementChild;function p(i){n(i),m.replaceChildren(...i.map(v=>qt(v,()=>e.navigate("operator",v.id)))),i.length||m.append(R(o("emptyFleet")))}p(e.instances),Re(e.signal,5e3,async()=>{let i=await e.sampleFleet();i&&(m.contains(document.activeElement)?n(i):p(i))}),e.root.append(a,c("section","workspace-section",c("h2","section-title",o("workspaces")),d),c("div","overview-bottom",u,e.can("manage_instances")&&c("section","overview-panel",c("h2","",o("templates")),dt(e)))),!b.demo&&e.info.platform_update?.configured&&e.root.append(jn(e))}function ln(e,t,n){let r=Se(e,R(t),c("div","actions",L("cancel",()=>r.close()),L("confirm",async()=>{await n(),r.close()},"primary")))}function lt(e){if(!e)return"—";let t=e.commit?e.commit.slice(0,7):"";return e.id?t&&!e.id.includes(t)?`${e.id} (${t})`:e.id:e.version||t||"—"}function dn(e){if(!e)return"—";try{return new Date(e).toLocaleTimeString()}catch{return"—"}}function jn(e){let t=c("section","overview-panel stack");t.style.marginTop="16px";let n=e.can("manage_access"),r=e.info.platform_update,a=se();t.append(a);async function s(){let p=await b.request("studio/platform-update",{signal:e.signal});p?.platform_update&&(r=p.platform_update,e.info.platform_update=r,m())}async function d(p){let i=await b.request("studio/platform-update/config",{method:"PUT",body:p});i?.platform_update&&(r=i.platform_update,e.info.platform_update=r,te(o("saved"),!1),m())}async function u(p,i){let v=await b.request(p,{method:"POST",body:i});v?.platform_update&&(r=v.platform_update,e.info.platform_update=r),te(v?.queued?o("platformUpdateQueued"):o("done"),!1),m()}function m(){let p=r,i=p.targets.web_client,v=p.targets.engine,k=p.busy?q(`${o("platformUpdating")} (${p.phase})`,"amber"):p.last_error?q(o("error"),"bad"):p.update_available?q(o("platformHasUpdate"),"amber"):q(o("platformUpToDate"),"ok"),y=U(c("h2","",o("platformUpdateTitle")),k,R(o("platformLastCheck",{time:dn(p.last_check_ms)}))),g=se(),C=i.configured?i.update_available?q(o("platformHasUpdate"),"amber"):q(o("platformUpToDate"),"ok"):q(o("platformNotConfigured"),"");g.append(U(c("strong","",o("platformWebClient")),C,G(`${lt(i.installed)} → ${lt(i.available)}`),n&&i.configured&&!p.busy&&Q(o("platformApplyWeb"),()=>u("studio/platform-update/apply",{target:"web_client",async:!0}),i.update_available?"primary":""),n&&i.can_rollback&&!p.busy&&Q(o("platformRollback"),()=>ln("platformRollback",o("platformRollbackWebConfirm"),()=>u("studio/platform-update/rollback",{target:"web_client"})))));let h=v.configured?v.update_available?q(o("platformHasUpdate"),"amber"):q(o("platformUpToDate"),"ok"):q(o("platformNotConfigured"),""),f=v.game_active_target?.split(/[\\/]/).pop()??"";g.append(U(c("strong","",o("platformEngine")),h,G(`${lt(v.installed)!=="—"?lt(v.installed):f||"—"} → ${lt(v.available)}`),n&&v.configured&&!p.busy&&Q(o("platformApplyEngine"),()=>u("studio/platform-update/apply",{target:"engine",async:!0}),v.update_available?"primary":""),n&&v.can_rollback&&!p.busy&&Q(o("platformRollback"),()=>ln("platformRollback",o("platformRollbackEngineConfirm"),()=>u("studio/platform-update/rollback",{target:"engine"}))))),v.configured&&g.append(R(o("platformEngineNote")));let S=[];if(n){let I=pe([["off",o("platformChannelOff")],["main",o("platformChannelMain")],["stable",o("platformChannelStable")]],p.channel);I.onchange=()=>{d({channel:I.value})};let X=[["0",o("platformPollManual")],["60","60 s"],["120","120 s"],["300","300 s"],["600","600 s"]];X.some(([ce])=>ce===String(p.poll_interval_secs))||X.push([String(p.poll_interval_secs),`${p.poll_interval_secs} s`]);let be=pe(X,String(p.poll_interval_secs));be.onchange=()=>{d({poll_interval_secs:Number(be.value)})},S.push(U(V("platformUpdateChannel",I),V("platformPollInterval",be),i.configured&&Pe("platformAutoWeb",p.auto_apply_web_client,ce=>{d({auto_apply_web_client:ce})}),v.configured&&Pe("platformAutoEngine",p.auto_apply_engine,ce=>{d({auto_apply_engine:ce})}),!p.busy&&Q(o("platformUpdateCheck"),()=>u("studio/platform-update/check",{apply:!1,async:!1})),!p.busy&&(i.update_available||v.update_available)&&Q(o("platformUpdateApplyAll"),()=>u("studio/platform-update/apply",{target:"all",async:!0}),"primary")))}let M=p.last_error?q(p.last_error,"bad"):!1,T=p.busy&&p.detail?R(p.detail):!1,F=p.history?.length?se(R(o("platformHistory")),...p.history.slice(0,4).map(I=>U(q(I.ok?"OK":"ERR",I.ok?"ok":"bad"),G(dn(I.ts_ms)),G(`${I.kind}/${I.target}`),R(I.message)))):!1,E=[y,g];for(let I of S)I&&E.push(I);T&&E.push(T),M&&E.push(M),F&&E.push(F),a.replaceChildren(...E)}return m(),Re(e.signal,3e3,async()=>{if(!t.contains(document.activeElement)||r.busy)try{await s()}catch{}}),t}var Gn={...Ut,t:o,api:b,buildApiUrl:rt,HttpError:ke,withBridgeToken:We,buildAtelierImageUrl:nn,imports:dt},un;function Je(){return un??=new Promise((e,t)=>{let n=document.createElement("script");n.services=Gn;let r="?v=14ae1a1ac3";n.src=We(`./tools.js${r}`),n.onload=n.onerror=()=>{n.remove(),n.tools?e(n.tools):(un=void 0,t(Error(o("error"))))},document.head.append(n)})}var ct=e=>async t=>{let n=R(o("loading"));t.root.append(n);try{let r=await Je();t.signal.aborted||r[e](t)}catch(r){if(!t.signal.aborted)throw t.root.append(L("refresh",()=>ct(e)(t))),r}finally{n.remove()}};function pn(e,t){let n=e?e.split(`
`):[],r=t?t.split(`
`):[],a=[],s=0,d=0,u=n.length,m=r.length;for(;s<u&&d<m&&n[s]===r[d];)a.push({kind:"same",text:n[s++]}),d++;for(;u>s&&m>d&&n[u-1]===r[m-1];)u--,m--;let p=u-s,i=m-d,v=i+1,k=s,y=d,g=p*i<=1e6?new Uint32Array((p+1)*v):null;if(g)for(let C=p-1;C>=0;C--)for(let h=i-1;h>=0;h--){let f=C*v+h;g[f]=n[k+C]===r[y+h]?1+g[f+v+1]:Math.max(g[f+1],g[f+v])}for(;s<u||d<m;){let C=(s-k)*v+d-y;s<u&&d<m&&n[s]===r[d]?(a.push({kind:"same",text:n[s++]}),d++):s<u&&(d===m||!g||g[C+v]>=g[C+1])?a.push({kind:"remove",text:n[s++]}):a.push({kind:"add",text:r[d++]})}for(;s<n.length;s++)a.push({kind:"same",text:n[s]});return a}var mn=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];function zn(e,t){let n=[...e],r=U(),a=z();function s(){r.replaceChildren(...n.map((u,m)=>{let p=Q(u+" ×",()=>{n.splice(m,1),t([...n]),s()},"chip");return p.title=o("remove"),p}))}let d=()=>{let u=a.value.trim();u&&!n.includes(u)&&(n.push(u),t([...n])),a.value="",s()};return a.onkeydown=u=>{(u.key==="Enter"||u.key===",")&&(u.preventDefault(),d())},a.onblur=d,s(),se(r,U(a,L("add",d)))}function Qe(e,t,n,r){if(b.demo||e.info.local_picker===!1)return t;let a=L("browse",async()=>{try{let d=await b.request("system/pick-path",{method:"POST",body:{kind:n,extensions:r}});!d.cancelled&&d.path&&(t.value=we(n==="file"&&d.in_workspace&&d.relative_path?d.relative_path:d.path))}catch(d){let u=d.status;if(u===403||u===501)a.hidden=!0,te(o("pickerUnavailable"),!0);else throw d}}),s=U();return t.before(s),s.append(t,a),s}function fn(e,t,n,r,a){let s={};function d(f,S="text"){let M=f.endsWith("_port"),T=String(t[f]??""),F=f==="dme_path"||f==="worktree_dir",E=M?qe(T,1,65535):z(F?we(T):T,S);return E.required=["name","http_port","dme_path","bind_addr"].includes(f),s[f]=()=>M?E.value?E.valueAsNumber:null:F?we(E.value):E.value,V(f,f==="dme_path"?Qe(e,E,"file",["dme"]):f==="worktree_dir"?Qe(e,E,"folder"):E)}function u(f,S,M=!1){let T=Pe(S??(f==="auto_restart"?f:"flag_"+f),!!(t[f]??M));return s[f]=()=>T.querySelector("input").checked,T}function m(f){let S=t[f];return s[f]=()=>S,V(f,zn(S,M=>{S=M}))}let p=pe(["legacy","pubkey","email","email-verify","sso"],t.auth_mode),i=pe([250,500,1e3,2e3,5e3].map(f=>[String(f),f+" ms"]),String(t.hot_reload_interval_ms??500)),v=kt(t.extra_args.join(`
`));s.hot_reload_interval_ms=()=>Number(i.value)||500;let k=se();function y(f="",S=""){let M=z(f),T=z(S);M.setAttribute("aria-label",o("key")),T.setAttribute("aria-label",o("value"));let F=U(M,T,L("remove",()=>F.remove()));k.append(F)}Object.entries(t.extra_env).forEach(([f,S])=>y(f,S));let g=Le("save",[he("network",Ce(...["name","dme_path","worktree_dir","bind_addr","http_port","byond_native_port","byond_topic_port","public_url"].map(f=>d(f)))),he("runtime",U(...["lenient","fast_init","hot_reload","hot_reload_watch","no_cache","auto_restart"].map(f=>u(f))),U(u("replay_enabled","replayEnabled",!0),u("replay_publish","replayPublish",!0),u("replay_include_chat","replayIncludeChat",!0),u("replay_include_statpanel","replayIncludeStatpanel",!0)),m("defines"),Ce(V("auth_mode",p),V("hotWatchInterval",i),V("extra_args",v)),c("h4","",o("extra_env")),k,L("add",()=>y())),he("community",Ce(...["server_name","server_desc","server_region","hub_url","hub_public_key","admin_token"].map(f=>d(f,f==="admin_token"?"password":"text")),m("server_tags")))],async()=>{let f=C();if(!e.can("manage_instances"))for(let S of["admin_token","webhook_secret","extra_env","extra_args","worktree_dir"])delete f[S];for(let S of Object.keys(f))JSON.stringify(f[S])===JSON.stringify(h[S])&&delete f[S];Object.keys(f).length&&await b.request(n,{method:"PUT",body:f}),await e.refresh(),te(o("saved"))});e.can("manage_git")||(g.hidden=!0);function C(){let f=Object.fromEntries(Object.entries(s).map(([S,M])=>[S,M()]));return f.auth_mode=p.value,f.extra_args=v.value.split(`
`).filter(Boolean),f.extra_env=Object.fromEntries(Array.from(k.children).map(S=>Array.from(S.querySelectorAll("input"),M=>M.value)).filter(([S])=>S)),f}let h=C();r.append(g),e.can("read_configs")&&ye(()=>$n(e,n,r,a))}async function $n(e,t,n,r){let a=await b.request(t+"/configs",{signal:r,wrap:"files"}),s=[...new Set([...mn,...a.map(i=>i.path)])],d=pe(s.map(i=>[i,i])),u=se();n.append(he("files",V("file",d),u));let m=0;async function p(){let i=++m,v=d.value;u.replaceChildren(R(o("loading")));let k=a.find(M=>M.path===v),y=!k||k.exists===!1?{raw:"",entries:[],format:v.endsWith(".json")?"json":"ss13_txt"}:await b.request(t+"/configs/file",{query:{path:v},wrap:"file",signal:r});if(i!==m||r.aborted)return;let g=y.raw,C="visual",h=se(),f=c("div");function S(M){if(C=M,f.replaceChildren(st(["visual","raw"],C,S)),h.replaceChildren(),C==="raw"){let T=kt(g);T.setAttribute("aria-label",o("raw")),T.oninput=()=>{g=T.value},h.append(T);return}if(y.format==="json"){let T;try{if(T=JSON.parse(g||"{}"),!T||typeof T!="object"||Array.isArray(T))throw Error()}catch{S("raw");return}for(let[F,E]of Object.entries(T)){let I=z(typeof E=="string"?E:JSON.stringify(E));I.oninput=()=>{try{T[F]=typeof E=="string"?I.value:JSON.parse(I.value),I.setCustomValidity(""),g=JSON.stringify(T,null,2)+`
`}catch{I.setCustomValidity(o("invalid"))}},h.append(V(F,I))}Object.keys(T).length||S("raw")}else{let T=g.split(`
`);for(let F=0;F<T.length;F++){let E=/^(\s*)([^#\s]\S*)(\s*)(.*)$/.exec(T[F]);if(!E)continue;let I=z(E[4]);I.oninput=()=>{T[F]=E[1]+E[2]+(I.value?(E[3]||" ")+I.value:""),g=T.join(`
`)},h.append(V(E[2],I))}h.children.length||S("raw")}}u.replaceChildren(f,h,...e.can("edit_configs")?[L("previewDiff",()=>{for(let E of h.querySelectorAll("input"))if(!E.reportValidity())return;let M=pn(y.raw,g),T=c("pre","diff",...M.map(E=>c("div",E.kind,(E.kind==="add"?"+":E.kind==="remove"?"-":" ")+" "+E.text))),F=Se("previewDiff",T,R(o("backupHint")),L("save",async()=>{let E=await b.request(t+"/configs/file",{method:"PUT",body:{path:v,raw:g},wrap:"result",signal:r});F.close(),te(E.backup_path?o("backup",{path:E.backup_path}):o("saved")),k?k.exists=!0:a.push({path:v,exists:!0}),await p()},"primary"))})]:[]),S(C)}d.onchange=()=>ye(p),await p()}function gn(e,t,n){let r=Math.max(...t,1)*1.15,a=t.map((d,u)=>[240*u/Math.max(1,t.length-1),52-d/r*50].join(",")).join(" "),s=Ie("svg",{viewBox:"0 0 240 56",preserveAspectRatio:"none","aria-hidden":"true"},Ie("polygon",{points:"0,56 "+a+" 240,56",fill:"currentColor",opacity:".14"}),Ie("polyline",{points:a,fill:"none",stroke:"currentColor","stroke-width":"2"}));return c("div","metric",R(o(e)),G((t.at(-1)??"—")+" "+n),s)}async function hn(e,t,n,r){r.throwIfAborted();let a=pe(["all","stdout","runtime.log"]),s=z("","search"),d=c("div","log-output"),u=c("div","metric-grid"),m=q(o("connecting")),p=!1,i=L("pause",()=>{p=!p,i.textContent=o(p?"resume":"pause"),p||X(!0)}),v=[],k=[],y=[],g=new Set,C=new Intl.DateTimeFormat(void 0,{timeStyle:"medium"}),h=0,f=0,S=!1,M,T,F;r.addEventListener("abort",()=>{M!==void 0&&cancelAnimationFrame(M),T!==void 0&&cancelAnimationFrame(T)},{once:!0});function E(W){r.aborted||(F=W,T===void 0&&(T=requestAnimationFrame(()=>{T=void 0,I(F)})))}function I(W){if(!W||!Number.isFinite(W.tick_lag_ms)){u.replaceChildren(R(o("outdated")));return}v.push(W.tick_lag_ms),k.push(W.players),v.length>60&&(v.shift(),k.shift()),u.replaceChildren(gn("tickMs",v,"ms"),gn("players",k,""),c("div","metric",R(o("phase")),G(W.phase),R(o("uptime")+" · "+Math.floor(W.uptime_secs)+" s")))}function X(W=!1){r.aborted||p&&!W||(S||=W,M===void 0&&(M=requestAnimationFrame(be)))}function be(){if(M=void 0,p&&!S)return;let W=y[0]?.id??h;if(S||f<=W)d.replaceChildren(),f=W,S=!1;else for(;d.firstElementChild&&Number(d.firstElementChild.getAttribute("data-log-id"))<W;)d.firstElementChild.remove();let B=s.value.toLowerCase(),H=a.value,$=document.createDocumentFragment();for(let ie=f-W;ie<y.length;ie++){let x=y[ie],w=x.message;if(H!=="all"&&H!==x.stream||B&&!w.toLowerCase().includes(B))continue;let O=/error|fatal|exception/i.test(w)?"ERROR":/warn/i.test(w)?"WARN":"INFO",ee=new Date(x.ts_ms??x.ts??Date.now()),ge=c("div","log-line",G(Number.isFinite(ee.getTime())?C.format(ee):"—"),q(o(O),O==="ERROR"?"bad":O==="WARN"?"amber":"ok"),G(x.stream),c("span","",w));ge.dataset.logId=String(x.id),$.append(ge)}f=h,d.append($),p||(d.scrollTop=Number.MAX_SAFE_INTEGER)}function ce(W,B="stdout"){let H=typeof W=="string"?{line:W,stream:B}:W;if(H.seq!==void 0){if(g.has(H.seq))return;g.add(H.seq)}let $=String(H.line??H.text??"");if(y.push({id:h++,seq:H.seq,ts:H.ts_ms??H.ts??Date.now(),stream:H.stream??B,message:$.length>16384?$.slice(0,16383)+"…":$}),y.length>500){let ie=y.shift();ie.seq!==void 0&&g.delete(ie.seq)}X()}s.oninput=()=>X(!0),n.append(u,he("logs",U(m,V("stream",a),V("search",s),i,L("clear",()=>{y.length=0,g.clear(),X(!0)})),d)),E(e.runtime.telemetry);let re=[],xe=!1;async function Y(){if(!(b.demo||xe||a.value==="stdout")){xe=!0;try{let B=(await b.request(t+"/logs",{query:{tail:200,source:"runtime"},signal:r,wrap:"lines"})).slice(-200).map($=>$.slice(0,16385)),H=Math.min(re.length,B.length);for(;H;){let $=re.length-H,ie=0;for(;ie<H&&re[$+ie]===B[ie];)ie++;if(ie===H)break;H--}for(let $=H;$<B.length;$++)ce(B[$],"runtime.log");re=B}catch{}finally{xe=!1}}}if(a.onchange=()=>{X(!0),Y()},b.demo){(await b.request(t+"/logs",{signal:r})).forEach(B=>ce(B)),m.textContent=o("demo"),Re(r,2500,async()=>{let B=(await b.request("instances",{signal:r})).find(H=>H.id===e.id);E(B?.runtime.telemetry),B?.runtime.state==="running"&&ce("[tick] "+B.runtime.telemetry?.tick+" · "+B.runtime.telemetry?.tick_lag_ms+" ms")});return}Y(),Re(r,4e3,Y);let le=new EventSource(tn(e.id,b.token));r.addEventListener("abort",()=>{le.onmessage=le.onopen=le.onerror=null,le.close()},{once:!0});function oe(W){let B=W.data;try{let H=JSON.parse(B);(H?.line!==void 0||H?.text!==void 0)&&(B=H)}catch{}ce(B)}le.onmessage=oe,le.addEventListener("log",oe,{signal:r}),le.addEventListener("telemetry",W=>{try{let B=JSON.parse(W.data);E(B.telemetry??(B.sampled_at_ms?B:void 0))}catch{}},{signal:r}),le.onopen=()=>{m.textContent=o("online")},le.onerror=()=>{m.textContent=o(le.readyState===EventSource.CLOSED?"offline":"connecting"),E()}}var vn=new Map,Ze="git";function bn(e,t){e.create(t);let n=document.querySelector("dialog.dialog[open]:last-of-type")?.querySelectorAll("input");!n||n.length!==5||n[2].type!=="text"||(Qe(e,n[2],"folder"),Qe(e,n[4],"file",["dme"]))}function yn(e){let t=c("aside","rail stack",U(c("h2","",o("fleet")),e.can("manage_instances")&&L("newInstance",()=>bn(e),"text-btn"))),n=se();t.append(n);function r(x){n.contains(document.activeElement)||n.replaceChildren(...x.map(w=>{let O=qt(w,()=>e.navigate("operator",w.id));return O.classList.toggle("current",w.id===e.selected),O}))}r(e.instances);let a=se();e.root.append(c("div","work-layout",t,a));let s=e.instances.find(x=>x.id===e.selected);if(!s){a.append(he("newInstance",R(o("emptyFleet")),dt({...e,create:x=>bn(e,x)})));return}let d="instances/"+encodeURIComponent(s.id),u=q(""),m=s.external_managed?q(o("externalManaged")):"";m&&s.systemd_unit&&(m.title=s.systemd_unit);let p=U(c("h1","",s.name),u,m),i=c("a","button",o("game")+(e.embedded?"":" ↗"));i.href=s.public_url?.trim()||"http://127.0.0.1:"+s.http_port+"/",e.embedded&&parent!==window?i.onclick=x=>{x.preventDefault(),parent.postMessage({type:"dmrun-studio-launch-game",address:i.href,title:s.name},location.origin)}:(i.target="_blank",i.rel="noopener noreferrer");let v=!1,k=!1,y=!1,g=!1;async function C(x,w){if(v)throw Error(o("noProbe"));if(y||k&&x!=="start")throw Error(o("interrupted"));let O;try{O=await b.request(d+"/"+x,{method:"POST",body:w,allowFailure:x==="git/sync"})}catch(ee){if(x!=="deploy-round-end"||!(ee instanceof ke)||ee.status!==404)throw ee;O=await b.request(d+"/deploy",{method:"POST",body:{mode:"round_end"}})}if(x==="git/sync"&&O.ok===!1&&!O.has_conflicts)throw Error(O.message||O.error||o("error"));x.startsWith("git/")&&vn.set(s.id,O),await e.refresh(),te(O?.message||o("done"))}function h(x){let w=c("p","bad");w.hidden=!0,w.setAttribute("role","alert");let O=x==="start",ee=Se(O?"reviewStart":x,c("p","",o(O?"reviewConfirm":"confirmAction")),w,U(L("cancel",()=>ee.close()),L("confirm",async()=>{try{await C(x),ee.close()}catch(ge){w.hidden=!1,w.textContent=ge instanceof Error?ge.message:o("error")}},O?"primary":"danger")));e.signal.addEventListener("abort",()=>ee.close(),{once:!0})}let f=L("start",()=>k?h("start"):C("start"),"primary"),S=L("stop",()=>h("stop"),"danger"),M=L("restart",()=>h("restart")),T=L("deploy",()=>C("deploy-round-end"),"primary"),F=L("cancelDeploy",()=>C("cancel-deploy")),E=L("prepareOffline",()=>C("deploy",{mode:"manual"})),I=L("prewarm",()=>C("prewarm")),X=L("rollback",()=>C("git/rollback",{})),be=U(f,T,E,F,I,X,i,M,S);be.classList.add("instance-actions");let ce=c("section","release"),re=c("div","badge amber",o("noProbe"),L("refresh",B));re.setAttribute("role","alert");let xe=c("div"),Y=se(),le,oe;a.append(p,re,be,ce,xe,Y);function W(x){v=!x,re.hidden===v&&(re.hidden=!v),Y.inert=xe.inert=be.inert=v,ce.hidden=be.hidden=v;let w=x?.runtime,O=!!w&&["starting","running","deploying","stopping"].includes(w.state),ee=w&&Fe(w);if(le=ee,k=!!w&&Ve(w),g=w?.deployment?.phase==="prepared_offline",y=!!w&&(["starting","deploying","stopping"].includes(w.state)||["draining","verifying","opening","switching","recovering"].includes(w.deployment?.phase??"")),Y.inert=v||(k||y||g)&&Ze!=="console",Ze==="roundControls"&&oe&&w?.state==="running"&&!k&&!y&&oe.update(ee),u.className="badge "+(w?.state==="running"&&ee?.ready&&!y?"ok":"amber"),u.textContent=o(w&&(w.state!=="running"||ee)?w.state:"outdated"),!x||!w){n.replaceChildren();return}let ge=!!x.external_managed,Te=e.can("operate_instance"),ft=e.can("manage_git");f.hidden=ge||!Te||O||y,f.textContent=o(k?"reviewStart":g?"activateOffline":"start"),S.hidden=M.hidden=ge||!Te||!O||k||y,T.hidden=ge||!Te||!O||k||y||w.pending_deploy,E.hidden=ge||!Te||O||y||g||k||!x.repo_url,F.hidden=ge||!Te||k||y||!(g||w.pending_deploy&&w.deployment?.phase==="waiting"),I.hidden=ge||!Te||k||y||g||x.no_cache===!0,X.hidden=!ft||k||y||g,i.hidden=!ee?.ready,sn(ce,x)}async function B(){let x=await e.sampleFleet();e.signal.aborted||(x&&r(x),W(x?.find(w=>w.id===s.id)))}W(s),Re(e.signal,3500,B);let H=Ye(e.signal),$=[...e.can("manage_git")||e.can("operate_instance")?["git"]:[],"roundControls","liveOps",...e.can("read_configs")||e.can("manage_git")?["engine"]:[],"console"];$.includes(Ze)||(Ze=$[0]);function ie(x){if($.includes(x)||(x=$[0]),H.abort(),H=Ye(e.signal),oe=void 0,Ze=x,Y.inert=v||(k||y||g)&&x!=="console",xe.replaceChildren(st($,x,ie)),Y.replaceChildren(),x==="git")Kn(e,s,d,Y,C);else if(x==="roundControls"){let w=H.signal;Y.replaceChildren(R(o("loading"))),ye(async()=>{try{let O=await Je();if(w.aborted)return;oe=O.roundControls(d,i.href,w,{instance:s,embedded:e.embedded,can:e.can,onInstanceUpdated:e.refresh}),Y.replaceChildren(oe.card),oe.update(le)}catch(O){w.aborted||Y.replaceChildren(R(String(O)))}})}else if(x==="liveOps"){let w=H.signal;Y.replaceChildren(R(o("loading"))),ye(async()=>{try{let O=await Je();if(w.aborted)return;Y.replaceChildren(O.liveOps(e,s,d,w))}catch(O){w.aborted||Y.replaceChildren(R(String(O)))}})}else x==="engine"?fn(e,s,d,Y,H.signal):ye(()=>hn(s,d,Y,H.signal))}ie(Ze)}function Kn(e,t,n,r,a){let s=z(t.repo_url),d=z(t.branch),u=pe([0,5,15,30,60,360].map(h=>[String(h),h===0?o("manual"):h<60?o("minutes",{n:h}):o("hours",{n:h/60})]),String(t.auto_pull_interval_mins)),m=pe(["manual","round_end","immediate"],t.auto_deploy_mode),p=z(t.webhook_secret,"password"),i=new URL(t.webhook_path||n,location.protocol==="file:"?"http://127.0.0.1:8400":location.origin).href,v=z(i);v.readOnly=!0,r.append(he("policy",Le("savePolicy",[Ce(V("repo_url",Qe(e,s,"folder")),V("branch",d),V("interval",u),V("deployMode",m)),V("webhook",U(v,L("copy",()=>Ct(i)))),...e.can("manage_instances")?[V("secret",U(p,L("reveal",()=>{p.type=p.type==="password"?"text":"password"}),L("copy",()=>Ct(p.value))))]:[]],async()=>{let h={repo_url:we(s.value),branch:d.value,auto_pull_interval_mins:Number(u.value),auto_deploy_mode:m.value};e.can("manage_instances")&&(h.webhook_secret=p.value),await b.request(n,{method:"PUT",body:h}),await e.refresh(),te(o("saved"))}),L("sync",()=>a("git/sync"))));let k=qe("",1);k.required=!0;let y=z(),g=he("merges",Le("addPr",[Ce(V("pr",k),V("prTitle",y))],async()=>{await b.request(n+"/test-merges",{method:"POST",body:{pr_number:k.valueAsNumber,title:y.value,enabled:!0}}),await e.refresh()}));for(let h of t.test_merges??[]){let f=n+"/test-merges/"+h.pr_number,S=Pe("enabled",h.enabled);S.querySelector("input").onchange=()=>ye(async()=>{let M=S.querySelector("input");M.disabled=!0;try{await b.request(f,{method:"PATCH",body:{enabled:M.checked}}),await e.refresh()}catch(T){throw M.checked=h.enabled,T}finally{M.disabled=!1}}),g.append(c("div","record",U(G("#"+h.pr_number),c("strong","",h.title),q(o(h.last_status),h.last_status==="conflict"?"bad":"ok"),G(h.commit_sha?.slice(0,7))),R(h.last_message),U(S,L("remove",async()=>{await b.request(f,{method:"DELETE"}),await e.refresh()}))))}let C=vn.get(t.id);r.append(g,he("syncResult",G((C?.previous_commit??t.runtime.previous_commit??"—")+" → "+(C?.commit??t.runtime.git_commit??"—")),C?.has_conflicts&&q(o("conflict"),"bad"),C?.message&&R(C.message),...(C?.changed_files??[]).map(G))),e.can("manage_instances")&&r.append(L("remove",()=>{let h=Se("remove",c("p","",o("confirmDelete",{name:t.name})),L("confirm",async()=>{await b.request(n,{method:"DELETE"}),h.close(),await e.refresh()},"danger"))},"danger"))}function Be(e,t){try{return t!==void 0&&localStorage.setItem("dmrun_studio_"+e,t),localStorage.getItem("dmrun_studio_"+e)}catch{return null}}var Ft=new URL(location.href),me=Ft.searchParams,je=document.documentElement,Ge=/^(1|true)$/.test(me.get("embed")??"");Ge&&(je.dataset.embed="1");var wn=e=>new RegExp(`(?:^|;\\s*)${e}=([^;]+)`).exec(document.cookie)?.[1];b.bridgeToken=document.querySelector('meta[name="dmrun-bridge-token"]')?.content.trim()||me.get("dmrun_tok")?.trim()||decodeURIComponent(location.port&&wn("dmrun_tok_"+location.port)||wn("dmrun_tok")||"");b.token=me.get("token")??Be("token")??"";var Et={overview:cn,operator:yn,developer:ct("developer"),atelier:ct("atelier"),access:ct("access")},Tt=e=>/^(?:atelier-)?(world|dmi|gags|dmm)$/i.exec(e?.trim()??"")?.[1].toLowerCase(),Sn=e=>{let t=(e??"").trim().toLowerCase().replace(/^#/,"");return Tt(t)||t.startsWith("atelier")?"atelier":t==="dev"?"developer":Object.hasOwn(Et,t)?t:void 0},jt=e=>e&&/^(?:zh|en|ja|jp|ko|kr|ru|es)/i.test(e.trim())?Nt(e):void 0,Gt=e=>e==="light"||e==="dark"||e==="system"?e:void 0,Yn=Sn(me.get("persona")),et=Tt(me.get("tool"))??Tt(me.get("persona")),zt=me.get("instance")?.trim()??"";zt&&(je.dataset.pendingLiveInstance=zt);if(me.has("token")||me.has("dmrun_tok")||me.has("instance")){me.has("token")&&Be("token",b.token),me.delete("token"),me.delete("dmrun_tok"),me.delete("instance");try{history.replaceState(history.state,"",Ft)}catch{location.replace(Ft.href)}}yt(jt(me.get("lang"))??jt(Be("lang"))??"zh-Hans");var Oe=Gt(me.get("theme"))??Gt(Be("theme"))??"dark",Cn=typeof matchMedia=="function"?matchMedia("(prefers-color-scheme: light)"):null,Lt=()=>{let e=Oe==="system"?Cn?.matches?"light":"dark":Oe;je.dataset.theme=je.style.colorScheme=e};Lt();Cn?.addEventListener?.("change",()=>{Oe==="system"&&(Lt(),tt())});var xn=()=>{let e=location.hash.slice(1);return Object.hasOwn(Et,e)?e:Yn??"overview"},Z=xn(),mt=zt,fe={},Kt=[],Vt=new AbortController,_n="",kn="";function Jn(){if(!Ge||parent===window)return;let e=Z==="atelier"?et??"world":"";if(!(Z===_n&&e===kn)){_n=Z,kn=e;try{let t=location.origin&&location.origin!=="null"?location.origin:"*";parent.postMessage({type:"dmrun:studio-view-changed",view:Z,...e?{tool:e}:{}},t)}catch{}}}var ne="connecting",ut,$t=c("header","topbar"),De=c("aside","demo-banner"),Xe=c("main","main"),Yt=c("div","toasts");Yt.id="toasts";Yt.setAttribute("aria-live","polite");document.querySelector("#studio").append($t,De,Xe,Yt);_t(document);var pt=e=>!fe.principal||fe.principal.permissions.includes(e),An=e=>e==="access"?pt("manage_access")||pt("view_audit"):e==="developer"?pt("use_developer"):e==="atelier"?pt("use_atelier"):!0;function tt(){if(je.lang=_e,$t.hidden=Ge,!Ge){let n=c("img");n.src=We("./assets/dmrun-studio-mark.svg"),n.alt="";let r=Q("",()=>Mt("overview"),"brand");r.append(n,o("brand"));let a=c("nav","tabs");a.setAttribute("aria-label",o("nav"));for(let p of Object.keys(Et).filter(An)){let i=L(p,()=>Mt(p),p===Z?"active":"");p===Z&&i.setAttribute("aria-current","page"),a.append(i)}let s=pe(vt.map(p=>[p,en[p]]),_e);s.className="utility",s.style.cssText="width:auto;padding:3px 6px",s.title=o("language"),s.setAttribute("aria-label",s.title),s.setAttribute("aria-label",o("language")),s.onchange=()=>{yt(s.value),Be("lang",_e),Tn()};let d=St(Oe==="system"?"◐":je.dataset.theme==="dark"?"☀":"☾","theme",()=>{Oe=Oe==="dark"?"light":Oe==="light"?"system":"dark",Be("theme",Oe),Lt(),tt()}),u=L(b.token?"unlocked":"lock",Jt,"utility");u.prepend(Qn());let m=fe.principal?q(o("role_"+fe.principal.role),fe.principal.role==="owner"||fe.principal.role==="operator"?"ok":"amber"):"";$t.replaceChildren(r,a,c("div","utilities",q(o(ne),ne==="online"?"ok":"amber"),m,u,s,d))}let e=b.demo?void 0:fe.self_update,t=b.demo?void 0:fe.platform_update;if(b.demo)De.hidden=!1,De.replaceChildren(o("banner"),location.protocol!=="file:"?Q(o("refresh")+" API",He):"");else if(e?.staged_binary_pending){De.hidden=!1;let n=async()=>{try{await b.request("studio/restart",{method:"POST",body:{}}),te(o("studioRestarting"),!1),setTimeout(()=>{He()},2200)}catch(a){te(String(a?.message??a),!0)}},r=!fe.principal||fe.principal.permissions.includes("manage_access");De.replaceChildren(o("studioUpdateReady"),r?Q(o("studioRestartNow"),()=>{n()}):"")}else if(t?.configured&&t.update_available){De.hidden=!1;let n=!fe.principal||fe.principal.permissions.includes("manage_access"),r=async()=>{try{await b.request("studio/platform-update/apply",{method:"POST",body:{target:"all",async:!0}}),te(o("platformUpdateQueued"),!1)}catch(a){te(String(a?.message??a),!0)}};De.replaceChildren(o("platformUpdateBanner"),n&&!t.busy?Q(o("platformUpdateApplyAll"),()=>{r()}):"")}else De.hidden=!0,De.replaceChildren()}function Qn(){return Ie("svg",{viewBox:"0 0 16 16",width:"14","aria-hidden":"true"},Ie("path",{d:"M4.5 7V5a3.5 3.5 0 017 0v2M3 7h10v7H3z",fill:"none",stroke:"currentColor"}))}var At=0;async function Rt(e){let t=++At,n=e?Ye(e):new AbortController,r=setTimeout(()=>n.abort(),1e4);try{let a=await b.request("instances",{wrap:"instances",signal:n.signal});if(!Array.isArray(a))throw Error(o("error"));return t!==At||e?.aborted?void 0:(Kt=a,e&&ne==="offline"&&(ne=b.demo?"demo":"online",tt()),a.some(s=>s.id===mt)||(mt=a[0]?.id??""),a)}catch(a){if(!e)throw a;!e.aborted&&t===At&&(ne="offline",Z==="operator"?tt():Ne())}finally{clearTimeout(r),n.abort()}}async function Zn(){await Rt()&&Ne()}function Mt(e,t){if(t&&(mt=t),Z=e,location.hash!=="#"+e)try{history.pushState(null,"","#"+e)}catch{location.hash=e}Ne(),window.scrollTo(0,0)}window.addEventListener("hashchange",()=>{let e=xn();Z!==e&&(Z=e,Ne())});Ge&&window.addEventListener("message",e=>{if(e.source!==parent||e.origin!==location.origin||e.data?.type!=="dmrun-studio-sync")return;let t=e.data,n=!1,r=!1,a=Gt(t.theme);a&&(Oe=a,Lt());let s=jt(t.lang),d=Tt(t.tool),u=Sn(t.view),m=typeof t.instance=="string"?t.instance.trim():"";if(s&&s!==_e&&(yt(s),n=!0),d&&d!==et&&(et=d,r=!0),u&&u!==Z){if(Z=u,location.hash!=="#"+u)try{history.replaceState(null,"","#"+u)}catch{}r=!0}m&&(mt=m,je.dataset.pendingLiveInstance=m),r?Ne():n&&Tn(),m&&window.dispatchEvent(new CustomEvent("dmrun-studio-attach-instance",{detail:{instanceId:m}}))});function Tn(){if(Z==="atelier"&&ne!=="connecting"&&ne!=="locked"&&ne!=="offline"&&Xe.querySelector(".wb2")){tt(),window.dispatchEvent(new CustomEvent("dmrun-studio-lang-changed",{detail:{language:_e}}));return}Ne()}function Ne(){if(Vt.abort(),Vt=new AbortController,tt(),Xe.replaceChildren(),ne==="connecting"){Xe.append(R(o("loading")));return}if(ne==="locked"||ne==="offline"){Xe.append(c("section","hero",c("div","hero-content",q(o("brand"),"amber"),c("h1","",o(ne)),ne==="locked"?U(L("lock",Jt,"primary"),Z==="atelier"&&et==="world"&&L("demo",()=>He(!0))):U(L("refresh",He,"primary"),L("demo",()=>He(!0))))));return}An(Z)||(Z="overview"),Jn();let e=c("div","view "+Z);Xe.append(e);let t={root:e,signal:Vt.signal,instances:Kt,info:fe,selected:mt,embedded:Ge,initialTool:et,can:pt,navigate:Mt,refresh:Zn,sampleFleet:()=>Rt(t.signal),create:Xn};ye(()=>Et[Z](t))}async function Xn(e){let t=e??"nova";async function n(k,y,g,C,h){let f=await b.request("instances",{method:"POST",body:{name:k,repo_url:y,branch:g,dme_path:C,http_port:h,defines:["CBT"],lenient:!0},wrap:"instance"});await Rt(),Mt("operator",f?.id),te(o("done"))}let r=Math.max(8379,...Kt.map(k=>k.http_port))+1;if(e&&e!=="custom"){await n(Ee[e].name,Ee[e].repo,"master","tgstation.dme",r);return}let a=pe(Object.keys(Ee),t),s=z(),d=z(),u=z("master"),m=z("tgstation.dme"),p=qe(r,1,65535);s.required=d.required=u.required=m.required=p.required=!0;let i=()=>{s.value=Ee[a.value].name,d.value=Ee[a.value].repo};a.onchange=i,i();let v=Se("newInstance",Le("create",[V("preset",a),Ce(V("name",s),V("http_port",p)),V("repo_url",d),Ce(V("branch",u),V("dme_path",m))],async()=>{await n(s.value.trim(),we(d.value),u.value,we(m.value),p.valueAsNumber),v.close()}))}function Jt(){if(ut?.open)return;let e=z(b.token,"password");e.autocomplete="off",e.required=!0;let t=R("");t.setAttribute("role","alert"),t.hidden=!0;let n;e.addEventListener("input",()=>{n?.abort(),t.hidden=!0});let r=Se("unlockTitle",R(o("tokenHint")),b.worldDraft?.recovery(),Le("lock",[V("token",e),t],async()=>{let a=e.value.trim(),s=b.session;if(t.hidden=!0,location.protocol!=="file:"){let d={...b,demo:void 0,token:a,onUnauthorized:()=>{}},u=n=new AbortController,m=setTimeout(()=>u.abort(new DOMException(o("error"),"TimeoutError")),1e4),p=()=>r.open&&r===ut&&b.session===s&&e.value.trim()===a&&n===u;try{let i=await d.request("instances",{wrap:"instances",signal:u.signal});if(!p()||u.signal.aborted)return;if(!Array.isArray(i))throw Error(o("error"))}catch(i){p()&&i.name!=="AbortError"&&(t.textContent=i.message||o("error"),t.hidden=!1,e.focus());return}finally{clearTimeout(m),n=void 0}}if(a!==b.token){if(await b.worldDraft?.confirmSwitch()===!1||!r.open||r!==ut||b.session!==s)return;b.worldDraft?.forget(),b.token=a}else if(ne==="online"&&Z==="atelier"){r.close();return}Be("token",b.token),r.close(),await He()}),L("signout",async()=>{let a=b.session;await b.worldDraft?.confirmSwitch()!==!1&&(!r.open||r!==ut||b.session!==a||(b.worldDraft?.forget(),b.token="",Be("token",""),r.close(),await He()))},"text-btn"));r.addEventListener("close",()=>n?.abort(),{once:!0}),ut=r,e.focus()}b.onUnauthorized=()=>{ne="locked",Ne(),Jt()};async function He(e=location.protocol==="file:"){if(!!b.demo!==e){let n=b.session;if(await b.worldDraft?.confirmSwitch()===!1||b.session!==n)return;b.worldDraft?.forget()}let t=++b.session;At++,ne="connecting",b.demo=void 0,Ne();try{if(e){let n=await Je();if(b.session!==t)return;b.demo=n.demoTransport,fe={mode:"demo"}}else for(let n of["studio/info","health"])try{let r=await b.request(n,{wrap:"info",signal:AbortSignal.timeout(5e3)});if(b.session!==t)return;fe=r;break}catch(r){if(b.session!==t)return;if(n==="health"||r instanceof ke&&r.status===401)throw r}if(await Rt(),b.session!==t)return;ne=e?"demo":"online"}catch(n){if(b.session!==t)return;ne=n instanceof ke&&n.status===401?"locked":"offline"}Ne(),Ge&&parent!==window&&parent.postMessage({type:"dmrun-studio-ready",status:ne,view:Z,...Z==="atelier"?{tool:et??"world"}:{}},location.origin)}ye(He);})();
