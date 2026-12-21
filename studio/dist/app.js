"use strict";(()=>{var Mn=Object.defineProperty;var En=(e,t)=>{for(var n in t)Mn(e,n,{get:t[n],enumerable:!0})};function Ee(e){let t=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(t)&&!/^[a-z]:/i.test(t))return t;let n=t.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(n.startsWith("//")?"/":"")+n.replace(/\/{2,}/g,"/")}var rn=`brand|DMRun Studio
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
externalGitHint|外部托管实例：拉取更新后将直接原地同步并触发实时热更新，不会等待回合结束或重启进程。|External systemd instance: pulls fast-forward in place and trigger live hot reload without waiting for round end or restarting.|外部託管實例：拉取更新後將直接原地同步並觸發即時熱更新，不會等待回合結束或重啟進程。`;var kt=["zh-Hans","zh-Hant","en","ja","ko","ru","es"],on={"zh-Hans":"简体中文","zh-Hant":"繁體中文",en:"English",ja:"日本語",ko:"한국어",ru:"Русский",es:"Español"};function Ht(e,t="zh-Hans"){let n=(e??"").trim().toLowerCase().replace(/_/g,"-");if(/^zh-(?:hant|tw|hk|mo)/.test(n))return"zh-Hant";if(/^zh/.test(n))return"zh-Hans";for(let[r,a]of[[/^en/,"en"],[/^(?:ja|jp)/,"ja"],[/^(?:ko|kr)/,"ko"],[/^ru/,"ru"],[/^es/,"es"]])if(r.test(n))return a;return t}var Re=Object.fromEntries(kt.map(e=>[e,Object.create(null)]));Re.zh=Re["zh-Hans"];for(let e of rn.split(`
`)){let[t,n,r,a,...c]=e.split("|");Re.zh[t]=n,Re.en[t]=r||n,Re["zh-Hant"][t]=a||n,kt.slice(3).forEach((d,u)=>Re[d][t]=c[u]||Re.en[t])}var Se="zh-Hans";function St(e){Se=Ht(e)}function o(e,t={}){return(Re[Se][e]??Re.en[e]??e).replace(/\{(\w+)\}/g,(n,r)=>String(t[r]??n))}function dt(e,t={}){let[n,r]=e.split("?"),a=new URLSearchParams(r);for(let[d,u]of Object.entries(t))u!==void 0&&a.set(d,String(u));let c=a.toString();return(n.startsWith("/api/v1/")?n:"/api/v1/"+n.replace(/^\/+/,""))+(c?"?"+c:"")}function qe(e,t=m.bridgeToken){if(!t||e.includes("dmrun_tok="))return e;let[n,r]=e.split("#");return n+(n.includes("?")?"&":"?")+"dmrun_tok="+encodeURIComponent(t)+(r!==void 0?"#"+r:"")}function an(e,t=""){return dt("instances/"+encodeURIComponent(e)+"/logs/stream",{token:t||void 0,dmrun_tok:m.bridgeToken||void 0})}function sn(e,t=""){return dt("atelier/dmi/image",{path:Ee(e),token:t||void 0,dmrun_tok:m.bridgeToken||void 0})}var be=class extends Error{status;detail;constructor(t,n,r){super(r?`${n}: ${r}`:n),this.status=t,this.detail=r}},m={session:0,token:"",bridgeToken:"",demo:void 0,onUnauthorized:()=>{},worldDraft:void 0,async request(e,t={}){let{method:n="GET",query:r,body:a,signal:c,wrap:d}=t,u=this.session;c?.throwIfAborted();let g;if(this.demo)g=this.demo(e,t);else{let i=await fetch(dt(e,r),{method:n,signal:c,cache:"no-store",credentials:"same-origin",headers:{Accept:"application/json",...a&&{"Content-Type":"application/json"},...this.token&&{Authorization:"Bearer "+this.token},...this.bridgeToken&&{"X-DMRun-Token":this.bridgeToken}},body:a?JSON.stringify(a):void 0});if(c?.throwIfAborted(),u!==m.session)throw new DOMException("Stale session","AbortError");i.status===401&&this.onUnauthorized();let _=await i.text();if(c?.throwIfAborted(),u!==m.session)throw new DOMException("Stale session","AbortError");try{g=_?JSON.parse(_):{}}catch{throw new be(i.status,i.ok?o("error"):"HTTP "+i.status)}if(!i.ok||g?.ok===!1&&!t.allowFailure){let y=String(g?.error??g?.message??"HTTP "+i.status),h=typeof g?.detail=="string"&&g.detail.trim()?g.detail.trim():void 0;throw new be(i.status,y,h)}}let p=g?.data??g;return d&&p&&typeof p=="object"&&d in p?p[d]:p}};var Le={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var Ft={};En(Ft,{action:()=>Z,area:()=>Bn,badge:()=>U,btn:()=>A,copy:()=>tt,disclosure:()=>Ze,el:()=>l,enhanceSelect:()=>ut,field:()=>z,form:()=>Fe,grid:()=>Ge,iconButton:()=>Tt,input:()=>ie,installCustomSelectObserver:()=>At,modal:()=>xe,mono:()=>j,muted:()=>E,numeric:()=>mt,panel:()=>Ve,poll:()=>De,report:()=>pt,row:()=>H,run:()=>Te,scoped:()=>nt,segment:()=>Vt,select:()=>me,stack:()=>ye,svg:()=>Ie,toast:()=>ae,toggle:()=>et});var Ct="http://www.w3.org/2000/svg",Ye="dm-cselect-native",Ut="dm-cselect-trigger",Rn="dm-cselect-menu",Ln=["flex","width","minWidth","maxWidth"],Dn=["disabled","hidden","class","title","aria-label","aria-labelledby","aria-describedby","style","lang","id","multiple","size","data-native-select","label","selected"],On=0,Bt=new WeakSet,ct=new WeakMap,Xe=new WeakMap,ln=new WeakMap;function cn(e){return!!e&&e.nodeType===1}function Nn(e){return cn(e)&&e.tagName==="SELECT"}function qt(e){return!!(!e||e.tagName!=="SELECT"||typeof e.options>"u"||e.multiple||Number(e.size)>1||e.dataset?.nativeSelect==="true")}function Pn(e){let n=e.ownerDocument?.defaultView?.HTMLSelectElement?.prototype??Object.getPrototypeOf(e);if(!n)return{};let r=ln.get(n);if(r)return r;let a=Object.getOwnPropertyDescriptor(n,"value"),c=Object.getOwnPropertyDescriptor(n,"selectedIndex"),d={valueDesc:a,indexDesc:c};if(ln.set(n,d),a?.get&&a?.set)try{Object.defineProperty(n,"value",{configurable:!0,enumerable:a.enumerable??!0,get(){return a.get.call(this)},set(u){a.set.call(this,u);let g=ct.get(this);g&&(g.syncLabel(),g.isOpen()&&g.syncMenuSelection())}})}catch{}if(c?.get&&c?.set)try{Object.defineProperty(n,"selectedIndex",{configurable:!0,enumerable:c.enumerable??!0,get(){return c.get.call(this)},set(u){c.set.call(this,u);let g=ct.get(this);g&&(g.syncLabel(),g.isOpen()&&g.syncMenuSelection())}})}catch{}return d}function In(e){let t=e.createElementNS(Ct,"svg");t.setAttribute("viewBox","0 0 12 12"),t.setAttribute("width","12"),t.setAttribute("height","12"),t.setAttribute("fill","none"),t.setAttribute("stroke","currentColor"),t.setAttribute("stroke-width","1.65"),t.setAttribute("stroke-linecap","round"),t.setAttribute("stroke-linejoin","round"),t.setAttribute("aria-hidden","true");let n=e.createElementNS(Ct,"path");return n.setAttribute("d","M2.5 4.25 6 7.75 9.5 4.25"),t.appendChild(n),t}function Hn(e){let t=e.createElementNS(Ct,"svg");t.setAttribute("viewBox","0 0 14 14"),t.setAttribute("width","13"),t.setAttribute("height","13"),t.setAttribute("fill","none"),t.setAttribute("stroke","currentColor"),t.setAttribute("stroke-width","2"),t.setAttribute("stroke-linecap","round"),t.setAttribute("stroke-linejoin","round"),t.setAttribute("aria-hidden","true");let n=e.createElementNS(Ct,"path");return n.setAttribute("d","M2.5 7.4 5.5 10.4 11.5 3.8"),t.appendChild(n),t}function Wt(e){return e?(e.label||e.textContent||"").trim():""}function Un(e){let t=e.ownerDocument??document,n=t.defaultView??(typeof window<"u"?window:null),a=`dm-cselect-menu-${++On}`,{valueDesc:c,indexDesc:d}=Pn(e),u=()=>d?.get?Number(d.get.call(e)):e.selectedIndex,g=()=>c?.get?String(c.get.call(e)):e.value,p=(s,b)=>{let k=u(),M=g();return c?.set?c.set.call(e,s.value):e.value=s.value,u()!==b&&(d?.set?d.set.call(e,b):e.selectedIndex=b),u()!==k||g()!==M},i=t.createElement("button");i.type="button",i.className=Ut,i.setAttribute("aria-haspopup","listbox"),i.setAttribute("aria-expanded","false");let _=t.createElement("span");_.className="dm-cselect-label";let y=t.createElement("span");y.className="dm-cselect-caret",y.setAttribute("aria-hidden","true"),y.appendChild(In(t)),i.append(_,y);let h=!1,f=null,C=null,S=[],L=-1,V=null,q=null,T=!1,F=!1,X=!1,I="",te,ce=()=>{I="",te!==void 0&&(clearTimeout(te),te=void 0)},ue=()=>{let s=u();if(s>=0&&s<e.options.length)return e.options[s]??null;let b=g();for(let k=0;k<e.options.length;k++){let M=e.options[k];if(M&&M.value===b)return M}return e.options[0]??null},fe=()=>{let s=ue();_.textContent=Wt(s);let b=s?.getAttribute("lang");b?_.setAttribute("lang",b):_.removeAttribute("lang")},ve=()=>{let s=[Ut];e.classList&&e.classList.forEach(k=>{k&&k!==Ye&&k!==Ut&&s.push(k)});let b=s.join(" ");i.className!==b&&(i.className=b),i.disabled=!!e.disabled,i.hidden=!!e.hidden,i.title=e.title||"",e.id?i.dataset.selectId=e.id:delete i.dataset.selectId;for(let k of["aria-label","aria-labelledby","aria-describedby"]){let M=e.getAttribute(k);M!==null?i.setAttribute(k,M):i.removeAttribute(k)}for(let k of Ln){let M=e.style?.[k]??"";i.style[k]!==M&&(i.style[k]=M)}h&&(i.disabled||i.hidden)&&P(!1)},Me=()=>{if(!F){F=!0;try{e.classList.contains(Ye)||e.classList.add(Ye),e.tabIndex!==-1&&(e.tabIndex=-1),e.getAttribute("aria-hidden")!=="true"&&e.setAttribute("aria-hidden","true")}finally{F=!1}}},ge=()=>{if(!h||!f)return;let s=u();for(let b=0;b<S.length;b++){let k=S[b],M=k.index===s;k.button.setAttribute("aria-selected",String(M)),k.button.classList.toggle("is-selected",M)}},W=(s,b=!0)=>{if(s<0||s>=S.length){L>=0&&L<S.length&&S[L].button.classList.remove("is-active"),L=-1,i.removeAttribute("aria-activedescendant");return}L>=0&&L<S.length&&L!==s&&S[L].button.classList.remove("is-active"),L=s;let k=S[s];k.button.classList.add("is-active"),i.setAttribute("aria-activedescendant",k.button.id),b&&typeof k.button.scrollIntoView=="function"&&k.button.scrollIntoView({block:"nearest"})},we=(s,b)=>{let k=S.length;if(k===0)return-1;let M=s;for(;M>=0&&M<k;){if(!S[M].disabled)return M;M+=b}return-1},$=()=>we(0,1),_e=()=>we(S.length-1,-1),O=(s,b=!0)=>{if(s.disabled)return;let k=p(s.option,s.index);if(fe(),P(b),k){let M=n?.Event??Event;e.dispatchEvent(new M("input",{bubbles:!0})),e.dispatchEvent(new M("change",{bubbles:!0}))}},B=()=>{if(!f)return;f.replaceChildren(),S=[];let s=u(),b=0,k=(M,D,Q)=>{if(D.hidden)return;let re=!!(Q||D.disabled),R=Wt(D),J=D.index,G=t.createElement("button");G.type="button",G.id=`${a}-opt-${b++}`,G.className="dm-cselect-option",G.setAttribute("role","option"),G.dataset.value=D.value;let oe=J===s;G.setAttribute("aria-selected",String(oe)),oe&&G.classList.add("is-selected"),G.tabIndex=-1,re&&(G.disabled=!0,G.setAttribute("aria-disabled","true")),D.title&&(G.title=D.title);let se=D.getAttribute("lang");se&&G.setAttribute("lang",se);let Ae=t.createElement("span");Ae.className="dm-cselect-option-label",Ae.textContent=R;let he=t.createElement("span");he.className="dm-cselect-check",he.setAttribute("aria-hidden","true"),he.appendChild(Hn(t)),G.append(Ae,he);let nn=S.length,lt={option:D,button:G,index:J,disabled:re,label:R};S.push(lt),G.addEventListener("pointerenter",()=>{re||W(nn,!1)}),G.addEventListener("pointerdown",We=>{We.preventDefault()}),G.addEventListener("click",We=>{We.preventDefault(),We.stopPropagation(),O(lt,!0)}),M.appendChild(G)};for(let M=0;M<e.children.length;M++){let D=e.children[M];if(D)if(D.tagName==="OPTGROUP"){let Q=D;if(Q.hidden)continue;let re=t.createElement("div");if(re.className="dm-cselect-group",re.setAttribute("role","presentation"),Q.label){let R=t.createElement("div");R.className="dm-cselect-group-label",R.setAttribute("role","presentation"),R.textContent=Q.label,re.appendChild(R)}for(let R=0;R<Q.children.length;R++){let J=Q.children[R];J&&J.tagName==="OPTION"&&k(re,J,!!Q.disabled)}re.childElementCount>0&&f.appendChild(re)}else D.tagName==="OPTION"&&k(f,D,!1)}},N=()=>{if(!f||!h)return;let s=i.getBoundingClientRect(),b=n?.innerWidth||t.documentElement.clientWidth||1024,k=n?.innerHeight||t.documentElement.clientHeight||768;if(s.bottom<0||s.top>k||s.width===0&&s.height===0){P(!1);return}let M=4,D=8,Q=260,re=Math.min(Math.max(s.width,120),Math.max(120,b-D*2));f.style.minWidth=`${Math.round(re)}px`,f.style.maxWidth=`${Math.max(120,b-D*2)}px`,f.style.maxHeight=`${Q}px`,f.style.left="0px",f.style.top="0px";let R=f.getBoundingClientRect(),J=Math.min(Math.max(R.width||re,re),Math.max(120,b-D*2)),G=Math.min(Math.max(f.scrollHeight+2,R.height||0),Q),oe=s.left;oe+J>b-D&&(oe=b-D-J),oe=Math.max(D,oe);let se=k-s.bottom-M-D,Ae=s.top-M-D,he=se<G&&Ae>se,lt=Math.max(72,Math.min(Q,Math.floor(he?Ae:se)));f.style.maxHeight=`${lt}px`,f.dataset.placement=he?"top":"bottom";let We=Math.min(G,lt),It=he?s.top-M-We:s.bottom+M;It=Math.max(D,Math.min(k-D-We,It));let wt=Math.round(oe),_t=Math.round(It);if(f.style.left=`${wt}px`,f.style.top=`${_t}px`,C===t.body)return;let Je=f.getBoundingClientRect();Number.isFinite(Je.left)&&Number.isFinite(Je.top)&&(Math.abs(Je.left-wt)>1||Math.abs(Je.top-_t)>1)&&(f.style.left=`${Math.round(wt-(Je.left-wt))}px`,f.style.top=`${Math.round(_t-(Je.top-_t))}px`)},P=(s=!1)=>{h&&(h=!1,ce(),Xe.get(t)===vt&&Xe.delete(t),V?.abort(),V=null,f&&(f.remove(),f=null),C=null,S=[],L=-1,i.setAttribute("aria-expanded","false"),i.removeAttribute("aria-controls"),i.removeAttribute("aria-activedescendant"),s&&i.isConnected&&!i.disabled&&!i.hidden&&i.focus({preventScroll:!0}))},K=(s="selected")=>{if(i.disabled||i.hidden||!i.isConnected)return;let b=Xe.get(t);if(b&&b!==vt&&b.close(!1),h){N();return}f=t.createElement("div"),f.id=a,f.className=Rn,f.setAttribute("role","listbox");let k=i.getAttribute("aria-label");k&&f.setAttribute("aria-label",k);let M=i.getAttribute("aria-labelledby");if(M&&f.setAttribute("aria-labelledby",M),B(),S.length===0){f=null;return}if(C=e.closest("dialog[open]")??t.body,!C){f=null;return}if(h=!0,Xe.set(t,vt),f.style.visibility="hidden",C.appendChild(f),i.setAttribute("aria-expanded","true"),i.setAttribute("aria-controls",a),N(),!h||!f)return;f.style.visibility="";let D=u(),Q=-1;s==="first"?Q=$():s==="last"?Q=_e():(Q=S.findIndex(oe=>oe.index===D&&!oe.disabled),Q<0&&(Q=$())),W(Q,!0);let re=n?.AbortController??AbortController;V=new re;let{signal:R}=V;t.addEventListener("pointerdown",oe=>{let se=oe.target;if(!se||f?.contains(se)||i===se||i.contains(se))return;let Ae=e.labels;if(Ae){for(let he=0;he<Ae.length;he++)if(Ae[he]?.contains(se))return}P(!1)},{capture:!0,signal:R}),n?.addEventListener("blur",()=>P(!1),{signal:R});let J,G=()=>{J!==void 0||!n||(J=n.requestAnimationFrame(()=>{J=void 0,N()}))};R.addEventListener("abort",()=>{J!==void 0&&n?.cancelAnimationFrame(J)},{once:!0}),n?.addEventListener("resize",G,{passive:!0,signal:R}),t.addEventListener("scroll",oe=>{let se=oe.target;se&&f&&(se===f||f.contains(se))||G()},{capture:!0,passive:!0,signal:R}),C.tagName==="DIALOG"&&C.addEventListener("cancel",oe=>{h&&(oe.preventDefault(),P(!0))},{signal:R})},Ce=s=>{let b=s.toLowerCase();I+=b,te!==void 0&&clearTimeout(te),te=setTimeout(()=>{I="",te=void 0},650);let k=I.length>1&&[...I].every(R=>R===b),M=k?b:I,D=h?S.map((R,J)=>({pos:J,label:R.label.toLowerCase(),disabled:R.disabled})):Array.from(e.options).filter(R=>!R.hidden).map(R=>({pos:R.index,label:Wt(R).toLowerCase(),disabled:!!(R.disabled||R.parentElement?.tagName==="OPTGROUP"&&R.parentElement.disabled)}));if(D.length===0)return-1;let Q=h?L:D.findIndex(R=>R.pos===u()),re=k||M.length===1?(Q+1)%D.length:Math.max(0,Q);for(let R=0;R<D.length;R++){let J=D[(re+R)%D.length];if(!J.disabled&&J.label.startsWith(M))return J.pos}return-1},w=s=>{if(h&&!(s.isComposing||s.keyCode===229)){if(s.key==="Escape"){s.preventDefault(),s.stopImmediatePropagation(),P(!0);return}if(s.key==="Tab"){P(!1);return}if(s.key==="ArrowDown"){s.preventDefault(),s.stopPropagation();let b=L<0?$():we(L+1,1);b>=0&&W(b,!0);return}if(s.key==="ArrowUp"){s.preventDefault(),s.stopPropagation();let b=L<0?_e():we(L-1,-1);b>=0&&W(b,!0);return}if(s.key==="Home"||s.key==="PageUp"){s.preventDefault(),s.stopPropagation();let b=$();b>=0&&W(b,!0);return}if(s.key==="End"||s.key==="PageDown"){s.preventDefault(),s.stopPropagation();let b=_e();b>=0&&W(b,!0);return}if(s.key==="Enter"||s.key===" "&&I===""){s.preventDefault(),s.stopPropagation(),L>=0&&L<S.length?O(S[L],!0):P(!0);return}if(s.key.length===1&&!s.ctrlKey&&!s.metaKey&&!s.altKey){s.preventDefault(),s.stopPropagation();let b=Ce(s.key);b>=0&&W(b,!0)}}};i.addEventListener("pointerdown",()=>{X=!0,queueMicrotask(()=>{X=!1})}),i.addEventListener("click",s=>{s.preventDefault(),s.stopPropagation(),!i.disabled&&(i.focus({preventScroll:!0}),h?P(!0):K("selected"))}),i.addEventListener("keydown",s=>{if(!h&&!(s.isComposing||s.keyCode===229)&&!i.disabled){if(s.key==="ArrowDown"){s.preventDefault(),s.stopPropagation(),K("selected");return}if(s.key==="ArrowUp"){s.preventDefault(),s.stopPropagation(),K("selected");return}if(s.key==="Home"){s.preventDefault(),s.stopPropagation(),K("first");return}if(s.key==="End"){s.preventDefault(),s.stopPropagation(),K("last");return}if(s.key==="Enter"||s.key===" "&&I===""){s.preventDefault(),s.stopPropagation(),K("selected");return}if(s.key.length===1&&!s.ctrlKey&&!s.metaKey&&!s.altKey){s.preventDefault(),s.stopPropagation();let b=Ce(s.key);if(b>=0&&b<e.options.length){let k=e.options[b];if(k&&!k.disabled){let M=p(k,b);if(fe(),M){let D=n?.Event??Event;e.dispatchEvent(new D("input",{bubbles:!0})),e.dispatchEvent(new D("change",{bubbles:!0}))}}}}}}),e.addEventListener("click",s=>{e.classList.contains(Ye)&&(X||(s.preventDefault(),s.stopPropagation(),!(i.disabled||!i.isConnected)&&(i.focus({preventScroll:!0}),h?P(!0):K("selected"))))}),e.addEventListener("focus",()=>{e.classList.contains(Ye)&&i.isConnected&&!i.disabled&&!i.hidden&&i.focus({preventScroll:!0})}),e.addEventListener("change",()=>{fe(),ge()}),e.addEventListener("input",()=>{fe(),ge()});let v=n?.MutationObserver??(typeof MutationObserver<"u"?MutationObserver:void 0),x=()=>{if(qt(e)){Pt();return}if(Me(),ve(),fe(),h)if(B(),S.length===0)P(!1);else{N();let s=u(),b=S.findIndex(k=>k.index===s&&!k.disabled);W(b>=0?b:$(),!1)}};v&&(q=new v(()=>{F||x()}));let ne=()=>{T||!q||(T=!0,q.observe(e,{childList:!0,subtree:!0,characterData:!0,attributes:!0,attributeFilter:Dn}))},pe=()=>{!T||!q||(T=!1,q.disconnect?.())},ke=()=>{if(qt(e)){Pt();return}let s=e.parentNode;if(!s){fe();return}Me(),ve(),fe(),e.nextSibling!==i&&s.insertBefore(i,e.nextSibling),ne()},Nt=()=>{P(!1),pe(),i.remove()},Pt=()=>{P(!1),pe(),i.remove(),F=!0;try{e.classList.remove(Ye),e.tabIndex===-1&&e.removeAttribute("tabindex"),e.getAttribute("aria-hidden")==="true"&&e.removeAttribute("aria-hidden")}finally{F=!1}},vt={select:e,trigger:i,labelEl:_,isOpen:()=>h,mount:ke,unmount:Nt,demote:Pt,syncAll:x,syncLabel:fe,syncMenuSelection:ge,open:K,close:P,handleOpenKeydown:w};return vt}function ut(e){if(!e||e.tagName!=="SELECT")return;let t=ct.get(e);if(qt(e)){t?.demote();return}let n=t??Un(e);t||ct.set(e,n),n.mount()}function dn(e,t){if(cn(e)){if(Nn(e)){t.add(e);return}if(typeof e.querySelectorAll=="function"){let n=e.querySelectorAll("select");for(let r=0;r<n.length;r++){let a=n[r];a&&a.tagName==="SELECT"&&t.add(a)}}}}function At(e=typeof document<"u"?document:void 0){if(!e||!e.documentElement)return()=>{};if(Bt.has(e))return()=>{};Bt.add(e);let t=e.defaultView??(typeof window<"u"?window:null);if(typeof e.querySelectorAll=="function"){let c=e.querySelectorAll("select");for(let d=0;d<c.length;d++)ut(c[d])}let n=c=>{let d=Xe.get(e);d&&d.handleOpenKeydown(c)};t?.addEventListener("keydown",n,{capture:!0});let r=t?.MutationObserver??(typeof MutationObserver<"u"?MutationObserver:void 0),a=null;return r&&(a=new r(c=>{let d=new Set,u=new Set;for(let g=0;g<c.length;g++){let p=c[g];if(p){for(let i=0;i<p.addedNodes.length;i++)dn(p.addedNodes[i],d);for(let i=0;i<p.removedNodes.length;i++)dn(p.removedNodes[i],u)}}for(let g of u)g.isConnected||ct.get(g)?.unmount();for(let g of d)g.isConnected&&ut(g)}),a.observe(e.documentElement,{childList:!0,subtree:!0})),()=>{a?.disconnect?.(),t?.removeEventListener("keydown",n,{capture:!0}),Xe.get(e)?.close(!1),Bt.delete(e)}}function l(e,t="",...n){let r=document.createElement(e);t&&(r.className=t);for(let a of n)a!=null&&a!==!1&&r.append(a instanceof Node?a:String(a));return r}function Ie(e,t,...n){let r=document.createElementNS("http://www.w3.org/2000/svg",e);for(let a in t)r.setAttribute(a,t[a]);return r.append(...n),r}var H=(...e)=>l("div","row",...e),ye=(...e)=>l("div","stack",...e),j=e=>l("span","mono",String(e??"—")),E=e=>l("small","muted",e),U=(e,t="")=>l("span","badge "+t,e),Ve=(e,...t)=>l("section","panel stack",e?l("h3","",o(e)):!1,...t);function Ze(e,t,...n){let r=l("details","disclosure",l("summary","",e),l("div","disclosure-body stack",...n));return r.open=t,r}function ae(e,t=!1){let n=l("div","toast "+(t?"bad":""),e);n.setAttribute("role",t?"alert":"status"),document.getElementById("toasts")?.append(n),setTimeout(()=>n.remove(),5500)}function pt(e){e instanceof DOMException&&e.name==="AbortError"||ae(e instanceof Error?e.message:String(e),!0)}function Te(e){Promise.resolve().then(e).catch(pt)}function Z(e,t,n=""){let r=l("button",n,e);return r.type="button",r.onclick=async()=>{if(!r.disabled){r.disabled=!0;try{await t()}catch(a){pt(a)}finally{r.disabled=!1}}},r}var A=(e,t,n="")=>Z(o(e),t,n);function ie(e="",t="text"){let n=l("input");return n.type=t,n.value=e,n}function mt(e,t=0,n){let r=ie(String(e),"number");return r.min=String(t),n!==void 0&&(r.max=String(n)),r}function Bn(e){let t=l("textarea","mono");return t.value=e,t.spellcheck=!1,t}function me(e,t){let n=l("select");for(let r of e){let[a,c]=typeof r=="string"?[r,o(r)]:r;n.add(new Option(c,a))}return t!==void 0&&(n.value=t),ut(n),n}function z(e,t){return l("label","field",l("span","",o(e)),t)}function et(e,t,n){let r=ie("","checkbox");return r.checked=t,r.onchange=()=>n?.(r.checked),l("label","check",r,o(e))}function xe(e,...t){let n=l("dialog","dialog"),r=l("h2","",o(e));return r.id="dialog-"+ ++Wn,n.setAttribute("aria-labelledby",r.id),n.append(l("div","dialog-head",r,Tt("×","close",()=>n.close())),...t.filter(a=>a instanceof Node||typeof a=="string")),n.onclose=()=>n.remove(),document.body.append(n),n.showModal(),n}var Wn=0;function Tt(e,t,n){let r=Z(e,n,"icon");return r.title=o(t),r.setAttribute("aria-label",o(t)),r}async function tt(e,t){if(navigator.clipboard?.writeText)await navigator.clipboard.writeText(e);else{let n=l("textarea");n.value=e;let r=document.activeElement;n.readOnly=!0,n.style.cssText="position:fixed;inset:0;opacity:0;pointer-events:none",(t??r?.closest("dialog[open]")??document.body).append(n);try{if(n.focus({preventScroll:!0}),n.select(),document.activeElement!==n||n.selectionStart!==0||n.selectionEnd!==n.value.length||!document.execCommand("copy"))throw Error(o("error"))}finally{n.remove(),r instanceof HTMLElement&&r.focus({preventScroll:!0})}}ae(o("copied"))}function Fe(e,t,n){let r=l("button","primary",o(e));r.type="submit";let a=l("form","stack",...t,l("div","actions",r));return a.onsubmit=async c=>{if(c.preventDefault(),!r.disabled){r.disabled=!0;try{await n()}catch(d){pt(d)}finally{r.disabled=!1}}},a}function Vt(e,t,n){return l("div","segments",...e.map(r=>{let a=A(r,()=>n(r),t===r?"selected":"");return a.setAttribute("aria-pressed",String(r===t)),a}))}var Ge=(...e)=>l("div","form-grid",...e);function De(e,t,n){if(e.aborted)return;let r=!1,a=setInterval(async()=>{if(!(r||document.hidden)){r=!0;try{await n()}catch(c){pt(c)}finally{r=!1}}},t);e.addEventListener("abort",()=>clearInterval(a),{once:!0})}function nt(e){let t=new AbortController,n=()=>t.abort();return e.aborted?n():e.addEventListener("abort",n,{once:!0,signal:t.signal}),t}function je(e){return e.state==="orphaned"||e.deployment?.phase==="interrupted"||e.deployment?.blocked==="rollback_blocked"}function ze(e,t=Date.now()){let n=e.telemetry;if(je(e)||!n||n.online!==!0||!Number.isSafeInteger(n.sampled_at_ms)||n.sampled_at_ms<=0)return;let r=t-n.sampled_at_ms;if(!(!Number.isSafeInteger(n.players)||n.players<0||r>15e3||r<-3e4))return n}function xt(e){if(!e||!Number.isFinite(e))return"—";let t=new Date(e);return t.toDateString()===new Date().toDateString()?t.toLocaleTimeString(Se):t.toLocaleString(Se,{dateStyle:"short",timeStyle:"short"})}function Gt(e,t,n){let r=l("span","revision",E(o(e)),j(t?.slice(0,8)??"—"));return r.title=[t,n?"SHA-256: "+n:""].filter(Boolean).join(`
`),r}function un(e,t){let n=t.runtime,r=n.deployment,a=ze(n),c=(a?.save_warnings??0)>0,d=je(n),u=r?.phase==="waiting"?"pendingDeploy":r?.phase,g=c?"volatile_saves":!a&&r?.phase==="waiting"&&["players","confirming","handshake"].includes(r.blocked??"")?"probe_missing":r?.blocked,p=H(l("h3","",o("release")),u&&U(o(u),/failed|interrupted/.test(u)?"bad":g?"amber":"ok"),g&&l("span",c?"bad":"muted",o(g==="players"?"occupied":/^(busy|changed|expired)$/.test(g)?"drain_deferred":g==="probe_missing"?"outdated":g)),a&&U(o("players")+" · "+a.players,"ok"),a&&c&&U(o("saveWarnings")+" · "+a.save_warnings,"bad"),a&&!!a.runtime_errors&&U(o("errorsSinceBoot")+" · "+a.runtime_errors,"amber"),!a&&n.state==="running"&&!d&&g!=="probe_missing"&&U(o("outdated"),"amber"),a&&E(o("sampleAt")+" · "+xt(a.sampled_at_ms))),i=n.next_pull_at_ms??(n.last_pull_at_ms&&t.auto_pull_interval_mins?n.last_pull_at_ms+t.auto_pull_interval_mins*6e4:void 0),_=[Gt("currentVer",n.git_commit,r?.active_sha256),r?.candidate_commit?Gt("candidateVer",r.candidate_commit,r.candidate_sha256):!1,n.previous_commit?Gt("previousVer",n.previous_commit,r?.previous_sha256):!1].filter(Boolean),y=l("div","revisions",..._,l("span","release-foot",r?.last_success_ms?E(o("lastOK")+" · "+xt(r.last_success_ms)):!1,n.last_pull_at_ms?E(o("lastPull")+" · "+xt(n.last_pull_at_ms)):!1,t.auto_pull_interval_mins&&i?E(o("nextPull")+" · "+xt(i)):!1));if(e.replaceChildren(p,y),d||u==="prepared_offline"){let C=l("div","release-guidance",o(d?"reviewGuide":"preparedGuide"));C.setAttribute("role","status"),e.append(C),!d&&t.no_cache&&e.append(E(o("noCacheNotice")))}let h=a?.round;if(!h)return;let f=l("div","round-windows");for(let C of["fast_init","first","second","steady"]){let S=h[C],L=C==="first"?"0–60 s":C==="second"?"60–120 s":o(C),V=S?.ticks>0&&[S.ticks,S.overruns,S.max_ms,S.input_wait_ms].every(Number.isFinite)?S.ticks:0,q=l("meter");q.max=V||1,q.value=V?S.overruns:0,q.setAttribute("aria-label",L+" · "+o("overBudget")),f.append(l("div","window"+(q.value?" slow":""),H(l("strong","",L),j(V?S.overruns+"/"+V:"—")),q,E((V?S.max_ms.toFixed(1)+"ms":"—")+(V?" · in "+S.input_wait_ms.toFixed(1)+"ms":""))))}e.append(H(l("h4","",o("roundHealth")),E(o("overBudget")+" / Tick"),h.first_view_ms>0&&E(o("firstView")+" · "+Math.round(h.first_view_ms)+" ms")),f)}var qn=["operator","developer","atelier"];function jt(e,t){let n=Z("",t,"fleet-card"),r=ze(e.runtime),a=[e.branch,e.runtime.git_commit?.slice(0,7)??"—",":"+e.http_port,r&&Number.isFinite(r.tick_lag_ms)?r.tick_lag_ms.toFixed(0)+"ms":""].filter(Boolean);return n.append(l("span","dot "+(e.runtime.state==="running"&&r?.ready!==!1&&r?"live":"")),ye(H(l("strong","",e.name),je(e.runtime)&&U(o("interrupted"),"amber")),j(a.join(" · "))),l("span","fleet-count",j(r?.players??"—"),E(o("players")))),n}function rt(e){return ye(...Object.keys(Le).map((t,n)=>{let r=Z("",()=>e.create(t),"template");return r.append(l("span","template-icon",["⌘","◇","+"][n]),ye(l("strong","",o(t)),j(Le[t].repo.replace("https://github.com/","").replace(".git","")||o("templateDesc"))),l("span","arrow","↗")),r}))}function fn(e){let t=[j(""),j("")];function n(y){let h=y.filter(C=>C.runtime.state==="running"),f=y.some(C=>je(C.runtime)||C.runtime.state==="deploying");t[0].textContent=f?"—":String(h.length).padStart(2,"0"),t[1].textContent=f||h.some(C=>!ze(C.runtime))?"—":String(h.reduce((C,S)=>C+ze(S.runtime).players,0)).padStart(2,"0")}n(e.instances);let r=U(o(m.demo?"demo":"health"),m.demo?"amber":"ok");r.title=[o(m.demo?"demo":"health"),e.info.version,e.info.workspace_root].filter(Boolean).join(" · ");let a=l("section","hero",l("div","hero-content",l("div","hero-copy",H(r),l("h1","",o("hero")),l("p","",o("deck"))),l("div","hero-right",l("div","hero-stats",...["runningCount","players"].map((y,h)=>l("div","hero-stat",l("b","",t[h]),l("span","",o(y))))),e.can("manage_instances")&&Z("＋ "+o("newServer"),()=>e.create(),"primary")))),c=qn.filter(y=>y==="developer"?e.can("use_developer"):y==="atelier"?e.can("use_atelier"):!0),d=l("div","persona-grid",...c.map(y=>{let h=Z("",()=>e.navigate(y),"persona"),f=l("img");return f.src=qe("./assets/persona-"+y+".svg"),f.alt="",h.append(f,l("div","persona-copy",H(l("h3","",o(y)),l("span","arrow","↗")),E(o(y+"Desc")))),h})),u=ye(),g=l("section","overview-panel stack",H(l("h2","",o("fleet")),A("openFleet",()=>e.navigate("operator"),"text-btn")),u);function p(y){n(y),u.replaceChildren(...y.map(h=>jt(h,()=>e.navigate("operator",h.id)))),y.length||(u.append(E(o("emptyFleet"))),e.can("manage_instances")&&u.append(rt(e)))}p(e.instances),De(e.signal,5e3,async()=>{let y=await e.sampleFleet();y&&(u.contains(document.activeElement)?n(y):p(y))});let _=!m.demo&&!!e.info.platform_update?.configured?Vn(e):e.can("manage_instances")&&e.instances.length>0?l("section","overview-panel stack",l("h2","",o("templates")),rt(e)):!1;e.root.append(a,d,l("div",_?"overview-bottom":"overview-bottom single-col",g,_))}function pn(e,t,n){let r=xe(e,E(t),l("div","actions",A("cancel",()=>r.close()),A("confirm",async()=>{await n(),r.close()},"primary")))}function ft(e){if(!e)return"—";let t=e.commit?e.commit.slice(0,7):"";return e.id?t&&!e.id.includes(t)?`${e.id} (${t})`:e.id:e.version||t||"—"}function mn(e){if(!e)return"—";try{return new Date(e).toLocaleTimeString()}catch{return"—"}}function Vn(e){let t=l("section","overview-panel stack"),n=e.can("manage_access"),r=e.info.platform_update,a=ye();t.append(a);async function c(){let p=await m.request("studio/platform-update",{signal:e.signal});p?.platform_update&&(r=p.platform_update,e.info.platform_update=r,g())}async function d(p){let i=await m.request("studio/platform-update/config",{method:"PUT",body:p});i?.platform_update&&(r=i.platform_update,e.info.platform_update=r,ae(o("saved"),!1),g())}async function u(p,i){let _=await m.request(p,{method:"POST",body:i});_?.platform_update&&(r=_.platform_update,e.info.platform_update=r),ae(_?.queued?o("platformUpdateQueued"):o("done"),!1),g()}function g(){let p=r,i=p.targets.web_client,_=p.targets.engine,y=p.busy?U(`${o("platformUpdating")} (${p.phase})`,"amber"):p.last_error?U(o("error"),"bad"):p.update_available?U(o("platformHasUpdate"),"amber"):U(o("platformUpToDate"),"ok"),h=H(l("h2","",o("platformUpdateTitle")),y,E(o("platformLastCheck",{time:mn(p.last_check_ms)}))),f=ye(),C=i.configured?i.update_available?U(o("platformHasUpdate"),"amber"):U(o("platformUpToDate"),"ok"):U(o("platformNotConfigured"),"");f.append(l("div","pu-item",H(l("strong","",o("platformWebClient")),C,j(`${ft(i.installed)} → ${ft(i.available)}`)),H(n&&i.configured&&!p.busy&&Z(o("platformApplyWeb"),()=>u("studio/platform-update/apply",{target:"web_client",async:!0}),i.update_available?"primary":""),n&&i.can_rollback&&!p.busy&&Z(o("platformRollback"),()=>pn("platformRollback",o("platformRollbackWebConfirm"),()=>u("studio/platform-update/rollback",{target:"web_client"})),"text-btn"))));let S=_.configured?_.update_available?U(o("platformHasUpdate"),"amber"):U(o("platformUpToDate"),"ok"):U(o("platformNotConfigured"),""),L=_.game_active_target?.split(/[\\/]/).pop()??"";f.append(l("div","pu-item",H(l("strong","",o("platformEngine")),S,j(`${ft(_.installed)!=="—"?ft(_.installed):L||"—"} → ${ft(_.available)}`)),H(n&&_.configured&&!p.busy&&Z(o("platformApplyEngine"),()=>u("studio/platform-update/apply",{target:"engine",async:!0}),_.update_available?"primary":""),n&&_.can_rollback&&!p.busy&&Z(o("platformRollback"),()=>pn("platformRollback",o("platformRollbackEngineConfirm"),()=>u("studio/platform-update/rollback",{target:"engine"})),"text-btn")))),_.configured&&f.append(E(o("platformEngineNote")));let V=[];if(n){let I=me([["off",o("platformChannelOff")],["main",o("platformChannelMain")],["stable",o("platformChannelStable")]],p.channel);I.onchange=()=>{d({channel:I.value})};let te=[["0",o("platformPollManual")],["60","60 s"],["120","120 s"],["300","300 s"],["600","600 s"]];te.some(([ue])=>ue===String(p.poll_interval_secs))||te.push([String(p.poll_interval_secs),`${p.poll_interval_secs} s`]);let ce=me(te,String(p.poll_interval_secs));ce.onchange=()=>{d({poll_interval_secs:Number(ce.value)})},V.push(l("div","stack pu-controls",H(z("platformUpdateChannel",I),z("platformPollInterval",ce),!p.busy&&Z(o("platformUpdateCheck"),()=>u("studio/platform-update/check",{apply:!1,async:!1})),!p.busy&&(i.update_available||_.update_available)&&Z(o("platformUpdateApplyAll"),()=>u("studio/platform-update/apply",{target:"all",async:!0}),"primary")),l("div","toggle-row",i.configured&&et("platformAutoWeb",p.auto_apply_web_client,ue=>{d({auto_apply_web_client:ue})}),_.configured&&et("platformAutoEngine",p.auto_apply_engine,ue=>{d({auto_apply_engine:ue})}))))}let q=p.last_error?U(p.last_error,"bad"):!1,T=p.busy&&p.detail?E(p.detail):!1,F=p.history?.length?Ze(`${o("platformHistory")} (${p.history.length})`,!1,...p.history.slice(0,6).map(I=>H(U(I.ok?"OK":"ERR",I.ok?"ok":"bad"),j(mn(I.ts_ms)),j(`${I.kind}/${I.target}`),E(I.message)))):!1,X=[h,f];for(let I of V)I&&X.push(I);T&&X.push(T),q&&X.push(q),F&&X.push(F),a.replaceChildren(...X)}return g(),De(e.signal,3e3,async()=>{if(!t.contains(document.activeElement)||r.busy)try{await c()}catch{}}),t}function ot(e,t,n,r){if(m.demo||e.info.local_picker===!1)return t;let a=A("browse",async()=>{try{let d=await m.request("system/pick-path",{method:"POST",body:{kind:n,extensions:r}});!d.cancelled&&d.path&&(t.value=Ee(n==="file"&&d.in_workspace&&d.relative_path?d.relative_path:d.path),t.dispatchEvent(new Event("input",{bubbles:!0})))}catch(d){let u=d.status;if(u===403||u===501)a.hidden=!0,ae(o("pickerUnavailable"),!0);else throw d}}),c=H();return t.before(c),c.append(t,a),c}var Fn={...Ft,t:o,api:m,buildApiUrl:dt,HttpError:be,withBridgeToken:qe,buildAtelierImageUrl:sn,imports:rt,withBrowse:ot},gn;function $e(){return gn??=new Promise((e,t)=>{let n=document.createElement("script");n.services=Fn;let r="?v=4efba68841";n.src=qe(`./tools.js${r}`),n.onload=n.onerror=()=>{n.remove(),n.tools?e(n.tools):(gn=void 0,t(Error(o("error"))))},document.head.append(n)})}var gt=e=>async t=>{let n=E(o("loading"));t.root.append(n);try{let r=await $e();t.signal.aborted||r[e](t)}catch(r){if(!t.signal.aborted)throw t.root.append(A("refresh",()=>gt(e)(t))),r}finally{n.remove()}};function hn(e,t,n){let r=Math.max(...t,1)*1.15,a=t.map((d,u)=>[240*u/Math.max(1,t.length-1),52-d/r*50].join(",")).join(" "),c=Ie("svg",{viewBox:"0 0 240 56",preserveAspectRatio:"none","aria-hidden":"true"},Ie("polygon",{points:"0,56 "+a+" 240,56",fill:"currentColor",opacity:".14"}),Ie("polyline",{points:a,fill:"none",stroke:"currentColor","stroke-width":"2"}));return l("div","metric",E(o(e)),j((t.at(-1)??"—")+(n?" "+n:"")),c)}function Gn(e){let t=Math.max(0,Math.floor(e)),n=Math.floor(t/3600),r=Math.floor(t%3600/60);return n>0?`${n}h ${r}m`:r>0?`${r}m ${t%60}s`:`${t}s`}async function bn(e,t,n,r){r.throwIfAborted();let a=me(["all","stdout","runtime.log"]),c=me(["all","ERROR","WARN","INFO"]),d=ie("","search"),u=l("div","log-output"),g=l("div","metric-grid"),p=U(o("connecting"));d.placeholder=o("search")+"…";let i=!1,_=A("pause",()=>{i=!i,_.textContent=o(i?"resume":"pause"),_.classList.toggle("selected",i),i||ce(!0)}),y=[],h=[],f=[],C=new Set,S=new Intl.DateTimeFormat(void 0,{timeStyle:"medium"}),L=0,V=0,q=!1,T,F,X;r.addEventListener("abort",()=>{T!==void 0&&cancelAnimationFrame(T),F!==void 0&&cancelAnimationFrame(F)},{once:!0});function I(O){r.aborted||(X=O,F===void 0&&(F=requestAnimationFrame(()=>{F=void 0,te(X)})))}function te(O){if(!O||!Number.isFinite(O.tick_lag_ms)){g.replaceChildren(E(o("outdated")));return}y.push(O.tick_lag_ms),h.push(O.players),y.length>60&&(y.shift(),h.shift()),g.replaceChildren(hn("tickMs",y,"ms"),hn("players",h,""),l("div","metric",E(o("phase")),j(O.phase),E(o("uptime")+" · "+Gn(O.uptime_secs))))}function ce(O=!1){r.aborted||i&&!O||(q||=O,T===void 0&&(T=requestAnimationFrame(fe)))}function ue(O){return/error|fatal|exception/i.test(O)?"ERROR":/warn/i.test(O)?"WARN":"INFO"}function fe(){if(T=void 0,i&&!q)return;let O=f[0]?.id??L;if(q||V<=O)u.replaceChildren(),V=O,q=!1;else for(;u.firstElementChild&&Number(u.firstElementChild.getAttribute("data-log-id"))<O;)u.firstElementChild.remove();let B=d.value.toLowerCase(),N=a.value,P=c.value,K=document.createDocumentFragment();for(let Ce=V-O;Ce<f.length;Ce++){let w=f[Ce],v=w.message;if(N!=="all"&&N!==w.stream)continue;let x=ue(v);if(P!=="all"&&x!==P||B&&!v.toLowerCase().includes(B))continue;let ne=new Date(w.ts_ms??w.ts??Date.now()),ke=l("div",x==="ERROR"?"log-line log-error":x==="WARN"?"log-line log-warn":"log-line",j(Number.isFinite(ne.getTime())?S.format(ne):"—"),U(o(x),x==="ERROR"?"bad":x==="WARN"?"amber":"ok"),j(w.stream),l("span","",v));ke.dataset.logId=String(w.id),K.append(ke)}V=L,u.append(K),i||(u.scrollTop=Number.MAX_SAFE_INTEGER)}function ve(O,B="stdout"){let N=typeof O=="string"?{line:O,stream:B}:O;if(N.seq!==void 0){if(C.has(N.seq))return;C.add(N.seq)}let P=String(N.line??N.text??"");if(f.push({id:L++,seq:N.seq,ts:N.ts_ms??N.ts??Date.now(),stream:N.stream??B,message:P.length>16384?P.slice(0,16383)+"…":P}),f.length>500){let K=f.shift();K.seq!==void 0&&C.delete(K.seq)}ce()}d.oninput=()=>ce(!0),c.onchange=()=>ce(!0);let Me=l("div","row log-toolbar",H(p,z("stream",a),z("levelFilter",c),d),H(_,A("copyLogs",()=>tt(f.map(O=>O.message).join(`
`))),A("clear",()=>{f.length=0,C.clear(),ce(!0)})));n.append(g,Ve("logs",Me,u)),I(e.runtime.telemetry);let ge=[],W=!1;async function we(){if(!(m.demo||W||a.value==="stdout")){W=!0;try{let B=(await m.request(t+"/logs",{query:{tail:200,source:"runtime"},signal:r,wrap:"lines"})).slice(-200).map(P=>P.slice(0,16385)),N=Math.min(ge.length,B.length);for(;N;){let P=ge.length-N,K=0;for(;K<N&&ge[P+K]===B[K];)K++;if(K===N)break;N--}for(let P=N;P<B.length;P++)ve(B[P],"runtime.log");ge=B}catch{}finally{W=!1}}}if(a.onchange=()=>{ce(!0),we()},m.demo){(await m.request(t+"/logs",{signal:r})).forEach(B=>ve(B)),p.textContent=o("demo"),p.className="badge amber",De(r,2500,async()=>{let B=(await m.request("instances",{signal:r})).find(N=>N.id===e.id);I(B?.runtime.telemetry),B?.runtime.state==="running"&&ve("[tick] "+B.runtime.telemetry?.tick+" · "+B.runtime.telemetry?.tick_lag_ms+" ms")});return}we(),De(r,4e3,we);let $=new EventSource(an(e.id,m.token));r.addEventListener("abort",()=>{$.onmessage=$.onopen=$.onerror=null,$.close()},{once:!0});function _e(O){let B=O.data;try{let N=JSON.parse(B);(N?.line!==void 0||N?.text!==void 0)&&(B=N)}catch{}ve(B)}$.onmessage=_e,$.addEventListener("log",_e,{signal:r}),$.addEventListener("telemetry",O=>{try{let B=JSON.parse(O.data);I(B.telemetry??(B.sampled_at_ms?B:void 0))}catch{}},{signal:r}),$.onopen=()=>{p.textContent=o("online"),p.className="badge ok"},$.onerror=()=>{p.textContent=o($.readyState===EventSource.CLOSED?"offline":"connecting"),p.className="badge amber",I()}}var yn=new Map,He="liveOps";function zt(e,t){e.create(t);let n=document.querySelector("dialog.dialog[open]:last-of-type")?.querySelectorAll("input");!n||n.length!==5||n[2].type!=="text"||(ot(e,n[2],"folder"),ot(e,n[4],"file",["dme"]))}function vn(e){let t=e.instances.length>1,n=l("aside","rail stack",H(l("h2","",o("fleet")),e.can("manage_instances")&&A("newInstance",()=>zt(e),"text-btn"))),r=ye();n.append(r);function a(w){r.contains(document.activeElement)||r.replaceChildren(...w.map(v=>{let x=jt(v,()=>e.navigate("operator",v.id));return x.classList.toggle("current",v.id===e.selected),x}))}a(e.instances),n.hidden=!t;let c=ye();e.root.append(l("div",t?"work-layout":"work-layout single",n,c));let d=e.instances.find(w=>w.id===e.selected);if(!d){c.append(Ve("newInstance",E(o("emptyFleet")),rt({...e,create:w=>zt(e,w)})));return}let u="instances/"+encodeURIComponent(d.id),g=U(""),p=d.external_managed?U(o("externalManaged")+(d.systemd_unit?" · "+d.systemd_unit.replace(/\.service$/,""):"")):"";p&&d.systemd_unit&&(p.title=d.systemd_unit);let i=l("a","button primary",o("game")+(e.embedded?"":" ↗"));i.href=d.public_url?.trim()||"http://127.0.0.1:"+d.http_port+"/",e.embedded&&parent!==window?i.onclick=w=>{w.preventDefault(),parent.postMessage({type:"dmrun-studio-launch-game",address:i.href,title:d.name},location.origin)}:(i.target="_blank",i.rel="noopener noreferrer");let _=!1,y=!1,h=!1,f=!1;async function C(w,v){if(_)throw Error(o("noProbe"));if(h||y&&w!=="start")throw Error(o("interrupted"));let x;try{x=await m.request(u+"/"+w,{method:"POST",body:v,allowFailure:w==="git/sync"})}catch(ne){if(w!=="deploy-round-end"||!(ne instanceof be)||ne.status!==404)throw ne;x=await m.request(u+"/deploy",{method:"POST",body:{mode:"round_end"}})}if(w==="git/sync"&&x.ok===!1&&!x.has_conflicts)throw Error(x.message||x.error||o("error"));w.startsWith("git/")&&yn.set(d.id,x),await e.refresh(),ae(x?.message||o("done"))}function S(w){let v=l("p","bad");v.hidden=!0,v.setAttribute("role","alert");let x=w==="start",ne=xe(x?"reviewStart":w,l("p","",o(x?"reviewConfirm":"confirmAction")),v,H(A("cancel",()=>ne.close()),A("confirm",async()=>{try{await C(w),ne.close()}catch(pe){v.hidden=!1,v.textContent=pe instanceof Error?pe.message:o("error")}},x?"primary":"danger")));e.signal.addEventListener("abort",()=>ne.close(),{once:!0})}let L=A("start",()=>y?S("start"):C("start"),"primary"),V=A("stop",()=>S("stop"),"danger"),q=A("restart",()=>S("restart")),T=A("deploy",()=>C("deploy-round-end"),"primary"),F=A("cancelDeploy",()=>C("cancel-deploy")),X=A("prepareOffline",()=>C("deploy",{mode:"manual"})),I=A("prewarm",()=>C("prewarm")),te=A("rollback",()=>C("git/rollback",{})),ce=!t&&e.can("manage_instances")?A("newInstance",()=>zt(e),"text-btn"):"",ue=H(L,T,X,F,I,te,i,q,V,ce);ue.classList.add("instance-actions");let fe=l("div","op-header",l("div","op-title",l("h1","",d.name),g,p),ue),ve=l("section","release"),Me=l("div","badge amber",o("noProbe"),A("refresh",B));Me.setAttribute("role","alert");let ge=l("div"),W=ye(),we,$,_e;c.append(fe,Me,ve,ge,W);function O(w){_=!w,Me.hidden===_&&(Me.hidden=!_),W.inert=ge.inert=ue.inert=_,ve.hidden=ue.hidden=_;let v=w?.runtime,x=!!v&&["starting","running","deploying","stopping"].includes(v.state),ne=v&&ze(v);if(we=ne,y=!!v&&je(v),f=v?.deployment?.phase==="prepared_offline",h=!!v&&(["starting","deploying","stopping"].includes(v.state)||["draining","verifying","opening","switching","recovering"].includes(v.deployment?.phase??"")),W.inert=_||(y||h||f)&&He!=="console",He==="roundControls"&&$&&v?.state==="running"&&!y&&!h&&$.update(ne),g.className="badge "+(v?.state==="running"&&ne?.ready&&!h?"ok":"amber"),g.textContent=o(v&&(v.state!=="running"||ne)?v.state:"outdated"),!w||!v){r.replaceChildren();return}let pe=!!w.external_managed,ke=e.can("operate_instance"),Nt=e.can("manage_git");L.hidden=pe||!ke||x||h,L.textContent=o(y?"reviewStart":f?"activateOffline":"start"),V.hidden=q.hidden=pe||!ke||!x||y||h,T.hidden=pe||!ke||!x||y||h||v.pending_deploy,X.hidden=pe||!ke||x||h||f||y||!w.repo_url,F.hidden=pe||!ke||y||h||!(f||v.pending_deploy&&v.deployment?.phase==="waiting"),I.hidden=pe||!ke||y||h||f||w.no_cache===!0,te.hidden=!Nt||y||h||f,i.hidden=!ne?.ready,un(ve,w)}async function B(){let w=await e.sampleFleet();e.signal.aborted||(w&&a(w),O(w?.find(v=>v.id===d.id)))}O(d),De(e.signal,3500,B);let N=nt(e.signal),P=["liveOps","roundControls","console",...e.can("read_configs")||e.can("manage_git")?["engine"]:[],...e.can("manage_git")||e.can("operate_instance")?["git"]:[]];P.includes(He)||(He=P[0]);function K(w){if(w!==He){if(He==="engine"&&_e?.hasUnsaved()){let v=xe("confirm",l("p","confirm-modal-msg",o("unsavedConfirm")),l("div","row confirm-modal-actions",A("cancel",()=>v.close()),A("discardChanges",()=>{v.close(),_e=void 0,Ce(w)},"danger")));v.classList.add("confirm-modal");return}Ce(w)}}function Ce(w){if(P.includes(w)||(w=P[0]),N.abort(),N=nt(e.signal),$=void 0,_e=void 0,He=w,W.inert=_||(y||h||f)&&w!=="console",ge.replaceChildren(Vt(P,w,K)),W.replaceChildren(),w==="git")jn(e,d,u,W,C);else if(w==="roundControls"){let v=N.signal;W.replaceChildren(E(o("loading"))),Te(async()=>{try{let x=await $e();if(v.aborted)return;$=x.roundControls(u,i.href,v,{instance:d,embedded:e.embedded,can:e.can,onInstanceUpdated:e.refresh}),W.replaceChildren($.card),$.update(we)}catch(x){v.aborted||W.replaceChildren(E(String(x)))}})}else if(w==="liveOps"){let v=N.signal;W.replaceChildren(E(o("loading"))),Te(async()=>{try{let x=await $e();if(v.aborted)return;W.replaceChildren(x.liveOps(e,d,u,v))}catch(x){v.aborted||W.replaceChildren(E(String(x)))}})}else if(w==="engine"){let v=N.signal;W.replaceChildren(E(o("loading"))),Te(async()=>{try{let x=await $e();if(v.aborted)return;W.replaceChildren(),_e=x.configuration(e,d,u,W,v)}catch(x){v.aborted||W.replaceChildren(E(String(x)))}})}else Te(()=>bn(d,u,W,N.signal))}Ce(He)}function jn(e,t,n,r,a){let c=ie(t.repo_url),d=ie(t.branch),u=me([0,1,5,15,30,60,360].map(T=>[String(T),T===0?o("manual"):T<60?o("minutes",{n:T}):o("hours",{n:T/60})]),String(t.auto_pull_interval_mins)),g=t.external_managed?["hot_reload","manual"]:["hot_reload","round_end","immediate","manual"],p=t.external_managed&&t.auto_deploy_mode!=="manual"?"hot_reload":t.auto_deploy_mode,i=me(g,p),_=ie(t.webhook_secret,"password"),y=new URL(t.webhook_path||n,location.protocol==="file:"?"http://127.0.0.1:8400":location.origin).href,h=ie(y);h.readOnly=!0;let f=Fe("savePolicy",[t.external_managed?l("div","info-callout",o("externalGitHint")):!1,Ge(z("repo_url",ot(e,c,"folder")),z("branch",d),z("interval",u),z("deployMode",i)),Ze(o("webhook"),!1,z("webhook",H(h,A("copy",()=>tt(y)))),...e.can("manage_instances")?[z("secret",H(_,A("reveal",()=>{_.type=_.type==="password"?"text":"password"}),A("copy",()=>tt(_.value))))]:[])],async()=>{let T={repo_url:Ee(c.value),branch:d.value,auto_pull_interval_mins:Number(u.value),auto_deploy_mode:i.value};e.can("manage_instances")&&(T.webhook_secret=_.value);try{await m.request(n,{method:"PUT",body:T})}catch(F){if(T.auto_deploy_mode==="hot_reload"&&F instanceof be&&F.status===400)T.auto_deploy_mode="round_end",await m.request(n,{method:"PUT",body:T});else throw F}await e.refresh(),ae(o("saved"))});f.querySelector(".actions")?.append(A("sync",()=>a("git/sync"))),r.append(Ve("policy",f));let C=mt("",1);C.required=!0;let S=ie(),L=t.test_merges??[],V=[Fe("addPr",[Ge(z("pr",C),z("prTitle",S))],async()=>{await m.request(n+"/test-merges",{method:"POST",body:{pr_number:C.valueAsNumber,title:S.value,enabled:!0}}),await e.refresh()})];for(let T of L){let F=n+"/test-merges/"+T.pr_number,X=et("enabled",T.enabled);X.querySelector("input").onchange=()=>Te(async()=>{let I=X.querySelector("input");I.disabled=!0;try{await m.request(F,{method:"PATCH",body:{enabled:I.checked}}),await e.refresh()}catch(te){throw I.checked=T.enabled,te}finally{I.disabled=!1}}),V.push(l("div","record",H(j("#"+T.pr_number),l("strong","",T.title),U(o(T.last_status),T.last_status==="conflict"?"bad":"ok"),j(T.commit_sha?.slice(0,7)),X,A("remove",async()=>{await m.request(F,{method:"DELETE"}),await e.refresh()},"text-btn")),T.last_message?E(T.last_message):""))}let q=yn.get(t.id);r.append(Ze(`${o("merges")}${L.length?` (${L.length})`:""}`,L.length>0,...V),Ve("syncResult",H(j((q?.previous_commit??t.runtime.previous_commit??"—").slice(0,9)+" → "+(q?.commit??t.runtime.git_commit??"—").slice(0,9)),q?.has_conflicts&&U(o("conflict"),"bad"),q?.message&&E(q.message)),...(q?.changed_files??[]).map(j))),e.can("manage_instances")&&r.append(A("remove",()=>{let T=xe("remove",l("p","",o("confirmDelete",{name:t.name})),H(A("cancel",()=>T.close()),A("confirm",async()=>{await m.request(n,{method:"DELETE"}),T.close(),await e.refresh()},"danger")))},"danger"))}function Be(e,t){try{return t!==void 0&&localStorage.setItem("dmrun_studio_"+e,t),localStorage.getItem("dmrun_studio_"+e)}catch{return null}}var Kt=new URL(location.href),le=Kt.searchParams,Ke=document.documentElement,Qe=/^(1|true)$/.test(le.get("embed")??"");Qe&&(Ke.dataset.embed="1");var wn=e=>new RegExp(`(?:^|;\\s*)${e}=([^;]+)`).exec(document.cookie)?.[1];m.bridgeToken=document.querySelector('meta[name="dmrun-bridge-token"]')?.content.trim()||le.get("dmrun_tok")?.trim()||decodeURIComponent(location.port&&wn("dmrun_tok_"+location.port)||wn("dmrun_tok")||"");m.token=le.get("token")??Be("token")??"";var Lt={overview:fn,operator:vn,developer:gt("developer"),atelier:gt("atelier"),access:gt("access")},Et=e=>/^(?:atelier-)?(world|dmi|gags|dmm)$/i.exec(e?.trim()??"")?.[1].toLowerCase(),Sn=e=>{let t=(e??"").trim().toLowerCase().replace(/^#/,"");return Et(t)||t.startsWith("atelier")?"atelier":t==="dev"?"developer":Object.hasOwn(Lt,t)?t:void 0},Qt=e=>e&&/^(?:zh|en|ja|jp|ko|kr|ru|es)/i.test(e.trim())?Ht(e):void 0,Jt=e=>e==="light"||e==="dark"||e==="system"?e:void 0,zn=Sn(le.get("persona")),it=Et(le.get("tool"))??Et(le.get("persona")),Yt=le.get("instance")?.trim()??"";Yt&&(Ke.dataset.pendingLiveInstance=Yt);if(le.has("token")||le.has("dmrun_tok")||le.has("instance")){le.has("token")&&Be("token",m.token),le.delete("token"),le.delete("dmrun_tok"),le.delete("instance");try{history.replaceState(history.state,"",Kt)}catch{location.replace(Kt.href)}}St(Qt(le.get("lang"))??Qt(Be("lang"))??"zh-Hans");var Ne=Jt(le.get("theme"))??Jt(Be("theme"))??"dark",Cn=typeof matchMedia=="function"?matchMedia("(prefers-color-scheme: light)"):null,Dt=()=>{let e=Ne==="system"?Cn?.matches?"light":"dark":Ne;Ke.dataset.theme=Ke.style.colorScheme=e};Dt();Cn?.addEventListener?.("change",()=>{Ne==="system"&&(Dt(),st())});var An=()=>{let e=location.hash.slice(1);return Object.hasOwn(Lt,e)?e:zn??"overview"},Y=An(),yt=Yt,de={},Zt=[],$t=new AbortController,_n="",kn="";function $n(){if(!Qe||parent===window)return;let e=Y==="atelier"?it??"world":"";if(!(Y===_n&&e===kn)){_n=Y,kn=e;try{let t=location.origin&&location.origin!=="null"?location.origin:"*";parent.postMessage({type:"dmrun:studio-view-changed",view:Y,...e?{tool:e}:{}},t)}catch{}}}var ee="connecting",ht,Xt=l("header","topbar"),Oe=l("aside","demo-banner"),at=l("main","main"),en=l("div","toasts");en.id="toasts";en.setAttribute("aria-live","polite");document.querySelector("#studio").append(Xt,Oe,at,en);At(document);var bt=e=>!de.principal||de.principal.permissions.includes(e),Tn=e=>e==="access"?bt("manage_access")||bt("view_audit"):e==="developer"?bt("use_developer"):e==="atelier"?bt("use_atelier"):!0;function st(){if(Ke.lang=Se,Xt.hidden=Qe,!Qe){let n=l("img");n.src=qe("./assets/dmrun-studio-mark.svg"),n.alt="";let r=Z("",()=>Rt("overview"),"brand");r.append(n,o("brand"));let a=l("nav","tabs");a.setAttribute("aria-label",o("nav"));for(let p of Object.keys(Lt).filter(Tn)){let i=A(p,()=>Rt(p),p===Y?"active":"");p===Y&&i.setAttribute("aria-current","page"),a.append(i)}let c=me(kt.map(p=>[p,on[p]]),Se);c.className="utility",c.style.cssText="width:auto;padding:3px 6px",c.title=o("language"),c.setAttribute("aria-label",c.title),c.setAttribute("aria-label",o("language")),c.onchange=()=>{St(c.value),Be("lang",Se),xn()};let d=Tt(Ne==="system"?"◐":Ke.dataset.theme==="dark"?"☀":"☾","theme",()=>{Ne=Ne==="dark"?"light":Ne==="light"?"system":"dark",Be("theme",Ne),Dt(),st()}),u=A(m.token?"unlocked":"lock",tn,"utility");u.prepend(Kn());let g=de.principal?U(o("role_"+de.principal.role),de.principal.role==="owner"||de.principal.role==="operator"?"ok":"amber"):"";Xt.replaceChildren(r,a,l("div","utilities",U(o(ee),ee==="online"?"ok":"amber"),g,u,c,d))}let e=m.demo?void 0:de.self_update,t=m.demo?void 0:de.platform_update;if(m.demo)Oe.hidden=!1,Oe.replaceChildren(o("banner"),location.protocol!=="file:"?Z(o("refresh")+" API",Ue):"");else if(e?.staged_binary_pending){Oe.hidden=!1;let n=async()=>{try{await m.request("studio/restart",{method:"POST",body:{}}),ae(o("studioRestarting"),!1),setTimeout(()=>{Ue()},2200)}catch(a){ae(String(a?.message??a),!0)}},r=!de.principal||de.principal.permissions.includes("manage_access");Oe.replaceChildren(o("studioUpdateReady"),r?Z(o("studioRestartNow"),()=>{n()}):"")}else if(t?.configured&&t.update_available){Oe.hidden=!1;let n=!de.principal||de.principal.permissions.includes("manage_access"),r=async()=>{try{await m.request("studio/platform-update/apply",{method:"POST",body:{target:"all",async:!0}}),ae(o("platformUpdateQueued"),!1)}catch(a){ae(String(a?.message??a),!0)}};Oe.replaceChildren(o("platformUpdateBanner"),n&&!t.busy?Z(o("platformUpdateApplyAll"),()=>{r()}):"")}else Oe.hidden=!0,Oe.replaceChildren()}function Kn(){return Ie("svg",{viewBox:"0 0 16 16",width:"14","aria-hidden":"true"},Ie("path",{d:"M4.5 7V5a3.5 3.5 0 017 0v2M3 7h10v7H3z",fill:"none",stroke:"currentColor"}))}var Mt=0;async function Ot(e){let t=++Mt,n=e?nt(e):new AbortController,r=setTimeout(()=>n.abort(),1e4);try{let a=await m.request("instances",{wrap:"instances",signal:n.signal});if(!Array.isArray(a))throw Error(o("error"));return t!==Mt||e?.aborted?void 0:(Zt=a,e&&ee==="offline"&&(ee=m.demo?"demo":"online",st()),a.some(c=>c.id===yt)||(yt=a[0]?.id??""),a)}catch(a){if(!e)throw a;!e.aborted&&t===Mt&&(ee="offline",Y==="operator"?st():Pe())}finally{clearTimeout(r),n.abort()}}async function Qn(){await Ot()&&Pe()}function Rt(e,t){if(t&&(yt=t),Y=e,location.hash!=="#"+e)try{history.pushState(null,"","#"+e)}catch{location.hash=e}Pe(),window.scrollTo(0,0)}window.addEventListener("hashchange",()=>{let e=An();Y!==e&&(Y=e,Pe())});Qe&&window.addEventListener("message",e=>{if(e.source!==parent||e.origin!==location.origin||e.data?.type!=="dmrun-studio-sync")return;let t=e.data,n=!1,r=!1,a=Jt(t.theme);a&&(Ne=a,Dt());let c=Qt(t.lang),d=Et(t.tool),u=Sn(t.view),g=typeof t.instance=="string"?t.instance.trim():"";if(c&&c!==Se&&(St(c),n=!0),d&&d!==it&&(it=d,r=!0),u&&u!==Y){if(Y=u,location.hash!=="#"+u)try{history.replaceState(null,"","#"+u)}catch{}r=!0}g&&(yt=g,Ke.dataset.pendingLiveInstance=g),r?Pe():n&&xn(),g&&window.dispatchEvent(new CustomEvent("dmrun-studio-attach-instance",{detail:{instanceId:g}}))});function xn(){if(Y==="atelier"&&ee!=="connecting"&&ee!=="locked"&&ee!=="offline"&&at.querySelector(".wb2")){st(),window.dispatchEvent(new CustomEvent("dmrun-studio-lang-changed",{detail:{language:Se}}));return}Pe()}function Pe(){if($t.abort(),$t=new AbortController,st(),at.replaceChildren(),ee==="connecting"){at.append(E(o("loading")));return}if(ee==="locked"||ee==="offline"){at.append(l("section","hero",l("div","hero-content",U(o("brand"),"amber"),l("h1","",o(ee)),ee==="locked"?H(A("lock",tn,"primary"),Y==="atelier"&&it==="world"&&A("demo",()=>Ue(!0))):H(A("refresh",Ue,"primary"),A("demo",()=>Ue(!0))))));return}Tn(Y)||(Y="overview"),$n();let e=l("div","view "+Y);at.append(e);let t={root:e,signal:$t.signal,instances:Zt,info:de,selected:yt,embedded:Qe,initialTool:it,can:bt,navigate:Rt,refresh:Qn,sampleFleet:()=>Ot(t.signal),create:Jn};Te(()=>Lt[Y](t))}async function Jn(e){let t=e??"nova";async function n(y,h,f,C,S){let L=await m.request("instances",{method:"POST",body:{name:y,repo_url:h,branch:f,dme_path:C,http_port:S,defines:["CBT"],lenient:!0},wrap:"instance"});await Ot(),Rt("operator",L?.id),ae(o("done"))}let r=Math.max(8379,...Zt.map(y=>y.http_port))+1;if(e&&e!=="custom"){await n(Le[e].name,Le[e].repo,"master","tgstation.dme",r);return}let a=me(Object.keys(Le),t),c=ie(),d=ie(),u=ie("master"),g=ie("tgstation.dme"),p=mt(r,1,65535);c.required=d.required=u.required=g.required=p.required=!0;let i=()=>{c.value=Le[a.value].name,d.value=Le[a.value].repo};a.onchange=i,i();let _=xe("newInstance",Fe("create",[z("preset",a),Ge(z("name",c),z("http_port",p)),z("repo_url",d),Ge(z("branch",u),z("dme_path",g))],async()=>{await n(c.value.trim(),Ee(d.value),u.value,Ee(g.value),p.valueAsNumber),_.close()}))}function tn(){if(ht?.open)return;let e=ie(m.token,"password");e.autocomplete="off",e.required=!0;let t=E("");t.setAttribute("role","alert"),t.hidden=!0;let n;e.addEventListener("input",()=>{n?.abort(),t.hidden=!0});let r=xe("unlockTitle",E(o("tokenHint")),m.worldDraft?.recovery(),Fe("lock",[z("token",e),t],async()=>{let a=e.value.trim(),c=m.session;if(t.hidden=!0,location.protocol!=="file:"){let d={...m,demo:void 0,token:a,onUnauthorized:()=>{}},u=n=new AbortController,g=setTimeout(()=>u.abort(new DOMException(o("error"),"TimeoutError")),1e4),p=()=>r.open&&r===ht&&m.session===c&&e.value.trim()===a&&n===u;try{let i=await d.request("instances",{wrap:"instances",signal:u.signal});if(!p()||u.signal.aborted)return;if(!Array.isArray(i))throw Error(o("error"))}catch(i){p()&&i.name!=="AbortError"&&(t.textContent=i.message||o("error"),t.hidden=!1,e.focus());return}finally{clearTimeout(g),n=void 0}}if(a!==m.token){if(await m.worldDraft?.confirmSwitch()===!1||!r.open||r!==ht||m.session!==c)return;m.worldDraft?.forget(),m.token=a}else if(ee==="online"&&Y==="atelier"){r.close();return}Be("token",m.token),r.close(),await Ue()}),A("signout",async()=>{let a=m.session;await m.worldDraft?.confirmSwitch()!==!1&&(!r.open||r!==ht||m.session!==a||(m.worldDraft?.forget(),m.token="",Be("token",""),r.close(),await Ue()))},"text-btn"));r.addEventListener("close",()=>n?.abort(),{once:!0}),ht=r,e.focus()}m.onUnauthorized=()=>{ee="locked",Pe(),tn()};async function Ue(e=location.protocol==="file:"){if(!!m.demo!==e){let n=m.session;if(await m.worldDraft?.confirmSwitch()===!1||m.session!==n)return;m.worldDraft?.forget()}let t=++m.session;Mt++,ee="connecting",m.demo=void 0,Pe();try{if(e){let n=await $e();if(m.session!==t)return;m.demo=n.demoTransport,de={mode:"demo"}}else for(let n of["studio/info","health"])try{let r=await m.request(n,{wrap:"info",signal:AbortSignal.timeout(5e3)});if(m.session!==t)return;de=r;break}catch(r){if(m.session!==t)return;if(n==="health"||r instanceof be&&r.status===401)throw r}if(await Ot(),m.session!==t)return;ee=e?"demo":"online"}catch(n){if(m.session!==t)return;ee=n instanceof be&&n.status===401?"locked":"offline"}Pe(),Qe&&parent!==window&&parent.postMessage({type:"dmrun-studio-ready",status:ee,view:Y,...Y==="atelier"?{tool:it??"world"}:{}},location.origin)}Te(Ue);})();
