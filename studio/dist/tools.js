"use strict";(()=>{var st=document.currentScript,{action:F,addMessages:rr,api:x,area:An,badge:$,btn:q,buildApiUrl:nr,buildAtelierImageUrl:ar,copy:Xe,disclosure:Mt,el:s,field:Q,form:kt,grid:Se,HttpError:Pe,imports:or,input:se,modal:lt,mono:L,muted:S,numeric:ue,panel:Y,poll:dt,row:R,run:Z,scoped:xt,segment:qt,select:he,stack:X,t:c,toast:K,toggle:Te,withBridgeToken:ir,withBrowse:Dn}=st.services;function Ce(e,r={}){return r.signal?.aborted?Promise.resolve(!1):new Promise(t=>{let a=!1,o=f=>{a||(a=!0,t(f))},n=s("button","",r.cancelLabel||c("cancel"));n.type="button",n.dataset.confirmCancel="true";let p=s("button",r.danger?"danger":"primary",r.confirmLabel||c("confirm"));p.type="button",p.dataset.confirmOk="true";let i=s("p","confirm-modal-msg",e),l=s("div","row confirm-modal-actions",n,p),d=lt(r.title||"confirm",i,l);d.classList.add("confirm-modal"),d.dataset.confirmModal="true";let m=()=>{o(!1),d.open&&d.close()};r.signal?.addEventListener("abort",m,{once:!0}),n.onclick=()=>{o(!1),d.close()},p.onclick=()=>{o(!0),d.close()},d.addEventListener("cancel",()=>o(!1),{once:!0}),d.addEventListener("close",()=>{r.signal?.removeEventListener("abort",m),o(!1)},{once:!0}),(r.danger?n:p).focus()})}var sr=`/* Workbench & Tool Views (loaded lazily with tools.js) */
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
`;var lr=`editRegion|在此建造|Build here|在此建造|ここで建築|여기서 건축|Строить здесь|Construir aquí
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
partialPush|文件已保存，热推失败 · {error}|File saved, hot-push failed · {error}|文件已保存，熱推失败 · {error}`;var dr={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var Ht=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];var cr=`brand|DMRun Studio
overview|生态总览|Overview|生態總覽|概要|개요|Обзор|Resumen
operator|服主台|Operator|服主臺|運営|운영|Оператор|Operador
developer|开发者台|Developer|開發者臺|開発|개발|Разработка|Desarrollo
world|世界建造|World builder|世界建造|ワールド建築|월드 건축|Строительство|Construcción
atelier|绘图师工坊|Atelier|繪圖師工坊|アトリエ|아틀리에|Ателье|Taller
online|已连接|Connected|已連接|接続済|연결됨|В сети|Conectado
demo|演示预览|Offline demo|演示預覽|デモ|데모|Демо|Demo
connecting|连接中|Connecting|連接中|接続中|연결 중|Подкл…|Conectando
offline|连接中断|Disconnected|連接中斷|切断|연결 끊김|Откл.|Desconectado
banner|演示预览模式 · 更改仅保留在本次会话中。|Offline demo · Changes stay in this session.|演示預覽模式 · 更改仅保留在本次会话中。|||Офлайн-демо · Изменения остаются только в этой сессии.
close|关闭|Close|關閉|閉じる|닫기|Закрыть|Cerrar
lock|解锁|Unlock|解鎖|解除|잠금 해제|Открыть|Desbloquear
unlocked|令牌|Token||トークン|토큰|Токен
token|访问令牌|Access token||||Токен доступа
look|界面风格|Look|介面風格|外観|화면 스타일|Вид|Aspecto
styleDefault|默认|Default|預設|デフォルト|기본|Обычный|Predeterminado
styleFlat|扁平|Flat|扁平|フラット|플랫|Плоский|Plano
unlockTitle|连接到 Studio|Connect to Studio|連接到 Studio|||Подключение к Studio
tokenHint|输入 Studio 启动时输出的访问令牌。|Enter the access token printed when Studio started.|输入 Studio 啟動時输出的访问令牌。|||Введите токен доступа, который выводится при запуске Studio.
theme|切换明暗主题|Switch theme|切換明暗主题|テーマ|테마|Тема|Tema
language|切换语言|Switch language|切換語言|言語|언어|Язык|Idioma
langButton|中文 / EN|EN / 中文
nav|工作区导航|Workspace navigation|工作區導航|ナビ|탐색|Навигация|Navegación
hero|空间站控制中心|Station control|空間站控制中心|制御センター|제어 센터|Центр управления|Control estación
deck|管理服务器实例、调试 DM 运行时，创作空间站像素与地图。|Operate your fleet, debug the DM runtime, and build station art and maps.|管理服務器實例、調试 DM 运行時，创作空間站像素与地圖。|||Управляйте серверами, отлаживайте рантайм DM, рисуйте спрайты и карты станции.
health|Studio 就绪|Studio ready||準備完了|준비됨|Готово|Listo
runningCount|运行实例|Running instances|运行實例|||Запущено серверов
players|在线人数|Players online|在線人數|||Игроков онлайн
newServer|新建服务器实例|New server instance|新建服務器實例|新規サーバー|새 서버|Новый сервер|Nuevo servidor
newInstance|新建实例|New instance|新建實例|||Новый сервер
workspaces|工作台|Workspaces|工作臺|作業場|작업 공간|Разделы|Espacios
templates|快速导入|Quick import|快速導入|||Быстрый импорт
fleet|实例舰队|Active fleet|實例艦隊|フリート|인스턴스|Серверы|Flota
enter|进入工作台|Open workspace|进入工作臺|||Открыть раздел
operatorDesc|管理实例、同步仓库与回合部署|Manage instances, Git sync and round deployments|管理實例、同步仓库与回合部署|||Серверы, синхронизация с Git и обновления по раундам
developerDesc|实时热重载、性能剖析与黑匣子调试|Hot reload, profiling & blackbox debugging|實時熱重載、效能剖析與黑匣子除錯|||Горячая перезагрузка, профилирование и отладка через чёрный ящик
atelierDesc|编辑 DMI 动画、调色与地图检查|Edit DMI animations, palettes and maps|編辑 DMI 動畫、調色与地圖检查|||Анимации DMI, палитры и карты
nova|NovaSector / TGstation 模板|TGstation / NovaSector
splurt|TGstation 模板|TGstation server||||Сервер TGstation
custom|自定义 GitHub 仓库|Custom GitHub repository||||Свой репозиторий GitHub
emptyFleet|从模板创建你的第一个实例。|Create your first instance from a template.|从模板创建你的第一个實例。|||Создайте первый сервер из шаблона.
name|实例名称|Instance name|實例名称|||Имя сервера
repo_url|GitHub 仓库 URL|GitHub repository URL||||URL репозитория GitHub
branch|分支|Branch||||Ветка
dme_path|DME 入口|DME entry point||||Файл DME
http_port|HTTP 端口|HTTP port||||HTTP-порт
create|创建|Create||||Создать
cancel|取消|Cancel||キャンセル|취소|Отмена|Cancelar
saved|已保存|Saved||||Сохранено
done|操作完成|Completed||||Готово
copy|复制|Copy|復制|||Копировать
copied|已复制|Copied|已復制|||Скопировано
loading|加载中…|Loading…|加載中…|||Загрузка…
none|暂无记录|No records|暂無记录|||Нет записей
remove|删除|Delete|刪除|||Удалить
confirmDelete|删除实例 {name}？|Delete instance {name}?|刪除實例 {name}？|||Удалить сервер {name}?
confirm|确认|Confirm|確认|||Подтвердить
save|保存配置|Save configuration||保存|저장|Сохранить|Guardar
refresh|刷新|Refresh||更新|새로고침|Обновить|Actualizar
search|搜索|Search||||Поиск
clear|清空|Clear||||Очистить
enabled|已启用|Enabled|已啟用|||Включено
disabled|已关闭|Disabled|已關閉|||Выключено
missing|未检测到|Unavailable||||Недоступно
pending|待处理|Pending||||Ожидание
running|运行中|Running||||Работает
stopped|已停止|Stopped||||Остановлен
starting|启动中|Starting|啟動中|||Запуск
stopping|停止中|Stopping||||Остановка
crashed|已崩溃|Crashed||||Упал
merged|已合并|Merged||||Слито
conflict|有冲突|Conflict||||Конфликт
start|启动|Start|啟動|起動|시작|Старт|Iniciar
stop|平滑停止|Graceful stop||停止|중지|Стоп|Detener
restart|立即重启|Restart now|立即重啟|再起動|재시작|Рестарт|Reiniciar
deploy|回合结束部署|Deploy at round end||||Развернуть в конце раунда
prewarm|预热缓存|Prewarm cache|預熱缓存|||Прогреть кэш
roundControls|下回合待命与回放|Next-Round Standby & Replay||||Резерв на следующий раунд и записи
standby|内存待命|In-memory standby||||Резерв в памяти
warmNext|预热下回合|Prewarm Next Round||||Прогреть следующий раунд
warming|预热中|Warming||||Прогрев
snapshotReady|快照就绪|Snapshot ready||||Снимок готов
liveReady|下回合已在内存中就绪|Live standby ready||||Резерв в памяти готов
standbyDisabled|此实例未启用回合待命。|Warm standby is disabled on this instance.||||Тёплый резерв на этом сервере отключён.
recording|录制中|Recording||||Запись
liveReplay|本回合录制|Round recording||||Запись раунда
replayDropped|丢弃 {n}|Dropped {n}||||Потеряно: {n}
startReplay|开始录制|Start recording||||Начать запись
stopReplay|停止录制|Stop recording||||Остановить запись
bookmarkName|书签名称|Bookmark label||||Название закладки
addBookmark|添加书签|Add Bookmark||||Добавить закладку
archives|回合存档|Archived rounds||||Архив раундов
unpublished|回放发布未开启或服务器版本不支持。|Replay publishing is disabled or unsupported.||||Публикация записей отключена или не поддерживается.
downloadReplay|下载 .dmrec|Download .dmrec||||Скачать .dmrec
watchReplay|在客户端观看|Watch in Client||||Смотреть в клиенте
copyReplay|复制回放链接|Copy replay URL||||Копировать ссылку на запись
replays|工作区回放|Workspace Replays||||Записи раундов
verifyReplay|验证确定性|Verify Determinism||||Проверить детерминизм
verifyingReplay|正在验证…|Verifying…||||Проверка…
verifyPass|验证通过|Passed||||Пройдено
verifyFail|验证失败|Failed||||Не пройдено
verifyTimeout|验证超时|Timed out||||Время истекло
rollback|回退版本|Roll back||||Откатить
game|打开游戏|Open game|打開游戏|||Открыть игру
git|Git 与定时更新|Git & scheduling|Git 与定時更新|||Git и расписание
engine|引擎与游戏配置|Engine & configuration||||Движок и настройки
console|实时控制台与指标|Console & metrics|實時控制臺与指標|||Консоль и метрики
policy|仓库同步策略|Repository sync policy||||Синхронизация репозитория
interval|定时拉取周期（分钟，0 = 手动）|Pull interval (min, 0 = manual)|定時拉取週期（分鐘，0 = 手動）|||Интервал опроса (мин, 0 = вручную)
minutes|每 {n} 分钟|Every {n} min||||Каждые {n} мин
hours|每 {n} 小时|Every {n} h|每 {n} 小時|||Каждые {n} ч
manual|手动|Manual|手動|||Вручную
hot_reload|热更新（不重启）|Hot reload (live)|熱更新（不重啟）|||Горячая перезагрузка
round_end|回合结束|Round end||||В конце раунда
immediate|立即|Immediate||||Сразу
deployMode|部署模式|Deployment mode||||Режим развёртывания
savePolicy|保存同步策略|Save sync policy||||Сохранить настройки синхронизации
sync|立即拉取同步|Sync now||||Синхронизировать
webhook|GitHub Webhook|||||Вебхук GitHub
secret|Webhook 密钥|Webhook secret||||Секрет вебхука
reveal|显示 / 隐藏|Show / hide||||Показать / скрыть
merges|PR 测试合并|PR test merges||||Тест-мержи PR
pr|PR 编号|PR number|PR 編号|||Номер PR
prTitle|标题（可选）|Title (optional)|標题（可選）|||Название (необязательно)
addPr|加入测试合并|Add test merge||||Добавить тест-мерж
syncResult|最近同步|Recent sync||||Последняя синхронизация
worktree_dir|工作树目录|Worktree directory||||Рабочая папка
network|网络与端口|Network & ports|網絡与端口|||Сеть и порты
bind_addr|绑定地址|Bind address||||Адрес привязки
byond_native_port|BYOND 原生端口|BYOND native port||||Порт BYOND
byond_topic_port|BYOND Topic 端口|BYOND Topic port||||Порт BYOND Topic
public_url|公开 URL|Public URL|公開 URL|||Публичный URL
runtime|运行参数|Runtime options|运行參數|||Параметры запуска
defines|宏定义 (-D)|Defines (-D)||||Дефайны (-D)
add|添加|Add||||Добавить
auto_start|随 Studio 自启|Auto-start on boot|隨 Studio 自啟|||Запускать вместе со Studio
auto_restart|崩溃自动重启|Auto restart|崩溃自動重啟|||Автоперезапуск
auth_mode|身份验证|Authentication|身份驗证|||Авторизация
community|社区信息|Community|社區信息|||Сообщество
server_name|服务器名称|Server name|服務器名称|||Публичное название
server_desc|服务器介绍|Description|服務器介绍|||Описание
server_region|地区|Region|地區|||Регион
server_tags|服务器标签|Server tags|服務器標簽|||Теги сервера
hub_url|Hub URL|||||URL хаба
hub_public_key|Hub 公钥|Hub public key||||Публичный ключ хаба
admin_token|管理员令牌|Admin token||||Токен администратора
extra_env|环境变量|Environment variables||||Переменные окружения
extra_args|额外参数（每行一个）|Extra arguments (one per line)|额外參數（每行一个）|||Доп. аргументы (по одному на строку)
key|键|Key||||Ключ
value|值|Value||||Значение
files|配置文件|Configuration files||||Файлы конфигурации
file|文件|File||||Файл
visual|键值表单|Key / value||||Ключ / значение
raw|原始文本|Raw text||||Текст
previewDiff|预览更改|Preview changes|預覽更改|||Показать изменения
backup|备份已写入 {path}|Backup written to {path}||||Резервная копия сохранена в {path}
backupHint|覆盖已有文件时将自动创建备份。|Existing files are backed up on save.|覆盖已有文件時将自動创建备份。|||При сохранении создаётся резервная копия текущих файлов.
all|全部|All||||Все
pause|暂停滚动|Pause scrolling|暂停滚動|||Остановить прокрутку
resume|恢复滚动|Resume scrolling|恢復滚動|||Продолжить прокрутку
tickMs|目标 Tick 间隔|Target tick interval|目標 Tick 間隔|||Целевой интервал тика
phase|阶段|Phase|階段|||Фаза
uptime|运行时间|Uptime|运行時間|||Время работы
logs|实时日志|Live logs|實時日志|||Логи
stream|日志来源|Log stream||||Поток логов
ready|就绪|Ready||||Готово
waiting|等待数据|Awaiting data|等待數据|||Ожидание данных
hot|实时热重载|Hot reload|實時熱重載|ホットリロード|핫 리로드|Перезагрузка|Recarga
reload|立即热重载|Reload now|立即熱重載|再読込|다시 로드|Обновить|Recargar
watch|文件监听|File watcher||||Отслеживание файлов
changes|变更文件|Changed files||||Изменённые файлы
errors|编译诊断|Diagnostics|編譯診斷|||Диагностика
sample|开始采样|Start capture|開始采样|||Начать замер
idle|空闲|Idle||||Простой
preset|示例|Preset||||Пресет
tools|IDE 工具链|IDE toolchain||||Инструменты IDE
dmi|DMI 像素与动画|DMI pixels & animation|DMI 像素与動畫|DMI 編集|DMI 편집|DMI|DMI
gags|GAGS 灰度调色|GAGS palette|GAGS 灰度調色|GAGS 配色|GAGS 팔레트|GAGS|GAGS
dmm|DMM 地图速览|DMM map inspector|DMM 地圖速覽|DMM マップ|DMM 맵|DMM|DMM
paths|资源文件|Asset files||||Файлы ресурсов
states|状态|States|状態|||Состояния
path|路径|Path||||Путь
width|宽度|Width|寬度|||Ширина
height|高度|Height||||Высота
dirs|方向|Directions||||Направления
frames|帧数|Frames|幀數|||Кадры
grid|像素网格|Pixel grid|像素網格|||Пиксельная сетка
fill|填充 (G)|Flood fill (G)||||Заливка (G)
mirror|水平镜像 (M)|Mirror X (M)|水平鏡像 (M)|||Зеркало по X (M)
color|颜色|Color|顏色|||Цвет
undo|撤销|Undo||||Отменить
redo|重做|Redo||||Повторить
animation|动画预览|Animation preview|動畫預覽|||Предпросмотр анимации
play|播放|Play||||Воспроизвести
rewind|往返播放|Rewind||||Туда-обратно
delay|帧延迟 (ds)|Frame delay (ds)|幀延迟 (ds)|||Задержка кадра (дс)
frame|帧 {n}|Frame {n}|幀 {n}|||Кадр {n}
push|保存并热推|Save & hot-push|保存并熱推|||Сохранить и отправить
layers|图层追踪|Layer trace|圖层追踪|||Слои на тайле
level|Z 层|Z level||||Z-уровень
tile|图块详情|Tile inspector|圖块详情|||Инспектор тайла
status|状态|Status|状態|||Статус
preview|预览|Preview|預覽|||Предпросмотр
editor|像素画布|Pixel canvas|像素畫布|||Холст
invalid|输入无效|Invalid input|输入無效|||Неверный ввод
error|请求失败|Request failed||||Ошибка запроса
openFleet|查看全部|View all||||Показать все
templateDesc|从 GitHub 部署|Deploy from GitHub||||Развернуть из GitHub
signout|清除令牌|Clear token||||Сбросить токен
pendingDeploy|等待回合结束|Deploy queued||||Развёртывание в очереди
locked|需要令牌|Token required||||Нужен токен
rsc_rev|rsc_rev
skin_rev|skin_rev
client_rev|client_rev
INFO|信息|INFO
WARN|警告|WARN
ERROR|错误|ERROR|錯误
turf|地块|Turf||||Турф
area|区域|Area|區域|||Зона
mob|生物|Mob||||Моб
obj|物体|Object||||Объект
release|发布状态|Deployment|發佈狀態|デプロイ|배포 상태|Развёртывание|Despliegue
currentVer|当前版本|Current|當前版本|現在|현재|Сейчас|Actual
candidateVer|候选版本|Candidate|候選版本|候補|후보|Кандидат|Candidata
previousVer|回退版本|Fallback|回退版本|直前|이전|Резерв|Anterior
lastOK|最近成功|Last success||最終成功|최근 성공|Последний успех|Último éxito
nextPull|下次同步|Next sync||次の同期|다음 동기화|След. синхр.|Próxima sinc.
lastPull|最近同步|Last sync||最終同期|최근 동기화|Синхронизация|Última sinc.
sampleAt|采样时间|Sampled|採樣時間|計測時刻|샘플 시간|Замер|Muestra
outdated|状态未知|Status unknown|狀態未知|状態不明|상태 미상|Нет данных|Sin datos
noProbe|未收到新状态，操作已暂停|No fresh sample. Actions are paused.|未收到新狀態，操作已暫停|||Нет свежего замера. Действия приостановлены.
confirmAction|此操作会断开在线玩家。确定继续吗？|This disconnects active players. Continue?|此操作會讓線上玩家斷線。確定繼續嗎？|||Игроки на сервере будут отключены. Продолжить?
roundHealth|本轮性能|Round metrics|本輪效能|ラウンド計測|라운드 성능|Раунд|Rendimiento
firstView|首个视图|First view|首個畫面|最初の表示|첫 화면|Первый кадр|Primer cuadro
overBudget|超预算|Over budget|超預算|超過|초과|Превышения|Excesos
slowest|最长帧|Slowest tick|最長幀|最長|최장|Максимум|Peor ciclo
maxInput|最长输入等待|Max input wait|最長輸入等待|||Макс. ожидание ввода
fast_init|快速初始化|Fast init|快速初始化|初期化|초기화|Загрузка|Inicio
steady|稳态|Steady|穩態|定常|안정|Стабильно|Estable
saveWarnings|仅内存写入|Memory-only changes|僅記憶體寫入|未保存|미저장|Без записи|Sin persistir
errorsSinceBoot|本轮异常|Runtime errors|本輪異常|実行時エラー|실행 오류|Ошибки|Errores
active|已验证|Verified|已驗證|検証済|검증됨|Проверено|Verificada
synced|已同步|Synced||同期済|동기화됨|Готово|Sincronizado
staged|已暂存|Staged|已暫存|||Подготовлено
prepared|已预检|Checked|已預檢|||Предпроверено
draining|等待安全退出|Draining|等待安全結束|||Освобождение
switching|切换中|Switching|切換中|||Переключение
verifying|验证中|Verifying|驗證中|||Проверка
opening|准备开放|Opening admission|準備開放|||Открытие входа
failed|已阻止|Blocked||ブロック|차단됨|Блокировка|Bloqueado
rolled_back|已自动回退|Rolled back|已自動回退|||Откачено
cancelled|已取消|Cancelled||||Отменено
interrupted|待核查|Needs review|待核查|要確認|확인 필요|Нужна проверка|Revisar
orphaned|原进程待核查|World may still be running|原程序待核查|旧プロセスを確認|기존 프로세스 확인|Проверить процесс|Verificar proceso
world_lease_held|无法取得世界独占锁，请保留现有进程及文件|World lock unavailable. Leave the process and files in place.|無法取得世界鎖，請保留原程序與檔案|||Мир заблокирован. Не трогайте процесс и файлы.
reviewGuide|仍可能有玩家在线。请核实原进程已正常退出，再检查版本、存档和日志。不要删除锁文件。|Players may still be online. Verify a clean exit, then review the revision, saves and logs. Keep lock files in place.|仍可能有玩家在線。請確認原程序正常退出，再檢查版本、存檔與日誌。不要刪除鎖檔。|||Игроки могут быть ещё на сервере. Убедитесь, что процесс завершился чисто, затем проверьте ревизию, сохранения и логи. Файлы блокировки не удаляйте.
reviewStart|核查后启动|Review and start|核查後啟動|確認して起動|확인 후 시작|Проверить и запустить|Revisar e iniciar
reviewConfirm|我已确认原进程退出，并核对了所选版本与存档。继续启动吗？|Have you verified that the original process exited and checked the selected build and saves? Start it now?|已確認原程序退出並核對版本與存檔。繼續啟動嗎？|||Исходный процесс точно завершился, выбранная сборка и сохранения проверены? Запустить сейчас?
recovering|正在验证恢复|Verifying recovery|正在驗證恢復|||Проверка восстановления
deploying|正在部署|Deploying|正在部署|||Развёртывание
prepared_offline|候选已就绪|Prepared offline|候選已就緒|||Подготовлено офлайн
noCacheNotice|已关闭缓存，未预热解析结果|Cache disabled. Parsed inputs were not prewarmed.|快取已關閉，未預熱解析結果|||Кэш отключён. Разобранные данные не прогреты.
preparedGuide|实例仍处于停止状态。启动会验证并启用候选版本，取消部署会保留原版本。|The instance is stopped. Start verifies and activates the candidate. Cancel to keep the existing version.|實例仍停止。啟動會驗證並啟用候選版本，取消會保留原版本。|||Сервер остановлен. Запуск проверит и активирует кандидата, отмена оставит текущую версию.
prepareOffline|离线准备候选|Prepare offline|離線準備候選|オフライン準備|오프라인 준비|Подготовить офлайн|Preparar sin conexión
activateOffline|启动候选版本|Start candidate|啟動候選版本|||Запустить кандидата
wrong_plan|部署编号不一致，请核对版本|Plan changed. Check the selected revision.|部署編號不符，請核對版本|||План изменился. Проверьте выбранную ревизию.
startup_errors|启动时发生错误|Startup errors|啟動時發生錯誤|||Ошибки запуска
cancelDeploy|取消部署|Cancel deployment|取消部署|デプロイ中止|배포 취소|Отменить|Cancelar
confirming|正在确认空服|Checking for idle|正在確認空服|||Проверка простоя
occupied|等待玩家离开|Waiting for players to leave|等待玩家離開|||Ждём, пока игроки выйдут
handshake|连接建立中|Join in progress|連線建立中|||Идёт подключение
incomplete_probe|等待完整的进程确认|Waiting for process confirmation|等待完整的程序確認|||Ждём подтверждения от процесса
volatile_saves|旧档修改未落盘，已暂停更新|Legacy saves have unsaved changes. Update paused.|舊檔修改未寫入，已暫停更新|||В старых сохранениях есть незаписанные изменения. Обновление приостановлено.
flush_failed|刷盘失败，将重试|Save flush failed. Retrying.|寫入失敗，將重試|||Не удалось записать сохранения. Повторяем.
startup_failed|候选启动失败|Candidate failed to start|候選啟動失敗|||Кандидат не запустился
prewarm_failed|预热失败|Prewarm failed|預熱失敗|||Прогрев не удался
rollback_blocked|回退条件不满足，请检查存档与日志|Rollback blocked. Check saves and logs.|回退條件不符，請檢查存檔與紀錄|||Откат заблокирован. Проверьте сохранения и логи.
opening_unknown|无法确认准入状态，请检查进程|Check process before taking any action.|請檢查程序與准入狀態|||Проверьте процесс, прежде чем что-либо делать.
supervisor_changed|管理进程已更换，请核查中断的部署|Supervisor changed. Review the interrupted deployment.|管理程序已更換，請核查中斷的部署|||Супервизор сменился. Проверьте прерванное развёртывание.
restart_limit|重启过于频繁，已暂停|Restart limit reached|重啟過於頻繁，已暫停|||Достигнут лимит перезапусков
candidate_changed|版本校验失败|Candidate identity check failed|版本驗證失敗|||Кандидат не прошёл проверку подлинности
sync_failed|同步失败|Sync failed|同步失敗|||Ошибка синхронизации
unconfirmed_exit|未确认安全退出|Exit unconfirmed|未確認安全結束|||Выход не подтверждён
drain_deferred|等待下一次排空检查|Waiting for the next drain check|等待下一次清空檢查|||Ждём следующей проверки освобождения
browse|浏览…|Browse…|瀏覽…|参照…|찾아보기…|Обзор…|Examinar…
pickerUnavailable|本地选择器不可用|Local picker unavailable|本機選取器不可用|選択不可|선택 불가|Недоступно|No disponible
browseLocalDmm|浏览本地 .dmm…|Browse local .dmm…|瀏覽本機 .dmm…|||Открыть локальный .dmm…
switchWorkspace|选择项目文件夹…|Switch project folder…|選擇專案資料夾…|||Сменить папку проекта…
workspaceSwitched|已切换工作区：{path}|Workspace switched: {path}|已切換工作區：{path}|||Папка проекта: {path}
flag_lenient|宽松模式|Lenient mode||||Мягкий режим
flag_fast_init|快速启动|Fast init||||Быстрая инициализация
flag_hot_reload|启用热更新|Enable hot reload||||Горячая перезагрузка
flag_hot_reload_watch|自动监听代码|Auto-watch files||||Следить за файлами
flag_no_cache|禁用预编译缓存|Disable parse cache||||Без кэша разбора
replayEnabled|自动录制整局|Auto-record rounds||||Записывать раунды
replayPublish|回合结束公开|Publish to players||||Публиковать для игроков
replayIncludeChat|采集聊天|Record chat||||Записывать чат
replayIncludeStatpanel|采集状态栏|Record status panel||||Записывать панель статуса
replayMaxDisk|回放磁盘配额（0 = 不限制）|Replay disk quota (0 = unlimited)||||Место под записи (0 = без лимита)
replayMaxRounds|回放保留局数（0 = 不限制）|Max replay rounds (0 = unlimited)||||Хранить раундов (0 = без лимита)
hotWatchInterval|轮询间隔 (ms)|Poll interval (ms)||||Интервал опроса (мс)
access|权限与令牌|Access & Tokens||||Доступ и токены
liveOps|实时运维|Live Ops||||Онлайн-управление
externalManaged|外部托管|External||||Внешний
role_owner|服主|Owner||||Владелец
role_operator|运维|Operator||||Оператор
role_moderator|管理|Moderator||||Модератор
role_developer|开发|Developer||||Разработчик
role_viewer|只读|Viewer||||Наблюдатель
studioUpdateReady|检测到新版 Studio 已就绪（空闲/换局后自动切换）|New Studio binary ready (auto-replaces on idle / round swap)|偵測到新版 Studio 已就緒（空閒/換局後自動切換）|||Новая версия Studio готова (заменится при простое или смене раунда)
studioRestartNow|立即重启 Studio|Restart Studio now|立即重啟 Studio|||Перезапустить Studio
studioRestarting|正在重启 Studio，稍后自动重连…|Restarting Studio, reconnecting shortly…|正在重啟 Studio，稍後自動重連…|||Studio перезапускается, скоро переподключимся…
platformUpdateTitle|平台自更新 · Web 客户端 & DMRun 引擎|Platform Auto-Update · Web Client & Engine|平台自更新 · Web 客戶端 & DMRun 引擎|||Автообновление платформы · веб-клиент и движок
platformUpdateBanner|检测到新版 Web 客户端或 DMRun 引擎可更新|Update available for Web client or DMRun engine|偵測到新版 Web 客戶端或 DMRun 引擎可更新|||Есть обновление веб-клиента или движка DMRun
platformUpdateApplyAll|一键更新|Update now|一鍵更新|||Обновить
platformUpdateQueued|已开始后台更新，请稍候…|Background update started…|已開始背景更新，請稍候…|||Обновление запущено в фоне…
platformUpdateCheck|检查更新|Check now|檢查更新|||Проверить
platformUpdateChannel|更新通道|Channel|更新通道|||Канал
platformChannelOff|关闭（手动）|Off (manual)|關閉（手動）|||Выкл. (вручную)
platformChannelMain|主干滚动 (main)|Main rolling (main)|主幹滾動 (main)|||Основная ветка (main)
platformChannelStable|稳定发布 (stable)|Stable release (stable)|穩定發佈 (stable)|||Стабильный релиз (stable)
platformPollInterval|轮询间隔（秒，0 = 手动）|Poll interval (s, 0 = manual)|輪詢間隔（秒，0 = 手動）|||Интервал опроса (с, 0 = вручную)
platformPollManual|仅手动|Manual only|僅手動|||Только вручную
platformAutoWeb|自动更新 Web 客户端|Auto-update Web client|自動更新 Web 客戶端|||Автообновление веб-клиента
platformAutoEngine|自动更新 DMRun 引擎|Auto-update DMRun engine|自動更新 DMRun 引擎|||Автообновление движка DMRun
platformWebClient|Web 客户端|Web client|Web 客戶端|||Веб-клиент
platformEngine|DMRun 引擎 & Studio|DMRun engine & Studio|DMRun 引擎 & Studio|||Движок DMRun и Studio
platformUpToDate|已是最新|Up to date|已是最新|||Актуально
platformHasUpdate|有新版本|Update available|有新版本|||Есть обновление
platformNotConfigured|未配置路径|Not configured|未配置路徑|||Не настроено
platformUpdating|更新中…|Updating…|更新中…|||Обновление…
platformApplyWeb|更新 Web 客户端|Update Web client|更新 Web 客戶端|||Обновить веб-клиент
platformApplyEngine|更新引擎|Update engine|更新引擎|||Обновить движок
platformRollback|回退上一版|Rollback|回退上一版|||Откатить
platformRollbackWebConfirm|确定将 Web 客户端回退到上一版本吗？|Roll back Web client to previous bundle?|確定將 Web 客戶端回退到上一版本嗎？|||Откатить веб-клиент к предыдущей сборке?
platformRollbackEngineConfirm|确定将 DMRun 引擎与 Studio 软链回退到上一版本吗？|Roll back DMRun engine & Studio links to previous release?|確定將 DMRun 引擎與 Studio 軟鏈回退到上一版本嗎？|||Откатить ссылки движка DMRun и Studio к предыдущему релизу?
platformEngineNote|新引擎将在空服或本局结束后自动切换，不中断当前回合。|New engine activates cleanly at round end or when idle.|新引擎將在空服或本局結束後自動切換，不中斷當前回合。|||Новый движок включится в конце раунда или при простое.
platformLastCheck|上次检查：{time}|Last check: {time}|上次檢查：{time}|||Последняя проверка: {time}
platformHistory|最近更新记录|Recent update events|最近更新紀錄|||Последние обновления
unsavedCount|有 {n} 项未保存修改|{n} unsaved change(s)|有 {n} 項未儲存修改|||Несохранённых изменений: {n}
discardChanges|放弃修改|Discard|放棄修改|||Сбросить
unsavedConfirm|当前配置有未保存修改，确定放弃并离开吗？|Discard unsaved configuration changes?|目前設定有未儲存修改，確定放棄並離開嗎？|||Сбросить несохранённые изменения настроек?
systemdManagedRestart|由 systemd ({unit}) 托管|Managed by systemd ({unit})|由 systemd ({unit}) 託管|||Под управлением systemd ({unit})
externalRuntimeNote|当前实例由外部 systemd 服务 ({unit}) 托管：进程启停与崩溃重启由系统服务负责，热更新、回放与配置文件可在此直接修改生效。|Externally managed by systemd ({unit}): lifecycle & crash restart are controlled by systemd; hot reload, replays & configs apply here.|目前實例由外部 systemd 服務 ({unit}) 託管：進程啟停與崩潰重啟由系統服務負責，熱更新、回放與設定檔可在此直接修改生效。|||Сервер управляется systemd ({unit}): запуск, остановку и перезапуск после падения контролирует systemd, а горячая перезагрузка, записи и конфиги применяются здесь.
advancedSettings|网络、社区与高级参数|Network, community & advanced|網路、社群與進階參數|||Сеть, сообщество и дополнительно
copyLogs|复制日志|Copy logs|複製日誌|||Копировать логи
levelFilter|日志级别|Level|日誌級別|||Уровень
externalGitHint|外部托管实例：拉取更新后将直接原地同步并触发实时热更新，不会等待回合结束或重启进程。|External systemd instance: pulls fast-forward in place and trigger live hot reload without waiting for round end or restarting.|外部託管實例：拉取更新後將直接原地同步並觸發即時熱更新，不會等待回合結束或重啟進程。|||Внешний сервер под systemd: обновления подтягиваются fast-forward на месте и сразу применяются горячей перезагрузкой, без ожидания конца раунда и перезапуска.`;var pr=["zh-Hans","zh-Hant","en","ja","ko","ru","es"];var je=Object.fromEntries(pr.map(e=>[e,Object.create(null)]));je.zh=je["zh-Hans"];function ln(e){for(let r of e.split(`
`)){if(!r)continue;let[t,a,o,n,...p]=r.split("|");je.zh[t]=a,je.en[t]=o||a,je["zh-Hant"][t]=n||a,pr.slice(3).forEach((i,l)=>je[i][t]=p[l]||je.en[t])}}ln(cr);var dn="zh-Hans";function Fe(e,r={}){return(je[dn][e]??je.en[e]??e).replace(/\{(\w+)\}/g,(t,a)=>String(r[a]??t))}var Ae=new Map,ur="icons/objects/maintenance_drone.dmi",mr="greyscale/configs/maintenance_drone.json",cn="_maps/station/orbital.dmm";function At(e,r=1,t=1){return{name:e,dirs:r,frames:t,delays:Array(t).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function Ut(e,r){let t=document.createElement("canvas");return t.width=e,t.height=r,t}function gr(e,r,t,a,o,n){let p=t+(o%3===1?1:0),i=(l,d,m,f,u)=>{e.fillStyle=u,e.fillRect(r+l,p+d,m,f)};i(6,9,20,14,"#192735"),i(4,12,24,8,n[0]),i(8,7,16,16,n[0]),i(7,10,18,8,n[1]),i(9,11,14,5,"#153144"),i(10+a%3,12,4,2,n[2]),i(19,12,2,2,n[2]),i(5,21,6,4,"#52657b"),i(21,21,6,4,"#52657b"),i(7,25,2,1+o%3,n[2]),i(23,25,2,1+o%3,n[2]),i(13,18,6,2,"#334155"),i(18,4,2,4,"#8795a4"),i(17,3,3,2,n[2])}function fr(e,r,t,a,o=!1){let n=Ut(r*a.dirs,t*a.frames),p=n.getContext("2d");if(o)for(let l=0;l<a.frames;l++)for(let d=0;d<a.dirs;d++)gr(p,d*r,l*t,d,l,["#c17825","#efd395","#5eead4"]);let i={path:e,width:r,height:t,cols:a.dirs,rows:a.frames,sheet_width:n.width,sheet_height:n.height,states:[a],png_base64:n.toDataURL().split(",")[1]};return Ae.set(e,i),i}function br(e){return"data:image/png;base64,"+Ae.get(e).png_base64}var Pt=[["space","#131e30"],["hallway","#527385"],["engineering","#ce9340"],["medical","#66afa7"],["bridge","#7589ab"]],et=64,$e=40;function yr(e,r,t){return e<4||e>60||r<5||r>35?0:r>=18&&r<=21||e>=30&&e<=33?1:r<8||r>32||e%14<2?0:2+(Math.floor(e/14)+Math.floor(r/20)+t)%3}function hr(e,r,t){let a=yr(e,r,t),o=[{path:"/area/"+Pt[a][0],kind:"area",vars:[]},{path:a?"/turf/open/floor/plating":"/turf/open/space",kind:"turf",vars:[]}];return a&&e%7===0&&r%5===0&&o.push({path:"/obj/machinery/light",kind:"obj",vars:[{key:"dir",value:"2"}]}),a&&e%19===0&&r%11===0&&o.push({path:"/mob/living/silicon/robot",kind:"mob",vars:[]}),{x:e,y:r,z:t,key:"a"+a,prefabs:o}}function vr(e,r,t){!Ae.size&&e.startsWith("dmi/")&&fr(ur,32,32,At("hover",4,4),!0);let a=String(r.path??t.path??""),o=Number(r.z??1),n=String(r.q??"").toLowerCase(),p=i=>i.filter(l=>l.toLowerCase().includes(n)).map(l=>({path:l,name:l.split("/").pop(),size:Ae.get(l)?.png_base64.length??2048}));switch(e){case"dmi/tree":return{files:p([...Ae.keys()]),total:Ae.size};case"dmi/meta":return structuredClone(Ae.get(a));case"dmi/create":if(Ae.has(a))throw Error(Fe("duplicate"));return fr(a,Number(t.width),Number(t.height),At(String(t.initial_state),Number(t.dirs),Number(t.frames)));case"dmi/save":{let i=Ae.get(a),l=structuredClone(t.states),d=l.reduce((b,A)=>b+A.frames*A.dirs,0),m=atob(String(t.png_base64).slice(0,32)),f=b=>[0,1,2,3].reduce((A,M)=>A*256+m.charCodeAt(b+M),0),u=f(16),v=f(20);return Ae.set(a,{...i,states:l,cols:u/i.width,rows:v/i.height,sheet_width:u,sheet_height:v,png_base64:String(t.png_base64)}),{path:a,state_count:l.length,slots:d}}case"gags/list":return{configs:p([mr]),total:1};case"gags/config":return{path:mr,name:"maintenance_drone",states:["hover","alert"],color_slots:3,color_ids:[1,2,3],inferred_icon_path:ur,raw_config:{}};case"gags/render":{let i=Ut(32,32),l=t.colors;return gr(i.getContext("2d"),0,0,Number(t.dir),t.icon_state==="alert"?1:0,l),{width:32,height:32,png_base64:i.toDataURL().split(",")[1],layers:l.map((d,m)=>({layer_type:"icon_state",icon_state:["body","shell","visor"][m],applied_color:d,blend_mode:"multiply",found:!0}))}}case"dmm/list":return{files:p([cn]),total:1};case"dmm/summary":{let i=Ut(et,$e),l=i.getContext("2d"),d=Pt.map(()=>0),m=0,f=0;for(let u=1;u<=$e;u++)for(let v=1;v<=et;v++){let b=yr(v,u,o);d[b]++,l.fillStyle=Pt[b][1],l.fillRect(v-1,$e-u,1,1),b&&v%7===0&&u%5===0&&m++,b&&v%19===0&&u%11===0&&f++}return{width:et,height:$e,z_levels:[1,2],z_level:o,areas:et*$e,unique_areas:5,total_keys:5,turfs:et*$e,objs:m,mobs:f,minimap_width:et,minimap_height:$e,scale:1,minimap_png_base64:i.toDataURL().split(",")[1],legend:Pt.map(([u,v],b)=>({id:u,label:"/area/"+u,color:v,count:d[b]}))}}case"dmm/tile":return hr(Number(r.x),Number(r.y),o);case"dmm/search":{let i=[];for(let l of[1,2])for(let d=1;d<=$e;d++)for(let m=1;m<=et;m++){let f=hr(m,d,l);for(let u of f.prefabs)u.path.includes(n)&&i.push({x:m,y:d,z:l,path:u.path,kind:u.kind,key:f.key})}return{matches:i.slice(0,200),total_matches:i.length,truncated:i.length>200}}default:throw Error(Fe("missing"))}}function xr(e,r){return{id:e,name:r,repo_url:dr.nova.repo,branch:"master",dme_path:"tgstation.dme",worktree_dir:null,auto_pull_interval_mins:15,auto_deploy_mode:"round_end",webhook_secret:"preview-hook-"+e,http_port:8390,bind_addr:"127.0.0.1",byond_native_port:8392,byond_topic_port:8392,lenient:!0,fast_init:!0,no_cache:!1,hot_reload:!0,hot_reload_watch:!0,defines:["CBT"],auth_mode:"legacy",server_name:r,server_desc:"",server_region:"APAC",server_tags:["SS13"],public_url:"",hub_url:"",hub_public_key:"",admin_token:"",auto_start:!0,auto_restart:!0,extra_args:[],extra_env:{},build_command:[],test_merges:[],resolved_worktree_dir:"worktrees/"+e,webhook_path:"/api/v1/instances/"+e+"/webhook",runtime:{state:"stopped",git_commit:"8b27a4f",previous_commit:"a65d7bc",git_dirty:!1,pending_deploy:!1,crash_count:0}}}var Me=xr("nova-sector","NovaSector");Me.runtime.state="running";Me.runtime.started_at_ms=Date.now()-724e4;Me.runtime.last_pull_at_ms=Date.now()-26e4;Me.runtime.deployment={phase:"active",last_success_ms:Me.runtime.started_at_ms,active_sha256:"abc4a1bdef",previous_sha256:"9c616ff240",rollback_count:0};Me.test_merges.push({pr_number:516,title:"Engineering shuttle lighting",enabled:!0,commit_sha:"2dc8a91",last_status:"merged",last_message:"Fast-forward"});var ct=[Me],pt=new Map,Gt=new Set,St={round_id:"42",map_name:"MetaStation",duration_ms:382e4,size_bytes:34078720,markers_count:3,kind:"visual",status:"final",path:"data/replays/42.dmrec"},Sr={kind:"visual",status:"partial",round_id:"43",map_name:"Delta",size_bytes:131072,path:"data/replays/.pending/43.dmrec.partial"},Wt={...Sr,status:"recovered",path:"data/replays/.recovered/43.recovered.dmrec",name:"43.recovered.dmrec",duration_ms:25e3},Dt=!1,wr=new Map([[Me.id,[{id:"1",captured_unix_ms:Date.now()-45e3,tick:139800,spike_ms:99,budget_ms:50,trigger_reason:"lag_spike",client_count:26}]]]),Vt=1;function pn(e){let r=Math.floor((Date.now()-(e.runtime.started_at_ms??Date.now()))/1e3),t=e.runtime.state==="running";e.runtime.telemetry={raw_status:{next_round_standby:Gt.has(e.id)},online:t,ready:t,phase:t?"playing":"offline",players:t?26+Math.round(3*Math.sin(r/33)):0,tick:t?r*20:0,tick_lag_ms:t?+(12.5+2*Math.sin(r/8)).toFixed(2):0,uptime_secs:t?r:0,boot:1,world_name:e.name,sampled_at_ms:Date.now(),save_warnings:0,runtime_errors:0,round:t?{first_view_ms:870,fast_init:{ticks:42,overruns:1,max_ms:56,input_wait_ms:0},first:{ticks:1200,overruns:6,max_ms:62,input_wait_ms:26},second:{ticks:1200,overruns:0,max_ms:20,input_wait_ms:7},steady:{ticks:122500,overruns:0,max_ms:13.4,input_wait_ms:6.5}}:void 0}}var _r=new Map,un=[`{
  "defines": ["CBT"],
  "hot_reload": true
}
`,`SERVERNAME NovaSector
ALLOW_WEBCLIENT
`,`VOTE_DELAY 60
`,`preview_admin = Host
`,`Welcome aboard NovaSector.
`];function mn(e,r){return r?Object.entries(JSON.parse(e)).map(([t,a],o)=>({line:o+1,key:t,value:typeof a=="string"?a:JSON.stringify(a),kind:typeof a,comment:""})):e.trimEnd().split(`
`).map((t,a)=>{let[o,...n]=t.split(/\s+/);return{line:a+1,key:o,value:n.join(" "),kind:o?o.startsWith("#")?"comment":"string":"blank",comment:t.slice(1)}})}var kr={enabled:!0,watch:!0,watch_client:!0,interval_ms:500,configured_interval_ms:500,watched_files:148,rsc_rev:12,skin_rev:3,client_rev:7,reload_count:6,failed_reload_count:0,last_reload_ms:18,last_changed_files:["code/modules/shuttle/engine.dm"],recompiled_procs:["/obj/machinery/shuttle/engine/process"],total_procs_reloaded:14,total_assets_reloaded:3,errors:[]},ut=new Map,fn={ticks:{count:120,mean_ms:12.8},phases_ms:{vm:71,gc:8,view:16,input:4,hot_reload:1},top_procs:[{name:"/datum/controller/master/Loop",calls:120,self_ms:520,total_ms:780,share_pct:54},{name:"/datum/controller/subsystem/atmos/fire",calls:60,self_ms:310,total_ms:385,share_pct:32}],top_natives:[{name:"view",calls:2160,total_ms:48,share_pct:62},{name:"get_dist",calls:5490,total_ms:16,share_pct:21}]},Cr=(e,{method:r="GET",query:t={},body:a={}})=>{let o=a;if(e.startsWith("atelier/"))return vr(e.slice(8),t,o);if(e==="instances"){if(r==="POST"){let d=Object.assign(xr("preview-"+ ++Vt,String(o.name)),o);return ct.push(d),d}return ct.forEach(pn),structuredClone(ct)}if(e.startsWith("dev/")){if(e==="dev/replays")return[St,Dt?Wt:Sr,{kind:"deterministic",status:"final",path:"audit.dmreplay",size_bytes:2048}];if(e==="dev/replays/verify")return{passed:!0,elapsed_ms:47,exit_code:0,stderr:"[demo] 40 checkpoints"};let d=String(t.instance??o.instance_id??Me.id);ut.has(d)||ut.set(d,{hot:structuredClone(kr),active:!1});let m=ut.get(d);if(e.endsWith("toolchain"))return Object.fromEntries(["dmrun-lsp","dmrun-dap","dmrun-pack","./dm"].map(f=>[f,{available:!0}]));if(e.endsWith("hot-reload"))return r==="POST"&&(m.hot.reload_count++,m.hot.total_procs_reloaded++,m.hot.rsc_rev++),m.hot;if(e.endsWith("/start")&&(m.active=!0),e.endsWith("/stop")&&(m.active=!1),t.format==="chrome")return{traceEvents:[{ph:"X",name:"world.tick",pid:1,tid:1,ts:0,dur:12800}]};if(e.includes("/profile/"))return{...fn,active:m.active}}let[,n,...p]=e.split("/"),i=p.join("/"),l=ct.find(d=>d.id===decodeURIComponent(n));if(!l)throw Error(Fe("missing"));if(p[0]==="incidents"){let d=wr.get(n)??[];if(!p[1])return d.slice();if(p[1]==="capture"&&r==="POST")return d.unshift({id:String(++Vt),captured_unix_ms:Date.now(),tick:l.runtime.telemetry?.tick??0,spike_ms:99,budget_ms:50,trigger_reason:"manual",client_count:26}),wr.set(n,d),{ok:!0};let m=d.find(f=>f.id===p[1]);if(!m)throw Error(Fe("missing"));return{manifest:m,ticks:[{tick:m.tick-1,vm_ms:22,gc_ms:1,view_ms:9,input_ms:0},{tick:m.tick,vm_ms:71,gc_ms:8,view_ms:16,input_ms:4}],heap_summary:{total_objs:24910,live_lists:1506,gc_pending:47,gc_collecting:9,top_types:[["/turf/open/floor",10481],["/obj/item",3245]]},stacks_folded:`tick;vm;/mob/Life 52000
tick;vm;/datum/controller/subsystem/atmos/fire 19000`}}if(i==="replay/recover"&&r==="POST"){let d=!Dt&&l===Me;return d&&(Dt=!0),{recovered:d?[{name:Wt.name,incomplete:!0,discarded_tail_bytes:38}]:[],skipped:0,errors:[]}}if(i==="replays")return[St];if(/^replay\/(archives|config|delete)$/.test(i)){let d=l._rc??={enabled:!0,record_hz:5,keyframe_secs:15,max_disk_mib:4096,max_rounds:50,publish_after_round_end:!0,include_chat:!0,include_statpanel:!0};i==="replay/config"&&r==="POST"&&Object.assign(d,o);let m={archive_count:1,archive_bytes:St.size_bytes,pending_count:0,pending_bytes:0,total_bytes:St.size_bytes,max_disk_mib:d.max_disk_mib,max_rounds:d.max_rounds,disk_available_bytes:336e9};return i==="replay/archives"?{items:[{...St,published:d.publish_after_round_end}],storage:m,config:d}:i==="replay/delete"?{deleted:!0,id:o.id,storage:m}:{recording:pt.has(n),ticks:0,bytes:0,config:d,storage:m}}if(i.startsWith("hot-reload/")){let d=ut.get(n)??(ut.set(n,{hot:structuredClone(kr),active:!1}),ut.get(n));return i==="hot-reload/config"&&r==="POST"?Object.assign(d.hot,o):i==="hot-reload/trigger"?d.hot.reload_count++:i==="hot-reload/reload-client"&&d.hot.client_rev++,{...d.hot,enabled:l.hot_reload}}if(i==="prewarm-next-round"&&Gt.add(n),i==="replay/start"&&pt.set(n,Date.now()),i==="replay/stop"&&pt.delete(n),i==="replay/status"){let d=Math.floor((Date.now()-(pt.get(n)??Date.now()))/50);return{recording:pt.has(n),ticks:d,bytes:d*128,recovered:Dt&&l===Me?[Wt]:[]}}if(!i)return r==="DELETE"?ct.splice(ct.indexOf(l),1):r==="PUT"&&Object.assign(l,o),l;if(["start","restart","stop"].includes(i)){Gt.delete(n),pt.delete(n);let d=l.runtime.deployment;i==="start"&&d?.phase==="prepared_offline"&&(l.runtime.previous_commit=l.runtime.git_commit,l.runtime.git_commit=d.candidate_commit,l.runtime.deployment={...d,phase:"active",candidate_commit:void 0,last_success_ms:Date.now()}),l.runtime.state=i==="stop"?"stopped":"running",l.runtime.started_at_ms=Date.now(),l.runtime.pending_deploy=!1}else if(i==="deploy"&&l.runtime.state==="stopped"&&o.mode==="manual")l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:"prepared_offline",blocked:void 0,candidate_commit:"f41d313"};else if(i==="deploy-round-end"||i==="cancel-deploy"){let d=i==="deploy-round-end";l.runtime.pending_deploy=d,l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:d?"waiting":"cancelled",blocked:d?"players":void 0,candidate_commit:d?"f41d313":void 0}}else if(i==="git/sync"||i==="git/rollback"){let d=l.runtime,m=d.git_commit;return d.git_commit=i.endsWith("sync")?(++Vt*745693).toString(16).padStart(7,"0"):d.previous_commit,d.previous_commit=m,d.last_pull_at_ms=Date.now(),l.test_merges.filter(f=>f.enabled).forEach(f=>{f.last_status="merged",f.commit_sha=d.git_commit}),{commit:d.git_commit,previous_commit:m,branch:l.branch,changed_files:["code/world.dm"],message:Fe("done"),has_conflicts:!1}}else if(i.startsWith("test-merges")){let d=Number(p[1]??o.pr_number),m=l.test_merges.find(f=>f.pr_number===d);if(r==="DELETE"&&m)l.test_merges.splice(l.test_merges.indexOf(m),1);else if(r==="PATCH"&&m)Object.assign(m,o);else{if(m)throw Error(Fe("duplicate"));l.test_merges.push({pr_number:d,title:String(o.title??""),enabled:!0,last_status:"pending",last_message:""})}}else{if(i==="configs")return Ht.map(d=>({path:d,exists:!0}));if(i==="configs/file"){let d=String(t.path??o.path),m=n+"/"+d,f=d.endsWith(".json"),u=String(o.raw??_r.get(m)??un[Ht.indexOf(d)]??""),v={path:d,raw:u,entries:mn(u,f),format:f?"json":"ss13_txt",size_bytes:new TextEncoder().encode(u).length,modified_ms:Date.now()};return r==="PUT"?(_r.set(m,u),{...v,backup_path:"backups/"+m+".bak"}):v}else if(i==="logs")return[{ts:Date.now(),stream:"stdout",line:"[world] NovaSector station initialized"},{ts:Date.now(),stream:"runtime.log",line:"[INFO] Round controller ready"}]}return l};var hn={title:["权限、多令牌与审计日志","Access Tokens & Audit Log"],identity:["当前登录身份","Current Session Identity"],roleOwner:["服主 (Owner)","Owner"],roleOperator:["运维 / 副服主 (Operator)","Operator"],roleModerator:["管理 / 巡查 (Moderator)","Moderator"],roleDeveloper:["开发 / 美工 (Developer)","Developer"],roleViewer:["只读观察 (Viewer)","Viewer"],descOwner:["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。","Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],descOperator:["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。","Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],descModerator:["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。","Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],descDeveloper:["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。","Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],descViewer:["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。","Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],issueTitle:["签发新访问令牌","Issue New Access Token"],label:["令牌名称 / 成员备注","Token label / member"],labelPh:["例如：副服主-小明 / 巡查组-回放","e.g. Co-Host Alice / Mod Team"],role:["角色权限","Role"],expiry:["有效期（小时，0 = 永不过期）","Expiration (hours, 0 = never)"],expNever:["永不过期","Never expires"],exp24h:["24 小时","24 hours"],exp7d:["7 天","7 days"],exp30d:["30 天","30 days"],exp90d:["90 天","90 days"],scope:["实例访问范围（不勾选 = 全部实例）","Instance scope (unchecked = all instances)"],allInstances:["全部实例","All instances"],issueBtn:["生成令牌","Generate Token"],secretTitle:["新令牌已生成（仅展示这一次，请立即复制保存）","Token Created (Shown Once — Copy Now)"],tokenSecret:["访问令牌 (Token)","Access Token"],directLogin:["网页一键直登链接","One-Click Web Login URL"],clientHint:["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。","Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],dismiss:["我已保存","Done"],tokensTitle:["已签发令牌列表","Issued Access Tokens"],emptyTokens:["尚未签发子令牌。当前仅使用主服主令牌（root）。","No scoped tokens issued yet. Only the master root token is active."],statusActive:["有效","Active"],statusRevoked:["已吊销","Revoked"],statusExpired:["已过期","Expired"],rotate:["轮换密钥","Rotate"],revoke:["吊销","Revoke"],restore:["恢复启用","Re-enable"],remove:["删除","Delete"],confirmRevoke:["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。","Revoke token '{label}' immediately? Existing sessions using it will be blocked."],confirmRotate:["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。","Rotate secret for '{label}'? The previous token will stop working immediately."],confirmDelete:["确定永久删除令牌记录「{label}」吗？","Permanently delete token record '{label}'?"],usageInfo:["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}","{n} uses · last IP: {ip} · last used: {at}"],neverUsed:["尚未使用","Never used"],expiresAt:["到期: {at}","Expires: {at}"],auditTitle:["操作审计日志","Audit Log"],auditEmpty:["暂无符合条件的审计记录。","No matching audit entries."],filterRole:["按角色筛选","Role"],filterInst:["按实例筛选","Instance"],filterQuery:["搜索操作 / 人员 / 路径","Search action / actor / path"],allRoles:["全部角色","All roles"],noAccess:["当前角色无权查看令牌或审计日志。","Your role does not have access to tokens or audit logs."],demoNote:["演示模式下权限管理为本地模拟预览。","Access control is read-only in demo mode."],copied:["已复制到剪贴板","Copied to clipboard"]};function j(e,r){let t=hn[e];if(!t)return c(e,r);let o=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?t[0]:t[1];return r?o.replace(/\{(\w+)\}/g,(n,p)=>String(r[p]??n)):o}var Rr=["owner","operator","moderator","developer","viewer"];function mt(e){switch(e){case"owner":return j("roleOwner");case"operator":return j("roleOperator");case"moderator":return j("roleModerator");case"developer":return j("roleDeveloper");case"viewer":return j("roleViewer");default:return e||"—"}}function Ft(e){let r="desc"+e.slice(0,1).toUpperCase()+e.slice(1);return j(r)}function Et(e){return e==="owner"||e==="operator"?"ok":e==="moderator"||e==="developer"?"amber":""}function $t(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Tr(e){let r=e.can("manage_access"),t=e.can("view_audit"),a=X();e.root.append(a);let o=e.info.principal;if(o){let u=o.allowed_instances?.length?o.allowed_instances.join(", "):j("allInstances");a.append(Y("",R(s("h2","",j("identity")),$(mt(o.role),Et(o.role)),L(o.label+" ("+o.token_id+")")),S(Ft(o.role)),R(S(j("scope").split("（")[0]+":"),L(u))))}if(!r&&!t){a.append(Y("",S(j("noAccess"))));return}if(x.demo){a.append(Y("",S(j("demoNote"))));return}let n=s("div","access-reveal-wrap");n.hidden=!0,a.append(n);function p(u,v){let A=`${location.origin+location.pathname}?token=${encodeURIComponent(u)}`,M=se(u);M.readOnly=!0;let w=se(A);w.readOnly=!0,n.hidden=!1,n.replaceChildren(s("section","panel access-secret-card",R(s("strong","",j("secretTitle")),$(mt(v.role),Et(v.role)),L(v.label)),Q(j("tokenSecret"),R(M,F(c("copy"),()=>{Xe(u),K(j("copied"))},"primary"))),Q(j("directLogin"),R(w,F(c("copy"),()=>{Xe(A),K(j("copied"))}))),S(j("clientHint")),R(F(j("dismiss"),()=>{n.hidden=!0,n.replaceChildren()})))),n.scrollIntoView({behavior:"smooth",block:"nearest"})}if(r){let u=se();u.placeholder=j("labelPh"),u.maxLength=80;let v=he(Rr.map(T=>[T,mt(T)]),"operator"),b=S(Ft(v.value));v.onchange=()=>{b.textContent=Ft(v.value)};let A=ue(720,0);A.step="1";let M=new Set,w=R();for(let T of e.instances){let D=se("","checkbox");D.onchange=()=>{D.checked?M.add(T.id):M.delete(T.id)},w.append(s("label","check",D,`${T.name} (${T.id})`))}e.instances.length||w.append(S(j("allInstances")));let E=X(),_=F(j("issueBtn"),async()=>{let T=u.value.trim();if(!T){u.focus();return}let D=Math.max(0,Math.round(Number(A.value)||0)),h=await x.request("access/tokens",{method:"POST",body:{label:T,role:v.value,allowed_instances:[...M],expires_in_hours:D>0?D:null},signal:e.signal});u.value="",p(h.token,h.record),K(c("done")),await C(),t&&await f()},"primary");a.append(s("div","access-grid",Y("",s("h3","",j("issueTitle")),Se(s("label","field",s("span","",j("label")),u),s("label","field",s("span","",j("role")),v),s("label","field",s("span","",j("expiry")),A)),b,s("div","field",s("span","",j("scope")),w),R(_)),Y("",s("div","row panel-head",s("h3","",j("tokensTitle")),q("refresh",C,"text-btn")),E)));async function C(){let T=await x.request("access/tokens",{signal:e.signal});if(e.signal.aborted)return;let D=T.tokens??[];if(!D.length){E.replaceChildren(S(j("emptyTokens")));return}E.replaceChildren(...D.map(h=>{let V=h.status==="active"?"statusActive":h.status==="revoked"?"statusRevoked":"statusExpired",P=h.status==="active"?"ok":h.status==="revoked"?"bad":"amber",ae=h.allowed_instances.length?h.allowed_instances.join(", "):j("allInstances"),ee=h.use_count>0?j("usageInfo",{n:h.use_count,ip:h.last_used_ip||"—",at:$t(h.last_used_at_ms)}):j("neverUsed"),O=h.expires_at_ms?j("expiresAt",{at:$t(h.expires_at_ms)}):j("expNever"),B=F(j("rotate"),async()=>{if(!await Ce(j("confirmRotate",{label:h.label}),{signal:e.signal}))return;let ce=await x.request("access/tokens/"+encodeURIComponent(h.id)+"/rotate",{method:"POST",signal:e.signal});p(ce.token,ce.record),K(c("done")),await C(),t&&await f()}),z=h.revoked?F(j("restore"),async()=>{await x.request("access/tokens/"+encodeURIComponent(h.id),{method:"PATCH",body:{revoked:!1},signal:e.signal}),K(c("done")),await C(),t&&await f()}):F(j("revoke"),async()=>{await Ce(j("confirmRevoke",{label:h.label}),{danger:!0,signal:e.signal})&&(await x.request("access/tokens/"+encodeURIComponent(h.id)+"/revoke",{method:"POST",signal:e.signal}),K(c("done")),await C(),t&&await f())},"danger"),te=F(j("remove"),async()=>{await Ce(j("confirmDelete",{label:h.label}),{danger:!0,signal:e.signal})&&(await x.request("access/tokens/"+encodeURIComponent(h.id),{method:"DELETE",signal:e.signal}),K(c("done")),await C(),t&&await f())},"text-btn");return s("div","record access-token-row",R(s("strong","",h.label),$(mt(h.role),Et(h.role)),$(j(V),P),L(h.token_prefix),L(ae)),S(`${ee} · ${O}`),R(B,z,te))}))}Z(C)}let i=s("div","stack audit-scroll"),l=he([["",j("allRoles")],...Rr.map(u=>[u,mt(u)])],""),d=he([["",j("allInstances")],...e.instances.map(u=>[u.id,u.name])],""),m=se("","search");m.placeholder=j("filterQuery");async function f(){if(!t)return;let u=await x.request("access/audit",{query:{limit:150,role:l.value||void 0,instance:d.value||void 0,action:m.value.trim()||void 0},signal:e.signal});if(e.signal.aborted)return;let v=u.entries??[];if(!v.length){i.replaceChildren(S(j("auditEmpty")));return}i.replaceChildren(...v.map(b=>{let A=b.status>=500?"bad":b.status===403?"amber":b.status>=400?"bad":"ok";return s("div","audit-row",R(L($t(b.ts_ms)),$(String(b.status),A),$(mt(b.role),Et(b.role)),s("strong","",b.actor_label),L(b.ip),L(`${b.method} ${b.action}`),b.instance_id&&$(b.instance_id)),S(b.path+(b.detail?` — ${b.detail}`:"")))}))}t&&(l.onchange=()=>Z(f),d.onchange=()=>Z(f),m.onkeydown=u=>{u.key==="Enter"&&Z(f)},a.append(Y("",s("div","row panel-head",s("h3","",j("auditTitle")),q("refresh",f,"text-btn")),s("div","form-grid-3",s("label","field",s("span","",j("filterRole")),l),s("label","field",s("span","",j("filterInst")),d),s("label","field",s("span","",j("filterQuery")),m)),i)),Z(f))}function ft(e){let r=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(r)&&!/^[a-z]:/i.test(r))return r;let t=r.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(t.startsWith("//")?"/":"")+t.replace(/\/{2,}/g,"/")}var gn=[2],bn=[2,1,4,8],yn=[2,1,4,8,6,10,5,9];function Ot(e){return e===8?yn:e===4?bn:gn}function Mr(e,r,t,a){return e+a*r+t}function Kt(e,r,t,a){return{x:e%r*t,y:Math.floor(e/r)*a,width:t,height:a}}function Pr(e,r,t){let a=Array.from({length:e},(o,n)=>n);return t&&a.push(...a.slice(1,-1).reverse()),a.map(o=>({frame:o,ms:(r[o]>0?r[o]:1)*100}))}function Jt(e,r,t,a,o,n){if(a<0||a>=r||o<0||o>=t)return 0;let p=o*r+a,i=e.slice(p*4,p*4+4);if(i.every((f,u)=>f===n[u]))return 0;let l=[p];e.set(n,p*4);let d=0;function m(f){i.every((u,v)=>u===e[f*4+v])&&(e.set(n,f*4),l.push(f))}for(;l.length;){let f=l.pop();d++,f%r&&m(f-1),f%r<r-1&&m(f+1),f>=r&&m(f-r),f<r*(t-1)&&m(f+r)}return d}function Ar(e,r,t,a){let o=[],n=Math.abs(t-e),p=-Math.abs(a-r),i=Math.sign(t-e),l=Math.sign(a-r),d=n+p;for(;;){if(o.push([e,r]),e===t&&r===a)return o;let m=d*2;m>=p&&(d+=p,e+=i),m<=n&&(d+=n,r+=l)}}var Lt=class{past=[];future=[];get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(r){this.past.push(r),this.past.length>30&&this.past.shift(),this.future=[]}undo(r){if(this.past.length)return this.future.push(r),this.past.pop()}redo(r){if(this.future.length)return this.past.push(r),this.future.pop()}};function Dr(e,r,t,a){let o=(n,p)=>Math.max(0,Math.min(p-1,Math.floor(n*p)));return{x:1+o(e,t),y:a-o(r,a)}}function Er(e,r,t,a){return{left:100*(e-.5)/t,top:100*(a-r+.5)/a}}function Yt(e,r,t){let{x:a,y:o,width:n,height:p}=Kt(t,e.cols,e.width,e.height),i=new Uint8ClampedArray(n*p*4);for(let l=0;l<p;l++){let d=((o+l)*r.width+a)*4;i.set(r.data.subarray(d,d+n*4),l*n*4)}return{data:i,width:n,height:p}}function It(e,r,t,a){let{x:o,y:n,width:p,height:i}=Kt(t,e.cols,e.width,e.height);for(let l=0;l<i;l++)r.data.set(a.data.subarray(l*p*4,(l+1)*p*4),((n+l)*r.width+o)*4)}function Lr(e,r,t,a){let o=0,n=t.map(m=>{let f=o;return o+=m.dirs*m.frames,{...m,first_slot:f}}),p=Math.min(Math.max(1,e.cols),o),i=Math.ceil(o/p),l={...e,states:n,cols:p,rows:i,sheet_width:p*e.width,sheet_height:i*e.height},d={width:l.sheet_width,height:l.sheet_height,data:new Uint8ClampedArray(l.sheet_width*l.sheet_height*4)};return l.states.forEach((m,f)=>{let u=e.states[f];if(u)for(let v=0;v<m.frames;v++)for(let b=0;b<Math.min(u.dirs,m.dirs);b++){let A=v+ +(a?.state===f&&v>=a.frame);A<u.frames&&It(l,d,m.first_slot+v*m.dirs+b,Yt(e,r,u.first_slot+A*u.dirs+b))}}),{sheet:l,pixels:d}}function ht(e,r){let t=s("canvas");return t.width=e,t.height=r,t.getContext("2d").imageSmoothingEnabled=!1,t}function Ke(e,r){let t=e.getContext("2d"),a=t.createImageData(r.width,r.height);a.data.set(r.data),t.putImageData(a,0,0)}function vn(e){let r=t=>parseInt(e.slice(t,t+2),16);return[r(1),r(3),r(5),255]}function Or(e,r,t=3){return"#"+Array.from(e.subarray(r,r+t),a=>a.toString(16).padStart(2,"0")).join("")}var Ir=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],Qt=new Map;function Nr(e,r){let t=se("icons/new.dmi"),a=se("idle"),o=ue(32,1,512),n=ue(32,1,512),p=he(["1","4","8"]),i=ue(1,1,128);t.required=o.required=n.required=i.required=!0,t.pattern=".+\\.[dD][mM][iI]";let l=lt("newDmi",kt("create",[Q("path",t),Q("stateName",a),Se(Q("width",o),Q("height",n),Q("dirs",p),Q("frames",i))],async()=>{if(o.valueAsNumber*n.valueAsNumber*Number(p.value)*i.valueAsNumber>16777216)throw Error(c("invalid"));let d=ft(t.value);if((await x.request("atelier/dmi/tree",{query:{q:d,limit:500},wrap:"files",signal:r})).some(f=>ft(f.path).toLowerCase()===d.toLowerCase()))throw Error(c("duplicate"));await x.request("atelier/dmi/create",{method:"POST",signal:r,body:{path:d,width:o.valueAsNumber,height:n.valueAsNumber,initial_state:a.value,dirs:Number(p.value),frames:i.valueAsNumber}}),l.close(),await e(d)}))}async function wn(e,r){let t=await x.request("atelier/dmi/meta",{query:{path:e},signal:r,wrap:"meta"}),a=new Image;a.src=x.demo?br(e):ar(e,x.token),await a.decode(),r.throwIfAborted();let o=ht(a.naturalWidth,a.naturalHeight),n=o.getContext("2d");return n.drawImage(a,0,0),{sheet:t,pixels:n.getImageData(0,0,o.width,o.height),history:new Lt,state:0,frame:0,dir:0,dirty:!1}}async function jr(e,r,t,a){let o=(x.demo?"demo:":"live:")+t,n=Qt.get(o)??await wn(t,a);a.throwIfAborted();let{width:p,height:i}=n.sheet,l=()=>n.sheet.states[n.state],d=(g=n.frame)=>Mr(l().first_slot,l().dirs,n.dir,g),m=(g=n.frame)=>Yt(n.sheet,n.pixels,d(g)),f=()=>{n.dirty=!0,Qt.set(o,n),u.textContent=t+" *"},u=L(t),v=R(),b=R(),A=X(),M=s("div","frames"),w=ht(p,i),E=s("div","pixel-layers"),_=s("div","pixel-board"),C=ht(p,i),T=ht(p,i),D=s("div","pixel-grid"),h=L("—"),V=X(),P=X(),ae=new Map,ee=se(Ir[0],"color"),O=ue(8,1,24);O.type="range",O.setAttribute("aria-label",c("zoom"));let B=L("8×"),z=()=>l(),te="pencil",ce=!1,J=!1,me=!0,H=!0,le=0,_e=0,ye=0,ge;w.tabIndex=0,w.setAttribute("aria-label",c("editor")),C.setAttribute("aria-label",c("animation"));function yt(g=!1){return{state:n.state,dir:n.dir,frame:n.frame,cell:g?{...n.pixels,width:n.pixels.width,height:n.pixels.height,data:n.pixels.data.slice()}:m(),sheet:g?structuredClone(n.sheet):void 0}}function Be(g=!1){n.history.push(yt(g)),f()}function nt(g){let k=g?n.history.redoTarget:n.history.undoTarget;if(!k)return;k.sheet||(n.state=k.state,n.frame=k.frame,n.dir=k.dir);let U=yt(!!k.sheet),de=g?n.history.redo(U):n.history.undo(U);n.state=de.state,n.frame=de.frame,n.dir=de.dir,de.sheet?(n.sheet=de.sheet,n.pixels=de.cell):It(n.sheet,n.pixels,d(),de.cell),f(),ke()}function De(g){te=g;for(let[k,U]of ae)U.classList.toggle("selected",k===te),U.setAttribute("aria-pressed",String(k===te))}for(let g of["pencil","eraser","fill","dropper"]){let k=q(g,()=>De(g));b.append(k),ae.set(g,k)}let ze=Te("mirror",!1,g=>{ce=g});De(te),b.append(ze,q("undo",()=>nt(!1)),q("redo",()=>nt(!0)));function Je(){let g=Number(O.value);E.style.width=p*g+"px",E.style.height=i*g+"px",D.style.backgroundSize=g+"px "+g+"px",D.hidden=!me||g<3,B.textContent=g+"×"}O.oninput=Je;let qe=255;ee.oninput=()=>{qe=255},E.append(T,w,D),_.append(E);function Ee(g=!1){if(Ke(w,m()),T.hidden=!J||z().frames<2,T.hidden||Ke(T,m((n.frame+z().frames-1)%z().frames)),g){let k=M.children[n.frame]?.querySelector("canvas");k&&Ke(k,m())}else for(let[k,U]of Array.from(M.querySelectorAll("canvas")).entries())Ke(U,m(k));H||Ke(C,m())}function He(){if(clearTimeout(_e),a.aborted)return;if(!H){Ke(C,m());return}let g=Pr(z().frames,z().delays,z().rewind),k=g[le%g.length];Ke(C,m(k.frame)),_e=window.setTimeout(()=>{if(le=(le+1)%g.length,!le&&++ye>=z().loop_count&&z().loop_count>0){H=!1,Ye.textContent=c("play");return}He()},k.ms)}let Ye=q("stopPlay",()=>{H=!H,ye=0,Ye.textContent=c(H?"stopPlay":"play"),He()});a.addEventListener("abort",()=>clearTimeout(_e),{once:!0});function Ue(g,k){Be(!0),Object.assign(n,Lr(n.sheet,n.pixels,g,k)),n.dir=Math.min(n.dir,z().dirs-1),n.frame=Math.min(n.frame,z().frames-1),ke()}function Le(){let g=se(),k=he(["1","4","8"]),U=lt("newState",kt("add",[Q("stateName",g),Q("dirs",k)],()=>{if(n.sheet.states.some(de=>de.name===g.value))throw Error(c("duplicate"));Ue([...n.sheet.states,At(g.value,Number(k.value))]),n.state=n.sheet.states.length-1,n.dir=n.frame=0,ke(),U.close()}))}function ke(){v.replaceChildren(...n.sheet.states.map((oe,pe)=>{let fe=(oe.name||c("blankState"))+" · "+oe.dirs+"×"+oe.frames,xe=F(fe,()=>{n.state=pe,n.frame=n.dir=0,ke()},pe===n.state?"selected":"");return xe.title=fe,xe}),q("newState",Le));let g=he(["1","4","8"],String(z().dirs)),k=ue(z().delays[n.frame]??1,.01);k.step="any",g.onchange=()=>{let oe=structuredClone(n.sheet.states);oe[n.state].dirs=Number(g.value),Ue(oe)},k.onchange=()=>{!k.value||!k.reportValidity()||(Be(!0),z().delays[n.frame]=k.valueAsNumber,He())};let U={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};A.replaceChildren(Q("dirs",g),R(...Ot(z().dirs).map((oe,pe)=>F(U[oe]+" "+oe,()=>{n.dir=pe,ke()},pe===n.dir?"selected":"")))),M.replaceChildren(...Array.from({length:z().frames},(oe,pe)=>{let fe=F("",()=>{n.frame=pe,ke()},pe===n.frame?"selected":""),xe=ht(p,i);return fe.title=c("frame",{n:pe+1}),fe.setAttribute("aria-label",fe.title),fe.append(xe,L(pe+1)),fe}));let de=q("delFrame",()=>{let oe=structuredClone(n.sheet.states),pe=oe[n.state];pe.frames--,pe.delays.splice(n.frame,1),Ue(oe,{state:n.state,frame:n.frame})});de.disabled=z().frames===1,P.replaceChildren(Q("delay",k),Te("rewind",z().rewind,oe=>{Be(!0),z().rewind=oe,le=0,He()}),R(q("addFrame",()=>{let oe=structuredClone(n.sheet.states);oe[n.state].frames++,oe[n.state].delays.push(1),Ue(oe)}),de)),le=n.frame,ye=0,Ee(),He(),Je()}function Rt(g){let k=w.getBoundingClientRect();return{x:Math.min(p-1,Math.max(0,Math.floor((g.clientX-k.left)*p/k.width))),y:Math.min(i-1,Math.max(0,Math.floor((g.clientY-k.top)*i/k.height)))}}function We(g,k,U){h.textContent="("+k+", "+U+")  "+Or(g.data,(U*p+k)*4,4).toUpperCase()}function Qe(g,k){if(!ge)return;let{cell:U}=ge,[de,oe,pe]=vn(ee.value),fe=te==="eraser"?[0,0,0,0]:[de,oe,pe,qe];if(te==="fill")Jt(U.data,p,i,g,k,fe),ce&&Jt(U.data,p,i,p-1-g,k,fe);else for(let[xe,Oe]of Ar(ge.x,ge.y,g,k))U.data.set(fe,(Oe*p+xe)*4),ce&&U.data.set(fe,(Oe*p+p-1-xe)*4);ge.x=g,ge.y=k,It(n.sheet,n.pixels,d(),U),Ee(!0),We(U,g,k)}w.onpointerdown=g=>{if(g.button!==0||ge)return;let{x:k,y:U}=Rt(g),de=m();if(w.focus(),We(de,k,U),te==="dropper"){ee.value=Or(de.data,(U*p+k)*4),qe=de.data[(U*p+k)*4+3];return}Be(),w.setPointerCapture(g.pointerId),ge={id:g.pointerId,x:k,y:U,cell:de},Qe(k,U)},w.onpointermove=g=>{let{x:k,y:U}=Rt(g);ge?.id===g.pointerId&&te!=="fill"?Qe(k,U):We(ge?.cell??m(),k,U)},w.onlostpointercapture=()=>{ge=void 0},w.onpointerup=g=>{w.hasPointerCapture(g.pointerId)&&w.releasePointerCapture(g.pointerId)},window.addEventListener("keydown",g=>{if(document.querySelector("dialog[open]")||g.target instanceof Element&&g.target.closest("input,textarea,select,[contenteditable]"))return;let k=g.key.toLowerCase();if(g.ctrlKey||g.metaKey){(k==="z"||k==="y")&&(g.preventDefault(),nt(k==="y"||g.shiftKey));return}let U={b:"pencil",e:"eraser",g:"fill",i:"dropper"};U[k]&&De(U[k]),k==="m"&&ze.querySelector("input").click()},{signal:a}),V.append(C,Ye,M,P);let vt=e.instances.filter(g=>g.runtime.state==="running"),Ve=he(vt.map(g=>[g.id,g.name]));async function Ge(g){let k=ht(n.pixels.width,n.pixels.height);Ke(k,n.pixels);let U={path:t,width:p,height:i,states:n.sheet.states,png_base64:k.toDataURL("image/png").split(",")[1],...g&&{live_push_target:Ve.value}},de=n.history.undoTarget,oe=Ve.value,pe=Ve.selectedOptions[0]?.text,fe=await x.request("atelier/dmi/save",{method:"POST",body:U,signal:a,wrap:"result"});if(n.history.undoTarget===de&&(Qt.delete(o),n.dirty=!1,u.textContent=t),K(c("saved")+" · "+t),g)try{fe.live_push||await x.request("dev/hot-reload",{method:"POST",body:{instance_id:oe,paths:[t]},signal:a}),K(c("pushSent",{name:pe}))}catch(xe){throw Error(c("partialPush",{error:String(xe)}))}}let Ze=q("push",()=>Ge(!0));Ze.disabled=!vt.length;let at=R(...Ir.map(g=>{let k=F("",()=>{ee.value=g,qe=255},"swatch");return k.style.backgroundColor=g,k.title=c("color")+" "+g,k.setAttribute("aria-label",k.title),k})),ot=Y("states",v);e.root.querySelector(".rail")?.append(ot),a.addEventListener("abort",()=>ot.remove(),{once:!0}),r.append(u,s("div","pixel-layout",Y("editor",b,_,R(Q("zoom",O),B,Te("grid",!0,g=>{me=g,Je()}),Te("onion",!1,g=>{J=g,Ee()})),R(Q("color",ee),at),h),Y("animation",A,V)),R(q("saveDmi",()=>Ge(!1),"primary"),Q("selectInstance",Ve),Ze)),n.dirty&&(u.textContent+=" *"),ke()}var Br=(e,r)=>Math.max(1,Math.min(r,e));function zr(e,r,t,a,o,n){let p=Math.min(o,35),i=Math.min(n,23);return{path:e,z:a,width:p,height:i,x:Br(r-Math.floor(p/2),o-p+1),y:Br(t-Math.floor(i/2),n-i+1)}}async function qr(e,r,t,a){let o=await x.request("atelier/gags/config",{query:{path:t},wrap:"config",signal:a}),n=he(o.states.map(_=>[_,_||c("blankState")])),p=he(Ot(8).map(_=>String(_))),i=he(["4","8","12"].map(_=>[_,_+"×"]),"8"),l=se(o.inferred_icon_path??""),d=ue(0),m=s("img","pixel-image"),f=X(),u=S("");m.alt=c("preview");let v=s("div","gags-stage",m),b=32,A=0;function M(){m.style.width=b*Number(i.value)+"px"}let w=Array.from({length:o.color_slots},(_,C)=>se(["#d19345","#f5d6a0","#65e6d3","#7099ba"][C%4],"color"));async function E(){let _=++A,C=await x.request("atelier/gags/render",{method:"POST",signal:a,wrap:"result",body:{config_path:t,icon_state:n.value,dir:Number(p.value),frame:d.valueAsNumber||0,icon_path:l.value||void 0,colors:w.map(T=>T.value)}});_!==A||a.aborted||(b=C.width,m.src="data:image/png;base64,"+C.png_base64,M(),u.textContent=C.missing_icon??"",f.replaceChildren(...C.layers.map(T=>R($(c(T.found?"detected":"missing"),T.found?"ok":"bad"),L(T.layer_type),L(T.icon_state),L(T.blend_mode),L(T.applied_color)))))}for(let _ of[n,p,l,d,...w])_.onchange=()=>Z(E);i.onchange=M,r.append(L(t),s("div","inspector-grid",Y("palette",Q("path",l),Se(Q("states",n),Q("dirs",p),Q("frames",d),Q("zoom",i)),R(...w.map((_,C)=>Q(c("color")+" "+(o.color_ids[C]??C+1),_))),q("random",async()=>{for(let _ of w)_.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await E()})),Y("preview",v,u)),Y("layers",f)),await E()}async function Hr(e,r,t,a,o){let n=he(["1"]),p=he(["1","2","4","8"].map(O=>[O,O+"×"])),i=X(),l=L(""),d=X(S(c("tileHint"))),m=s("div","hit-list"),f=se("","search"),u=s("img","map-image"),v=s("div","map-pins"),b=s("div","map-sheet",u,v),A=s("div","map-viewport",b);u.draggable=!1,u.alt=c("dmm"),A.tabIndex=0;let M,w,E=[],_=0,C=0;function T(O,B,z,te){let ce=Er(O,B,M.width,M.height),J=F("",()=>h(O,B),"pin"+(te?" focus":""));return J.style.left=ce.left+"%",J.style.top=ce.top+"%",J.title=z,J.setAttribute("aria-label",z),J}function D(){if(!M)return;let O=Number(n.value);v.replaceChildren(...E.filter(B=>B.z===O).map(B=>T(B.x,B.y,B.path+" ("+[B.x,B.y,B.z].join(",")+")",!1))),w?.z===O&&v.append(T(w.x,w.y,c("tile")+" "+[w.x,w.y,O].join(","),!0))}async function h(O,B,z=Number(n.value)){let te=++C;if(z!==Number(n.value)&&(n.value=String(z),await V(z)),te!==C||a.aborted)return;w={x:O,y:B,z},D();let ce=await x.request("atelier/dmm/tile",{query:{path:t,x:O,y:B,z},signal:a,wrap:"tile"});te!==C||a.aborted||d.replaceChildren(L("("+[O,B,z].join(", ")+") · "+(ce.key??"—")),...ce.prefabs.map(J=>s("div","record",R($(c(J.kind)),L(J.path)),...(J.vars??[]).map(me=>L(me.key+" = "+me.value)))))}async function V(O){let B=++_,z=await x.request("atelier/dmm/summary",{query:{path:t,z:O},wrap:"summary",signal:a});B!==_||a.aborted||(M=z,n.replaceChildren(...M.z_levels.map(te=>new Option(String(te),String(te)))),n.value=String(M.z_level),u.src="data:image/png;base64,"+M.minimap_png_base64,l.textContent=M.width+" × "+M.height+" · Z "+M.z_level,i.replaceChildren(...M.legend.map(te=>{let ce=s("i","legend-color");return ce.style.backgroundColor=te.color,R(ce,L(te.label),$(String(te.count)))})),D())}n.onchange=()=>{C++,w=void 0,d.replaceChildren(S(c("tileHint"))),Z(()=>V(Number(n.value)))},p.onchange=()=>{b.style.width=Number(p.value)*100+"%"};let P;b.onpointerdown=O=>{O.button!==0||O.target.closest("button")||!M||(b.setPointerCapture(O.pointerId),P={x:O.clientX,y:O.clientY,left:A.scrollLeft,top:A.scrollTop,moved:!1})},b.onpointermove=O=>{if(!P)return;let B=O.clientX-P.x,z=O.clientY-P.y;Math.hypot(B,z)>4&&(P.moved=!0),P.moved&&(A.scrollLeft=P.left-B,A.scrollTop=P.top-z)},b.onpointerup=O=>{if(!P)return;let B=P.moved;if(P=void 0,!B){let z=b.getBoundingClientRect(),te=Dr((O.clientX-z.left)/z.width,(O.clientY-z.top)/z.height,M.width,M.height);Z(()=>h(te.x,te.y))}},b.onpointercancel=()=>{P=void 0},A.onkeydown=O=>{if(!M||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(O.key))return;O.preventDefault();let B=(w?.x??1)+ +(O.key==="ArrowRight")-+(O.key==="ArrowLeft"),z=(w?.y??1)+ +(O.key==="ArrowUp")-+(O.key==="ArrowDown");Z(()=>h(Math.max(1,Math.min(M.width,B)),Math.max(1,Math.min(M.height,z))))};let ae=S(""),ee=kt("search",[Q("mapSearch",f)],async()=>{if(!f.value.trim()){E=[],m.replaceChildren(),ae.textContent="",D();return}let O=await x.request("atelier/dmm/search",{query:{path:t,q:f.value,limit:200},signal:a,wrap:"result"});E=O.matches,ae.textContent=c("hits",{n:O.total_matches})+(O.truncated?" · "+E.length:""),D(),m.replaceChildren(...E.map(B=>F("("+[B.x,B.y,B.z].join(", ")+") "+B.path,async()=>{await h(B.x,B.y,B.z),v.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});r.append(L(t),Y("dmm",R(Q("level",n),Q("zoom",p),l,!x.demo&&q("editRegion",()=>{M&&o(zr(t,w?.x??Math.ceil(M.width/2),w?.y??Math.ceil(M.height/2),M.z_level,M.width,M.height))},"primary")),A),Se(Y("tile",d),Y("legend",i)),Y("mapSearch",ee,ae,m)),await V(1)}var Zt;async function Ur(e,r,t){Zt??=new Promise((o,n)=>{let p=document.createElement("script");p.services=st.services;let i="?v=01c3349a59";p.src=st.services.withBridgeToken(`./world.js${i}`),p.onload=p.onerror=()=>{p.remove(),p.mount?o(p.mount):(Zt=void 0,n(Error(c("error"))))},document.head.append(p)});let a=S(c("loading"));e.replaceChildren(a);try{let o=await Zt;r.aborted||o(e,r,t)}finally{a.remove()}}var Nt="world",Wr={};function Vr(e){e.initialTool&&(Nt=e.initialTool);let r=s("div",e.embedded?"embed-subtabs":""),t=s("div","atelier-layout"),a=e.embedded?null:s("h1","",c("atelier"));e.desk?e.root.append(t):e.root.append(s("div","atelier-top row",a,r),t);let o=xt(e.signal);window.addEventListener("dmrun-studio-lang-changed",()=>{a&&(a.textContent=c("atelier")),r.replaceChildren(qt(["world","dmm","dmi","gags"],Nt,n))},{signal:e.signal});function n(p,i){o.abort(),o=xt(e.signal),Nt=p;let l=o.signal;if(r.replaceChildren(qt(["world","dmm","dmi","gags"],p,n)),t.className=p==="world"?"world-root":"atelier-layout",p==="world"){Z(()=>Ur(t,l,i));return}let d=s("aside","rail stack"),m=s("div","atelier-editor stack"),f=X(),u=se("","search");t.replaceChildren(d,m),d.append(s("h3","",c("paths")),Q("search",u),f);let v=xt(o.signal),b=0,A="",M=0;function w(_){v.abort(),v=xt(o.signal),m.replaceChildren(),A=Wr[p]=_,e.desk?.opened(_);for(let C of f.querySelectorAll("button"))C.classList.toggle("current",C.dataset.path===_);Z(()=>p==="dmm"?Hr(e,m,_,v.signal,C=>e.desk?e.desk.openMap(C):n("world",C)):(p==="dmi"?jr:qr)(e,m,_,v.signal))}async function E(){let _=++b,C=p==="dmi"?"dmi/tree":p+"/list",T=await x.request("atelier/"+C,{query:{q:ft(u.value),limit:500},wrap:p==="gags"?"configs":"files",signal:l});if(!(_!==b||l.aborted)){for(let D of T)D.path=ft(D.path);if(f.replaceChildren(...T.map(D=>{let h=q(D.name,()=>w(D.path),"file-choice");return h.title=D.path,h.dataset.path=D.path,h.classList.toggle("current",D.path===A),h})),!T.length){f.append(S(c("noAssets")));return}A||w(e.desk?.path??T.find(D=>D.path===Wr[p])?.path??T[0].path)}}p==="dmi"&&d.append(q("newDmi",()=>Nr(async _=>{u.value="",await E(),w(_)},o.signal))),u.oninput=()=>{clearTimeout(M),b++,M=window.setTimeout(()=>Z(E),150)},o.signal.addEventListener("abort",()=>clearTimeout(M),{once:!0}),Z(E)}n(Nt)}function Gr(e){return e.status==="partial"?[".dmrec.partial","amber"]:e.status==="recovered"?[".recovered.dmrec","ok"]:[e.kind==="visual"?".dmrec":".dmreplay",""]}function Fr(e=""){let r=new Map;for(let t of e.split(`
`)){let a=t.trimEnd(),o=a.lastIndexOf(" ");if(o<1)continue;let n=a.slice(0,o).split(";"),p=n.at(-1).trim();if(!p||p==="(vm_overhead)"||n[0]==="tick"&&n.length<=2)continue;let i=Number(a.slice(o+1));i>0&&Number.isFinite(i)&&r.set(p,(r.get(p)??0)+i)}return[...r].sort((t,a)=>a[1]-t[1]).slice(0,8)}function $r(e){let r=e?.next_round_standby??e?.warm_standby??e?.warmStandby??e?.prewarm_next_round??e?.next_round??e?.warm_standby_state,t=typeof r=="object"&&r?r.state??r.status??r.ready:r;return typeof t=="number"?["idle","warming","snapshotReady","liveReady","waitingVote"][t]??"missing":t==="waiting_vote"?"waitingVote":t==="snapshot"?"snapshotReady":t==="ready"?"liveReady":t===!0?"ready":t===!1?"idle":t||"missing"}function be(e){if(e==null)return"—";if(e<1024)return e+" B";let r=e<1048576?1:e<1073741824?2:3;return(e/1024**r).toFixed(1)+[""," KiB"," MiB"," GiB"][r]}function jt(e){let r=Math.floor((e.duration_ms??0)/1e3),t=e.duration_ms==null?"":Math.floor(r/60)+":"+String(r%60).padStart(2,"0");return[e.map_name||e.header?.map_name||e.world_name||e.header?.world_name,t,be(e.size_bytes??e.byte_len)].filter(Boolean).join(" · ")}function Kr(e,r){let t=encodeURIComponent(r.id??r.round_id??r.filename??""),a=new URL(e);a.pathname.endsWith("/")||(a.pathname+="/");let o=a.href,n=a.origin;function p(i,l){if(i)try{let d=i.startsWith("/")&&!i.startsWith("//")&&a.pathname!=="/"&&!i.startsWith(a.pathname)?i.slice(1):i,m=new URL(d,o);if(m.origin===n&&!m.username&&!m.password&&/^https?:$/.test(m.protocol))return m.href}catch{}return new URL(l,o).href}return{download:p(r.download_url||(r.path?.startsWith("/api/replays/")?r.path:void 0),"api/replays/"+t+"/file"),watch:p(r.watch_url,"?replay="+t)}}function Xt(e){let r=0,t=s("div","phase-bar"),a=R();return Object.entries(e??{}).forEach(([o,n],p)=>{let i=typeof n=="number"?n:n.total_ms,l=s("i","phase-"+p),d=o+" "+i+" ms";r+=i,l.style.flex=String(i),l.title=d,t.append(l),a.append(s("span","phase-label phase-"+p,d))}),{total:r,bar:t,labels:a}}function tt(e){return e instanceof Pe&&e.status===404?c("unsupportedRound"):e instanceof Error?e.message:c("error")}var gt=e=>+e.toFixed(3);function _n(e){let{ticks:r,heap_summary:t}=e,a=X(),o=X();if(r?.length){let l=function(){let d=r[i.valueAsNumber],{bar:m,labels:f}=Xt({VM:gt(d.vm_ms),GC:gt(d.gc_ms),View:gt(d.view_ms),Input:gt(d.input_ms)}),u=c("roundTick",{n:d.tick});i.setAttribute("aria-valuetext",u),o.replaceChildren(R($(u),f),m)};var p=l;let i=se("","range");i.setAttribute("aria-label",c("tickHistory")),i.min="0",i.max=String(r.length-1),i.value=i.max,i.oninput=l,l(),a.append(o),r.length>1&&a.append(s("label","tick-history",S(c("tickHistory")),i))}else a.append(S(c("missing")));let n=Fr(e.stacks_folded);return X(a,s("h4","",c("hotProcedures")+" · stacks.folded"),n.length?s("div","hot-procs",...n.map(([i,l])=>R(L(i),S(l/1e3+" ms")))):S(c("emptyStacks")),s("h4","",c("heapSummary")),t?R($(c("objectsCount",{n:t.total_objs})),$(c("listsCount",{n:t.live_lists})),S(c("gcQueue",{pending:t.gc_pending,active:t.gc_collecting}))):S(c("missing")),t?.top_types?.length?R(...t.top_types.slice(0,5).map(([i,l])=>L(i+" × "+l))):null)}function Bt(e,r){let t=e+"/incidents",a=s("div","replay-list",S(c("loading"))),o=X();o.setAttribute("aria-live","polite");let n=0,p=0,i="",l="";function d(u){let v=new Date(u.captured_unix_ms).toLocaleString(),b=F("",async()=>{let M=++n;if(a.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),l===u.id){l="",o.replaceChildren();return}l=u.id,b.setAttribute("aria-expanded","true"),o.replaceChildren(S(c("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(u.id))throw Error(c("invalid"));let w=await x.request(t+"/"+u.id,{signal:r,wrap:"incident"});M===n&&o.replaceChildren(_n(w))}catch(w){!r.aborted&&M===n&&o.replaceChildren(S(w instanceof Pe&&w.status===404?c("incidentGone"):tt(w)))}},"incident");b.setAttribute("aria-expanded",String(l===u.id));let A=$(gt(u.spike_ms)+" / "+gt(u.budget_ms)+" ms",u.spike_ms>u.budget_ms?"amber":"");return A.title=c("spikeBudget"),b.append(L(v),L(c("roundTick",{n:u.tick})),A,s("span","",u.trigger_reason),S(c("clientsCount",{n:u.client_count}))),b}async function m(){let u=++p;try{let v=await x.request(t,{signal:r,wrap:"incidents"});if(u!==p)return;if(!Array.isArray(v))throw Error(c("missing"));f.hidden=!1;let b=v.map(A=>A.id).join(",")||"empty";if(i===b)return;l&&!v.some(A=>A.id===l)&&(++n,l="",o.replaceChildren()),v.sort((A,M)=>M.captured_unix_ms-A.captured_unix_ms),a.replaceChildren(...v.map(d)),v.length||a.append(S(c("none"))),i=b}catch(v){if(u!==p||r.aborted)return;i="",f.hidden=v instanceof Pe&&v.status===404,a.replaceChildren(S(tt(v)))}}let f=q("captureBlackbox",async()=>{try{await x.request(t+"/capture",{signal:r,method:"POST"}),K(c("roundQueued")),await new Promise(u=>setTimeout(u,500)),r.aborted||await m()}catch(u){r.aborted||K(u instanceof Pe&&u.status===503?c("captureUnavailable"):tt(u),!0)}},"primary");return Z(m),dt(r,15e3,async()=>{f.hidden||await m()}),Y("",s("div","row panel-head",s("h3","",c("blackbox")),R(f,q("refresh",m,"text-btn"))),a,o)}function Jr(e){let{total:r,bar:t,labels:a}=Xt(e.phases_ms),o=typeof e.ticks=="object"?e.ticks.count:e.ticks,n=X(L((o??0)+" ticks · "+r.toFixed(2)+" ms"),t,a);for(let[p,i]of[["top_procs",e.top_procs],["top_natives",e.top_natives]])if(i?.length){n.append(s("h4","mono",c(p)));for(let l of[...i].sort((d,m)=>m.share_pct-d.share_pct)){let d=s("i");d.style.width=Math.max(0,Math.min(100,l.share_pct))+"%",n.append(s("div","flame",d,R(L(l.name),S(c("calls",{n:l.calls})+" · "+(l.self_ms??l.total_ms)+" ms · "+l.share_pct+"%"))))}}return n}async function kn(e,r){let t=await x.request("dev/toolchain",{signal:r,wrap:"toolchain"});e.replaceChildren();for(let[a,o]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"]]){let n=t[o]??t[a],p=Array.isArray(n)?n.length>0:n?.available,i=$(`${a} · ${c(p?"detected":"missing")}`,p?"ok":"");i.title=Array.isArray(n)?n.join(`
`):n?.path??n?.version??"",e.append(i)}}function xn(e,r,t){let a=s("div","replay-list"),o=X();o.setAttribute("role","status");let n=q("recoverPartial",async()=>{o.replaceChildren(S(c("loading")));try{let f=await x.request(r+"/replay/recover",{method:"POST",signal:e}),{recovered:u,skipped:v,errors:b}=f;o.replaceChildren($(c("recoveryResult",{n:u.length,skip:v,errors:b.length}),b.length||v?"amber":"ok"),...u.map(A=>R(L(A.name),A.incomplete&&S(c("lostTail",{size:be(A.discarded_tail_bytes)})))),...b.map(A=>s("span","bad mono",A.name+" · "+A.error))),await d()}catch(f){e.aborted||o.replaceChildren(s("span","bad",tt(f)))}},"primary"),p=t?R(n,S(c("recoverTarget",{name:t}))):S(c("recoverOffline"));p.hidden=!0;function i(f){let u=f.kind==="visual",v=[u?jt(f):be(f.size_bytes)];f.markers_count!=null&&v.push(c(f.markers_count===1?"oneMarker":"markers",{n:f.markers_count}));let[b,A]=Gr(f),M=R($(b,A),L(f.path),S(v.join(" · "))),w=X();return w.setAttribute("role","status"),f.error&&w.append(S(f.error)),u||M.append(q("verifyReplay",async()=>{w.replaceChildren($(c("verifyingReplay"),"amber"));try{let E=await x.request("dev/replays/verify",{method:"POST",body:{path:f.path},signal:e,allowFailure:!0}),_=E.timed_out?"verifyTimeout":E.passed?"verifyPass":"verifyFail";w.replaceChildren(R($(c(_),E.passed?"ok":"bad"),L(E.elapsed_ms+" ms · "+c("exitCode",{n:E.exit_code}))));let C=[E.stdout,E.stderr].filter(Boolean).join(`
`);C&&w.append(s("pre","",C))}catch(E){e.aborted||w.replaceChildren(s("span","bad",String(E)))}})),s("div","detail",M,w)}let l=0;async function d(){let f=++l;p.hidden=!0,a.replaceChildren(S(c("loading")));try{let u=await x.request("dev/replays",{signal:e,wrap:"replays"});if(f!==l)return;p.hidden=!u.some(v=>v.status==="partial"),a.replaceChildren(...u.map(i)),u.length||a.append(S(c("none")))}catch(u){!e.aborted&&f===l&&a.replaceChildren(S(String(u)))}}Z(d);let m=Y("",s("div","row panel-head",s("h3","",c("replays")),q("refresh",d,"text-btn")),p,o,a);return m.classList.add("span-full"),m}function Yr(e){let{signal:r}=e,t=he(e.instances.map(l=>[l.id,l.name]),e.selected);t.onchange=()=>e.navigate("developer",t.value);let a=e.instances.length>1?Q("selectInstance",t):e.instances.length===1?$(e.instances[0].name,"ok"):"";e.embedded?a&&e.root.append(R(a)):e.root.append(R(s("h1","",c("developer")),a));let o=s("div","dev-grid"),n="instances/"+encodeURIComponent(e.selected);if(e.root.append(o),!e.selected)o.append(Y("newInstance",S(c("emptyFleet")),or(e)));else{let l={instance:e.selected,instance_id:e.selected},d={instance_id:e.selected},m=X(),f=X(),u=$(c("waiting")),v=$(c("waiting")),b=!1;async function A(){let _=await x.request("dev/hot-reload",{signal:r,query:l,wrap:"status"});v.className="badge "+(_.enabled?"ok":""),v.textContent=c(_.enabled?"enabled":"disabled")+" · "+c("watch")+" "+c(_.watch?"enabled":"disabled");let C=s("div","stat-grid");for(let D of["watched_files","reload_count","failed_reload_count","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])C.append(s("div","stat",S(c(D)),L(_[D]??0)));let T=S(`rsc#${_.rsc_rev??0} · skin#${_.skin_rev??0} · client#${_.client_rev??0}`);m.replaceChildren(C,T);for(let[D,h]of[["changes",_.last_changed_files],["procs",_.recompiled_procs],["errors",_.errors]])h?.length&&m.append(s("div","detail",S(c(D)),s("pre",D==="errors"?"diagnostic":"",h.map(V=>typeof V=="string"?V:JSON.stringify(V)).join(`
`))))}async function M(){let _=await x.request("dev/profile/status",{signal:r,query:l,wrap:"status"});u.className="badge "+(_.active?"amber":"ok"),u.textContent=c(_.active?"sampling":"idle"),_.phases_ms&&!f.childElementCount&&f.append(Jr(_))}let w=_=>x.request("dev/profile/stop",{method:"POST",query:{format:_},body:d,signal:r,wrap:_==="json"?"summary":"trace"});o.append(Y("",s("div","row panel-head",R(s("h3","",c("hot")),v),q("reload",async()=>{await x.request("dev/hot-reload",{method:"POST",body:d,signal:r}),await A(),K(c("reload")+" · "+c("done"))},"primary")),m),Y("",s("div","row panel-head",R(s("h3","",c("profile")),u)),R(q("sample",async()=>{await x.request("dev/profile/start",{method:"POST",body:{...d,max_ticks:600,max_seconds:60},signal:r}),await M()},"primary"),q("analyze",async()=>{let _=await w("json");f.replaceChildren(Jr(_)),await M()}),q("trace",async()=>{let _=await w("chrome"),C=URL.createObjectURL(new Blob([JSON.stringify(_)],{type:"application/json"})),T=s("a");T.href=C,T.download="dmrun-trace.json",T.click(),setTimeout(()=>URL.revokeObjectURL(C),1e3),await M()})),f));async function E(){if(!b){b=!0;try{let _=await Promise.allSettled([A(),M()]);!r.aborted&&_[0].status==="rejected"&&m.replaceChildren(S(String(_[0].reason))),!r.aborted&&_[1].status==="rejected"&&(u.textContent=c("missing"))}finally{b=!1}}}Z(E),dt(r,5e3,E)}let p=e.instances.find(l=>l.id===e.selected&&l.runtime.state==="running");if(p){let l=Bt(n,r);l.classList.add("span-full"),o.append(l)}o.append(xn(r,n,p?.name));let i=s("div","toolchain-pills",S(c("loading")));e.root.append(s("div","toolchain-bar",R(s("strong","",c("tools")),i),q("vscode",()=>Xe(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),Z(()=>kn(i,r))}var Sn={playersTitle:["在线玩家实时列表","Live Online Players"],playersEmpty:["当前暂无在线玩家（或服务器尚未就绪）。","No players currently online (or server not ready)."],playersSearch:["搜索 ckey / 角色名 / 类型…","Search ckey / mob / type…"],playersCount:["{n} 人在线","{n} online"],inspectMob:["查看变量 (VV)","Inspect VV"],quickTitle:["快捷回合与世界管理","Quick Round & World Controls"],reboot:["优雅重启回合","Graceful Reboot"],rebootConfirm:["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。","Trigger graceful world reboot (/admin/reboot)? The current round will restart."],armUpgrade:["武装回合末热升级","Arm Round-End Upgrade"],armConfirm:["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。","Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],prewarmNext:["立即预热下一局","Prewarm Next Round"],captureIncident:["立即捕获性能事故包","Capture Incident"],snapshotName:["快照名称（可选）","Snapshot name (optional)"],snapshotSave:["保存世界快照","Save Snapshot"],snapshotRestore:["恢复世界快照","Restore Snapshot"],snapshotRestoreConfirm:["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。","Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],profilerTitle:["实时性能分析器 (Profiler)","Live Performance Profiler"],profTicks:["采样 Tick 数","Max ticks"],profSecs:["采样秒数","Max seconds"],profStart:["开始采样","Start Profiling"],profStop:["停止并查看热点","Stop & Inspect"],profChrome:["停止并导出 Chrome Trace","Stop & Export Chrome Trace"],profIdle:["未在采样","Idle"],profActive:["采样中…","Profiling…"],vvTitle:["实时变量检查器 (View Variables)","Live View Variables (VV)"],vvTileBtn:["查看格内对象","Inspect Tile"],vvObjBtn:["查看对象 ID","Inspect Object"],vvFilter:["筛选变量名 / 值…","Filter var name / value…"],vvSave:["修改","Set"],vvConfirm:["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？","Set var {key} on object #{id} to {val}?"],vvSaved:["已更新变量 {key}","Updated var {key}"],vvEmpty:["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。","Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],backupsTitle:["配置文件历史备份与回滚","Config Backup History & Restore"],backupsEmpty:["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。","No config backups yet (automatic backups are created on every config save)."],preview:["预览","Preview"],restore:["一键恢复","Restore"],restoreConfirm:["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。","Restore {target} from backup {name}? Current config will be backed up first."],restored:["已恢复 {path}","Restored {path}"],unavailable:["服务器未响应或接口未就绪：{msg}","Server unavailable or endpoint not ready: {msg}"]};function W(e,r){let t=Sn[e];if(!t)return c(e,r);let o=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?t[0]:t[1];return r?o.replace(/\{(\w+)\}/g,(n,p)=>String(r[p]??n)):o}function Cn(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Qr(e){if(Array.isArray(e))return e;if(e&&typeof e=="object"){let r=e;if(Array.isArray(r.clients))return r.clients;if(Array.isArray(r.players))return r.players;if(r.data&&typeof r.data=="object")return Qr(r.data)}return[]}function Zr(e,r,t,a){let o=s("div","live-grid"),n=e.can("view_players"),p=e.can("operate_instance"),i=e.can("capture_incidents"),l=e.can("use_profiler"),d=e.can("inspect_vv"),m=e.can("edit_vv"),f=e.can("read_configs"),u=e.can("edit_configs"),v;if(p||i){let w=R();p&&w.append(F(W("armUpgrade"),async()=>{await Ce(W("armConfirm"),{signal:a})&&(await x.request(t+"/arm-upgrade",{method:"POST",signal:a}),K(c("done")))},"primary"),F(W("prewarmNext"),async()=>{await x.request(t+"/prewarm-next-round",{method:"POST",signal:a}),K(c("done"))}),F(W("reboot"),async()=>{await Ce(W("rebootConfirm"),{danger:!0,signal:a})&&(await x.request(t+"/reboot",{method:"POST",signal:a}),K(c("done")))},"danger")),i&&w.append(F(W("captureIncident"),async()=>{await x.request(t+"/incidents/capture",{method:"POST",signal:a}),K(c("done"))}));let E=se("manual");E.placeholder=W("snapshotName"),E.style.maxWidth="170px";let _=p?R(E,F(W("snapshotSave"),async()=>{await x.request(t+"/snapshot/save",{method:"POST",body:{name:E.value.trim()||"manual"},signal:a}),K(c("done"))}),F(W("snapshotRestore"),async()=>{let T=E.value.trim()||"manual";await Ce(W("snapshotRestoreConfirm",{name:T}),{danger:!0,signal:a})&&(await x.request(t+"/snapshot/restore",{method:"POST",body:{name:T},signal:a}),K(c("done")))},"danger")):"",C=Y("",s("div","row panel-head",s("h3","",W("quickTitle")),_),w);C.classList.add("span-full"),o.append(C)}if(n){let T=function(){let h=E.value.trim().toLowerCase(),V=h?C.filter(P=>[P.ckey,P.key,P.mob_name,P.mob_type].some(ae=>String(ae??"").toLowerCase().includes(h))):C;if(w.textContent=W("playersCount",{n:C.length}),!V.length){_.replaceChildren(S(W("playersEmpty")));return}_.replaceChildren(...V.map(P=>{let ae=typeof P.mob_id=="number"?P.mob_id:Number(P.mob_id??0),ee=P.x!=null&&P.y!=null?`(${P.x}, ${P.y}, ${P.z??1})`:"";return s("div","live-player-row",R(s("strong","",String(P.key||P.ckey||"—")),P.ckey&&P.key&&P.ckey!==P.key?L(String(P.ckey)):"",P.mob_name?$(String(P.mob_name)):"",ee?L(ee):"",d&&ae>0?F(W("inspectMob"),()=>v?.(ae),"text-btn"):""),P.mob_type?S(String(P.mob_type)):"")}))};var b=T;let w=$("0","ok"),E=se("","search");E.placeholder=W("playersSearch");let _=s("div","stack vv-list"),C=[];async function D(){try{let h=await x.request(t+"/players",{signal:a});if(a.aborted)return;C=Qr(h),T()}catch(h){if(a.aborted)return;w.textContent="—",_.replaceChildren(S(W("unavailable",{msg:h instanceof Error?h.message:String(h)})))}}E.oninput=T,o.append(Y("",s("div","row panel-head",R(s("h3","",W("playersTitle")),w),q("refresh",D,"text-btn")),E,_)),Z(D),dt(a,8e3,D)}if(l){let D=function(h){let V=[];if(h.ticks&&typeof h.ticks=="object"&&V.push(L(`Ticks: ${h.ticks.count} · Mean: ${Number(h.ticks.mean_ms??0).toFixed(2)} ms`)),h.phases_ms&&typeof h.phases_ms=="object"){let P=Object.entries(h.phases_ms).map(([ae,ee])=>{let O=typeof ee=="number"?ee:ee.total_ms,B=typeof ee=="object"&&ee.pct!=null?` (${ee.pct.toFixed(1)}%)`:"";return $(`${ae}: ${Number(O??0).toFixed(1)}ms${B}`)});V.push(R(...P))}if(h.top_procs?.length)for(let P of h.top_procs.slice(0,20))V.push(s("div","vv-row",L(P.name),L(`${P.calls}× · ${Number(P.total_ms??0).toFixed(2)} ms (${Number(P.share_pct??0).toFixed(1)}%)`)));C.replaceChildren(...V.length?V:[S(c("done"))])};var A=D;let w=$(W("profIdle")),E=ue(200,1,1e4),_=ue(15,1,300),C=X();async function T(){try{let h=await x.request(t+"/profile/status",{signal:a});if(a.aborted)return;w.textContent=W(h.active?"profActive":"profIdle"),w.className="badge "+(h.active?"amber":"ok")}catch{w.textContent="—"}}o.append(Y("",s("div","row panel-head",R(s("h3","",W("profilerTitle")),w),q("refresh",T,"text-btn")),Se(s("label","field",s("span","",W("profTicks")),E),s("label","field",s("span","",W("profSecs")),_)),R(F(W("profStart"),async()=>{await x.request(t+"/profile/start",{method:"POST",body:{max_ticks:E.valueAsNumber||200,max_seconds:_.valueAsNumber||15},signal:a}),K(c("done")),await T()},"primary"),F(W("profStop"),async()=>{let h=await x.request(t+"/profile/stop",{method:"POST",body:{format:"json"},signal:a});D(h),await T()}),F(W("profChrome"),async()=>{let h=await x.request(t+"/profile/stop",{method:"POST",body:{format:"chrome"},signal:a}),V=typeof h=="string"?h:JSON.stringify(h),P=new Blob([V],{type:"application/json"}),ae=URL.createObjectURL(P),ee=s("a");ee.href=ae,ee.download=`${r.id}-profile-trace.json`,ee.click(),setTimeout(()=>URL.revokeObjectURL(ae),5e3),K(c("done")),await T()})),C)),Z(T)}if(d){let ae=function(){let J=T.value.trim().toLowerCase(),me=J?V.filter(H=>H.key.toLowerCase().includes(J)||H.value.toLowerCase().includes(J)):V;D.replaceChildren(s("div","row",s("strong","",P),L(`${me.length}/${V.length}`)),...me.slice(0,120).map(H=>{if(!m)return s("div","vv-row",L(H.key),L(H.value));let le=se(H.value);return s("div","vv-row vv-row-edit",L(H.key),le,F(W("vvSave"),async()=>{await Ce(W("vvConfirm",{id:h,key:H.key,val:le.value}),{signal:a})&&(await x.request(t+"/vv/set",{method:"POST",body:{id:h,key:H.key,value:le.value},signal:a}),H.value=le.value,K(W("vvSaved",{key:H.key})))}))}))};var M=ae;let w=ue(1,1,999),E=ue(1,1,999),_=ue(1,1,64),C=ue("",1,999999999),T=se("","search");T.placeholder=W("vvFilter");let D=s("div","stack vv-list",S(W("vvEmpty"))),h=0,V=[],P="";v=async J=>{C.value=String(J),D.replaceChildren(S(c("loading")));let me=await x.request(t+"/vv/obj",{query:{id:J},signal:a});if(a.aborted)return;h=J;let H=me.obj&&typeof me.obj=="object"?me.obj:me;P=`#${J} ${String(H.type??H.path??"")} ${String(H.name??"")}`.trim();let le=H.vars;Array.isArray(le)?V=le.map(_e=>{if(Array.isArray(_e))return{key:String(_e[0]??""),value:String(_e[1]??"")};let ye=_e;return{key:String(ye.key??ye.name??""),value:String(ye.value??"")}}):le&&typeof le=="object"?V=Object.entries(le).map(([_e,ye])=>({key:_e,value:typeof ye=="string"?ye:JSON.stringify(ye)})):V=[],ae(),D.scrollIntoView({behavior:"smooth",block:"nearest"})},T.oninput=()=>{h>0&&ae()};let ee=s("label","field vv-coord",s("span","","X"),w),O=s("label","field vv-coord",s("span","","Y"),E),B=s("label","field vv-coord",s("span","","Z"),_),z=s("label","field vv-oid",s("span","","Object ID"),C),te=s("div","vv-search",T),ce=Y("",s("h3","",W("vvTitle")),s("div","vv-controls",ee,O,B,F(W("vvTileBtn"),async()=>{D.replaceChildren(S(c("loading")));let J=await x.request(t+"/vv/tile",{query:{x:w.valueAsNumber||1,y:E.valueAsNumber||1,z:_.valueAsNumber||1},signal:a});if(a.aborted)return;let me=[];for(let H of["turf","area"])J[H]&&typeof J[H]=="object"&&me.push(J[H]);for(let H of["contents","atoms","objs","mobs","items"])if(Array.isArray(J[H]))for(let le of J[H])me.push(le);if(!me.length){D.replaceChildren(L(JSON.stringify(J,null,2)));return}D.replaceChildren(...me.map(H=>{let le=Number(H.id??H.ref_id??0);return s("div","record",R(L(`#${le}`),s("strong","",String(H.name??"")),L(String(H.type??H.path??"")),le>0?F(W("vvObjBtn"),()=>v?.(le),"text-btn"):""))}))}),z,F(W("vvObjBtn"),()=>{if(C.valueAsNumber>0)return v?.(C.valueAsNumber)},"primary"),te),D);ce.classList.add("span-full"),o.append(ce)}if(f){let w=X(S(c("loading"))),E=Mt(W("backupsTitle"),!1,R(q("refresh",()=>C(),"text-btn")),w);E.classList.add("span-full");let _=E.querySelector("summary");async function C(){let T=await x.request(t+"/configs/backups",{signal:a});if(a.aborted)return;let D=T.backups??[];if(_.textContent=`${W("backupsTitle")}${D.length?` (${D.length})`:""}`,!D.length){w.replaceChildren(S(W("backupsEmpty")));return}w.replaceChildren(...D.slice(0,40).map(h=>s("div","record",R(s("strong","",h.target_path||h.name),L(be(h.size_bytes)),S(Cn(h.modified_ms))),R(L(h.name),F(W("preview"),async()=>{let V=await x.request(t+"/configs/backups/read",{query:{name:h.name},signal:a}),P=s("pre","diff",V.raw),ae=lt(V.target_path||h.name,P,q("cancel",()=>ae.close()))}),u?F(W("restore"),async()=>{let V=h.target_path||h.name;if(!await Ce(W("restoreConfirm",{name:h.name,target:V}),{danger:!0,signal:a}))return;let P=await x.request(t+"/configs/backups/restore",{method:"POST",body:{name:h.name},signal:a});K(W("restored",{path:P.path||V})),await C()},"primary"):""))))}o.append(E),Z(C)}return o}var Rn={replaySettings:["整局回放配置","Full-round replay settings"],replayHz:["采样频率 (Hz，1–100)","Sample rate (Hz, 1–100)"],replayKeyframeSecs:["关键帧间隔 (秒)","Keyframe interval (s)"],replayMaxDisk:["磁盘配额（0 = 不限制）","Disk quota (0 = unlimited)"],replayMaxRounds:["最大保留回合数（0 = 不限制）","Max archived rounds (0 = unlimited)"],hotWatchIntervalMs:["轮询间隔 (ms，250–10000)","Poll interval (ms, 250–10000)"],saveReplayConfig:["保存并实时生效","Save & apply live"],replayConfigSaved:["回放配置已保存并实时生效","Replay settings saved & applied"],replayStorage:["回放存储占用","Replay storage usage"],storageSummary:["已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}"],storageSummaryNoQuota:["已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}"],chatMessages:["{n} 条聊天","{n} chat"],statSnapshots:["{n} 次状态栏","{n} stats"],deleteReplay:["删除回放","Delete replay"],confirmDeleteReplay:["确定永久删除回放存档 {id} 吗？","Permanently delete replay archive {id}?"],replayDeleted:["已删除回放 {id}","Deleted replay {id}"],unpublishedBadge:["未公开","Private"],recoveredBadge:["恢复档","Recovered"],adminTrackBadge:["管理轨","Admin"],exportClipBtn:["导出视频","Export clip"],recoveredStoragePart:[" · 恢复档 {count} 个 ({size})"," · {count} recovered ({size})"],unlimited:["不限制","Unlimited"],hotReloadConfig:["热更新配置（服主台）","Hot-reload configuration"],hotWatchAuto:["自动监听文件变更","Auto-watch source files"],hotWatchClient:["监听网页前端资源","Watch web client assets"],saveHotReload:["保存热更新配置","Save & apply hot-reload"],hotReloadSaved:["热更新配置已保存并实时生效","Hot-reload configuration updated"],reloadClientNow:["热刷新网页客户端","Reload web client"],hotReloadDisabledHint:["实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。","Hot reload was disabled at boot; enable it and restart to activate live reload."],waitingVote:["等待地图投票…","Waiting for map vote…"],standbyRoundEndHint:["穿梭机返航 / 回合结束自动预热","Auto-prewarms on shuttle / round-end"],standbyReasonShuttle:["穿梭机返航触发","Shuttle departure"],standbyReasonVoted:["投票选图完成触发","Map vote finalized"],standbyReasonCountdown:["回合结束倒计时触发","Round-end countdown"],standbyReasonChanged:["地图变更自动重预热","Re-warming after map change"],standbyReasonManual:["手动触发","Manual"]};function ie(e,r){let t=Rn[e];if(!t)return c(e,r);let o=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?t[0]:t[1];return r?o.replace(/\{(\w+)\}/g,(n,p)=>String(r[p]??n)):o}function Ct(e,r){return s("label","field",s("span","",ie(e)),r)}function Xr(e,r,t){let a=se("","checkbox");return a.checked=r,a.onchange=()=>t?.(a.checked),s("label","check",a,ie(e))}function er(e,r,t=""){return F(ie(e),r,t)}function en(e){return!Number.isFinite(e)||e<=0?["0","GiB"]:e%1024===0?[String(e/1024),"GiB"]:[String(e),"MiB"]}function Tn(e,r){let t=Number(e);return!Number.isFinite(t)||t<=0?0:Math.round(t*(r==="GiB"?1024:1))}function Mn(e,r){e.value=r,e.dispatchEvent(new Event("change",{bubbles:!1}))}function bt(e,r){let t=e.querySelector("input");t&&(t.checked=r)}function rt(e){return!!e.querySelector("input")?.checked}function Pn(e){if(!e||e<1e3)return"";let r=Math.floor(e/1e3),t=Math.floor(r/3600),a=Math.floor(r%3600/60),o=r%60;return t>0?`${t}:${String(a).padStart(2,"0")}:${String(o).padStart(2,"0")}`:`${a}:${String(o).padStart(2,"0")}`}function tn(e,r,t,a={}){let o=a.instance,n=a.can??(()=>!0),p=n("operate_instance"),i=n("operate_replays"),l=n("manage_replays"),d=n("manage_hot_reload"),m=$(""),f=S(""),u=$(c("waiting")),v=L(""),b=se();b.placeholder=c("bookmarkName"),b.setAttribute("aria-label",b.placeholder),b.maxLength=120;let A=s("div","replay-list",S(c("loading"))),M=[],w=s("div","storage-fill");w.style.width="0%";let E=S(c("waiting")),_=L(""),C=s("div","storage-meter",R(s("strong","",ie("replayStorage")),_),s("div","storage-bar",w),E);C.hidden=!0;function T(y){if(!y){C.hidden=!0;return}C.hidden=!1,_.textContent=y.dir||"data/replays";let I=y.max_disk_mib>0?y.max_disk_mib*1024*1024:0,G=I>0?Math.min(100,Math.round(y.total_bytes/I*100)):0;w.style.width=(I>0?Math.max(G,y.total_bytes>0?2:0):0)+"%",w.className="storage-fill"+(G>=90?" full":G>=70?" warn":"");let re=y.disk_available_bytes!=null?be(y.disk_available_bytes):"—",N=y.pending_bytes>0?be(y.pending_bytes):"0 B",ne=y.recovered_count>0?ie("recoveredStoragePart",{count:y.recovered_count,size:be(y.recovered_bytes)}):"";E.textContent=(I>0?ie("storageSummary",{used:be(y.total_bytes),quota:be(I),archives:y.archive_count,pending:N,free:re}):ie("storageSummaryNoQuota",{used:be(y.total_bytes),archives:y.archive_count,pending:N,free:re}))+ne,fe.hidden=y.pending_count===0}let D=!1,h=()=>{D=!0},V=Te("replayEnabled",o?.replay_enabled??!0,h),P=Te("replayPublish",o?.replay_publish??!0,h),ae=Te("replayIncludeChat",o?.replay_include_chat??!0,h),ee=Te("replayIncludeStatpanel",o?.replay_include_statpanel??!0,h),O=ue(o?.replay_record_hz??2,1,100);O.step="1";let B=ue(o?.replay_keyframe_secs??180,1);B.step="1";let[z,te]=en(o?.replay_max_disk_mib??4096),ce=ue(z,0);ce.step="any";let J=he([["GiB","GiB"],["MiB","MiB"]],te),me=R(ce,J),H=ue(o?.replay_max_rounds??50,0);H.step="1";for(let y of[O,B,ce,H])y.addEventListener("input",h),y.addEventListener("change",h);J.addEventListener("change",h);function le(y){if(!y||D)return;bt(V,y.enabled),bt(P,y.publish_after_round_end),bt(ae,y.include_chat),bt(ee,y.include_statpanel),O.value=String(y.record_hz),B.value=String(y.keyframe_secs);let[I,G]=en(y.max_disk_mib);ce.value=I,Mn(J,G),H.value=String(y.max_rounds),D=!1}let _e=er("saveReplayConfig",async()=>{let y=rt(V),I=rt(P),G=rt(ae),re=rt(ee),N=Math.min(100,Math.max(1,Math.round(Number(O.value)||2))),ne=Math.max(1,Math.round(Number(B.value)||180)),ve=Tn(ce.value,J.value),Re=Math.max(0,Math.round(Number(H.value)||0));O.value=String(N),B.value=String(ne),H.value=String(Re),await x.request(e,{method:"PUT",signal:t,body:{replay_enabled:y,replay_publish:I,replay_include_chat:G,replay_include_statpanel:re,replay_record_hz:N,replay_keyframe_secs:ne,replay_max_disk_mib:ve,replay_max_rounds:Re}});try{await x.request(e+"/replay/config",{method:"POST",signal:t,body:{enabled:y,publish_after_round_end:I,include_chat:G,include_statpanel:re,record_hz:N,keyframe_secs:ne,max_disk_mib:ve,max_rounds:Re,apply_now:!0}})}catch(we){if(!(we instanceof Pe)||![404,409,502,503].includes(we.status))throw we}D=!1,await a.onInstanceUpdated?.(),K(ie("replayConfigSaved")),await Promise.allSettled([de(),U()])},"primary"),ye=Mt(ie("replaySettings"),!1,s("div","toggle-row",V,P,ae,ee),Se(Ct("replayHz",O),Ct("replayKeyframeSecs",B),Ct("replayMaxDisk",me),Ct("replayMaxRounds",H)),R(_e)),ge=!1,yt=0,Be=!1,nt=!!(o?.hot_reload??!0),De=()=>{ge=!0},ze=$(c("waiting")),Je=L(""),qe=S(ie("hotReloadDisabledHint"));qe.hidden=!0;let Ee=s("pre","diagnostic");Ee.hidden=!0;let He=Te("flag_hot_reload",o?.hot_reload??!0,De),Ye=Xr("hotWatchAuto",o?.hot_reload_watch??!0,De),Ue=Xr("hotWatchClient",!0,De),Le=ue(o?.hot_reload_interval_ms??500,250,1e4);Le.step="50",Le.addEventListener("input",De),Le.addEventListener("change",De);async function ke(){if(!(Be||t.aborted)){Be=!0,yt=Date.now();try{let y=await x.request(e+"/hot-reload/status",{signal:t});if(t.aborted)return;nt=!!y.enabled,ze.className="badge "+(y.enabled?y.watch?"ok":"amber":""),ze.textContent=y.enabled?c("enabled")+" · "+c("watch")+" "+c(y.watch?"enabled":"disabled"):c("disabled"),qe.hidden=y.enabled;let I=Array.isArray(y.watched_files)?y.watched_files.length:y.watched_files??0;if(Je.textContent=[c("watched_files")+" "+I,c("reload_count")+" "+(y.reload_count??0),y.failed_reload_count?c("failed_reload_count")+" "+y.failed_reload_count:"",y.last_reload_ms!=null?c("last_reload_ms")+" "+y.last_reload_ms+" ms":"","rsc#"+(y.rsc_rev??0)+" · client#"+(y.client_rev??0)].filter(Boolean).join(" · "),!ge&&y.enabled){bt(Ye,!!y.watch),typeof y.watch_client=="boolean"&&bt(Ue,y.watch_client);let re=y.configured_interval_ms??y.interval_ms;typeof re=="number"&&re>0&&(Le.value=String(re)),ge=!1}let G=(y.errors??[]).map(re=>typeof re=="string"?re:JSON.stringify(re)).filter(Boolean);Ee.hidden=!G.length,Ee.textContent=G.join(`
`),We.hidden=Qe.hidden=!y.enabled}catch{if(t.aborted)return;ze.className="badge",ze.textContent=c("stopped"),Je.textContent="",Ee.hidden=!0,We.hidden=Qe.hidden=!0}finally{Be=!1}}}let Rt=er("saveHotReload",async()=>{let y=rt(He),I=rt(Ye),G=rt(Ue),re=Math.min(1e4,Math.max(250,Math.round(Number(Le.value)||500)));if(Le.value=String(re),await x.request(e,{method:"PUT",signal:t,body:{hot_reload:y,hot_reload_watch:I,hot_reload_interval_ms:re}}),nt)try{await x.request(e+"/hot-reload/config",{method:"POST",signal:t,body:{watch:I,watch_client:G,interval_ms:re}})}catch(N){if(!(N instanceof Pe)||![404,409,502,503].includes(N.status))throw N}ge=!1,await a.onInstanceUpdated?.(),K(ie("hotReloadSaved")),await ke()},"primary"),We=q("reload",async()=>{await x.request(e+"/hot-reload/trigger",{method:"POST",signal:t,body:{}}),K(c("reload")+" · "+c("done")),await ke()}),Qe=er("reloadClientNow",async()=>{await x.request(e+"/hot-reload/reload-client",{method:"POST",signal:t}),K(ie("reloadClientNow")+" · "+c("done")),await ke()});We.hidden=Qe.hidden=!0;let vt=s("section","panel stack",s("h3","",ie("hotReloadConfig")),R(ze,Je),qe,s("div","toggle-row",He,Ye,Ue),Se(Ct("hotWatchIntervalMs",Le)),R(Rt,We,Qe),Ee);function Ve(y){return y instanceof Error&&y.message==="warm standby disabled"?c("standbyDisabled"):tt(y)}let Ge=0,Ze=0,at=!1,ot=!1,g=0,k;async function U(){let y=++Ze;g=Date.now();try{let I;try{let N=await x.request(e+"/replay/archives",{signal:t});if(y!==Ze)return;I=N.items,N.storage&&T(N.storage),N.config&&le(N.config)}catch(N){if(!(N instanceof Pe)||![404,405].includes(N.status))throw N;let ne=await x.request(e+"/replays",{signal:t,wrap:"replays"});if(y!==Ze)return;I=Array.isArray(ne)?ne:ne.items}if(!Array.isArray(I))throw Error(c("missing"));let G=new Set(I.map(N=>String(N.id??N.round_id??N.filename??"").replace(/\.dmrec$/,""))),re=[...I];for(let N of M){let ne=String(N.id??N.filename??"").replace(/\.dmrec$/,"");ne&&!G.has(ne)&&(G.add(ne),re.push({...N,id:ne,recovered:!0,published:!1}))}A.replaceChildren(...re.map(N=>{let ne=String(N.id??N.round_id??N.filename??"").replace(/\.dmrec$/,""),ve=!!(N.recovered||ne.endsWith(".recovered")),Re=Kr(r,N),we=!ve&&N.published!==!1,wt=ir(nr(e+"/replay/archives/"+encodeURIComponent(ne)+"/file",x.token?{token:x.token}:void 0)),an=we?Re.download:wt,_t=s("a","button",c("downloadReplay"));_t.href=an,_t.download=N.filename||ne+".dmrec";let it=s("a","button",c("watchReplay"));it.href=we?Re.watch:wt;let tr="";if(we||a.embedded&&parent!==window){let Ie=s("a","button",ie("exportClipBtn"));if(a.embedded&&parent!==window)Ie.href=we?Re.watch:wt,Ie.onclick=Ne=>{Ne.preventDefault();let Tt=we?Re.download:new URL(wt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Tt,assetBase:r,title:N.map_name||ne,export:!0},location.origin)};else{let Ne=new URL(Re.watch);Ne.searchParams.set("export","1"),Ie.href=Ne.href,Ie.target="_blank",Ie.rel="noopener noreferrer"}tr=Ie}a.embedded&&parent!==window?it.onclick=Ie=>{Ie.preventDefault();let Ne=we?Re.download:new URL(wt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Ne,assetBase:r,title:N.map_name||ne},location.origin)}:(it.target="_blank",it.rel="noopener noreferrer",we||(it.hidden=!0)),_t.target="_blank",_t.rel="noopener noreferrer";let on=l?q("remove",async()=>{if(!await Ce(ie("confirmDeleteReplay",{id:ne}),{title:"remove",danger:!0,signal:t}))return;let Ne=await x.request(e+"/replay/delete",{method:"POST",signal:t,body:{id:ne}});Ne.storage&&T(Ne.storage),M=M.filter(Tt=>String(Tt.id??Tt.filename??"").replace(/\.dmrec$/,"")!==ne),K(ie("replayDeleted",{id:ne})),await U()},"danger"):"";return R(L(ne),ve&&$(ie("recoveredBadge"),"amber"),!we&&!ve&&$(ie("unpublishedBadge"),"amber"),N.admin_track&&$(ie("adminTrackBadge"),""),S(jt(N)),it,tr,_t,we&&q("copyReplay",()=>Xe(Re.watch),"text-btn"),on)})),re.length||A.append(S(c("none")))}catch(I){y===Ze&&!t.aborted&&A.replaceChildren(S(I instanceof Pe&&I.status===404?c("unpublished"):Ve(I)))}}async function de(){let y=++Ge;ot=!0;try{let I=await x.request(e+"/replay/status",{signal:t});if(y!==Ge)return;if(typeof I.recording!="boolean")throw Error(c("missing"));let G=I.recording;M=(I.recovered??[]).map(ve=>({...ve,id:String(ve.name??ve.id??"").replace(/\.dmrec$/,""),filename:ve.name??ve.filename,recovered:!0,published:!1})),u.className="badge "+(G?"ok":""),u.textContent=c(G?"recording":"idle");let re=I.ticks??I.total_ticks,N=I.bytes??I.bytes_written??I.size_bytes,ne=Pn(I.duration_ms);v.textContent=[re!=null?re+" ticks":k!=null?c("roundTick",{n:k}):"— ticks",ne,N==null?"— B":be(N),I.chat_count?ie("chatMessages",{n:I.chat_count}):"",I.stat_snapshots?ie("statSnapshots",{n:I.stat_snapshots}):"",I.dropped&&c("replayDropped",{n:I.dropped})].filter(Boolean).join(" · "),pe.hidden=!i,pe.textContent=c(G?"stopReplay":"startReplay"),Oe.hidden=!G||!i,I.config&&le(I.config),I.storage&&T(I.storage)}catch(I){if(y!==Ge||t.aborted)return;u.className="muted",u.textContent=Ve(I),v.textContent="",pe.hidden=Oe.hidden=!0}finally{y===Ge&&(ot=!1)}}async function oe(y,I){if(!at){at=zt.inert=!0,++Ge;try{let G=await x.request(e+"/"+y,{method:"POST",signal:t,body:I});I&&(b.value=""),(y==="replay/stop"||y==="replay/recover")&&Z(U),K(G.message||c("roundQueued")),(y==="replay/start"||y==="replay/stop")&&await new Promise(re=>setTimeout(re,250))}catch(G){t.aborted||K(Ve(G),!0)}finally{t.aborted||await de(),at=zt.inert=!1}}}let pe=q("startReplay",()=>oe(Oe.hidden?"replay/start":"replay/stop")),fe=q("recoverPartial",()=>oe("replay/recover"));fe.hidden=!0;let xe=q("addBookmark",()=>{if(b.value.trim())return oe("replay/bookmark",{label:b.value.trim()});b.focus()});b.onkeydown=y=>{y.key==="Enter"&&!y.isComposing&&xe.click()};let Oe=R(b,xe);Oe.classList.add("bookmark"),pe.hidden=Oe.hidden=!0,ye.hidden=!l,vt.hidden=!d;let zt=X(R(S(c("standby")),m,f,p&&q("warmNext",()=>oe("prewarm-next-round"),"primary")),R(S(c("liveReplay")),u,v,pe,l&&fe,Oe)),rn=X(Y("roundControls",zt,C,R(s("h4","",c("archives")),q("refresh",U,"text-btn")),A,ye),s("div",d?"rounds-grid":"stack",vt,Bt(e,t)));function nn(y){let I=y?.raw_status,G=typeof I?.warm_standby=="object"&&I.warm_standby?I.warm_standby:void 0,re=I?.warm_standby_bytes??G?.bytes;k=y?.tick;let N=$r(I);m.textContent=ie(N)+(re?" · "+be(re):""),m.className="badge "+(N==="warming"||N==="waitingVote"?"amber":/ready/i.test(N)?"ok":"");let ne={shuttle_escape:ie("standbyReasonShuttle"),shuttle_map_voted:ie("standbyReasonVoted"),round_end_countdown:ie("standbyReasonCountdown"),map_changed:ie("standbyReasonChanged"),manual:ie("standbyReasonManual")},ve=[G?.map_name?`🗺 ${G.map_name}`:"",G?.reason?ne[G.reason]??G.reason:G?.mode==="round-end"&&N==="idle"?ie("standbyRoundEndHint"):"",G?.build_ms&&/ready/i.test(N)?`${(G.build_ms/1e3).toFixed(1)}s`:"",G?.swaps_total?`×${G.swaps_total}`:"",G?.last_error?`⚠ ${G.last_error}`:""].filter(Boolean);f.textContent=ve.join(" · "),!at&&!ot&&Z(de),Date.now()-g>3e4&&Z(U),Date.now()-yt>5e3&&Z(ke)}return{card:rn,update:nn}}rr(lr);document.head.append(s("style","",sr));st.tools={access:Tr,atelier:Vr,developer:Yr,liveOps:Zr,roundControls:tn,demoTransport:Cr};})();
