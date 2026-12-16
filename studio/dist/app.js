"use strict";(()=>{var An=Object.defineProperty;var Tn=(e,t)=>{for(var n in t)An(e,n,{get:t[n],enumerable:!0})};function ve(e){let t=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(t)&&!/^[a-z]:/i.test(t))return t;let n=t.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(n.startsWith("//")?"/":"")+n.replace(/\/{2,}/g,"/")}var Qt=`brand|DMRun Studio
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
studioRestarting|正在重启 Studio，稍后自动重连…|Restarting Studio, reconnecting shortly…|正在重啟 Studio，稍後自動重連…`;var gt=["zh-Hans","zh-Hant","en","ja","ko","ru","es"],Zt={"zh-Hans":"简体中文","zh-Hant":"繁體中文",en:"English",ja:"日本語",ko:"한국어",ru:"Русский",es:"Español"};function Ot(e,t="zh-Hans"){let n=(e??"").trim().toLowerCase().replace(/_/g,"-");if(/^zh-(?:hant|tw|hk|mo)/.test(n))return"zh-Hant";if(/^zh/.test(n))return"zh-Hans";for(let[r,o]of[[/^en/,"en"],[/^(?:ja|jp)/,"ja"],[/^(?:ko|kr)/,"ko"],[/^ru/,"ru"],[/^es/,"es"]])if(r.test(n))return o;return t}var Ae=Object.fromEntries(gt.map(e=>[e,Object.create(null)]));Ae.zh=Ae["zh-Hans"];for(let e of Qt.split(`
`)){let[t,n,r,o,...s]=e.split("|");Ae.zh[t]=n,Ae.en[t]=r||n,Ae["zh-Hant"][t]=o||n,gt.slice(3).forEach((c,m)=>Ae[c][t]=s[m]||Ae.en[t])}var xe="zh-Hans";function ht(e){xe=Ot(e)}function a(e,t={}){return(Ae[xe][e]??Ae.en[e]??e).replace(/\{(\w+)\}/g,(n,r)=>String(t[r]??n))}function Ze(e,t={}){let[n,r]=e.split("?"),o=new URLSearchParams(r);for(let[c,m]of Object.entries(t))m!==void 0&&o.set(c,String(m));let s=o.toString();return(n.startsWith("/api/v1/")?n:"/api/v1/"+n.replace(/^\/+/,""))+(s?"?"+s:"")}function Be(e,t=h.bridgeToken){if(!t||e.includes("dmrun_tok="))return e;let[n,r]=e.split("#");return n+(n.includes("?")?"&":"?")+"dmrun_tok="+encodeURIComponent(t)+(r!==void 0?"#"+r:"")}function Xt(e,t=""){return Ze("instances/"+encodeURIComponent(e)+"/logs/stream",{token:t||void 0,dmrun_tok:h.bridgeToken||void 0})}function en(e,t=""){return Ze("atelier/dmi/image",{path:ve(e),token:t||void 0,dmrun_tok:h.bridgeToken||void 0})}var ye=class extends Error{status;detail;constructor(t,n,r){super(r?`${n}: ${r}`:n),this.status=t,this.detail=r}},h={session:0,token:"",bridgeToken:"",demo:void 0,onUnauthorized:()=>{},worldDraft:void 0,async request(e,t={}){let{method:n="GET",query:r,body:o,signal:s,wrap:c}=t,m=this.session;s?.throwIfAborted();let u;if(this.demo)u=this.demo(e,t);else{let i=await fetch(Ze(e,r),{method:n,signal:s,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...o&&{"Content-Type":"application/json"},...this.token&&{Authorization:"Bearer "+this.token},...this.bridgeToken&&{"X-DMRun-Token":this.bridgeToken}},body:o?JSON.stringify(o):void 0});if(s?.throwIfAborted(),m!==h.session)throw new DOMException("Stale session","AbortError");i.status===401&&this.onUnauthorized();let _=await i.text();if(s?.throwIfAborted(),m!==h.session)throw new DOMException("Stale session","AbortError");try{u=_?JSON.parse(_):{}}catch{throw new ye(i.status,i.ok?a("error"):"HTTP "+i.status)}if(!i.ok||u?.ok===!1&&!t.allowFailure){let k=String(u?.error??u?.message??"HTTP "+i.status),b=typeof u?.detail=="string"&&u.detail.trim()?u.detail.trim():void 0;throw new ye(i.status,k,b)}}let w=u?.data??u;return c&&w&&typeof w=="object"&&c in w?w[c]:w}};var Te={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var Bt={};Tn(Bt,{action:()=>ue,area:()=>yt,badge:()=>K,btn:()=>M,copy:()=>_t,el:()=>d,enhanceSelect:()=>et,field:()=>V,form:()=>Me,grid:()=>we,iconButton:()=>wt,input:()=>W,installCustomSelectObserver:()=>vt,modal:()=>Le,mono:()=>J,muted:()=>N,numeric:()=>qe,panel:()=>pe,poll:()=>Ne,report:()=>tt,row:()=>q,run:()=>he,scoped:()=>ze,segment:()=>rt,select:()=>me,stack:()=>se,svg:()=>Oe,toast:()=>de,toggle:()=>nt});var bt="http://www.w3.org/2000/svg",We="dm-cselect-native",Nt="dm-cselect-trigger",Ln="dm-cselect-menu",Mn=["flex","width","minWidth","maxWidth"],En=["disabled","hidden","class","title","aria-label","aria-labelledby","aria-describedby","style","lang","id","multiple","size","data-native-select","label","selected"],Dn=0,It=new WeakSet,Xe=new WeakMap,Ue=new WeakMap,tn=new WeakMap;function rn(e){return!!e&&e.nodeType===1}function Rn(e){return rn(e)&&e.tagName==="SELECT"}function Ht(e){return!!(!e||e.tagName!=="SELECT"||typeof e.options>"u"||e.multiple||Number(e.size)>1||e.dataset?.nativeSelect==="true")}function On(e){let n=e.ownerDocument?.defaultView?.HTMLSelectElement?.prototype??Object.getPrototypeOf(e);if(!n)return{};let r=tn.get(n);if(r)return r;let o=Object.getOwnPropertyDescriptor(n,"value"),s=Object.getOwnPropertyDescriptor(n,"selectedIndex"),c={valueDesc:o,indexDesc:s};if(tn.set(n,c),o?.get&&o?.set)try{Object.defineProperty(n,"value",{configurable:!0,enumerable:o.enumerable??!0,get(){return o.get.call(this)},set(m){o.set.call(this,m);let u=Xe.get(this);u&&(u.syncLabel(),u.isOpen()&&u.syncMenuSelection())}})}catch{}if(s?.get&&s?.set)try{Object.defineProperty(n,"selectedIndex",{configurable:!0,enumerable:s.enumerable??!0,get(){return s.get.call(this)},set(m){s.set.call(this,m);let u=Xe.get(this);u&&(u.syncLabel(),u.isOpen()&&u.syncMenuSelection())}})}catch{}return c}function Nn(e){let t=e.createElementNS(bt,"svg");t.setAttribute("viewBox","0 0 12 12"),t.setAttribute("width","12"),t.setAttribute("height","12"),t.setAttribute("fill","none"),t.setAttribute("stroke","currentColor"),t.setAttribute("stroke-width","1.65"),t.setAttribute("stroke-linecap","round"),t.setAttribute("stroke-linejoin","round"),t.setAttribute("aria-hidden","true");let n=e.createElementNS(bt,"path");return n.setAttribute("d","M2.5 4.25 6 7.75 9.5 4.25"),t.appendChild(n),t}function In(e){let t=e.createElementNS(bt,"svg");t.setAttribute("viewBox","0 0 14 14"),t.setAttribute("width","13"),t.setAttribute("height","13"),t.setAttribute("fill","none"),t.setAttribute("stroke","currentColor"),t.setAttribute("stroke-width","2"),t.setAttribute("stroke-linecap","round"),t.setAttribute("stroke-linejoin","round"),t.setAttribute("aria-hidden","true");let n=e.createElementNS(bt,"path");return n.setAttribute("d","M2.5 7.4 5.5 10.4 11.5 3.8"),t.appendChild(n),t}function Pt(e){return e?(e.label||e.textContent||"").trim():""}function Pn(e){let t=e.ownerDocument??document,n=t.defaultView??(typeof window<"u"?window:null),o=`dm-cselect-menu-${++Dn}`,{valueDesc:s,indexDesc:c}=On(e),m=()=>c?.get?Number(c.get.call(e)):e.selectedIndex,u=()=>s?.get?String(s.get.call(e)):e.value,w=(l,y)=>{let C=m(),D=u();return s?.set?s.set.call(e,l.value):e.value=l.value,m()!==y&&(c?.set?c.set.call(e,y):e.selectedIndex=y),m()!==C||u()!==D},i=t.createElement("button");i.type="button",i.className=Nt,i.setAttribute("aria-haspopup","listbox"),i.setAttribute("aria-expanded","false");let _=t.createElement("span");_.className="dm-cselect-label";let k=t.createElement("span");k.className="dm-cselect-caret",k.setAttribute("aria-hidden","true"),k.appendChild(Nn(t)),i.append(_,k);let b=!1,f=null,A=null,g=[],p=-1,S=null,L=null,T=!1,j=!1,E=!1,F="",oe,Re=()=>{F="",oe!==void 0&&(clearTimeout(oe),oe=void 0)},_e=()=>{let l=m();if(l>=0&&l<e.options.length)return e.options[l]??null;let y=u();for(let C=0;C<e.options.length;C++){let D=e.options[C];if(D&&D.value===y)return D}return e.options[0]??null},Z=()=>{let l=_e();_.textContent=Pt(l);let y=l?.getAttribute("lang");y?_.setAttribute("lang",y):_.removeAttribute("lang")},ke=()=>{let l=[Nt];e.classList&&e.classList.forEach(C=>{C&&C!==We&&C!==Nt&&l.push(C)});let y=l.join(" ");i.className!==y&&(i.className=y),i.disabled=!!e.disabled,i.hidden=!!e.hidden,i.title=e.title||"",e.id?i.dataset.selectId=e.id:delete i.dataset.selectId;for(let C of["aria-label","aria-labelledby","aria-describedby"]){let D=e.getAttribute(C);D!==null?i.setAttribute(C,D):i.removeAttribute(C)}for(let C of Mn){let D=e.style?.[C]??"";i.style[C]!==D&&(i.style[C]=D)}b&&(i.disabled||i.hidden)&&v(!1)},$=()=>{if(!j){j=!0;try{e.classList.contains(We)||e.classList.add(We),e.tabIndex!==-1&&(e.tabIndex=-1),e.getAttribute("aria-hidden")!=="true"&&e.setAttribute("aria-hidden","true")}finally{j=!1}}},ne=()=>{if(!b||!f)return;let l=m();for(let y=0;y<g.length;y++){let C=g[y],D=C.index===l;C.button.setAttribute("aria-selected",String(D)),C.button.classList.toggle("is-selected",D)}},X=(l,y=!0)=>{if(l<0||l>=g.length){p>=0&&p<g.length&&g[p].button.classList.remove("is-active"),p=-1,i.removeAttribute("aria-activedescendant");return}p>=0&&p<g.length&&p!==l&&g[p].button.classList.remove("is-active"),p=l;let C=g[l];C.button.classList.add("is-active"),i.setAttribute("aria-activedescendant",C.button.id),y&&typeof C.button.scrollIntoView=="function"&&C.button.scrollIntoView({block:"nearest"})},B=(l,y)=>{let C=g.length;if(C===0)return-1;let D=l;for(;D>=0&&D<C;){if(!g[D].disabled)return D;D+=y}return-1},H=()=>B(0,1),P=()=>B(g.length-1,-1),U=(l,y=!0)=>{if(l.disabled)return;let C=w(l.option,l.index);if(Z(),v(y),C){let D=n?.Event??Event;e.dispatchEvent(new D("input",{bubbles:!0})),e.dispatchEvent(new D("change",{bubbles:!0}))}},ee=()=>{if(!f)return;f.replaceChildren(),g=[];let l=m(),y=0,C=(D,I,z)=>{if(I.hidden)return;let te=!!(z||I.disabled),O=Pt(I),Y=I.index,G=t.createElement("button");G.type="button",G.id=`${o}-opt-${y++}`,G.className="dm-cselect-option",G.setAttribute("role","option"),G.dataset.value=I.value;let re=Y===l;G.setAttribute("aria-selected",String(re)),re&&G.classList.add("is-selected"),G.tabIndex=-1,te&&(G.disabled=!0,G.setAttribute("aria-disabled","true")),I.title&&(G.title=I.title);let ie=I.getAttribute("lang");ie&&G.setAttribute("lang",ie);let Se=t.createElement("span");Se.className="dm-cselect-option-label",Se.textContent=O;let ge=t.createElement("span");ge.className="dm-cselect-check",ge.setAttribute("aria-hidden","true"),ge.appendChild(In(t)),G.append(Se,ge);let Jt=g.length,Qe={option:I,button:G,index:Y,disabled:te,label:O};g.push(Qe),G.addEventListener("pointerenter",()=>{te||X(Jt,!1)}),G.addEventListener("pointerdown",He=>{He.preventDefault()}),G.addEventListener("click",He=>{He.preventDefault(),He.stopPropagation(),U(Qe,!0)}),D.appendChild(G)};for(let D=0;D<e.children.length;D++){let I=e.children[D];if(I)if(I.tagName==="OPTGROUP"){let z=I;if(z.hidden)continue;let te=t.createElement("div");if(te.className="dm-cselect-group",te.setAttribute("role","presentation"),z.label){let O=t.createElement("div");O.className="dm-cselect-group-label",O.setAttribute("role","presentation"),O.textContent=z.label,te.appendChild(O)}for(let O=0;O<z.children.length;O++){let Y=z.children[O];Y&&Y.tagName==="OPTION"&&C(te,Y,!!z.disabled)}te.childElementCount>0&&f.appendChild(te)}else I.tagName==="OPTION"&&C(f,I,!1)}},x=()=>{if(!f||!b)return;let l=i.getBoundingClientRect(),y=n?.innerWidth||t.documentElement.clientWidth||1024,C=n?.innerHeight||t.documentElement.clientHeight||768;if(l.bottom<0||l.top>C||l.width===0&&l.height===0){v(!1);return}let D=4,I=8,z=260,te=Math.min(Math.max(l.width,120),Math.max(120,y-I*2));f.style.minWidth=`${Math.round(te)}px`,f.style.maxWidth=`${Math.max(120,y-I*2)}px`,f.style.maxHeight=`${z}px`,f.style.left="0px",f.style.top="0px";let O=f.getBoundingClientRect(),Y=Math.min(Math.max(O.width||te,te),Math.max(120,y-I*2)),G=Math.min(Math.max(f.scrollHeight+2,O.height||0),z),re=l.left;re+Y>y-I&&(re=y-I-Y),re=Math.max(I,re);let ie=C-l.bottom-D-I,Se=l.top-D-I,ge=ie<G&&Se>ie,Qe=Math.max(72,Math.min(z,Math.floor(ge?Se:ie)));f.style.maxHeight=`${Qe}px`,f.dataset.placement=ge?"top":"bottom";let He=Math.min(G,Qe),Rt=ge?l.top-D-He:l.bottom+D;Rt=Math.max(I,Math.min(C-I-He,Rt));let mt=Math.round(re),ft=Math.round(Rt);if(f.style.left=`${mt}px`,f.style.top=`${ft}px`,A===t.body)return;let Ge=f.getBoundingClientRect();Number.isFinite(Ge.left)&&Number.isFinite(Ge.top)&&(Math.abs(Ge.left-mt)>1||Math.abs(Ge.top-ft)>1)&&(f.style.left=`${Math.round(mt-(Ge.left-mt))}px`,f.style.top=`${Math.round(ft-(Ge.top-ft))}px`)},v=(l=!1)=>{b&&(b=!1,Re(),Ue.get(t)===pt&&Ue.delete(t),S?.abort(),S=null,f&&(f.remove(),f=null),A=null,g=[],p=-1,i.setAttribute("aria-expanded","false"),i.removeAttribute("aria-controls"),i.removeAttribute("aria-activedescendant"),l&&i.isConnected&&!i.disabled&&!i.hidden&&i.focus({preventScroll:!0}))},R=(l="selected")=>{if(i.disabled||i.hidden||!i.isConnected)return;let y=Ue.get(t);if(y&&y!==pt&&y.close(!1),b){x();return}f=t.createElement("div"),f.id=o,f.className=Ln,f.setAttribute("role","listbox");let C=i.getAttribute("aria-label");C&&f.setAttribute("aria-label",C);let D=i.getAttribute("aria-labelledby");if(D&&f.setAttribute("aria-labelledby",D),ee(),g.length===0){f=null;return}if(A=e.closest("dialog[open]")??t.body,!A){f=null;return}if(b=!0,Ue.set(t,pt),f.style.visibility="hidden",A.appendChild(f),i.setAttribute("aria-expanded","true"),i.setAttribute("aria-controls",o),x(),!b||!f)return;f.style.visibility="";let I=m(),z=-1;l==="first"?z=H():l==="last"?z=P():(z=g.findIndex(re=>re.index===I&&!re.disabled),z<0&&(z=H())),X(z,!0);let te=n?.AbortController??AbortController;S=new te;let{signal:O}=S;t.addEventListener("pointerdown",re=>{let ie=re.target;if(!ie||f?.contains(ie)||i===ie||i.contains(ie))return;let Se=e.labels;if(Se){for(let ge=0;ge<Se.length;ge++)if(Se[ge]?.contains(ie))return}v(!1)},{capture:!0,signal:O}),n?.addEventListener("blur",()=>v(!1),{signal:O});let Y,G=()=>{Y!==void 0||!n||(Y=n.requestAnimationFrame(()=>{Y=void 0,x()}))};O.addEventListener("abort",()=>{Y!==void 0&&n?.cancelAnimationFrame(Y)},{once:!0}),n?.addEventListener("resize",G,{passive:!0,signal:O}),t.addEventListener("scroll",re=>{let ie=re.target;ie&&f&&(ie===f||f.contains(ie))||G()},{capture:!0,passive:!0,signal:O}),A.tagName==="DIALOG"&&A.addEventListener("cancel",re=>{b&&(re.preventDefault(),v(!0))},{signal:O})},Q=l=>{let y=l.toLowerCase();F+=y,oe!==void 0&&clearTimeout(oe),oe=setTimeout(()=>{F="",oe=void 0},650);let C=F.length>1&&[...F].every(O=>O===y),D=C?y:F,I=b?g.map((O,Y)=>({pos:Y,label:O.label.toLowerCase(),disabled:O.disabled})):Array.from(e.options).filter(O=>!O.hidden).map(O=>({pos:O.index,label:Pt(O).toLowerCase(),disabled:!!(O.disabled||O.parentElement?.tagName==="OPTGROUP"&&O.parentElement.disabled)}));if(I.length===0)return-1;let z=b?p:I.findIndex(O=>O.pos===m()),te=C||D.length===1?(z+1)%I.length:Math.max(0,z);for(let O=0;O<I.length;O++){let Y=I[(te+O)%I.length];if(!Y.disabled&&Y.label.startsWith(D))return Y.pos}return-1},ce=l=>{if(b&&!(l.isComposing||l.keyCode===229)){if(l.key==="Escape"){l.preventDefault(),l.stopImmediatePropagation(),v(!0);return}if(l.key==="Tab"){v(!1);return}if(l.key==="ArrowDown"){l.preventDefault(),l.stopPropagation();let y=p<0?H():B(p+1,1);y>=0&&X(y,!0);return}if(l.key==="ArrowUp"){l.preventDefault(),l.stopPropagation();let y=p<0?P():B(p-1,-1);y>=0&&X(y,!0);return}if(l.key==="Home"||l.key==="PageUp"){l.preventDefault(),l.stopPropagation();let y=H();y>=0&&X(y,!0);return}if(l.key==="End"||l.key==="PageDown"){l.preventDefault(),l.stopPropagation();let y=P();y>=0&&X(y,!0);return}if(l.key==="Enter"||l.key===" "&&F===""){l.preventDefault(),l.stopPropagation(),p>=0&&p<g.length?U(g[p],!0):v(!0);return}if(l.key.length===1&&!l.ctrlKey&&!l.metaKey&&!l.altKey){l.preventDefault(),l.stopPropagation();let y=Q(l.key);y>=0&&X(y,!0)}}};i.addEventListener("pointerdown",()=>{E=!0,queueMicrotask(()=>{E=!1})}),i.addEventListener("click",l=>{l.preventDefault(),l.stopPropagation(),!i.disabled&&(i.focus({preventScroll:!0}),b?v(!0):R("selected"))}),i.addEventListener("keydown",l=>{if(!b&&!(l.isComposing||l.keyCode===229)&&!i.disabled){if(l.key==="ArrowDown"){l.preventDefault(),l.stopPropagation(),R("selected");return}if(l.key==="ArrowUp"){l.preventDefault(),l.stopPropagation(),R("selected");return}if(l.key==="Home"){l.preventDefault(),l.stopPropagation(),R("first");return}if(l.key==="End"){l.preventDefault(),l.stopPropagation(),R("last");return}if(l.key==="Enter"||l.key===" "&&F===""){l.preventDefault(),l.stopPropagation(),R("selected");return}if(l.key.length===1&&!l.ctrlKey&&!l.metaKey&&!l.altKey){l.preventDefault(),l.stopPropagation();let y=Q(l.key);if(y>=0&&y<e.options.length){let C=e.options[y];if(C&&!C.disabled){let D=w(C,y);if(Z(),D){let I=n?.Event??Event;e.dispatchEvent(new I("input",{bubbles:!0})),e.dispatchEvent(new I("change",{bubbles:!0}))}}}}}}),e.addEventListener("click",l=>{e.classList.contains(We)&&(E||(l.preventDefault(),l.stopPropagation(),!(i.disabled||!i.isConnected)&&(i.focus({preventScroll:!0}),b?v(!0):R("selected"))))}),e.addEventListener("focus",()=>{e.classList.contains(We)&&i.isConnected&&!i.disabled&&!i.hidden&&i.focus({preventScroll:!0})}),e.addEventListener("change",()=>{Z(),ne()}),e.addEventListener("input",()=>{Z(),ne()});let Ce=n?.MutationObserver??(typeof MutationObserver<"u"?MutationObserver:void 0),ut=()=>{if(Ht(e)){Dt();return}if($(),ke(),Z(),b)if(ee(),g.length===0)v(!1);else{x();let l=m(),y=g.findIndex(C=>C.index===l&&!C.disabled);X(y>=0?y:H(),!1)}};Ce&&(L=new Ce(()=>{j||ut()}));let Sn=()=>{T||!L||(T=!0,L.observe(e,{childList:!0,subtree:!0,characterData:!0,attributes:!0,attributeFilter:En}))},Yt=()=>{!T||!L||(T=!1,L.disconnect?.())},xn=()=>{if(Ht(e)){Dt();return}let l=e.parentNode;if(!l){Z();return}$(),ke(),Z(),e.nextSibling!==i&&l.insertBefore(i,e.nextSibling),Sn()},Cn=()=>{v(!1),Yt(),i.remove()},Dt=()=>{v(!1),Yt(),i.remove(),j=!0;try{e.classList.remove(We),e.tabIndex===-1&&e.removeAttribute("tabindex"),e.getAttribute("aria-hidden")==="true"&&e.removeAttribute("aria-hidden")}finally{j=!1}},pt={select:e,trigger:i,labelEl:_,isOpen:()=>b,mount:xn,unmount:Cn,demote:Dt,syncAll:ut,syncLabel:Z,syncMenuSelection:ne,open:R,close:v,handleOpenKeydown:ce};return pt}function et(e){if(!e||e.tagName!=="SELECT")return;let t=Xe.get(e);if(Ht(e)){t?.demote();return}let n=t??Pn(e);t||Xe.set(e,n),n.mount()}function nn(e,t){if(rn(e)){if(Rn(e)){t.add(e);return}if(typeof e.querySelectorAll=="function"){let n=e.querySelectorAll("select");for(let r=0;r<n.length;r++){let o=n[r];o&&o.tagName==="SELECT"&&t.add(o)}}}}function vt(e=typeof document<"u"?document:void 0){if(!e||!e.documentElement)return()=>{};if(It.has(e))return()=>{};It.add(e);let t=e.defaultView??(typeof window<"u"?window:null);if(typeof e.querySelectorAll=="function"){let s=e.querySelectorAll("select");for(let c=0;c<s.length;c++)et(s[c])}let n=s=>{let c=Ue.get(e);c&&c.handleOpenKeydown(s)};t?.addEventListener("keydown",n,{capture:!0});let r=t?.MutationObserver??(typeof MutationObserver<"u"?MutationObserver:void 0),o=null;return r&&(o=new r(s=>{let c=new Set,m=new Set;for(let u=0;u<s.length;u++){let w=s[u];if(w){for(let i=0;i<w.addedNodes.length;i++)nn(w.addedNodes[i],c);for(let i=0;i<w.removedNodes.length;i++)nn(w.removedNodes[i],m)}}for(let u of m)u.isConnected||Xe.get(u)?.unmount();for(let u of c)u.isConnected&&et(u)}),o.observe(e.documentElement,{childList:!0,subtree:!0})),()=>{o?.disconnect?.(),t?.removeEventListener("keydown",n,{capture:!0}),Ue.get(e)?.close(!1),It.delete(e)}}function d(e,t="",...n){let r=document.createElement(e);t&&(r.className=t);for(let o of n)o!=null&&o!==!1&&r.append(o instanceof Node?o:String(o));return r}function Oe(e,t,...n){let r=document.createElementNS("http://www.w3.org/2000/svg",e);for(let o in t)r.setAttribute(o,t[o]);return r.append(...n),r}var q=(...e)=>d("div","row",...e),se=(...e)=>d("div","stack",...e),J=e=>d("span","mono",String(e??"—")),N=e=>d("small","muted",e),K=(e,t="")=>d("span","badge "+t,e),pe=(e,...t)=>d("section","panel stack",d("h3","",a(e)),...t);function de(e,t=!1){let n=d("div","toast "+(t?"bad":""),e);n.setAttribute("role",t?"alert":"status"),document.getElementById("toasts")?.append(n),setTimeout(()=>n.remove(),5500)}function tt(e){e instanceof DOMException&&e.name==="AbortError"||de(e instanceof Error?e.message:String(e),!0)}function he(e){Promise.resolve().then(e).catch(tt)}function ue(e,t,n=""){let r=d("button",n,e);return r.type="button",r.onclick=async()=>{if(!r.disabled){r.disabled=!0;try{await t()}catch(o){tt(o)}finally{r.disabled=!1}}},r}var M=(e,t,n="")=>ue(a(e),t,n);function W(e="",t="text"){let n=d("input");return n.type=t,n.value=e,n}function qe(e,t=0,n){let r=W(String(e),"number");return r.min=String(t),n!==void 0&&(r.max=String(n)),r}function yt(e){let t=d("textarea","mono");return t.value=e,t.spellcheck=!1,t}function me(e,t){let n=d("select");for(let r of e){let[o,s]=typeof r=="string"?[r,a(r)]:r;n.add(new Option(s,o))}return t!==void 0&&(n.value=t),et(n),n}function V(e,t){return d("label","field",d("span","",a(e)),t)}function nt(e,t,n){let r=W("","checkbox");return r.checked=t,r.onchange=()=>n?.(r.checked),d("label","check",r,a(e))}function Le(e,...t){let n=d("dialog","dialog"),r=d("h2","",a(e));return r.id="dialog-"+ ++Hn,n.setAttribute("aria-labelledby",r.id),n.append(d("div","dialog-head",r,wt("×","close",()=>n.close())),...t.filter(o=>o instanceof Node||typeof o=="string")),n.onclose=()=>n.remove(),document.body.append(n),n.showModal(),n}var Hn=0;function wt(e,t,n){let r=ue(e,n,"icon");return r.title=a(t),r.setAttribute("aria-label",a(t)),r}async function _t(e,t){if(navigator.clipboard?.writeText)await navigator.clipboard.writeText(e);else{let n=d("textarea");n.value=e;let r=document.activeElement;n.readOnly=!0,n.style.cssText="position:fixed;inset:0;opacity:0;pointer-events:none",(t??r?.closest("dialog[open]")??document.body).append(n);try{if(n.focus({preventScroll:!0}),n.select(),document.activeElement!==n||n.selectionStart!==0||n.selectionEnd!==n.value.length||!document.execCommand("copy"))throw Error(a("error"))}finally{n.remove(),r instanceof HTMLElement&&r.focus({preventScroll:!0})}}de(a("copied"))}function Me(e,t,n){let r=d("button","primary",a(e));r.type="submit";let o=d("form","stack",...t,d("div","actions",r));return o.onsubmit=async s=>{if(s.preventDefault(),!r.disabled){r.disabled=!0;try{await n()}catch(c){tt(c)}finally{r.disabled=!1}}},o}function rt(e,t,n){return d("div","segments",...e.map(r=>{let o=M(r,()=>n(r),t===r?"selected":"");return o.setAttribute("aria-pressed",String(r===t)),o}))}var we=(...e)=>d("div","form-grid",...e);function Ne(e,t,n){if(e.aborted)return;let r=!1,o=setInterval(async()=>{if(!(r||document.hidden)){r=!0;try{await n()}catch(s){tt(s)}finally{r=!1}}},t);e.addEventListener("abort",()=>clearInterval(o),{once:!0})}function ze(e){let t=new AbortController,n=()=>t.abort();return e.aborted?n():e.addEventListener("abort",n,{once:!0,signal:t.signal}),t}function Ve(e){return e.state==="orphaned"||e.deployment?.phase==="interrupted"||e.deployment?.blocked==="rollback_blocked"}function je(e,t=Date.now()){let n=e.telemetry;if(Ve(e)||!n||n.online!==!0||!Number.isSafeInteger(n.sampled_at_ms)||n.sampled_at_ms<=0)return;let r=t-n.sampled_at_ms;if(!(!Number.isSafeInteger(n.players)||n.players<0||r>15e3||r<-3e4))return n}function kt(e){if(!e||!Number.isFinite(e))return"—";let t=new Date(e);return t.toDateString()===new Date().toDateString()?t.toLocaleTimeString(xe):t.toLocaleString(xe,{dateStyle:"short",timeStyle:"short"})}function qt(e,t,n){let r=d("div","revision",N(a(e)),J(t?.slice(0,9)),n&&N("SHA-256 · "+n.slice(0,10)));return r.title=[t,n].filter(Boolean).join(`
`),r}function on(e,t){let n=t.runtime,r=n.deployment,o=je(n),s=(o?.save_warnings??0)>0,c=Ve(n),m=r?.phase==="waiting"?"pendingDeploy":r?.phase,u=s?"volatile_saves":!o&&r?.phase==="waiting"&&["players","confirming","handshake"].includes(r.blocked??"")?"probe_missing":r?.blocked,w=d("div","revisions",qt("currentVer",n.git_commit,r?.active_sha256),qt("candidateVer",r?.candidate_commit,r?.candidate_sha256),qt("previousVer",n.previous_commit,r?.previous_sha256)),i=q(d("h3","",a("release")),m&&K(a(m),/failed|interrupted/.test(m)?"bad":u?"amber":"ok"),u&&d("span",s?"bad":"muted",a(u==="players"?"occupied":/^(busy|changed|expired)$/.test(u)?"drain_deferred":u==="probe_missing"?"outdated":u))),_=n.next_pull_at_ms??(n.last_pull_at_ms&&t.auto_pull_interval_mins?n.last_pull_at_ms+t.auto_pull_interval_mins*6e4:void 0);if(e.replaceChildren(i,w,d("div","release-foot",N(a("lastOK")+" · "+kt(r?.last_success_ms)),N(a("lastPull")+" · "+kt(n.last_pull_at_ms)),!!t.auto_pull_interval_mins&&N(a("nextPull")+" · "+kt(_)))),c||m==="prepared_offline"){let A=d("div","release-guidance",a(c?"reviewGuide":"preparedGuide"));A.setAttribute("role","status"),e.append(A),!c&&t.no_cache&&e.append(N(a("noCacheNotice")))}if(!o){n.state==="running"&&!c&&u!=="probe_missing"&&e.append(K(a("outdated"),"amber"));return}let k=o.round,b=q(K(a("players")+" · "+o.players,"ok"),K(a("saveWarnings")+" · "+(o.save_warnings??"—"),s?"bad":""),K(a("errorsSinceBoot")+" · "+(o.runtime_errors??"—"),o.runtime_errors?"amber":""),N(a("sampleAt")+" · "+kt(o.sampled_at_ms)));if(e.append(b),!k)return;let f=d("div","round-windows");for(let A of["fast_init","first","second","steady"]){let g=k[A],p=A==="first"?"0–60 s":A==="second"?"60–120 s":a(A),S=g?.ticks>0&&[g.ticks,g.overruns,g.max_ms,g.input_wait_ms].every(Number.isFinite)?g.ticks:0,L=d("meter");L.max=S||1,L.value=S?g.overruns:0,L.setAttribute("aria-label",p+" · "+a("overBudget")),f.append(d("div","window"+(L.value?" slow":""),d("strong","",p),J(S?g.overruns+" / "+S:"—"),L,N(a("slowest")+" · "+(S?g.max_ms.toFixed(1)+" ms":"—")),N(a("maxInput")+" · "+(S?g.input_wait_ms.toFixed(1)+" ms":"—"))))}e.append(q(d("h3","",a("roundHealth")),N(a("overBudget")+" / Tick"),k.first_view_ms>0&&N(a("firstView")+" · "+Math.round(k.first_view_ms)+" ms")),f)}var Bn=["operator","developer","atelier"];function Vt(e,t){let n=ue("",t,"fleet-card"),r=je(e.runtime);return n.append(d("span","dot "+(e.runtime.state==="running"&&r?.ready!==!1&&r?"live":"")),se(d("strong","",e.name),Ve(e.runtime)&&K(a("interrupted"),"amber"),J(e.branch+" · "+(e.runtime.git_commit?.slice(0,7)??"—")+" · :"+e.http_port)),d("span","fleet-count",J(r?.players),N(a("players")))),n}function ot(e){return se(...Object.keys(Te).map((t,n)=>{let r=ue("",()=>e.create(t),"template");return r.append(d("span","template-icon",["⌘","◇","+"][n]),se(d("strong","",a(t)),J(Te[t].repo.replace("https://github.com/","").replace(".git","")||a("templateDesc"))),d("span","arrow","↗")),r}))}function an(e){let t=[J(""),J("")];function n(i){let _=i.filter(b=>b.runtime.state==="running"),k=i.some(b=>Ve(b.runtime)||b.runtime.state==="deploying");t[0].textContent=k?"—":String(_.length).padStart(2,"0"),t[1].textContent=k||_.some(b=>!je(b.runtime))?"—":String(_.reduce((b,f)=>b+je(f.runtime).players,0)).padStart(2,"0")}n(e.instances);let r=K(a(h.demo?"demo":"health"),h.demo?"amber":"ok");r.title=[a(h.demo?"demo":"health"),e.info.version,e.info.workspace_root].filter(Boolean).join(" · ");let o=d("section","hero",d("div","hero-content",r,d("h1","",a("hero")),d("p","",a("deck")),e.can("manage_instances")&&ue("＋ "+a("newServer"),()=>e.create(),"primary"),d("div","hero-stats",...["runningCount","players"].map((i,_)=>q(d("b","",t[_]),d("span","",a(i))))))),s=Bn.filter(i=>i==="developer"?e.can("use_developer"):i==="atelier"?e.can("use_atelier"):!0),c=d("div","persona-grid",...s.map(i=>{let _=ue("",()=>e.navigate(i),"persona"),k=d("img");return k.src=Be("./assets/persona-"+i+".svg"),k.alt="",_.append(k,d("div","persona-copy",q(d("h3","",a(i)),d("span","arrow","↗")),N(a(i+"Desc")))),_})),m=d("section","overview-panel",q(d("h2","",a("fleet")),M("openFleet",()=>e.navigate("operator"),"text-btn")),se()),u=m.lastElementChild;function w(i){n(i),u.replaceChildren(...i.map(_=>Vt(_,()=>e.navigate("operator",_.id)))),i.length||u.append(N(a("emptyFleet")))}w(e.instances),Ne(e.signal,5e3,async()=>{let i=await e.sampleFleet();i&&(u.contains(document.activeElement)?n(i):w(i))}),e.root.append(o,d("section","workspace-section",d("h2","section-title",a("workspaces")),c),d("div","overview-bottom",m,e.can("manage_instances")&&d("section","overview-panel",d("h2","",a("templates")),ot(e))))}var qn=new Map;function sn(e,t=1,n=1){return{name:e,dirs:t,frames:n,delays:Array(n).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function ln(e){return"data:image/png;base64,"+qn.get(e).png_base64}var Vn={...Bt,t:a,api:h,buildApiUrl:Ze,HttpError:ye,withBridgeToken:Be,buildAtelierImageUrl:en,blankState:sn,demoImage:ln,imports:ot},cn;function Ke(){return cn??=new Promise((e,t)=>{let n=document.createElement("script");n.services=Vn;let r="?v=6382d9166e";n.src=Be(`./tools.js${r}`),n.onload=n.onerror=()=>{n.remove(),n.tools?e(n.tools):(cn=void 0,t(Error(a("error"))))},document.head.append(n)})}var it=e=>async t=>{let n=N(a("loading"));t.root.append(n);try{let r=await Ke();t.signal.aborted||r[e](t)}catch(r){if(!t.signal.aborted)throw t.root.append(M("refresh",()=>it(e)(t))),r}finally{n.remove()}};function dn(e,t){let n=e?e.split(`
`):[],r=t?t.split(`
`):[],o=[],s=0,c=0,m=n.length,u=r.length;for(;s<m&&c<u&&n[s]===r[c];)o.push({kind:"same",text:n[s++]}),c++;for(;m>s&&u>c&&n[m-1]===r[u-1];)m--,u--;let w=m-s,i=u-c,_=i+1,k=s,b=c,f=w*i<=1e6?new Uint32Array((w+1)*_):null;if(f)for(let A=w-1;A>=0;A--)for(let g=i-1;g>=0;g--){let p=A*_+g;f[p]=n[k+A]===r[b+g]?1+f[p+_+1]:Math.max(f[p+1],f[p+_])}for(;s<m||c<u;){let A=(s-k)*_+c-b;s<m&&c<u&&n[s]===r[c]?(o.push({kind:"same",text:n[s++]}),c++):s<m&&(c===u||!f||f[A+_]>=f[A+1])?o.push({kind:"remove",text:n[s++]}):o.push({kind:"add",text:r[c++]})}for(;s<n.length;s++)o.push({kind:"same",text:n[s]});return o}var un=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];function jn(e,t){let n=[...e],r=q(),o=W();function s(){r.replaceChildren(...n.map((m,u)=>{let w=ue(m+" ×",()=>{n.splice(u,1),t([...n]),s()},"chip");return w.title=a("remove"),w}))}let c=()=>{let m=o.value.trim();m&&!n.includes(m)&&(n.push(m),t([...n])),o.value="",s()};return o.onkeydown=m=>{(m.key==="Enter"||m.key===",")&&(m.preventDefault(),c())},o.onblur=c,s(),se(r,q(o,M("add",c)))}function $e(e,t,n,r){if(h.demo||e.info.local_picker===!1)return t;let o=M("browse",async()=>{try{let c=await h.request("system/pick-path",{method:"POST",body:{kind:n,extensions:r}});!c.cancelled&&c.path&&(t.value=ve(n==="file"&&c.in_workspace&&c.relative_path?c.relative_path:c.path))}catch(c){let m=c.status;if(m===403||m===501)o.hidden=!0,de(a("pickerUnavailable"),!0);else throw c}}),s=q();return t.before(s),s.append(t,o),s}function pn(e,t,n,r,o){let s={};function c(p,S="text"){let L=p.endsWith("_port"),T=String(t[p]??""),j=p==="dme_path"||p==="worktree_dir",E=L?qe(T,1,65535):W(j?ve(T):T,S);return E.required=["name","http_port","dme_path","bind_addr"].includes(p),s[p]=()=>L?E.value?E.valueAsNumber:null:j?ve(E.value):E.value,V(p,p==="dme_path"?$e(e,E,"file",["dme"]):p==="worktree_dir"?$e(e,E,"folder"):E)}function m(p,S,L=!1){let T=nt(S??(p==="auto_restart"?p:"flag_"+p),!!(t[p]??L));return s[p]=()=>T.querySelector("input").checked,T}function u(p){let S=t[p];return s[p]=()=>S,V(p,jn(S,L=>{S=L}))}let w=me(["legacy","pubkey","email","email-verify","sso"],t.auth_mode),i=me([250,500,1e3,2e3,5e3].map(p=>[String(p),p+" ms"]),String(t.hot_reload_interval_ms??500)),_=yt(t.extra_args.join(`
`));s.hot_reload_interval_ms=()=>Number(i.value)||500;let k=se();function b(p="",S=""){let L=W(p),T=W(S);L.setAttribute("aria-label",a("key")),T.setAttribute("aria-label",a("value"));let j=q(L,T,M("remove",()=>j.remove()));k.append(j)}Object.entries(t.extra_env).forEach(([p,S])=>b(p,S));let f=Me("save",[pe("network",we(...["name","dme_path","worktree_dir","bind_addr","http_port","byond_native_port","byond_topic_port","public_url"].map(p=>c(p)))),pe("runtime",q(...["lenient","fast_init","hot_reload","hot_reload_watch","no_cache","auto_restart"].map(p=>m(p))),q(m("replay_enabled","replayEnabled",!0),m("replay_publish","replayPublish",!0),m("replay_include_chat","replayIncludeChat",!0),m("replay_include_statpanel","replayIncludeStatpanel",!0)),u("defines"),we(V("auth_mode",w),V("hotWatchInterval",i),V("extra_args",_)),d("h4","",a("extra_env")),k,M("add",()=>b())),pe("community",we(...["server_name","server_desc","server_region","hub_url","hub_public_key","admin_token"].map(p=>c(p,p==="admin_token"?"password":"text")),u("server_tags")))],async()=>{let p=A();if(!e.can("manage_instances"))for(let S of["admin_token","webhook_secret","extra_env","extra_args","worktree_dir"])delete p[S];for(let S of Object.keys(p))JSON.stringify(p[S])===JSON.stringify(g[S])&&delete p[S];Object.keys(p).length&&await h.request(n,{method:"PUT",body:p}),await e.refresh(),de(a("saved"))});e.can("manage_git")||(f.hidden=!0);function A(){let p=Object.fromEntries(Object.entries(s).map(([S,L])=>[S,L()]));return p.auth_mode=w.value,p.extra_args=_.value.split(`
`).filter(Boolean),p.extra_env=Object.fromEntries(Array.from(k.children).map(S=>Array.from(S.querySelectorAll("input"),L=>L.value)).filter(([S])=>S)),p}let g=A();r.append(f),e.can("read_configs")&&he(()=>Fn(e,n,r,o))}async function Fn(e,t,n,r){let o=await h.request(t+"/configs",{signal:r,wrap:"files"}),s=[...new Set([...un,...o.map(i=>i.path)])],c=me(s.map(i=>[i,i])),m=se();n.append(pe("files",V("file",c),m));let u=0;async function w(){let i=++u,_=c.value;m.replaceChildren(N(a("loading")));let k=o.find(L=>L.path===_),b=!k||k.exists===!1?{raw:"",entries:[],format:_.endsWith(".json")?"json":"ss13_txt"}:await h.request(t+"/configs/file",{query:{path:_},wrap:"file",signal:r});if(i!==u||r.aborted)return;let f=b.raw,A="visual",g=se(),p=d("div");function S(L){if(A=L,p.replaceChildren(rt(["visual","raw"],A,S)),g.replaceChildren(),A==="raw"){let T=yt(f);T.setAttribute("aria-label",a("raw")),T.oninput=()=>{f=T.value},g.append(T);return}if(b.format==="json"){let T;try{if(T=JSON.parse(f||"{}"),!T||typeof T!="object"||Array.isArray(T))throw Error()}catch{S("raw");return}for(let[j,E]of Object.entries(T)){let F=W(typeof E=="string"?E:JSON.stringify(E));F.oninput=()=>{try{T[j]=typeof E=="string"?F.value:JSON.parse(F.value),F.setCustomValidity(""),f=JSON.stringify(T,null,2)+`
`}catch{F.setCustomValidity(a("invalid"))}},g.append(V(j,F))}Object.keys(T).length||S("raw")}else{let T=f.split(`
`);for(let j=0;j<T.length;j++){let E=/^(\s*)([^#\s]\S*)(\s*)(.*)$/.exec(T[j]);if(!E)continue;let F=W(E[4]);F.oninput=()=>{T[j]=E[1]+E[2]+(F.value?(E[3]||" ")+F.value:""),f=T.join(`
`)},g.append(V(E[2],F))}g.children.length||S("raw")}}m.replaceChildren(p,g,e.can("edit_configs")&&M("previewDiff",()=>{for(let E of g.querySelectorAll("input"))if(!E.reportValidity())return;let L=dn(b.raw,f),T=d("pre","diff",...L.map(E=>d("div",E.kind,(E.kind==="add"?"+":E.kind==="remove"?"-":" ")+" "+E.text))),j=Le("previewDiff",T,N(a("backupHint")),M("save",async()=>{let E=await h.request(t+"/configs/file",{method:"PUT",body:{path:_,raw:f},wrap:"result",signal:r});j.close(),de(E.backup_path?a("backup",{path:E.backup_path}):a("saved")),k?k.exists=!0:o.push({path:_,exists:!0}),await w()},"primary"))})),S(A)}c.onchange=()=>he(w),await w()}function mn(e,t,n){let r=Math.max(...t,1)*1.15,o=t.map((c,m)=>[240*m/Math.max(1,t.length-1),52-c/r*50].join(",")).join(" "),s=Oe("svg",{viewBox:"0 0 240 56",preserveAspectRatio:"none","aria-hidden":"true"},Oe("polygon",{points:"0,56 "+o+" 240,56",fill:"currentColor",opacity:".14"}),Oe("polyline",{points:o,fill:"none",stroke:"currentColor","stroke-width":"2"}));return d("div","metric",N(a(e)),J((t.at(-1)??"—")+" "+n),s)}async function fn(e,t,n,r){r.throwIfAborted();let o=me(["all","stdout","runtime.log"]),s=W("","search"),c=d("div","log-output"),m=d("div","metric-grid"),u=K(a("connecting")),w=!1,i=M("pause",()=>{w=!w,i.textContent=a(w?"resume":"pause"),w||oe(!0)}),_=[],k=[],b=[],f=new Set,A=new Intl.DateTimeFormat(void 0,{timeStyle:"medium"}),g=0,p=0,S=!1,L,T,j;r.addEventListener("abort",()=>{L!==void 0&&cancelAnimationFrame(L),T!==void 0&&cancelAnimationFrame(T)},{once:!0});function E(B){r.aborted||(j=B,T===void 0&&(T=requestAnimationFrame(()=>{T=void 0,F(j)})))}function F(B){if(!B||!Number.isFinite(B.tick_lag_ms)){m.replaceChildren(N(a("outdated")));return}_.push(B.tick_lag_ms),k.push(B.players),_.length>60&&(_.shift(),k.shift()),m.replaceChildren(mn("tickMs",_,"ms"),mn("players",k,""),d("div","metric",N(a("phase")),J(B.phase),N(a("uptime")+" · "+Math.floor(B.uptime_secs)+" s")))}function oe(B=!1){r.aborted||w&&!B||(S||=B,L===void 0&&(L=requestAnimationFrame(Re)))}function Re(){if(L=void 0,w&&!S)return;let B=b[0]?.id??g;if(S||p<=B)c.replaceChildren(),p=B,S=!1;else for(;c.firstElementChild&&Number(c.firstElementChild.getAttribute("data-log-id"))<B;)c.firstElementChild.remove();let H=s.value.toLowerCase(),P=o.value,U=document.createDocumentFragment();for(let ee=p-B;ee<b.length;ee++){let x=b[ee],v=x.message;if(P!=="all"&&P!==x.stream||H&&!v.toLowerCase().includes(H))continue;let R=/error|fatal|exception/i.test(v)?"ERROR":/warn/i.test(v)?"WARN":"INFO",Q=new Date(x.ts_ms??x.ts??Date.now()),ce=d("div","log-line",J(Number.isFinite(Q.getTime())?A.format(Q):"—"),K(a(R),R==="ERROR"?"bad":R==="WARN"?"amber":"ok"),J(x.stream),d("span","",v));ce.dataset.logId=String(x.id),U.append(ce)}p=g,c.append(U),w||(c.scrollTop=Number.MAX_SAFE_INTEGER)}function _e(B,H="stdout"){let P=typeof B=="string"?{line:B,stream:H}:B;if(P.seq!==void 0){if(f.has(P.seq))return;f.add(P.seq)}let U=String(P.line??P.text??"");if(b.push({id:g++,seq:P.seq,ts:P.ts_ms??P.ts??Date.now(),stream:P.stream??H,message:U.length>16384?U.slice(0,16383)+"…":U}),b.length>500){let ee=b.shift();ee.seq!==void 0&&f.delete(ee.seq)}oe()}s.oninput=()=>oe(!0),n.append(m,pe("logs",q(u,V("stream",o),V("search",s),i,M("clear",()=>{b.length=0,f.clear(),oe(!0)})),c)),E(e.runtime.telemetry);let Z=[],ke=!1;async function $(){if(!(h.demo||ke||o.value==="stdout")){ke=!0;try{let H=(await h.request(t+"/logs",{query:{tail:200,source:"runtime"},signal:r,wrap:"lines"})).slice(-200).map(U=>U.slice(0,16385)),P=Math.min(Z.length,H.length);for(;P;){let U=Z.length-P,ee=0;for(;ee<P&&Z[U+ee]===H[ee];)ee++;if(ee===P)break;P--}for(let U=P;U<H.length;U++)_e(H[U],"runtime.log");Z=H}catch{}finally{ke=!1}}}if(o.onchange=()=>{oe(!0),$()},h.demo){(await h.request(t+"/logs",{signal:r})).forEach(H=>_e(H)),u.textContent=a("demo"),Ne(r,2500,async()=>{let H=(await h.request("instances",{signal:r})).find(P=>P.id===e.id);E(H?.runtime.telemetry),H?.runtime.state==="running"&&_e("[tick] "+H.runtime.telemetry?.tick+" · "+H.runtime.telemetry?.tick_lag_ms+" ms")});return}$(),Ne(r,4e3,$);let ne=new EventSource(Xt(e.id,h.token));r.addEventListener("abort",()=>{ne.onmessage=ne.onopen=ne.onerror=null,ne.close()},{once:!0});function X(B){let H=B.data;try{let P=JSON.parse(H);(P?.line!==void 0||P?.text!==void 0)&&(H=P)}catch{}_e(H)}ne.onmessage=X,ne.addEventListener("log",X,{signal:r}),ne.addEventListener("telemetry",B=>{try{let H=JSON.parse(B.data);E(H.telemetry??(H.sampled_at_ms?H:void 0))}catch{}},{signal:r}),ne.onopen=()=>{u.textContent=a("online")},ne.onerror=()=>{u.textContent=a(ne.readyState===EventSource.CLOSED?"offline":"connecting"),E()}}var hn=new Map,Ye="git";function gn(e,t){e.create(t);let n=document.querySelector("dialog.dialog[open]:last-of-type")?.querySelectorAll("input");!n||n.length!==5||n[2].type!=="text"||($e(e,n[2],"folder"),$e(e,n[4],"file",["dme"]))}function bn(e){let t=d("aside","rail stack",q(d("h2","",a("fleet")),e.can("manage_instances")&&M("newInstance",()=>gn(e),"text-btn"))),n=se();t.append(n);function r(x){n.contains(document.activeElement)||n.replaceChildren(...x.map(v=>{let R=Vt(v,()=>e.navigate("operator",v.id));return R.classList.toggle("current",v.id===e.selected),R}))}r(e.instances);let o=se();e.root.append(d("div","work-layout",t,o));let s=e.instances.find(x=>x.id===e.selected);if(!s){o.append(pe("newInstance",N(a("emptyFleet")),ot({...e,create:x=>gn(e,x)})));return}let c="instances/"+encodeURIComponent(s.id),m=K(""),u=s.external_managed?K(a("externalManaged")):"";u&&s.systemd_unit&&(u.title=s.systemd_unit);let w=q(d("h1","",s.name),m,u),i=d("a","button",a("game")+(e.embedded?"":" ↗"));i.href=s.public_url?.trim()||"http://127.0.0.1:"+s.http_port+"/",e.embedded&&parent!==window?i.onclick=x=>{x.preventDefault(),parent.postMessage({type:"dmrun-studio-launch-game",address:i.href,title:s.name},location.origin)}:(i.target="_blank",i.rel="noopener noreferrer");let _=!1,k=!1,b=!1,f=!1;async function A(x,v){if(_)throw Error(a("noProbe"));if(b||k&&x!=="start")throw Error(a("interrupted"));let R;try{R=await h.request(c+"/"+x,{method:"POST",body:v,allowFailure:x==="git/sync"})}catch(Q){if(x!=="deploy-round-end"||!(Q instanceof ye)||Q.status!==404)throw Q;R=await h.request(c+"/deploy",{method:"POST",body:{mode:"round_end"}})}if(x==="git/sync"&&R.ok===!1&&!R.has_conflicts)throw Error(R.message||R.error||a("error"));x.startsWith("git/")&&hn.set(s.id,R),await e.refresh(),de(R?.message||a("done"))}function g(x){let v=d("p","bad");v.hidden=!0,v.setAttribute("role","alert");let R=x==="start",Q=Le(R?"reviewStart":x,d("p","",a(R?"reviewConfirm":"confirmAction")),v,q(M("cancel",()=>Q.close()),M("confirm",async()=>{try{await A(x),Q.close()}catch(ce){v.hidden=!1,v.textContent=ce instanceof Error?ce.message:a("error")}},R?"primary":"danger")));e.signal.addEventListener("abort",()=>Q.close(),{once:!0})}let p=M("start",()=>k?g("start"):A("start"),"primary"),S=M("stop",()=>g("stop"),"danger"),L=M("restart",()=>g("restart")),T=M("deploy",()=>A("deploy-round-end"),"primary"),j=M("cancelDeploy",()=>A("cancel-deploy")),E=M("prepareOffline",()=>A("deploy",{mode:"manual"})),F=M("prewarm",()=>A("prewarm")),oe=M("rollback",()=>A("git/rollback",{})),Re=q(p,T,E,j,F,oe,i,L,S);Re.classList.add("instance-actions");let _e=d("section","release"),Z=d("div","badge amber",a("noProbe"),M("refresh",H));Z.setAttribute("role","alert");let ke=d("div"),$=se(),ne,X;o.append(w,Z,Re,_e,ke,$);function B(x){_=!x,Z.hidden===_&&(Z.hidden=!_),$.inert=ke.inert=Re.inert=_,_e.hidden=Re.hidden=_;let v=x?.runtime,R=!!v&&["starting","running","deploying","stopping"].includes(v.state),Q=v&&je(v);if(ne=Q,k=!!v&&Ve(v),f=v?.deployment?.phase==="prepared_offline",b=!!v&&(["starting","deploying","stopping"].includes(v.state)||["draining","verifying","opening","switching","recovering"].includes(v.deployment?.phase??"")),$.inert=_||(k||b||f)&&Ye!=="console",Ye==="roundControls"&&X&&v?.state==="running"&&!k&&!b&&X.update(Q),m.className="badge "+(v?.state==="running"&&Q?.ready&&!b?"ok":"amber"),m.textContent=a(v&&(v.state!=="running"||Q)?v.state:"outdated"),!x||!v){n.replaceChildren();return}let ce=!!x.external_managed,Ce=e.can("operate_instance"),ut=e.can("manage_git");p.hidden=ce||!Ce||R||b,p.textContent=a(k?"reviewStart":f?"activateOffline":"start"),S.hidden=L.hidden=ce||!Ce||!R||k||b,T.hidden=ce||!Ce||!R||k||b||v.pending_deploy,E.hidden=ce||!Ce||R||b||f||k||!x.repo_url,j.hidden=ce||!Ce||k||b||!(f||v.pending_deploy&&v.deployment?.phase==="waiting"),F.hidden=ce||!Ce||k||b||f||x.no_cache===!0,oe.hidden=!ut||k||b||f,i.hidden=!Q?.ready,on(_e,x)}async function H(){let x=await e.sampleFleet();e.signal.aborted||(x&&r(x),B(x?.find(v=>v.id===s.id)))}B(s),Ne(e.signal,3500,H);let P=ze(e.signal),U=[...e.can("manage_git")||e.can("operate_instance")?["git"]:[],"roundControls","liveOps",...e.can("read_configs")||e.can("manage_git")?["engine"]:[],"console"];U.includes(Ye)||(Ye=U[0]);function ee(x){if(U.includes(x)||(x=U[0]),P.abort(),P=ze(e.signal),X=void 0,Ye=x,$.inert=_||(k||b||f)&&x!=="console",ke.replaceChildren(rt(U,x,ee)),$.replaceChildren(),x==="git")Gn(e,s,c,$,A);else if(x==="roundControls"){let v=P.signal;$.replaceChildren(N(a("loading"))),he(async()=>{try{let R=await Ke();if(v.aborted)return;X=R.roundControls(c,i.href,v,{instance:s,embedded:e.embedded,can:e.can,onInstanceUpdated:e.refresh}),$.replaceChildren(X.card),X.update(ne)}catch(R){v.aborted||$.replaceChildren(N(String(R)))}})}else if(x==="liveOps"){let v=P.signal;$.replaceChildren(N(a("loading"))),he(async()=>{try{let R=await Ke();if(v.aborted)return;$.replaceChildren(R.liveOps(e,s,c,v))}catch(R){v.aborted||$.replaceChildren(N(String(R)))}})}else x==="engine"?pn(e,s,c,$,P.signal):he(()=>fn(s,c,$,P.signal))}ee(Ye)}function Gn(e,t,n,r,o){let s=W(t.repo_url),c=W(t.branch),m=me([0,5,15,30,60,360].map(g=>[String(g),g===0?a("manual"):g<60?a("minutes",{n:g}):a("hours",{n:g/60})]),String(t.auto_pull_interval_mins)),u=me(["manual","round_end","immediate"],t.auto_deploy_mode),w=W(t.webhook_secret,"password"),i=new URL(t.webhook_path||n,location.protocol==="file:"?"http://127.0.0.1:8400":location.origin).href,_=W(i);_.readOnly=!0,r.append(pe("policy",Me("savePolicy",[we(V("repo_url",$e(e,s,"folder")),V("branch",c),V("interval",m),V("deployMode",u)),V("webhook",q(_,M("copy",()=>_t(i)))),...e.can("manage_instances")?[V("secret",q(w,M("reveal",()=>{w.type=w.type==="password"?"text":"password"}),M("copy",()=>_t(w.value))))]:[]],async()=>{let g={repo_url:ve(s.value),branch:c.value,auto_pull_interval_mins:Number(m.value),auto_deploy_mode:u.value};e.can("manage_instances")&&(g.webhook_secret=w.value),await h.request(n,{method:"PUT",body:g}),await e.refresh(),de(a("saved"))}),M("sync",()=>o("git/sync"))));let k=qe("",1);k.required=!0;let b=W(),f=pe("merges",Me("addPr",[we(V("pr",k),V("prTitle",b))],async()=>{await h.request(n+"/test-merges",{method:"POST",body:{pr_number:k.valueAsNumber,title:b.value,enabled:!0}}),await e.refresh()}));for(let g of t.test_merges??[]){let p=n+"/test-merges/"+g.pr_number,S=nt("enabled",g.enabled);S.querySelector("input").onchange=()=>he(async()=>{let L=S.querySelector("input");L.disabled=!0;try{await h.request(p,{method:"PATCH",body:{enabled:L.checked}}),await e.refresh()}catch(T){throw L.checked=g.enabled,T}finally{L.disabled=!1}}),f.append(d("div","record",q(J("#"+g.pr_number),d("strong","",g.title),K(a(g.last_status),g.last_status==="conflict"?"bad":"ok"),J(g.commit_sha?.slice(0,7))),N(g.last_message),q(S,M("remove",async()=>{await h.request(p,{method:"DELETE"}),await e.refresh()}))))}let A=hn.get(t.id);r.append(f,pe("syncResult",J((A?.previous_commit??t.runtime.previous_commit??"—")+" → "+(A?.commit??t.runtime.git_commit??"—")),A?.has_conflicts&&K(a("conflict"),"bad"),A?.message&&N(A.message),...(A?.changed_files??[]).map(J))),e.can("manage_instances")&&r.append(M("remove",()=>{let g=Le("remove",d("p","",a("confirmDelete",{name:t.name})),M("confirm",async()=>{await h.request(n,{method:"DELETE"}),g.close(),await e.refresh()},"danger"))},"danger"))}function Pe(e,t){try{return t!==void 0&&localStorage.setItem("dmrun_studio_"+e,t),localStorage.getItem("dmrun_studio_"+e)}catch{return null}}var Ft=new URL(location.href),fe=Ft.searchParams,ct=document.documentElement,Je=/^(1|true)$/.test(fe.get("embed")??"");Je&&(ct.dataset.embed="1");var vn=e=>new RegExp(`(?:^|;\\s*)${e}=([^;]+)`).exec(document.cookie)?.[1];h.bridgeToken=document.querySelector('meta[name="dmrun-bridge-token"]')?.content.trim()||fe.get("dmrun_tok")?.trim()||decodeURIComponent(location.port&&vn("dmrun_tok_"+location.port)||vn("dmrun_tok")||"");h.token=fe.get("token")??Pe("token")??"";var Lt={overview:an,operator:bn,developer:it("developer"),atelier:it("atelier"),access:it("access")},xt=e=>/^(?:atelier-)?(world|dmi|gags|dmm)$/i.exec(e?.trim()??"")?.[1].toLowerCase(),yn=e=>{let t=(e??"").trim().toLowerCase().replace(/^#/,"");return xt(t)||t.startsWith("atelier")?"atelier":t==="dev"?"developer":Object.hasOwn(Lt,t)?t:void 0},Gt=e=>e&&/^(?:zh|en|ja|jp|ko|kr|ru|es)/i.test(e.trim())?Ot(e):void 0,Wt=e=>e==="light"||e==="dark"||e==="system"?e:void 0,Wn=yn(fe.get("persona")),Ct=xt(fe.get("tool"))??xt(fe.get("persona"));if(fe.has("token")||fe.has("dmrun_tok")){fe.has("token")&&Pe("token",h.token),fe.delete("token"),fe.delete("dmrun_tok");try{history.replaceState(history.state,"",Ft)}catch{location.replace(Ft.href)}}ht(Gt(fe.get("lang"))??Gt(Pe("lang"))??"zh-Hans");var Ee=Wt(fe.get("theme"))??Wt(Pe("theme"))??"dark",wn=typeof matchMedia=="function"?matchMedia("(prefers-color-scheme: light)"):null,Mt=()=>{let e=Ee==="system"?wn?.matches?"light":"dark":Ee;ct.dataset.theme=ct.style.colorScheme=e};Mt();wn?.addEventListener?.("change",()=>{Ee==="system"&&(Mt(),dt())});var _n=()=>{let e=location.hash.slice(1);return Object.hasOwn(Lt,e)?e:Wn??"overview"},le=_n(),At="",be={},zt=[],jt=new AbortController,ae="connecting",at,Ut=d("header","topbar"),Fe=d("aside","demo-banner"),st=d("main","main"),Kt=d("div","toasts");Kt.id="toasts";Kt.setAttribute("aria-live","polite");document.querySelector("#studio").append(Ut,Fe,st,Kt);vt(document);var lt=e=>!be.principal||be.principal.permissions.includes(e),kn=e=>e==="access"?lt("manage_access")||lt("view_audit"):e==="developer"?lt("use_developer"):e==="atelier"?lt("use_atelier"):!0;function dt(){if(ct.lang=xe,Ut.hidden=Je,!Je){let t=d("img");t.src=Be("./assets/dmrun-studio-mark.svg"),t.alt="";let n=ue("",()=>Tt("overview"),"brand");n.append(t,a("brand"));let r=d("nav","tabs");r.setAttribute("aria-label",a("nav"));for(let u of Object.keys(Lt).filter(kn)){let w=M(u,()=>Tt(u),u===le?"active":"");u===le&&w.setAttribute("aria-current","page"),r.append(w)}let o=me(gt.map(u=>[u,Zt[u]]),xe);o.className="utility",o.style.cssText="width:auto;padding:3px 6px",o.title=a("language"),o.setAttribute("aria-label",o.title),o.setAttribute("aria-label",a("language")),o.onchange=()=>{ht(o.value),Pe("lang",xe),De()};let s=wt(Ee==="system"?"◐":ct.dataset.theme==="dark"?"☀":"☾","theme",()=>{Ee=Ee==="dark"?"light":Ee==="light"?"system":"dark",Pe("theme",Ee),Mt(),dt()}),c=M(h.token?"unlocked":"lock",$t,"utility");c.prepend(Un());let m=be.principal?K(a("role_"+be.principal.role),be.principal.role==="owner"||be.principal.role==="operator"?"ok":"amber"):"";Ut.replaceChildren(n,r,d("div","utilities",K(a(ae),ae==="online"?"ok":"amber"),m,c,o,s))}let e=h.demo?void 0:be.self_update;if(h.demo)Fe.hidden=!1,Fe.replaceChildren(a("banner"),location.protocol!=="file:"?ue(a("refresh")+" API",Ie):"");else if(e?.staged_binary_pending){Fe.hidden=!1;let t=async()=>{try{await h.request("studio/restart",{method:"POST",body:{}}),de(a("studioRestarting"),"ok"),setTimeout(()=>{Ie()},2200)}catch(r){de(String(r?.message??r),"err")}},n=!be.principal||be.principal.permissions.includes("manage_access");Fe.replaceChildren(a("studioUpdateReady"),n?ue(a("studioRestartNow"),()=>{t()}):"")}else Fe.hidden=!0,Fe.replaceChildren()}function Un(){return Oe("svg",{viewBox:"0 0 16 16",width:"14","aria-hidden":"true"},Oe("path",{d:"M4.5 7V5a3.5 3.5 0 017 0v2M3 7h10v7H3z",fill:"none",stroke:"currentColor"}))}var St=0;async function Et(e){let t=++St,n=e?ze(e):new AbortController,r=setTimeout(()=>n.abort(),1e4);try{let o=await h.request("instances",{wrap:"instances",signal:n.signal});if(!Array.isArray(o))throw Error(a("error"));return t!==St||e?.aborted?void 0:(zt=o,e&&ae==="offline"&&(ae=h.demo?"demo":"online",dt()),o.some(s=>s.id===At)||(At=o[0]?.id??""),o)}catch(o){if(!e)throw o;!e.aborted&&t===St&&(ae="offline",le==="operator"?dt():De())}finally{clearTimeout(r),n.abort()}}async function zn(){await Et()&&De()}function Tt(e,t){if(t&&(At=t),le=e,location.hash!=="#"+e)try{history.pushState(null,"","#"+e)}catch{location.hash=e}De(),window.scrollTo(0,0)}window.addEventListener("hashchange",()=>{let e=_n();le!==e&&(le=e,De())});Je&&window.addEventListener("message",e=>{if(e.source!==parent||e.origin!==location.origin||e.data?.type!=="dmrun-studio-sync")return;let t=e.data,n=!1,r=Wt(t.theme);r&&(Ee=r,Mt());let o=Gt(t.lang),s=xt(t.tool),c=yn(t.view);o&&o!==xe&&(ht(o),n=!0),s&&s!==Ct&&(Ct=s,n=!0),c&&c!==le&&(le=c,n=!0),n&&De()});function De(){if(jt.abort(),jt=new AbortController,dt(),st.replaceChildren(),ae==="connecting"){st.append(N(a("loading")));return}if(ae==="locked"||ae==="offline"){st.append(d("section","hero",d("div","hero-content",K(a("brand"),"amber"),d("h1","",a(ae)),ae==="locked"?q(M("lock",$t,"primary"),le==="atelier"&&Ct==="world"&&M("demo",()=>Ie(!0))):q(M("refresh",Ie,"primary"),M("demo",()=>Ie(!0))))));return}kn(le)||(le="overview");let e=d("div","view "+le);st.append(e);let t={root:e,signal:jt.signal,instances:zt,info:be,selected:At,embedded:Je,initialTool:Ct,can:lt,navigate:Tt,refresh:zn,sampleFleet:()=>Et(t.signal),create:Kn};he(()=>Lt[le](t))}async function Kn(e){let t=e??"nova";async function n(k,b,f,A,g){let p=await h.request("instances",{method:"POST",body:{name:k,repo_url:b,branch:f,dme_path:A,http_port:g,defines:["CBT"],lenient:!0},wrap:"instance"});await Et(),Tt("operator",p?.id),de(a("done"))}let r=Math.max(8379,...zt.map(k=>k.http_port))+1;if(e&&e!=="custom"){await n(Te[e].name,Te[e].repo,"master","tgstation.dme",r);return}let o=me(Object.keys(Te),t),s=W(),c=W(),m=W("master"),u=W("tgstation.dme"),w=qe(r,1,65535);s.required=c.required=m.required=u.required=w.required=!0;let i=()=>{s.value=Te[o.value].name,c.value=Te[o.value].repo};o.onchange=i,i();let _=Le("newInstance",Me("create",[V("preset",o),we(V("name",s),V("http_port",w)),V("repo_url",c),we(V("branch",m),V("dme_path",u))],async()=>{await n(s.value.trim(),ve(c.value),m.value,ve(u.value),w.valueAsNumber),_.close()}))}function $t(){if(at?.open)return;let e=W(h.token,"password");e.autocomplete="off",e.required=!0;let t=N("");t.setAttribute("role","alert"),t.hidden=!0;let n;e.addEventListener("input",()=>{n?.abort(),t.hidden=!0});let r=Le("unlockTitle",N(a("tokenHint")),h.worldDraft?.recovery(),Me("lock",[V("token",e),t],async()=>{let o=e.value.trim(),s=h.session;if(t.hidden=!0,location.protocol!=="file:"){let c={...h,demo:void 0,token:o,onUnauthorized:()=>{}},m=n=new AbortController,u=setTimeout(()=>m.abort(new DOMException(a("error"),"TimeoutError")),1e4),w=()=>r.open&&r===at&&h.session===s&&e.value.trim()===o&&n===m;try{let i=await c.request("instances",{wrap:"instances",signal:m.signal});if(!w()||m.signal.aborted)return;if(!Array.isArray(i))throw Error(a("error"))}catch(i){w()&&i.name!=="AbortError"&&(t.textContent=i.message||a("error"),t.hidden=!1,e.focus());return}finally{clearTimeout(u),n=void 0}}if(o!==h.token){if(await h.worldDraft?.confirmSwitch()===!1||!r.open||r!==at||h.session!==s)return;h.worldDraft?.forget(),h.token=o}else if(ae==="online"&&le==="atelier"){r.close();return}Pe("token",h.token),r.close(),await Ie()}),M("signout",async()=>{let o=h.session;await h.worldDraft?.confirmSwitch()!==!1&&(!r.open||r!==at||h.session!==o||(h.worldDraft?.forget(),h.token="",Pe("token",""),r.close(),await Ie()))},"text-btn"));r.addEventListener("close",()=>n?.abort(),{once:!0}),at=r,e.focus()}h.onUnauthorized=()=>{ae="locked",De(),$t()};async function Ie(e=location.protocol==="file:"){if(!!h.demo!==e){let n=h.session;if(await h.worldDraft?.confirmSwitch()===!1||h.session!==n)return;h.worldDraft?.forget()}let t=++h.session;St++,ae="connecting",h.demo=void 0,De();try{if(e){let n=await Ke();if(h.session!==t)return;h.demo=n.demoTransport,be={mode:"demo"}}else for(let n of["studio/info","health"])try{let r=await h.request(n,{wrap:"info",signal:AbortSignal.timeout(5e3)});if(h.session!==t)return;be=r;break}catch(r){if(h.session!==t)return;if(n==="health"||r instanceof ye&&r.status===401)throw r}if(await Et(),h.session!==t)return;ae=e?"demo":"online"}catch(n){if(h.session!==t)return;ae=n instanceof ye&&n.status===401?"locked":"offline"}De(),Je&&parent!==window&&parent.postMessage({type:"dmrun-studio-ready",status:ae,view:le},location.origin)}he(Ie);})();
