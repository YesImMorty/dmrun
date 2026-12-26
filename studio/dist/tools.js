"use strict";(()=>{var nt=document.currentScript,{action:K,addMessages:Mt,api:S,area:kr,badge:H,btn:N,buildApiUrl:Sr,buildAtelierImageUrl:Cr,copy:Ge,disclosure:Dt,el:f,field:W,form:at,grid:ye,HttpError:he,imports:Rr,input:Q,modal:Ae,mono:O,muted:A,numeric:ne,panel:J,poll:ot,row:P,run:$,scoped:vt,segment:wt,select:oe,stack:G,t:u,toast:F,toggle:_e,withBridgeToken:Ar,withBrowse:Ja}=nt.services;function ce(t,e={}){return e.signal?.aborted?Promise.resolve(!1):new Promise(r=>{let n=!1,o=d=>{n||(n=!0,r(d))},a=f("button","",e.cancelLabel||u("cancel"));a.type="button",a.dataset.confirmCancel="true";let l=f("button",e.danger?"danger":"primary",e.confirmLabel||u("confirm"));l.type="button",l.dataset.confirmOk="true";let s=f("p","confirm-modal-msg",t),c=f("div","row confirm-modal-actions",a,l),i=Ae(e.title||"confirm",s,c);i.classList.add("confirm-modal"),i.dataset.confirmModal="true";let h=()=>{o(!1),i.open&&i.close()};e.signal?.addEventListener("abort",h,{once:!0}),a.onclick=()=>{o(!1),i.close()},l.onclick=()=>{o(!0),i.close()},i.addEventListener("cancel",()=>o(!1),{once:!0}),i.addEventListener("close",()=>{e.signal?.removeEventListener("abort",h),o(!1)},{once:!0}),(e.danger?a:l).focus()})}var Tr=`/* Workbench & Tool Views (loaded lazily with tools.js) */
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
`;var Pr=`editRegion|在此建造|Build here|在此建造|ここで建築|여기서 건축|Строить здесь|Construir aquí
warmNext|预热下回合|Prewarm Next Round||||Прогреть следующий раунд
standbyDisabled|此实例未启用回合待命。|Warm standby is disabled on this instance.||||Тёплый резерв на этом сервере отключён.
liveReplay|本回合录制|Round recording||||Запись раунда
replayDropped|丢弃 {n}|Dropped {n}||||Потеряно: {n}
startReplay|开始录制|Start recording||||Начать запись
stopReplay|停止录制|Stop recording||||Остановить запись
bookmarkName|书签名称|Bookmark label||||Название закладки
addBookmark|添加书签|Add Bookmark||||Добавить закладку
unpublished|回放发布未开启或服务器版本不支持。|Replay publishing is disabled or unsupported.||||Публикация записей отключена или не поддерживается.
downloadReplay|下载 .dmrec|Download .dmrec||||Скачать .dmrec
watchReplay|在客户端观看|Watch in Client||||Смотреть в клиенте
copyReplay|复制回放链接|Copy replay URL||||Копировать ссылку на запись
verifyReplay|验证确定性|Verify Determinism||||Проверить детерминизм
verifyingReplay|正在验证…|Verifying…||||Проверка…
verifyPass|验证通过|Passed||||Пройдено
verifyFail|验证失败|Failed||||Не пройдено
verifyTimeout|验证超时|Timed out||||Время истекло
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
partialPush|文件已保存，热推失败 · {error}|File saved, hot-push failed · {error}|文件已保存，熱推失败 · {error}`;var Mr={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var _t=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];var Dr=`brand|DMRun Studio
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
warming|预热中|Warming||||Прогрев
snapshotReady|快照就绪|Snapshot ready||||Снимок готов
liveReady|下回合已在内存中就绪|Live standby ready||||Резерв в памяти готов
recording|录制中|Recording||||Запись
archives|回合存档|Archived rounds||||Архив раундов
replays|工作区回放|Workspace Replays||||Записи раундов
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
externalGitHint|外部托管实例：拉取更新后将直接原地同步并触发实时热更新，不会等待回合结束或重启进程。|External systemd instance: pulls fast-forward in place and trigger live hot reload without waiting for round end or restarting.|外部託管實例：拉取更新後將直接原地同步並觸發即時熱更新，不會等待回合結束或重啟進程。|||Внешний сервер под systemd: обновления подтягиваются fast-forward на месте и сразу применяются горячей перезагрузкой, без ожидания конца раунда и перезапуска.`;var Er=["zh-Hans","zh-Hant","en","ja","ko","ru","es"];var Oe=Object.fromEntries(Er.map(t=>[t,Object.create(null)]));Oe.zh=Oe["zh-Hans"];function Xn(t){for(let e of t.split(`
`)){if(!e)continue;let[r,n,o,a,...l]=e.split("|");Oe.zh[r]=n,Oe.en[r]=o||n,Oe["zh-Hant"][r]=a||n,Er.slice(3).forEach((s,c)=>Oe[s][r]=l[c]||Oe.en[r])}}Xn(Dr);var Zn="zh-Hans";function qe(t,e={}){return(Oe[Zn][t]??Oe.en[t]??t).replace(/\{(\w+)\}/g,(r,n)=>String(e[n]??r))}var Te=new Map,Lr="icons/objects/maintenance_drone.dmi",Or="greyscale/configs/maintenance_drone.json",ea="_maps/station/orbital.dmm";function Lt(t,e=1,r=1){return{name:t,dirs:e,frames:r,delays:Array(r).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function Jt(t,e){let r=document.createElement("canvas");return r.width=t,r.height=e,r}function Ur(t,e,r,n,o,a){let l=r+(o%3===1?1:0),s=(c,i,h,d,p)=>{t.fillStyle=p,t.fillRect(e+c,l+i,h,d)};s(6,9,20,14,"#192735"),s(4,12,24,8,a[0]),s(8,7,16,16,a[0]),s(7,10,18,8,a[1]),s(9,11,14,5,"#153144"),s(10+n%3,12,4,2,a[2]),s(19,12,2,2,a[2]),s(5,21,6,4,"#52657b"),s(21,21,6,4,"#52657b"),s(7,25,2,1+o%3,a[2]),s(23,25,2,1+o%3,a[2]),s(13,18,6,2,"#334155"),s(18,4,2,4,"#8795a4"),s(17,3,3,2,a[2])}function Ir(t,e,r,n,o=!1){let a=Jt(e*n.dirs,r*n.frames),l=a.getContext("2d");if(o)for(let c=0;c<n.frames;c++)for(let i=0;i<n.dirs;i++)Ur(l,i*e,c*r,i,c,["#c17825","#efd395","#5eead4"]);let s={path:t,width:e,height:r,cols:n.dirs,rows:n.frames,sheet_width:a.width,sheet_height:a.height,states:[n],png_base64:a.toDataURL().split(",")[1]};return Te.set(t,s),s}function jr(t){return"data:image/png;base64,"+Te.get(t).png_base64}var Et=[["space","#131e30"],["hallway","#527385"],["engineering","#ce9340"],["medical","#66afa7"],["bridge","#7589ab"]],Ke=64,He=40;function Br(t,e,r){return t<4||t>60||e<5||e>35?0:e>=18&&e<=21||t>=30&&t<=33?1:e<8||e>32||t%14<2?0:2+(Math.floor(t/14)+Math.floor(e/20)+r)%3}function Nr(t,e,r){let n=Br(t,e,r),o=[{path:"/area/"+Et[n][0],kind:"area",vars:[]},{path:n?"/turf/open/floor/plating":"/turf/open/space",kind:"turf",vars:[]}];return n&&t%7===0&&e%5===0&&o.push({path:"/obj/machinery/light",kind:"obj",vars:[{key:"dir",value:"2"}]}),n&&t%19===0&&e%11===0&&o.push({path:"/mob/living/silicon/robot",kind:"mob",vars:[]}),{x:t,y:e,z:r,key:"a"+n,prefabs:o}}function zr(t,e,r){!Te.size&&t.startsWith("dmi/")&&Ir(Lr,32,32,Lt("hover",4,4),!0);let n=String(e.path??r.path??""),o=Number(e.z??1),a=String(e.q??"").toLowerCase(),l=s=>s.filter(c=>c.toLowerCase().includes(a)).map(c=>({path:c,name:c.split("/").pop(),size:Te.get(c)?.png_base64.length??2048}));switch(t){case"dmi/tree":return{files:l([...Te.keys()]),total:Te.size};case"dmi/meta":return structuredClone(Te.get(n));case"dmi/create":if(Te.has(n))throw Error(qe("duplicate"));return Ir(n,Number(r.width),Number(r.height),Lt(String(r.initial_state),Number(r.dirs),Number(r.frames)));case"dmi/save":{let s=Te.get(n),c=structuredClone(r.states),i=c.reduce((g,b)=>g+b.frames*b.dirs,0),h=atob(String(r.png_base64).slice(0,32)),d=g=>[0,1,2,3].reduce((b,v)=>b*256+h.charCodeAt(g+v),0),p=d(16),m=d(20);return Te.set(n,{...s,states:c,cols:p/s.width,rows:m/s.height,sheet_width:p,sheet_height:m,png_base64:String(r.png_base64)}),{path:n,state_count:c.length,slots:i}}case"gags/list":return{configs:l([Or]),total:1};case"gags/config":return{path:Or,name:"maintenance_drone",states:["hover","alert"],color_slots:3,color_ids:[1,2,3],inferred_icon_path:Lr,raw_config:{}};case"gags/render":{let s=Jt(32,32),c=r.colors;return Ur(s.getContext("2d"),0,0,Number(r.dir),r.icon_state==="alert"?1:0,c),{width:32,height:32,png_base64:s.toDataURL().split(",")[1],layers:c.map((i,h)=>({layer_type:"icon_state",icon_state:["body","shell","visor"][h],applied_color:i,blend_mode:"multiply",found:!0}))}}case"dmm/list":return{files:l([ea]),total:1};case"dmm/summary":{let s=Jt(Ke,He),c=s.getContext("2d"),i=Et.map(()=>0),h=0,d=0;for(let p=1;p<=He;p++)for(let m=1;m<=Ke;m++){let g=Br(m,p,o);i[g]++,c.fillStyle=Et[g][1],c.fillRect(m-1,He-p,1,1),g&&m%7===0&&p%5===0&&h++,g&&m%19===0&&p%11===0&&d++}return{width:Ke,height:He,z_levels:[1,2],z_level:o,areas:Ke*He,unique_areas:5,total_keys:5,turfs:Ke*He,objs:h,mobs:d,minimap_width:Ke,minimap_height:He,scale:1,minimap_png_base64:s.toDataURL().split(",")[1],legend:Et.map(([p,m],g)=>({id:p,label:"/area/"+p,color:m,count:i[g]}))}}case"dmm/tile":return Nr(Number(e.x),Number(e.y),o);case"dmm/search":{let s=[];for(let c of[1,2])for(let i=1;i<=He;i++)for(let h=1;h<=Ke;h++){let d=Nr(h,i,c);for(let p of d.prefabs)p.path.includes(a)&&s.push({x:h,y:i,z:c,path:p.path,kind:p.kind,key:d.key})}return{matches:s.slice(0,200),total_matches:s.length,truncated:s.length>200}}default:throw Error(qe("missing"))}}function Fr(t,e){return{id:t,name:e,repo_url:Mr.nova.repo,branch:"master",dme_path:"tgstation.dme",worktree_dir:null,auto_pull_interval_mins:15,auto_deploy_mode:"round_end",webhook_secret:"preview-hook-"+t,http_port:8390,bind_addr:"127.0.0.1",byond_native_port:8392,byond_topic_port:8392,lenient:!0,fast_init:!0,no_cache:!1,hot_reload:!0,hot_reload_watch:!0,defines:["CBT"],auth_mode:"legacy",server_name:e,server_desc:"",server_region:"APAC",server_tags:["SS13"],public_url:"",hub_url:"",hub_public_key:"",admin_token:"",auto_start:!0,auto_restart:!0,extra_args:[],extra_env:{},build_command:[],test_merges:[],resolved_worktree_dir:"worktrees/"+t,webhook_path:"/api/v1/instances/"+t+"/webhook",runtime:{state:"stopped",git_commit:"8b27a4f",previous_commit:"a65d7bc",git_dirty:!1,pending_deploy:!1,crash_count:0}}}var xe=Fr("nova-sector","NovaSector");xe.runtime.state="running";xe.runtime.started_at_ms=Date.now()-724e4;xe.runtime.last_pull_at_ms=Date.now()-26e4;xe.runtime.deployment={phase:"active",last_success_ms:xe.runtime.started_at_ms,active_sha256:"abc4a1bdef",previous_sha256:"9c616ff240",rollback_count:0};xe.test_merges.push({pr_number:516,title:"Engineering shuttle lighting",enabled:!0,commit_sha:"2dc8a91",last_status:"merged",last_message:"Fast-forward"});var it=[xe],st=new Map,er=new Set,xt={round_id:"42",map_name:"MetaStation",duration_ms:382e4,size_bytes:34078720,markers_count:3,kind:"visual",status:"final",path:"data/replays/42.dmrec"},Wr={kind:"visual",status:"partial",round_id:"43",map_name:"Delta",size_bytes:131072,path:"data/replays/.pending/43.dmrec.partial"},Yt={...Wr,status:"recovered",path:"data/replays/.recovered/43.recovered.dmrec",name:"43.recovered.dmrec",duration_ms:25e3},Ot=!1,qr=new Map([[xe.id,[{id:"1",captured_unix_ms:Date.now()-45e3,tick:139800,spike_ms:99,budget_ms:50,trigger_reason:"lag_spike",client_count:26}]]]),Qt=1;function ta(t){let e=Math.floor((Date.now()-(t.runtime.started_at_ms??Date.now()))/1e3),r=t.runtime.state==="running";t.runtime.telemetry={raw_status:{next_round_standby:er.has(t.id)},online:r,ready:r,phase:r?"playing":"offline",players:r?26+Math.round(3*Math.sin(e/33)):0,tick:r?e*20:0,tick_lag_ms:r?+(12.5+2*Math.sin(e/8)).toFixed(2):0,uptime_secs:r?e:0,boot:1,world_name:t.name,sampled_at_ms:Date.now(),save_warnings:0,runtime_errors:0,round:r?{first_view_ms:870,fast_init:{ticks:42,overruns:1,max_ms:56,input_wait_ms:0},first:{ticks:1200,overruns:6,max_ms:62,input_wait_ms:26},second:{ticks:1200,overruns:0,max_ms:20,input_wait_ms:7},steady:{ticks:122500,overruns:0,max_ms:13.4,input_wait_ms:6.5}}:void 0}}var Vr=new Map,ra=[`{
  "defines": ["CBT"],
  "hot_reload": true
}
`,`SERVERNAME NovaSector
ALLOW_WEBCLIENT
`,`VOTE_DELAY 60
`,`preview_admin = Host
`,`Welcome aboard NovaSector.
`],Xt=new Map;function kt(t){return Xt.has(t)||Xt.set(t,{files:new Set(_t),folders:new Set(["config/title_music"])}),Xt.get(t)}var Zt=(t,e)=>Vr.get(t+"/"+e)??ra[_t.indexOf(e)]??"";function na(t,e){return e?Object.entries(JSON.parse(t)).map(([r,n],o)=>({line:o+1,key:r,value:typeof n=="string"?n:JSON.stringify(n),kind:typeof n,comment:""})):t.trimEnd().split(`
`).map((r,n)=>{let[o,...a]=r.split(/\s+/);return{line:n+1,key:o,value:a.join(" "),kind:o?o.startsWith("#")?"comment":"string":"blank",comment:r.slice(1)}})}var Hr={enabled:!0,watch:!0,watch_client:!0,interval_ms:500,configured_interval_ms:500,watched_files:148,rsc_rev:12,skin_rev:3,client_rev:7,reload_count:6,failed_reload_count:0,last_reload_ms:18,last_changed_files:["code/modules/shuttle/engine.dm"],recompiled_procs:["/obj/machinery/shuttle/engine/process"],total_procs_reloaded:14,total_assets_reloaded:3,errors:[]},lt=new Map,aa={ticks:{count:120,mean_ms:12.8},phases_ms:{vm:71,gc:8,view:16,input:4,hot_reload:1},top_procs:[{name:"/datum/controller/master/Loop",calls:120,self_ms:520,total_ms:780,share_pct:54},{name:"/datum/controller/subsystem/atmos/fire",calls:60,self_ms:310,total_ms:385,share_pct:32}],top_natives:[{name:"view",calls:2160,total_ms:48,share_pct:62},{name:"get_dist",calls:5490,total_ms:16,share_pct:21}]},$r=(t,{method:e="GET",query:r={},body:n={}})=>{let o=n;if(t.startsWith("atelier/"))return zr(t.slice(8),r,o);if(t==="instances"){if(e==="POST"){let i=Object.assign(Fr("preview-"+ ++Qt,String(o.name)),o);return it.push(i),i}return it.forEach(ta),structuredClone(it)}if(t.startsWith("dev/")){if(t==="dev/replays")return[xt,Ot?Yt:Wr,{kind:"deterministic",status:"final",path:"audit.dmreplay",size_bytes:2048}];if(t==="dev/replays/verify")return{passed:!0,elapsed_ms:47,exit_code:0,stderr:"[demo] 40 checkpoints"};let i=String(r.instance??o.instance_id??xe.id);lt.has(i)||lt.set(i,{hot:structuredClone(Hr),active:!1});let h=lt.get(i);if(t.endsWith("toolchain"))return Object.fromEntries(["dmrun-lsp","dmrun-dap","dmrun-pack","./dm"].map(d=>[d,{available:!0}]));if(t.endsWith("hot-reload"))return e==="POST"&&(h.hot.reload_count++,h.hot.total_procs_reloaded++,h.hot.rsc_rev++),h.hot;if(t.endsWith("/start")&&(h.active=!0),t.endsWith("/stop")&&(h.active=!1),r.format==="chrome")return{traceEvents:[{ph:"X",name:"world.tick",pid:1,tid:1,ts:0,dur:12800}]};if(t.includes("/profile/"))return{...aa,active:h.active}}let[,a,...l]=t.split("/"),s=l.join("/"),c=it.find(i=>i.id===decodeURIComponent(a));if(!c)throw Error(qe("missing"));if(l[0]==="incidents"){let i=qr.get(a)??[];if(!l[1])return i.slice();if(l[1]==="capture"&&e==="POST")return i.unshift({id:String(++Qt),captured_unix_ms:Date.now(),tick:c.runtime.telemetry?.tick??0,spike_ms:99,budget_ms:50,trigger_reason:"manual",client_count:26}),qr.set(a,i),{ok:!0};let h=i.find(d=>d.id===l[1]);if(!h)throw Error(qe("missing"));return{manifest:h,ticks:[{tick:h.tick-1,vm_ms:22,gc_ms:1,view_ms:9,input_ms:0},{tick:h.tick,vm_ms:71,gc_ms:8,view_ms:16,input_ms:4}],heap_summary:{total_objs:24910,live_lists:1506,gc_pending:47,gc_collecting:9,top_types:[["/turf/open/floor",10481],["/obj/item",3245]]},stacks_folded:`tick;vm;/mob/Life 52000
tick;vm;/datum/controller/subsystem/atmos/fire 19000`}}if(s==="replay/recover"&&e==="POST"){let i=!Ot&&c===xe;return i&&(Ot=!0),{recovered:i?[{name:Yt.name,incomplete:!0,discarded_tail_bytes:38}]:[],skipped:0,errors:[]}}if(s==="replays")return[xt];if(/^replay\/(archives|config|delete)$/.test(s)){let i=c._rc??={enabled:!0,record_hz:5,keyframe_secs:15,max_disk_mib:4096,max_rounds:50,publish_after_round_end:!0,include_chat:!0,include_statpanel:!0};s==="replay/config"&&e==="POST"&&Object.assign(i,o);let h={archive_count:1,archive_bytes:xt.size_bytes,pending_count:0,pending_bytes:0,total_bytes:xt.size_bytes,max_disk_mib:i.max_disk_mib,max_rounds:i.max_rounds,disk_available_bytes:336e9};return s==="replay/archives"?{items:[{...xt,published:i.publish_after_round_end}],storage:h,config:i}:s==="replay/delete"?{deleted:!0,id:o.id,storage:h}:{recording:st.has(a),ticks:0,bytes:0,config:i,storage:h}}if(s.startsWith("hot-reload/")){let i=lt.get(a)??(lt.set(a,{hot:structuredClone(Hr),active:!1}),lt.get(a));return s==="hot-reload/config"&&e==="POST"?Object.assign(i.hot,o):s==="hot-reload/trigger"?i.hot.reload_count++:s==="hot-reload/reload-client"&&i.hot.client_rev++,{...i.hot,enabled:c.hot_reload}}if(s==="prewarm-next-round"&&er.add(a),s==="replay/start"&&st.set(a,Date.now()),s==="replay/stop"&&st.delete(a),s==="replay/status"){let i=Math.floor((Date.now()-(st.get(a)??Date.now()))/50);return{recording:st.has(a),ticks:i,bytes:i*128,recovered:Ot&&c===xe?[Yt]:[]}}if(!s)return e==="DELETE"?it.splice(it.indexOf(c),1):e==="PUT"&&Object.assign(c,o),c;if(["start","restart","stop"].includes(s)){er.delete(a),st.delete(a);let i=c.runtime.deployment;s==="start"&&i?.phase==="prepared_offline"&&(c.runtime.previous_commit=c.runtime.git_commit,c.runtime.git_commit=i.candidate_commit,c.runtime.deployment={...i,phase:"active",candidate_commit:void 0,last_success_ms:Date.now()}),c.runtime.state=s==="stop"?"stopped":"running",c.runtime.started_at_ms=Date.now(),c.runtime.pending_deploy=!1}else if(s==="deploy"&&c.runtime.state==="stopped"&&o.mode==="manual")c.runtime.deployment={rollback_count:0,...c.runtime.deployment,phase:"prepared_offline",blocked:void 0,candidate_commit:"f41d313"};else if(s==="deploy-round-end"||s==="cancel-deploy"){let i=s==="deploy-round-end";c.runtime.pending_deploy=i,c.runtime.deployment={rollback_count:0,...c.runtime.deployment,phase:i?"waiting":"cancelled",blocked:i?"players":void 0,candidate_commit:i?"f41d313":void 0}}else if(s==="git/sync"||s==="git/rollback"){let i=c.runtime,h=i.git_commit;return i.git_commit=s.endsWith("sync")?(++Qt*745693).toString(16).padStart(7,"0"):i.previous_commit,i.previous_commit=h,i.last_pull_at_ms=Date.now(),c.test_merges.filter(d=>d.enabled).forEach(d=>{d.last_status="merged",d.commit_sha=i.git_commit}),{commit:i.git_commit,previous_commit:h,branch:c.branch,changed_files:["code/world.dm"],message:qe("done"),has_conflicts:!1}}else if(s.startsWith("test-merges")){let i=Number(l[1]??o.pr_number),h=c.test_merges.find(d=>d.pr_number===i);if(e==="DELETE"&&h)c.test_merges.splice(c.test_merges.indexOf(h),1);else if(e==="PATCH"&&h)Object.assign(h,o);else{if(h)throw Error(qe("duplicate"));c.test_merges.push({pr_number:i,title:String(o.title??""),enabled:!0,last_status:"pending",last_message:""})}}else if(s==="configs"){let{files:i,folders:h}=kt(a);return{files:[...i].map(d=>({path:d,exists:!0,writable:!0,size_bytes:new Blob([Zt(a,d)]).size})),folders:[...h]}}else{if(s==="configs/folder")return kt(a).folders[e==="DELETE"?"delete":"add"](String(r.path)),{ok:!0};if(s==="configs/upload")return kt(a).files.add(String(r.path)),{ok:!0};if(s==="configs/download")return new Blob([Zt(a,String(r.path))]);if(s==="configs/file"&&e==="DELETE")return kt(a).files.delete(String(r.path)),{ok:!0};if(s==="configs/file"){let i=String(r.path??o.path),h=a+"/"+i,d=i.endsWith(".json"),p=String(o.raw??Zt(a,i)),m={path:i,raw:p,entries:na(p,d),format:d?"json":"ss13_txt",size_bytes:new TextEncoder().encode(p).length,modified_ms:Date.now()};return e==="PUT"?(Vr.set(h,p),kt(a).files.add(i),{...m,backup_path:"backups/"+h+".bak"}):m}else if(s==="logs")return[{ts:Date.now(),stream:"stdout",line:"[world] NovaSector station initialized"},{ts:Date.now(),stream:"runtime.log",line:"[INFO] Round controller ready"}]}return c};var oa={title:["权限、多令牌与审计日志","Access Tokens & Audit Log"],identity:["当前登录身份","Current Session Identity"],roleOwner:["服主 (Owner)","Owner"],roleOperator:["运维 / 副服主 (Operator)","Operator"],roleModerator:["管理 / 巡查 (Moderator)","Moderator"],roleDeveloper:["开发 / 美工 (Developer)","Developer"],roleViewer:["只读观察 (Viewer)","Viewer"],descOwner:["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。","Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],descOperator:["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。","Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],descModerator:["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。","Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],descDeveloper:["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。","Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],descViewer:["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。","Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],issueTitle:["签发新访问令牌","Issue New Access Token"],label:["令牌名称 / 成员备注","Token label / member"],labelPh:["例如：副服主-小明 / 巡查组-回放","e.g. Co-Host Alice / Mod Team"],role:["角色权限","Role"],expiry:["有效期（小时，0 = 永不过期）","Expiration (hours, 0 = never)"],expNever:["永不过期","Never expires"],exp24h:["24 小时","24 hours"],exp7d:["7 天","7 days"],exp30d:["30 天","30 days"],exp90d:["90 天","90 days"],scope:["实例访问范围（不勾选 = 全部实例）","Instance scope (unchecked = all instances)"],allInstances:["全部实例","All instances"],issueBtn:["生成令牌","Generate Token"],secretTitle:["新令牌已生成（仅展示这一次，请立即复制保存）","Token Created (Shown Once — Copy Now)"],tokenSecret:["访问令牌 (Token)","Access Token"],directLogin:["网页一键直登链接","One-Click Web Login URL"],clientHint:["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。","Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],dismiss:["我已保存","Done"],tokensTitle:["已签发令牌列表","Issued Access Tokens"],emptyTokens:["尚未签发子令牌。当前仅使用主服主令牌（root）。","No scoped tokens issued yet. Only the master root token is active."],statusActive:["有效","Active"],statusRevoked:["已吊销","Revoked"],statusExpired:["已过期","Expired"],rotate:["轮换密钥","Rotate"],revoke:["吊销","Revoke"],restore:["恢复启用","Re-enable"],remove:["删除","Delete"],confirmRevoke:["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。","Revoke token '{label}' immediately? Existing sessions using it will be blocked."],confirmRotate:["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。","Rotate secret for '{label}'? The previous token will stop working immediately."],confirmDelete:["确定永久删除令牌记录「{label}」吗？","Permanently delete token record '{label}'?"],usageInfo:["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}","{n} uses · last IP: {ip} · last used: {at}"],neverUsed:["尚未使用","Never used"],expiresAt:["到期: {at}","Expires: {at}"],auditTitle:["操作审计日志","Audit Log"],auditEmpty:["暂无符合条件的审计记录。","No matching audit entries."],filterRole:["按角色筛选","Role"],filterInst:["按实例筛选","Instance"],filterQuery:["搜索操作 / 人员 / 路径","Search action / actor / path"],allRoles:["全部角色","All roles"],noAccess:["当前角色无权查看令牌或审计日志。","Your role does not have access to tokens or audit logs."],demoNote:["演示模式下权限管理为本地模拟预览。","Access control is read-only in demo mode."],copied:["已复制到剪贴板","Copied to clipboard"]};function j(t,e){let r=oa[t];if(!r)return u(t,e);let o=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return e?o.replace(/\{(\w+)\}/g,(a,l)=>String(e[l]??a)):o}var Gr=["owner","operator","moderator","developer","viewer"];function ct(t){switch(t){case"owner":return j("roleOwner");case"operator":return j("roleOperator");case"moderator":return j("roleModerator");case"developer":return j("roleDeveloper");case"viewer":return j("roleViewer");default:return t||"—"}}function tr(t){let e="desc"+t.slice(0,1).toUpperCase()+t.slice(1);return j(e)}function It(t){return t==="owner"||t==="operator"?"ok":t==="moderator"||t==="developer"?"amber":""}function rr(t){if(!t)return"—";try{return new Date(t).toLocaleString()}catch{return String(t)}}function Kr(t){let e=t.can("manage_access"),r=t.can("view_audit"),n=G();t.root.append(n);let o=t.info.principal;if(o){let p=o.allowed_instances?.length?o.allowed_instances.join(", "):j("allInstances");n.append(J("",P(f("h2","",j("identity")),H(ct(o.role),It(o.role)),O(o.label+" ("+o.token_id+")")),A(tr(o.role)),P(A(j("scope").split("（")[0]+":"),O(p))))}if(!e&&!r){n.append(J("",A(j("noAccess"))));return}if(S.demo){n.append(J("",A(j("demoNote"))));return}let a=f("div","access-reveal-wrap");a.hidden=!0,n.append(a);function l(p,m){let b=`${location.origin+location.pathname}?token=${encodeURIComponent(p)}`,v=Q(p);v.readOnly=!0;let _=Q(b);_.readOnly=!0,a.hidden=!1,a.replaceChildren(f("section","panel access-secret-card",P(f("strong","",j("secretTitle")),H(ct(m.role),It(m.role)),O(m.label)),W(j("tokenSecret"),P(v,K(u("copy"),()=>{Ge(p),F(j("copied"))},"primary"))),W(j("directLogin"),P(_,K(u("copy"),()=>{Ge(b),F(j("copied"))}))),A(j("clientHint")),P(K(j("dismiss"),()=>{a.hidden=!0,a.replaceChildren()})))),a.scrollIntoView({behavior:"smooth",block:"nearest"})}if(e){let p=Q();p.placeholder=j("labelPh"),p.maxLength=80;let m=oe(Gr.map(T=>[T,ct(T)]),"operator"),g=A(tr(m.value));m.onchange=()=>{g.textContent=tr(m.value)};let b=ne(720,0);b.step="1";let v=new Set,_=P();for(let T of t.instances){let k=Q("","checkbox");k.onchange=()=>{k.checked?v.add(T.id):v.delete(T.id)},_.append(f("label","check",k,`${T.name} (${T.id})`))}t.instances.length||_.append(A(j("allInstances")));let M=G(),w=K(j("issueBtn"),async()=>{let T=p.value.trim();if(!T){p.focus();return}let k=Math.max(0,Math.round(Number(b.value)||0)),y=await S.request("access/tokens",{method:"POST",body:{label:T,role:m.value,allowed_instances:[...v],expires_in_hours:k>0?k:null},signal:t.signal});p.value="",l(y.token,y.record),F(u("done")),await x(),r&&await d()},"primary");n.append(f("div","access-grid",J("",f("h3","",j("issueTitle")),ye(f("label","field",f("span","",j("label")),p),f("label","field",f("span","",j("role")),m),f("label","field",f("span","",j("expiry")),b)),g,f("div","field",f("span","",j("scope")),_),P(w)),J("",f("div","row panel-head",f("h3","",j("tokensTitle")),N("refresh",x,"text-btn")),M)));async function x(){let T=await S.request("access/tokens",{signal:t.signal});if(t.signal.aborted)return;let k=T.tokens??[];if(!k.length){M.replaceChildren(A(j("emptyTokens")));return}M.replaceChildren(...k.map(y=>{let q=y.status==="active"?"statusActive":y.status==="revoked"?"statusRevoked":"statusExpired",L=y.status==="active"?"ok":y.status==="revoked"?"bad":"amber",Y=y.allowed_instances.length?y.allowed_instances.join(", "):j("allInstances"),de=y.use_count>0?j("usageInfo",{n:y.use_count,ip:y.last_used_ip||"—",at:rr(y.last_used_at_ms)}):j("neverUsed"),D=y.expires_at_ms?j("expiresAt",{at:rr(y.expires_at_ms)}):j("expNever"),U=K(j("rotate"),async()=>{if(!await ce(j("confirmRotate",{label:y.label}),{signal:t.signal}))return;let le=await S.request("access/tokens/"+encodeURIComponent(y.id)+"/rotate",{method:"POST",signal:t.signal});l(le.token,le.record),F(u("done")),await x(),r&&await d()}),ee=y.revoked?K(j("restore"),async()=>{await S.request("access/tokens/"+encodeURIComponent(y.id),{method:"PATCH",body:{revoked:!1},signal:t.signal}),F(u("done")),await x(),r&&await d()}):K(j("revoke"),async()=>{await ce(j("confirmRevoke",{label:y.label}),{danger:!0,signal:t.signal})&&(await S.request("access/tokens/"+encodeURIComponent(y.id)+"/revoke",{method:"POST",signal:t.signal}),F(u("done")),await x(),r&&await d())},"danger"),ie=K(j("remove"),async()=>{await ce(j("confirmDelete",{label:y.label}),{danger:!0,signal:t.signal})&&(await S.request("access/tokens/"+encodeURIComponent(y.id),{method:"DELETE",signal:t.signal}),F(u("done")),await x(),r&&await d())},"text-btn");return f("div","record access-token-row",P(f("strong","",y.label),H(ct(y.role),It(y.role)),H(j(q),L),O(y.token_prefix),O(Y)),A(`${de} · ${D}`),P(U,ee,ie))}))}$(x)}let s=f("div","stack audit-scroll"),c=oe([["",j("allRoles")],...Gr.map(p=>[p,ct(p)])],""),i=oe([["",j("allInstances")],...t.instances.map(p=>[p.id,p.name])],""),h=Q("","search");h.placeholder=j("filterQuery");async function d(){if(!r)return;let p=await S.request("access/audit",{query:{limit:150,role:c.value||void 0,instance:i.value||void 0,action:h.value.trim()||void 0},signal:t.signal});if(t.signal.aborted)return;let m=p.entries??[];if(!m.length){s.replaceChildren(A(j("auditEmpty")));return}s.replaceChildren(...m.map(g=>{let b=g.status>=500?"bad":g.status===403?"amber":g.status>=400?"bad":"ok";return f("div","audit-row",P(O(rr(g.ts_ms)),H(String(g.status),b),H(ct(g.role),It(g.role)),f("strong","",g.actor_label),O(g.ip),O(`${g.method} ${g.action}`),g.instance_id&&H(g.instance_id)),A(g.path+(g.detail?` — ${g.detail}`:"")))}))}r&&(c.onchange=()=>$(d),i.onchange=()=>$(d),h.onkeydown=p=>{p.key==="Enter"&&$(d)},n.append(J("",f("div","row panel-head",f("h3","",j("auditTitle")),N("refresh",d,"text-btn")),f("div","form-grid-3",f("label","field",f("span","",j("filterRole")),c),f("label","field",f("span","",j("filterInst")),i),f("label","field",f("span","",j("filterQuery")),h)),s)),$(d))}function dt(t){let e=t.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(e)&&!/^[a-z]:/i.test(e))return e;let r=e.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(r.startsWith("//")?"/":"")+r.replace(/\/{2,}/g,"/")}function Jr(t,e){let r=Q("icons/new.dmi"),n=Q("idle"),o=ne(32,1,512),a=ne(32,1,512),l=oe(["1","4","8"]),s=ne(1,1,128);r.required=o.required=a.required=s.required=!0,r.pattern=".+\\.[dD][mM][iI]";let c=Ae("newDmi",at("create",[W("path",r),W("stateName",n),ye(W("width",o),W("height",a),W("dirs",l),W("frames",s))],async()=>{if(o.valueAsNumber*a.valueAsNumber*Number(l.value)*s.valueAsNumber>16777216)throw Error(u("invalid"));let i=dt(r.value);if((await S.request("atelier/dmi/tree",{query:{q:i,limit:500},wrap:"files",signal:e})).some(d=>dt(d.path).toLowerCase()===i.toLowerCase()))throw Error(u("duplicate"));await S.request("atelier/dmi/create",{method:"POST",signal:e,body:{path:i,width:o.valueAsNumber,height:a.valueAsNumber,initial_state:n.value,dirs:Number(l.value),frames:s.valueAsNumber}}),c.close(),await t(i)}))}var ia=[2],sa=[2,1,4,8],la=[2,1,4,8,6,10,5,9];function Ut(t){return t===8?la:t===4?sa:ia}function nr(t,e,r,n){return{x:t%e*r,y:Math.floor(t/e)*n,width:r,height:n}}function ar(t,e,r){let n=Array.from({length:t},(o,a)=>a);return r&&n.push(...n.slice(1,-1).reverse()),n.map(o=>({frame:o,ms:(e[o]>0?e[o]:1)*100}))}function or(t,e,r,n,o,a){if(n<0||n>=e||o<0||o>=r)return 0;let l=o*e+n,s=t.slice(l*4,l*4+4);if(s.every((d,p)=>d===a[p]))return 0;let c=[l];t.set(a,l*4);let i=0;function h(d){s.every((p,m)=>p===t[d*4+m])&&(t.set(a,d*4),c.push(d))}for(;c.length;){let d=c.pop();i++,d%e&&h(d-1),d%e<e-1&&h(d+1),d>=e&&h(d-e),d<e*(r-1)&&h(d+e)}return i}function Yr(t,e,r,n){let o=[],a=Math.abs(r-t),l=-Math.abs(n-e),s=Math.sign(r-t),c=Math.sign(n-e),i=a+l;for(;;){if(o.push([t,e]),t===r&&e===n)return o;let h=i*2;h>=l&&(i+=l,t+=s),h<=a&&(i+=a,e+=c)}}var Nt=class{past=[];future=[];limit=30;get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(e){this.past.push(e),this.past.length>this.limit&&this.past.shift(),this.future=[]}undo(e){if(this.past.length)return this.future.push(e),this.past.pop()}redo(e){if(this.future.length)return this.past.push(e),this.future.pop()}};function Qr(t,e,r,n){let o=(a,l)=>Math.max(0,Math.min(l-1,Math.floor(a*l)));return{x:1+o(t,r),y:n-o(e,n)}}function Xr(t,e,r,n){return{left:100*(t-.5)/r,top:100*(n-e+.5)/n}}function Zr(t,e){let r=t?t.split(`
`):[],n=e?e.split(`
`):[],o=[],a=0,l=0,s=r.length,c=n.length;for(;a<s&&l<c&&r[a]===n[l];)o.push({kind:"same",text:r[a++]}),l++;for(;s>a&&c>l&&r[s-1]===n[c-1];)s--,c--;let i=s-a,h=c-l,d=h+1,p=a,m=l,g=i*h<=1e6?new Uint32Array((i+1)*d):null;if(g)for(let b=i-1;b>=0;b--)for(let v=h-1;v>=0;v--){let _=b*d+v;g[_]=r[p+b]===n[m+v]?1+g[_+d+1]:Math.max(g[_+1],g[_+d])}for(;a<s||l<c;){let b=(a-p)*d+l-m;a<s&&l<c&&r[a]===n[l]?(o.push({kind:"same",text:r[a++]}),l++):a<s&&(l===c||!g||g[b+d]>=g[b+1])?o.push({kind:"remove",text:r[a++]}):o.push({kind:"add",text:n[l++]})}for(;a<r.length;a++)o.push({kind:"same",text:r[a]});return o}function tn(t,e,r){let{x:n,y:o,width:a,height:l}=nr(r,t.cols,t.width,t.height),s=new Uint8ClampedArray(a*l*4);for(let c=0;c<l;c++){let i=((o+c)*e.width+n)*4;s.set(e.data.subarray(i,i+a*4),c*a*4)}return{data:s,width:a,height:l}}function rn(t,e,r,n){let{x:o,y:a,width:l,height:s}=nr(r,t.cols,t.width,t.height);for(let c=0;c<s;c++)e.data.set(n.data.subarray(c*l*4,(c+1)*l*4),((a+c)*e.width+o)*4)}var en=16384,ca=65536;function nn(t,e){let r=0,n=e.map(l=>{let s=r;return r+=l.dirs*l.frames,{...l,first_slot:s}}),o=ir(t,r),a=Math.ceil(r/o);if(!o)throw RangeError("Too many frames for one file");return{...t,states:n,cols:o,rows:a,sheet_width:o*t.width,sheet_height:a*t.height}}function ir(t,e){let r=Math.ceil(e/Math.floor(en/t.height)),n=Math.max(r,Math.min(Math.max(1,t.cols),e));return e>ca||n*t.width>en?0:n}var da=64<<20,jt=class{width;height;blank;history=new Nt;states;saved;at={state:0,dir:0,frame:0};sheet;lastId=0;constructor(e,r){this.sheet=e,this.width=e.width,this.height=e.height,this.blank=new Uint8ClampedArray(this.width*this.height*4),this.states=this.saved=e.states.map(({first_slot:n,...o})=>({...o,id:this.newId(),cells:Array.from({length:o.dirs*o.frames},(a,l)=>tn(e,r,n+l).data)}))}newId(){return++this.lastId}get state(){return this.states[this.at.state]}get dirty(){return this.states!==this.saved}cell(e=this.at.frame,r=this.at.dir){return this.state.cells[e*this.state.dirs+r]}begin(e=this.at){this.history.push({states:this.states,at:this.at,then:e})}draw(e){let{frame:r,dir:n}=this.at,{state:o}=this,a=[...o.cells];a[r*o.dirs+n]=e,this.states=an(this.states,this.at.state,{...o,cells:a})}change(e,r={}){let n=on(e,{...this.at,...r});this.begin(n),this.states=e,this.at=n}changeState(e,r){this.change(an(this.states,this.at.state,e),r)}addState(e,r=this.states.length){this.change([...this.states.slice(0,r),e,...this.states.slice(r)],{state:r,dir:0,frame:0})}removeState(e){this.change(this.states.filter((r,n)=>n!==e),{state:Math.min(e,this.states.length-2),dir:0,frame:0})}select(e){this.at=on(this.states,{...this.at,...e})}travel(e){let{history:r}=this,n=e?r.redoTarget:r.undoTarget;if(!n)return!1;let o={states:this.states,at:n.then,then:n.at};return e?r.redo(o):r.undo(o),this.states=n.states,this.at=n.at,!0}allowLongHistory(){this.history.limit=Math.max(30,Math.min(200,Math.floor(da/this.blank.length)))}isChanged(e){return this.dirty&&!this.savedStates().has(e)}isCellChanged(e,r){if(!this.isChanged(e))return!1;let n=this.saved.find(({id:o})=>o===e.id);return n?.dirs!==e.dirs||n.cells[r]!==e.cells[r]}fits(e){return ir(this.sheet,e.reduce((r,{dirs:n,frames:o})=>r+n*o,0))>0}laidOut(){return nn(this.sheet,this.states.map(({dirs:e,frames:r,name:n,delays:o,rewind:a,loop_count:l,movement:s,hotspot:c})=>({dirs:e,frames:r,name:n,delays:o,rewind:a,loop_count:l,movement:s,hotspot:c,first_slot:0})))}pack(){let e=this.laidOut(),r={width:e.sheet_width,height:e.sheet_height,data:new Uint8ClampedArray(e.sheet_width*e.sheet_height*4)};for(let[n,{cells:o}]of this.states.entries())for(let[a,l]of o.entries())rn(e,r,e.states[n].first_slot+a,{width:this.width,height:this.height,data:l});return{sheet:e,pixels:r}}savedSet;savedStates(){return this.savedSet?.of!==this.saved&&(this.savedSet={of:this.saved,items:new Set(this.saved)}),this.savedSet.items}};function an(t,e,r){return t.map((n,o)=>o===e?r:n)}function on(t,e){let r=Math.max(0,Math.min(e.state,t.length-1)),{dirs:n,frames:o}=t[r]??{dirs:1,frames:1};return{state:r,dir:Math.max(0,Math.min(e.dir,n-1)),frame:Math.max(0,Math.min(e.frame,o-1))}}function sn({width:t,height:e,states:r}){let n=["# BEGIN DMI","version = 4.0",`	width = ${t}`,`	height = ${e}`];for(let{name:o,dirs:a,frames:l,delays:s,loop_count:c,rewind:i,movement:h,hotspot:d}of r)n.push(`state = "${o.replace(/["\\]/g,"\\$&")}"`,`	dirs = ${a}`,`	frames = ${l}`),l>1&&n.push(`	delay = ${Array.from({length:l},(p,m)=>+(s[m]??s.at(-1)??1).toFixed(4)).join(",")}`),c>0&&n.push(`	loop = ${c}`),i&&n.push("	rewind = 1"),h&&n.push("	movement = 1"),d&&n.push(`	hotspot = ${d.join(",")},1`);return[...n,"# END DMI",""].join(`
`)}var cn=[137,80,78,71,13,10,26,10],dn={0:1,2:3,3:1,4:2,6:4},pa=[[0,0,8,8],[4,0,8,8],[0,4,4,8],[2,0,4,4],[0,2,2,4],[1,0,2,2],[0,1,1,2]],lr=()=>typeof CompressionStream=="function"&&typeof DecompressionStream=="function";async function pn(t){if(!cn.every((v,_)=>t[_]===v))throw Error("Not a PNG");let e=new DataView(t.buffer,t.byteOffset,t.byteLength),r=[],n,o,a;for(let v=8;v+12<=t.length;){let _=e.getUint32(v),M=String.fromCharCode(...t.subarray(v+4,v+8)),w=t.subarray(v+8,v+8+_);if(M==="IHDR")n=w;else if(M==="PLTE")o=w;else if(M==="tRNS")a=w;else if(M==="IDAT")r.push(w);else if(M==="IEND")break;v+=_+12}if(!n||!r.length)throw Error("Damaged PNG");let l=e.getUint32(16),s=e.getUint32(20),[c,i,,,h]=n.subarray(8),d=await sr(r,new DecompressionStream("deflate")),p=new Uint8ClampedArray(l*s*4),m=c*dn[i],g=ua(p,c,i,o,a),b=0;for(let[v,_,M,w]of h?pa:[[0,0,1,1]]){let x=Math.ceil((l-v)/M),T=Math.ceil((s-_)/w);if(x<=0||T<=0)continue;let k=Math.ceil(x*m/8);ma(d,b,k,T,Math.max(1,m>>3));for(let y=0;y<T;y++){let q=d.subarray(b+1,b+1+k),L=(_+y*w)*l;for(let Y=0;Y<x;Y++)g(q,Y,(L+v+Y*M)*4);b+=k+1}}return{width:l,height:s,data:p}}async function cr({width:t,height:e,data:r},n){let o=new Uint8Array(13),a=new DataView(o.buffer);a.setUint32(0,t),a.setUint32(4,e),o.set([8,6],8);let l=[new Uint8Array(cn),Bt("IHDR",o)];if(n!==void 0){let s=await sr([new TextEncoder().encode(n)],new CompressionStream("deflate"));l.push(Bt("zTXt",ln([new TextEncoder().encode("Description\0\0"),s])))}return l.push(Bt("IDAT",await sr([ha(t,e,r)],new CompressionStream("deflate"))),Bt("IEND",new Uint8Array)),ln(l)}function un(t){let e="";for(let r=0;r<t.length;r+=32768)e+=String.fromCharCode(...t.subarray(r,r+32768));return btoa(e)}function ua(t,e,r,n,o){let a=e===16?2:1,l=dn[r],s=e<8?255/((1<<e)-1):1,c=o&&(r===0||r===2)?[0,2,4].slice(0,l).map(d=>o[d]<<8|o[d+1]):void 0,i=(d,p)=>d[p*e>>3]>>8-e-p*e%8&(1<<e)-1,h=(d,p)=>a===2?d[p]<<8|d[p+1]:d[p];return(d,p,m)=>{if(r===3){let _=e<8?i(d,p):d[p];for(let M=0;M<3;M++)t[m+M]=n?.[_*3+M]??0;t[m+3]=o?.[_]??255;return}let g=p*l*a,b=l<3;if(e<8)t[m]=t[m+1]=t[m+2]=i(d,p)*s;else for(let _=0;_<3;_++)t[m+_]=d[g+(b?0:_*a)];let v=c?.every((_,M)=>_===(e<8?i(d,p):h(d,g+M*a)));t[m+3]=r&4?d[g+(l-1)*a]:v?0:255}}function ma(t,e,r,n,o){for(let a=0;a<n;a++){let l=e+a*(r+1),s=t[l];if(s>4)throw Error("Damaged PNG");if(s)for(let c=1;c<=r;c++){let i=c>o?t[l+c-o]:0,h=a?t[l+c-r-1]:0,d=a&&c>o?t[l+c-r-1-o]:0;t[l+c]+=s===1?i:s===2?h:s===3?i+h>>1:fa(i,h,d)}}}function fa(t,e,r){let n=t+e-r,o=Math.abs(n-t),a=Math.abs(n-e),l=Math.abs(n-r);return o<=a&&o<=l?t:a<=l?e:r}function ha(t,e,r){let n=t*4,o=new Uint8Array((n+1)*e),a=l=>l<128?l:256-l;for(let l=0;l<e;l++){let s=l*n,c=[0,0,0];for(let d=0;d<n;d++){let p=r[s+d];c[0]+=a(p),c[1]+=a(p-(d>3?r[s+d-4]:0)&255),c[2]+=a(p-(l?r[s+d-n]:0)&255)}let i=c.indexOf(Math.min(...c)),h=l*(n+1);o[h]=i;for(let d=0;d<n;d++)o[h+1+d]=r[s+d]-(i===1?d>3?r[s+d-4]:0:i===2&&l?r[s+d-n]:0)}return o}async function sr(t,e){return new Uint8Array(await new Response(new Blob(t).stream().pipeThrough(e)).arrayBuffer())}function ln(t){let e=new Uint8Array(t.reduce((n,o)=>n+o.length,0)),r=0;for(let n of t)e.set(n,r),r+=n.length;return e}function Bt(t,e){let r=new Uint8Array(e.length+12),n=new DataView(r.buffer);n.setUint32(0,e.length);for(let o=0;o<4;o++)r[4+o]=t.charCodeAt(o);return r.set(e,8),n.setUint32(e.length+8,ba(r.subarray(4,e.length+8))),r}var ga=Uint32Array.from({length:256},(t,e)=>{for(let r=0;r<8;r++)e=e&1?3988292384^e>>>1:e>>>1;return e});function ba(t){let e=-1;for(let r of t)e=ga[(e^r)&255]^e>>>8;return(e^-1)>>>0}var zt=class{files=new Map;get(e){return this.files.get(dr(e))}keep(e){this.files.set(dr(e.path),e)}drop(e){this.files.delete(dr(e))}isUnsaved(e){return!!this.get(e)?.doc.dirty}get unsaved(){return[...this.files.values()].filter(({path:e,doc:r})=>r.dirty&&this.isUnsaved(e)).map(({path:e})=>e)}get anyUnsaved(){return[...this.files.values()].some(({doc:e,saving:r})=>e.dirty||!!r)}async open(e,r){let n=this.get(e);if(n&&(n.doc.dirty||n.saving||await pr(e,r)===n.stamp))return n;let o=await ur(e,r);if(n){if(n.doc.dirty||n.saving)return n;o.view=n.view,o.doc.select(n.doc.at)}return this.keep(o),o}async save(e,r){if(e.saving)return e.saving;e.saving=this.write(e,r);try{return await e.saving}finally{e.saving=void 0,S.desk?.changed()}}download({path:e,doc:r}){let n=r.states,{sheet:o,pixels:a}=r.pack();return cr(a,sn(o)).then(l=>{let s=document.createElement("a");s.href=URL.createObjectURL(new Blob([l],{type:"image/png"})),s.download=e.split("/").at(-1),s.click(),setTimeout(()=>URL.revokeObjectURL(s.href),1e4),r.states===n&&F(u("dk_downloaded",{name:s.download}))})}async write(e,r){let{path:n,doc:o}=e,a=n.split("/").at(-1);if(await pr(n)!==e.stamp&&!await ce(u("dk_diskChanged",{name:a}),{danger:!0,confirmLabel:u("dk_overwrite")}))return!1;let l=await mr(n,o,r?.id).catch(s=>{throw s instanceof he&&s.status===413?Error(u("dk_tooLarge",{name:a})):s});return F(u("saved")+" · "+n),e.stamp=await pr(n).catch(()=>e.stamp),r&&await fr(n,l,r),!0}};async function ur(t,e){let[r,n]=await Promise.all([S.request("atelier/dmi/meta",{query:{path:t},signal:e,wrap:"meta"}),mn(t,e)]),o=new jt(r,await ya(n));return e.throwIfAborted(),{path:t,doc:o,stamp:fn(n),view:{zoom:0,x:0,y:0,query:""}}}async function mr(t,e,r,n){let o=e.states,{sheet:a,pixels:l}=e.pack(),s={path:t,width:e.width,height:e.height,states:a.states,png_base64:await va(l),...r!==void 0&&{live_push_target:r}},c=await S.request("atelier/dmi/save",{method:"POST",body:s,signal:n,wrap:"result"});return e.saved=o,c}async function fr(t,{live_push:e},{id:r,name:n},o){try{e||await S.request("dev/hot-reload",{method:"POST",body:{instance_id:r,paths:[t]},signal:o}),F(u("pushSent",{name:n}))}catch(a){throw Error(u("partialPush",{error:String(a)}))}}var dr=t=>(S.demo?"demo:":"live:")+t;async function mn(t,e){if(S.demo)return Uint8Array.from(atob(jr(t).split(",")[1]),n=>n.charCodeAt(0));let r=await fetch(Cr(t,S.token),{signal:e,cache:"no-store",credentials:"same-origin"});if(r.status===401&&S.onUnauthorized(),!r.ok)throw new he(r.status,(await r.json().catch(()=>({}))).error??"HTTP "+r.status);return new Uint8Array(await r.arrayBuffer())}async function pr(t,e){try{return fn(await mn(t,e))}catch(r){if(r instanceof he&&r.status===404)return"";throw r}}function fn(t){let e=2654435769,r=2246822507;for(let n of t)e=Math.imul(e^n,16777619),r=Math.imul(r^n,1540483477)^r>>>13;return[t.length,e>>>0,r>>>0].join()}async function ya(t){if(lr())try{return await pn(t)}catch(n){console.warn(n)}let e=await createImageBitmap(new Blob([t])),r=hn(e.width,e.height);return r.drawImage(e,0,0),r.getImageData(0,0,e.width,e.height)}async function va(t){if(lr())return un(await cr(t));let e=hn(t.width,t.height);return e.putImageData(new ImageData(t.data,t.width,t.height),0,0),e.canvas.toDataURL("image/png").split(",")[1]}function hn(t,e){let r=document.createElement("canvas");return r.width=t,r.height=e,r.getContext("2d")}function gn({data:t,width:e,height:r},{tool:n,color:o,mirror:a},l,s){let c=n==="eraser"?[0,0,0,0]:o;if(n==="fill"){or(t,e,r,s.x,s.y,c),a&&or(t,e,r,e-1-s.x,s.y,c);return}for(let[i,h]of Yr(l.x,l.y,s.x,s.y))t.set(c,(h*e+i)*4),a&&t.set(c,(h*e+e-1-i)*4)}function hr(t,{clientX:e,clientY:r},n,o){let a=t.getBoundingClientRect();return{x:Math.min(n-1,Math.max(0,Math.floor((e-a.left)*n/a.width))),y:Math.min(o-1,Math.max(0,Math.floor((r-a.top)*o/a.height)))}}function bn(t){let e=r=>parseInt(t.slice(r,r+2),16);return[e(1),e(3),e(5),255]}function gr(t,e,r=3){return"#"+Array.from({length:r},(n,o)=>t[e+o].toString(16).padStart(2,"0")).join("")}var yn=S;function vn(t,e,r){return{...t,dirs:e,cells:wa(t.frames,e,(n,o)=>o<t.dirs?t.cells[n*t.dirs+o]:r)}}function wn(t,e,r,n){return{...t,frames:t.frames+1,delays:xn(t.delays,e,0,n),cells:[...t.cells.slice(0,e*t.dirs),...r,...t.cells.slice(e*t.dirs)]}}function _n(t,e){return{...t,frames:t.frames-1,delays:xn(t.delays,e,1),cells:[...t.cells.slice(0,e*t.dirs),...t.cells.slice((e+1)*t.dirs)]}}function wa(t,e,r){return Array.from({length:t*e},(n,o)=>r(Math.floor(o/e),o%e))}function xn(t,e,r,...n){let o=[...t];return o.splice(e,r,...n),o}function qt(t,e){let r=f("canvas");return r.width=t,r.height=e,r.getContext("2d").imageSmoothingEnabled=!1,r}function Je(t,e){t.getContext("2d").putImageData(new ImageData(e,t.width,t.height),0,0)}var kn=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],pt=yn.sprites=new zt;async function Sn(t,e,r,n){let o=pt.isUnsaved(r)?pt.get(r):await ur(r,n),{doc:a}=o,{width:l,height:s}=a,c=R=>a.cell(R),i=()=>{pt.keep(o),h.textContent=r+" *"},h=O(r),d=P(),p=P(),m=G(),g=f("div","frames"),b=qt(l,s),v=f("div","pixel-layers"),_=f("div","pixel-board"),M=qt(l,s),w=qt(l,s),x=f("div","pixel-grid"),T=O("—"),k=G(),y=G(),q=new Map,L=Q(kn[0],"color"),Y=ne(8,1,24);Y.type="range",Y.setAttribute("aria-label",u("zoom"));let de=O("8×"),D=()=>a.state,U="pencil",ee=!1,ie=!1,le=!0,se=!0,ve=0,ke=0,Xe=0,Pe;b.tabIndex=0,b.setAttribute("aria-label",u("editor")),M.setAttribute("aria-label",u("animation"));function Ze(R){a.travel(R)&&(i(),Se())}function Ie(R){U=R;for(let[E,re]of q)re.classList.toggle("selected",E===U),re.setAttribute("aria-pressed",String(E===U))}for(let R of["pencil","eraser","fill","dropper"]){let E=N(R,()=>Ie(R));p.append(E),q.set(R,E)}let ft=_e("mirror",!1,R=>{ee=R});Ie(U),p.append(ft,N("undo",()=>Ze(!1)),N("redo",()=>Ze(!0)));function Fe(){let R=Number(Y.value);v.style.width=l*R+"px",v.style.height=s*R+"px",x.style.backgroundSize=R+"px "+R+"px",x.hidden=!le||R<3,de.textContent=R+"×"}Y.oninput=Fe;let We=255;L.oninput=()=>{We=255},v.append(w,b,x),_.append(v);function Me(R=!1){if(Je(b,c()),w.hidden=!ie||D().frames<2,w.hidden||Je(w,c((a.at.frame+D().frames-1)%D().frames)),R){let E=g.children[a.at.frame]?.querySelector("canvas");E&&Je(E,c())}else for(let[E,re]of Array.from(g.querySelectorAll("canvas")).entries())Je(re,c(E));se||Je(M,c())}function ge(){if(clearTimeout(ke),n.aborted)return;if(!se){Je(M,c());return}let R=ar(D().frames,D().delays,D().rewind),E=R[ve%R.length];Je(M,c(E.frame)),ke=window.setTimeout(()=>{if(ve=(ve+1)%R.length,!ve&&++Xe>=D().loop_count&&D().loop_count>0){se=!1,Ne.textContent=u("play");return}ge()},E.ms)}let Ne=N("stopPlay",()=>{se=!se,Xe=0,Ne.textContent=u(se?"stopPlay":"play"),ge()});n.addEventListener("abort",()=>clearTimeout(ke),{once:!0});function Ue(R){a.changeState(R),i(),Se()}function je(){let R=Q(),E=oe(["1","4","8"]),re=Ae("newState",at("add",[W("stateName",R),W("dirs",E)],()=>{if(a.states.some(pe=>pe.name===R.value))throw Error(u("duplicate"));let{first_slot:fe,...ae}=Lt(R.value,Number(E.value));a.addState({...ae,id:a.newId(),cells:Array(ae.dirs).fill(a.blank)}),i(),Se(),re.close()}))}function Se(){d.replaceChildren(...a.states.map((ae,pe)=>{let be=(ae.name||u("blankState"))+" · "+ae.dirs+"×"+ae.frames,Re=K(be,()=>{a.select({state:pe,dir:0,frame:0}),Se()},pe===a.at.state?"selected":"");return Re.title=be,Re}),N("newState",je));let R=oe(["1","4","8"],String(D().dirs)),E=ne(D().delays[a.at.frame]??1,.01);E.step="any",R.onchange=()=>{Ue(vn(D(),Number(R.value),a.blank))},E.onchange=()=>{if(!E.value||!E.reportValidity())return;let ae=[...D().delays];ae[a.at.frame]=E.valueAsNumber,a.changeState({...D(),delays:ae}),i(),ge()};let re={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};m.replaceChildren(W("dirs",R),P(...Ut(D().dirs).map((ae,pe)=>K(re[ae]+" "+ae,()=>{a.select({dir:pe}),Se()},pe===a.at.dir?"selected":"")))),g.replaceChildren(...Array.from({length:D().frames},(ae,pe)=>{let be=K("",()=>{a.select({frame:pe}),Se()},pe===a.at.frame?"selected":""),Re=qt(l,s);return be.title=u("frame",{n:pe+1}),be.setAttribute("aria-label",be.title),be.append(Re,O(pe+1)),be}));let fe=N("delFrame",()=>Ue(_n(D(),a.at.frame)));fe.disabled=D().frames===1,y.replaceChildren(W("delay",E),_e("rewind",D().rewind,ae=>{a.changeState({...D(),rewind:ae}),i(),ve=0,ge()}),P(N("addFrame",()=>Ue(wn(D(),D().frames,Array(D().dirs).fill(a.blank),1))),fe)),ve=a.at.frame,Xe=0,Me(),ge(),Fe()}function Ve(R,{x:E,y:re}){T.textContent="("+E+", "+re+")  "+gr(R,(re*l+E)*4,4).toUpperCase()}function et(R){if(!Pe)return;let[E,re,fe]=bn(L.value),ae=c().slice();gn({width:l,height:s,data:ae},{tool:U,mirror:ee,color:[E,re,fe,We]},Pe,R),Object.assign(Pe,R),a.draw(ae),Me(!0),Ve(ae,R)}b.onpointerdown=R=>{if(R.button!==0||Pe)return;let E=hr(b,R,l,s),re=c(),fe=(E.y*l+E.x)*4;if(b.focus(),Ve(re,E),U==="dropper"){L.value=gr(re,fe),We=re[fe+3];return}a.begin(),i(),b.setPointerCapture(R.pointerId),Pe={id:R.pointerId,...E},et(E)},b.onpointermove=R=>{let E=hr(b,R,l,s);Pe?.id===R.pointerId&&U!=="fill"?et(E):Ve(c(),E)},b.onlostpointercapture=()=>{Pe=void 0},b.onpointerup=R=>{b.hasPointerCapture(R.pointerId)&&b.releasePointerCapture(R.pointerId)},window.addEventListener("keydown",R=>{if(document.querySelector("dialog[open]")||R.target instanceof Element&&R.target.closest("input,textarea,select,[contenteditable]"))return;let E=R.key.toLowerCase();if(R.ctrlKey||R.metaKey){(E==="z"||E==="y")&&(R.preventDefault(),Ze(E==="y"||R.shiftKey));return}let re={b:"pencil",e:"eraser",g:"fill",i:"dropper"};re[E]&&Ie(re[E]),E==="m"&&ft.querySelector("input").click()},{signal:n}),k.append(M,Ne,g,y);let Ce=t.instances.filter(R=>R.runtime.state==="running"),Be=oe(Ce.map(R=>[R.id,R.name]));async function At(R){let E={id:Be.value,name:Be.selectedOptions[0]?.text},re=await mr(r,a,R?E.id:void 0,n);a.dirty||(pt.drop(r),h.textContent=r),F(u("saved")+" · "+r),R&&await fr(r,re,E,n)}let ze=N("push",()=>At(!0));ze.disabled=!Ce.length;let $e=P(...kn.map(R=>{let E=K("",()=>{L.value=R,We=255},"swatch");return E.style.backgroundColor=R,E.title=u("color")+" "+R,E.setAttribute("aria-label",E.title),E})),ht=J("states",d);t.root.querySelector(".rail")?.append(ht),n.addEventListener("abort",()=>ht.remove(),{once:!0}),e.append(h,f("div","pixel-layout",J("editor",p,_,P(W("zoom",Y),de,_e("grid",!0,R=>{le=R,Fe()}),_e("onion",!1,R=>{ie=R,Me()})),P(W("color",L),$e),T),J("animation",m,k)),P(N("saveDmi",()=>At(!1),"primary"),W("selectInstance",Be),ze)),a.dirty&&(h.textContent+=" *"),Se()}var Cn=(t,e)=>Math.max(1,Math.min(e,t));function Rn(t,e,r,n,o,a){let l=Math.min(o,35),s=Math.min(a,23);return{path:t,z:n,width:l,height:s,x:Cn(e-Math.floor(l/2),o-l+1),y:Cn(r-Math.floor(s/2),a-s+1)}}async function An(t,e,r,n){let o=await S.request("atelier/gags/config",{query:{path:r},wrap:"config",signal:n}),a=oe(o.states.map(w=>[w,w||u("blankState")])),l=oe(Ut(8).map(w=>String(w))),s=oe(["4","8","12"].map(w=>[w,w+"×"]),"8"),c=Q(o.inferred_icon_path??""),i=ne(0),h=f("img","pixel-image"),d=G(),p=A("");h.alt=u("preview");let m=f("div","gags-stage",h),g=32,b=0;function v(){h.style.width=g*Number(s.value)+"px"}let _=Array.from({length:o.color_slots},(w,x)=>Q(["#d19345","#f5d6a0","#65e6d3","#7099ba"][x%4],"color"));async function M(){let w=++b,x=await S.request("atelier/gags/render",{method:"POST",signal:n,wrap:"result",body:{config_path:r,icon_state:a.value,dir:Number(l.value),frame:i.valueAsNumber||0,icon_path:c.value||void 0,colors:_.map(T=>T.value)}});w!==b||n.aborted||(g=x.width,h.src="data:image/png;base64,"+x.png_base64,v(),p.textContent=x.missing_icon??"",d.replaceChildren(...x.layers.map(T=>P(H(u(T.found?"detected":"missing"),T.found?"ok":"bad"),O(T.layer_type),O(T.icon_state),O(T.blend_mode),O(T.applied_color)))))}for(let w of[a,l,c,i,..._])w.onchange=()=>$(M);s.onchange=v,e.append(O(r),f("div","inspector-grid",J("palette",W("path",c),ye(W("states",a),W("dirs",l),W("frames",i),W("zoom",s)),P(..._.map((w,x)=>W(u("color")+" "+(o.color_ids[x]??x+1),w))),N("random",async()=>{for(let w of _)w.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await M()})),J("preview",m,p)),J("layers",d)),await M()}async function Tn(t,e,r,n,o){let a=oe(["1"]),l=oe(["1","2","4","8"].map(D=>[D,D+"×"])),s=G(),c=O(""),i=G(A(u("tileHint"))),h=f("div","hit-list"),d=Q("","search"),p=f("img","map-image"),m=f("div","map-pins"),g=f("div","map-sheet",p,m),b=f("div","map-viewport",g);p.draggable=!1,p.alt=u("dmm"),b.tabIndex=0;let v,_,M=[],w=0,x=0;function T(D,U,ee,ie){let le=Xr(D,U,v.width,v.height),se=K("",()=>y(D,U),"pin"+(ie?" focus":""));return se.style.left=le.left+"%",se.style.top=le.top+"%",se.title=ee,se.setAttribute("aria-label",ee),se}function k(){if(!v)return;let D=Number(a.value);m.replaceChildren(...M.filter(U=>U.z===D).map(U=>T(U.x,U.y,U.path+" ("+[U.x,U.y,U.z].join(",")+")",!1))),_?.z===D&&m.append(T(_.x,_.y,u("tile")+" "+[_.x,_.y,D].join(","),!0))}async function y(D,U,ee=Number(a.value)){let ie=++x;if(ee!==Number(a.value)&&(a.value=String(ee),await q(ee)),ie!==x||n.aborted)return;_={x:D,y:U,z:ee},k();let le=await S.request("atelier/dmm/tile",{query:{path:r,x:D,y:U,z:ee},signal:n,wrap:"tile"});ie!==x||n.aborted||i.replaceChildren(O("("+[D,U,ee].join(", ")+") · "+(le.key??"—")),...le.prefabs.map(se=>f("div","record",P(H(u(se.kind)),O(se.path)),...(se.vars??[]).map(ve=>O(ve.key+" = "+ve.value)))))}async function q(D){let U=++w,ee=await S.request("atelier/dmm/summary",{query:{path:r,z:D},wrap:"summary",signal:n});U!==w||n.aborted||(v=ee,a.replaceChildren(...v.z_levels.map(ie=>new Option(String(ie),String(ie)))),a.value=String(v.z_level),p.src="data:image/png;base64,"+v.minimap_png_base64,c.textContent=v.width+" × "+v.height+" · Z "+v.z_level,s.replaceChildren(...v.legend.map(ie=>{let le=f("i","legend-color");return le.style.backgroundColor=ie.color,P(le,O(ie.label),H(String(ie.count)))})),k())}a.onchange=()=>{x++,_=void 0,i.replaceChildren(A(u("tileHint"))),$(()=>q(Number(a.value)))},l.onchange=()=>{g.style.width=Number(l.value)*100+"%"};let L;g.onpointerdown=D=>{D.button!==0||D.target.closest("button")||!v||(g.setPointerCapture(D.pointerId),L={x:D.clientX,y:D.clientY,left:b.scrollLeft,top:b.scrollTop,moved:!1})},g.onpointermove=D=>{if(!L)return;let U=D.clientX-L.x,ee=D.clientY-L.y;Math.hypot(U,ee)>4&&(L.moved=!0),L.moved&&(b.scrollLeft=L.left-U,b.scrollTop=L.top-ee)},g.onpointerup=D=>{if(!L)return;let U=L.moved;if(L=void 0,!U){let ee=g.getBoundingClientRect(),ie=Qr((D.clientX-ee.left)/ee.width,(D.clientY-ee.top)/ee.height,v.width,v.height);$(()=>y(ie.x,ie.y))}},g.onpointercancel=()=>{L=void 0},b.onkeydown=D=>{if(!v||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(D.key))return;D.preventDefault();let U=(_?.x??1)+ +(D.key==="ArrowRight")-+(D.key==="ArrowLeft"),ee=(_?.y??1)+ +(D.key==="ArrowUp")-+(D.key==="ArrowDown");$(()=>y(Math.max(1,Math.min(v.width,U)),Math.max(1,Math.min(v.height,ee))))};let Y=A(""),de=at("search",[W("mapSearch",d)],async()=>{if(!d.value.trim()){M=[],h.replaceChildren(),Y.textContent="",k();return}let D=await S.request("atelier/dmm/search",{query:{path:r,q:d.value,limit:200},signal:n,wrap:"result"});M=D.matches,Y.textContent=u("hits",{n:D.total_matches})+(D.truncated?" · "+M.length:""),k(),h.replaceChildren(...M.map(U=>K("("+[U.x,U.y,U.z].join(", ")+") "+U.path,async()=>{await y(U.x,U.y,U.z),m.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});e.append(O(r),J("dmm",P(W("level",a),W("zoom",l),c,!S.demo&&N("editRegion",()=>{v&&o(Rn(r,_?.x??Math.ceil(v.width/2),_?.y??Math.ceil(v.height/2),v.z_level,v.width,v.height))},"primary")),b),ye(J("tile",i),J("legend",s)),J("mapSearch",de,Y,h)),await q(1)}function Ht(t,e){let r;return()=>r??=new Promise((n,o)=>{let a=document.createElement("script");a.services=nt.services,a.src=nt.services.withBridgeToken(`./${t}${e?`?v=${e}`:""}`),a.onload=a.onerror=()=>{a.remove(),a.mount?n(a.mount):(r=void 0,o(Error(u("error"))))},document.head.append(a)})}var _a=Ht("sprites.js","1fdd969c86");async function Pn(t,e){let r=A(u("loading"));t.root.append(r);try{let n=await _a();t.signal.aborted||n(t,e)}finally{r.remove()}}var xa=Ht("world.js","1e89ca07a4");async function Mn(t,e,r){let n=A(u("loading"));t.replaceChildren(n);try{let o=await xa();e.aborted||o(t,e,r)}finally{n.remove()}}var St="world",br={};function Dn(t){if(t.initialTool&&(St=t.initialTool),t.desk&&St==="dmi"){let{desk:l}=t,s=c=>l.opened(br.dmi=c);return $(()=>Pn({...t,desk:{...l,opened:s}},pt))}let e=f("div",t.embedded?"embed-subtabs":""),r=f("div","atelier-layout"),n=t.embedded?null:f("h1","",u("atelier"));t.desk?t.root.append(r):t.root.append(f("div","atelier-top row",n,e),r);let o=vt(t.signal);window.addEventListener("dmrun-studio-lang-changed",()=>{n&&(n.textContent=u("atelier")),e.replaceChildren(wt(["world","dmm","dmi","gags"],St,a))},{signal:t.signal});function a(l,s){o.abort(),o=vt(t.signal),St=l;let c=o.signal;if(e.replaceChildren(wt(["world","dmm","dmi","gags"],l,a)),r.className=l==="world"?"world-root":"atelier-layout",l==="world"){$(()=>Mn(r,c,s));return}let i=f("aside","rail stack"),h=f("div","atelier-editor stack"),d=G(),p=Q("","search");r.replaceChildren(i,h),i.append(f("h3","",u("paths")),W("search",p),d);let m=vt(o.signal),g=0,b="",v=0;function _(w){m.abort(),m=vt(o.signal),h.replaceChildren(),b=br[l]=w,t.desk?.opened(w);for(let x of d.querySelectorAll("button"))x.classList.toggle("current",x.dataset.path===w);$(()=>l==="dmm"?Tn(t,h,w,m.signal,x=>t.desk?t.desk.openMap(x):a("world",x)):(l==="dmi"?Sn:An)(t,h,w,m.signal))}async function M(){let w=++g,x=l==="dmi"?"dmi/tree":l+"/list",T=await S.request("atelier/"+x,{query:{q:dt(p.value),limit:500},wrap:l==="gags"?"configs":"files",signal:c});if(!(w!==g||c.aborted)){for(let k of T)k.path=dt(k.path);if(d.replaceChildren(...T.map(k=>{let y=N(k.name,()=>_(k.path),"file-choice");return y.title=k.path,y.dataset.path=k.path,y.classList.toggle("current",k.path===b),y})),!T.length){d.append(A(u("noAssets")));return}b||_(t.desk?.path??T.find(k=>k.path===br[l])?.path??T[0].path)}}l==="dmi"&&i.append(N("newDmi",()=>Jr(async w=>{p.value="",await M(),_(w)},o.signal))),p.oninput=()=>{clearTimeout(v),g++,v=window.setTimeout(()=>$(M),150)},o.signal.addEventListener("abort",()=>clearTimeout(v),{once:!0}),$(M)}a(St)}Mt(`cfg_newFile|新建文件|New file|新增檔案|新しいファイル|새 파일|Новый файл|Archivo nuevo
cfg_newFolder|新建文件夹|New folder|新增資料夾|新しいフォルダー|새 폴더|Новая папка|Carpeta nueva
cfg_upload|上传|Upload|上傳|アップロード|업로드|Загрузить|Subir
cfg_download|下载|Download|下載|ダウンロード|다운로드|Скачать|Descargar
cfg_delete|删除|Delete|刪除|削除|삭제|Удалить|Eliminar
cfg_path|路径|Path|路徑|パス|경로|Путь|Ruta
cfg_create|创建|Create|建立|作成|만들기|Создать|Crear
cfg_deleteAsk|删除 {name}？备份中会保留一份副本。|Delete {name}? A copy stays in the backups.|刪除 {name}？備份中會保留一份副本。|{name} を削除しますか？コピーはバックアップに残ります。|{name}을(를) 삭제할까요? 사본은 백업에 남습니다.|Удалить {name}? Копия останется в резервных копиях.|¿Eliminar {name}? Queda una copia en las copias de seguridad.
cfg_folderAsk|删除文件夹 {name}？|Delete the folder {name}?|刪除資料夾 {name}？|フォルダー {name} を削除しますか？|{name} 폴더를 삭제할까요?|Удалить папку {name}?|¿Eliminar la carpeta {name}?
cfg_replaceAsk|已存在：{names}。要替换吗？|Already there: {names}. Replace?|已存在：{names}。要取代嗎？|既に存在します: {names}。置き換えますか？|이미 있음: {names}. 바꿀까요?|Уже есть: {names}. Заменить?|Ya existe: {names}. ¿Reemplazar?
cfg_replace|替换|Replace|取代|置き換え|바꾸기|Заменить|Reemplazar
cfg_exists|{name} 已存在|{name} already exists|{name} 已存在|{name} は既に存在します|{name}이(가) 이미 있습니다|{name} уже есть|{name} ya existe
cfg_binary|此文件不能作为文本编辑|This file cannot be edited as text|此檔案無法作為文字編輯|このファイルはテキストとして編集できません|이 파일은 텍스트로 편집할 수 없습니다|Этот файл нельзя править как текст|Este archivo no se puede editar como texto
cfg_folderEmpty|文件夹为空|The folder is empty|資料夾是空的|フォルダーは空です|폴더가 비어 있습니다|Папка пуста|La carpeta está vacía
cfg_folderFull|只能删除空文件夹|Only an empty folder can be deleted|只能刪除空資料夾|空のフォルダーだけ削除できます|빈 폴더만 삭제할 수 있습니다|Удалить можно только пустую папку|Solo se puede eliminar una carpeta vacía
cfg_linkOwner|config 是指向 {path} 的链接。允许后 Studio 才会打开它。|config is a link to {path}. Studio opens it only after you allow it.|config 是指向 {path} 的連結。允許後 Studio 才會開啟它。|config は {path} へのリンクです。許可すると Studio で開けます。|config는 {path}(으)로 연결된 링크입니다. 허용해야 Studio에서 열립니다.|config - это ссылка на {path}. Studio откроет её, только если вы разрешите.|config es un enlace a {path}. Studio lo abre solo si lo permites.
cfg_linkOther|config 是指向服务器目录之外的链接。需要所有者在此处允许。|config is a link to a folder outside the server. An owner has to allow it here.|config 是指向伺服器目錄之外的連結。需要擁有者在此處允許。|config はサーバー外のフォルダーへのリンクです。所有者がここで許可する必要があります。|config는 서버 밖의 폴더로 연결된 링크입니다. 소유자가 여기에서 허용해야 합니다.|config - это ссылка на папку вне сервера. Её должен разрешить здесь владелец.|config es un enlace a una carpeta fuera del servidor. Un propietario debe permitirlo aquí.
cfg_tooLarge|{name} 超过 16 MiB 上传限制|{name} exceeds the 16 MiB upload limit|{name} 超過 16 MiB 上傳限制|{name} は 16 MiB のアップロード上限を超えています|{name}이(가) 16 MiB 업로드 제한을 초과합니다|{name} превышает лимит загрузки 16 МиБ|{name} supera el límite de subida de 16 MiB
cfg_allow|允许此文件夹|Allow this folder|允許此資料夾|このフォルダーを許可|이 폴더 허용|Разрешить эту папку|Permitir esta carpeta`);var ka=16*1024*1024;function On(t,e,r){let n=new Map,o=G(),a=J("files",o),l="",s=async c=>{let i=await Sa(e,r),h=i.folders.map(x=>x+"/");if(r.aborted)return;let d=[...Ca(i),...h].sort((x,T)=>+(T==="dmrun.json")-+(x==="dmrun.json")||x.localeCompare(T));l=[c,l,"config/config.txt"].find(x=>x&&d.includes(x))??d[0];let p=oe(d.map(x=>[x,x]),l),m=P(),g=G(),b=Ta(e,r,i,n,s),{body:v,load:_}=Pa(t,e,i.files,r,n),M=async()=>{l=p.value;let x=i.files.find(y=>y.path===l),T=l.replace(/\/?[^/]*$/,"")||"config",k=t.can("edit_configs")&&i.undeclared_link===void 0;m.replaceChildren(...[k&&N("cfg_newFile",()=>b.newFile(T)),k&&N("cfg_newFolder",()=>b.newFolder(T)),k&&N("cfg_upload",()=>b.upload(T)),x?.exists&&N("cfg_download",()=>b.download(l)),k&&(l.endsWith("/")?En(i,T):Ra(x,t.can("manage_access")))&&N("cfg_delete",()=>l.endsWith("/")?b.removeFolder(T):b.remove(l),"danger")].filter(y=>y instanceof HTMLElement)),l.endsWith("/")?g.replaceChildren(A(u(En(i,T)?"cfg_folderEmpty":"cfg_folderFull"))):(g.replaceChildren(v),await _(l))};p.onchange=()=>$(M);let w=Aa(t,e,i,r,s);o.replaceChildren(...w?[w]:[],W("file",p),m,g),await M()};return $(()=>s()),a}async function Sa(t,e){let r=await S.request(t+"/configs",{signal:e});return{...r,files:r.files??[],folders:r.folders??[]}}function Ca({files:t,undeclared_link:e}){let r=[...new Set([..._t,...t.map(n=>n.path)])];return e===void 0?r:r.filter(n=>!n.startsWith("config/"))}var En=({files:t,folders:e},r)=>!t.some(n=>n.exists!==!1&&n.path.startsWith(r+"/"))&&!e.some(n=>n.startsWith(r+"/")),Ra=(t,e=!0)=>!!t&&t.exists!==!1&&t.writable!==!1&&t.path!=="dmrun.json"&&(e||!t.path.toLowerCase().includes("dbconfig"));function Aa(t,e,r,n,o){let a=r.undeclared_link;if(a!==void 0)return!a||!t.can("manage_instances")?f("p","muted",u("cfg_linkOther")):G(f("p","",u("cfg_linkOwner",{path:a})),P(N("cfg_allow",async()=>{let{external_storage:l}=await S.request(e,{signal:n,wrap:"instance"});await S.request(e,{method:"PATCH",body:{external_storage:{...l,config:a}},signal:n}),await o()},"primary")))}function Ta(t,e,r,n,o){let a=p=>r.files.some(m=>m.path===p&&m.exists!==!1);return{newFile:l,newFolder:s,upload:c,download:i,remove:h,removeFolder:d};function l(p){Ln("cfg_newFile",p,async m=>{if(a(m))throw Error(u("cfg_exists",{name:m}));await S.request(t+"/configs/file",{method:"PUT",body:{path:m,raw:m.endsWith(".json")?`{}
`:"",create:!0},signal:e}),await o(m)})}function s(p){Ln("cfg_newFolder",p,async m=>{await S.request(t+"/configs/folder",{method:"POST",query:{path:m},signal:e}),await o(m+"/")})}function c(p){let m=Q("","file");m.multiple=!0,m.onchange=()=>$(async()=>{let g=[...m.files??[]],b=g.find(w=>w.size>ka);if(b)throw Error(u("cfg_tooLarge",{name:b.name}));let v=g.filter(w=>a(p+"/"+w.name)),_=v.map(w=>w.name).join(", ");if(v.length&&!await ce(u("cfg_replaceAsk",{names:_}),{confirmLabel:u("cfg_replace"),danger:!0,signal:e}))return;let M;try{for(let w of g){let x=p+"/"+w.name;await S.request(t+"/configs/upload",{method:"PUT",query:{path:x,replace:v.includes(w)?1:void 0},upload:w,signal:e}),n.delete(x),M=x}F(u("done"))}finally{M&&await o(M)}}),m.click()}async function i(p){let m=await S.request(t+"/configs/download",{query:{path:p},download:!0,signal:e}),g=f("a"),b=URL.createObjectURL(m);g.href=b,g.download=p.split("/").pop(),g.click(),setTimeout(()=>URL.revokeObjectURL(b),1e3)}async function h(p){await ce(u("cfg_deleteAsk",{name:p}),{confirmLabel:u("cfg_delete"),danger:!0,signal:e})&&(await S.request(t+"/configs/file",{method:"DELETE",query:{path:p},signal:e}),n.delete(p),await o())}async function d(p){await ce(u("cfg_folderAsk",{name:p}),{confirmLabel:u("cfg_delete"),danger:!0,signal:e})&&(await S.request(t+"/configs/folder",{method:"DELETE",query:{path:p},signal:e}),await o())}}function Ln(t,e,r){let n=Q(e+"/"),o=N("cfg_create",async()=>{await r(n.value.trim().replace(/\/+$/,"")),a.close()},"primary");n.onkeydown=l=>{l.key!=="Enter"||l.isComposing||(l.preventDefault(),o.click())};let a=Ae(t,W("cfg_path",n),P(o));n.focus(),n.setSelectionRange(n.value.length,n.value.length)}function Pa(t,e,r,n,o=new Map,a=()=>{}){let l=G(),s=0;async function c(i){let h=++s;l.replaceChildren(A(u("loading")));let d=r.find(k=>k.path===i),p=t.can("edit_configs")&&d?.writable!==!1,m=!d||d.exists===!1?{raw:"",entries:[],format:i.endsWith(".json")?"json":"ss13_txt"}:await S.request(e+"/configs/file",{query:{path:i},wrap:"file",signal:n});if(h!==s||n.aborted)return;if(m.format==="binary"){l.replaceChildren(f("p","muted",u("cfg_binary")));return}let g=()=>p?o.get(i)??m.raw:m.raw,b=k=>{p&&(k===m.raw?o.delete(i):o.set(i,k))},v=m.format==="text"?"raw":"visual",_=G(),M=f("div"),w=Q("","search");w.placeholder=u("search")+"…",w.style.maxWidth="260px";function x(){let k=w.value.trim().toLowerCase();for(let y of _.children){if(!(y instanceof HTMLElement))continue;let q=(y.dataset.cfgKey||y.textContent||"").toLowerCase();y.hidden=!!k&&!q.includes(k)}}w.oninput=x;function T(k){if(v=k,m.format!=="text"&&M.replaceChildren(wt(["visual","raw"],v,T)),w.hidden=v==="raw",_.replaceChildren(),v==="raw"){let y=kr(g());y.setAttribute("aria-label",u("raw")),y.style.minHeight="260px",y.readOnly=!p,p&&(y.oninput=()=>{b(y.value)}),_.append(y);return}if(m.format==="json"){let y;try{if(y=JSON.parse(g()||"{}"),!y||typeof y!="object"||Array.isArray(y))throw Error()}catch{T("raw");return}for(let[q,L]of Object.entries(y)){let Y=Q(typeof L=="string"?L:JSON.stringify(L));Y.readOnly=!p,p&&(Y.oninput=()=>{try{y[q]=typeof L=="string"?Y.value:JSON.parse(Y.value),Y.setCustomValidity(""),b(JSON.stringify(y,null,2)+`
`)}catch{Y.setCustomValidity(u("invalid"))}});let de=W(q,Y);de.dataset.cfgKey=q,_.append(de)}Object.keys(y).length?x():T("raw")}else{let y=g().split(`
`);for(let q=0;q<y.length;q++){let L=/^(\s*)([^#\s]\S*)(\s*)(.*)$/.exec(y[q]);if(!L)continue;let Y=Q(L[4]);Y.readOnly=!p,p&&(Y.oninput=()=>{y[q]=L[1]+L[2]+(Y.value?(L[3]||" ")+Y.value:""),b(y.join(`
`))});let de=W(L[2],Y);de.dataset.cfgKey=L[2]+" "+L[4],_.append(de)}_.children.length?x():T("raw")}}l.replaceChildren(P(M,w),_,...p?[N("previewDiff",()=>{for(let L of _.querySelectorAll("input"))if(!L.reportValidity())return;let k=Zr(m.raw,g()),y=f("pre","diff",...k.map(L=>f("div",L.kind,(L.kind==="add"?"+":L.kind==="remove"?"-":" ")+" "+L.text))),q=Ae("previewDiff",y,A(u("backupHint")),N("save",async()=>{let L=await S.request(e+"/configs/file",{method:"PUT",body:{path:i,raw:g()},wrap:"result",signal:n});q.close(),F(L.backup_path?u("backup",{path:L.backup_path}):u("saved")),d?d.exists=!0:r.push({path:i,exists:!0}),o.delete(i),a(),await c(i)},"primary"))},"primary")]:[]),T(v)}return{body:l,load:c}}function In(t){return t.status==="partial"?[".dmrec.partial","amber"]:t.status==="recovered"?[".recovered.dmrec","ok"]:[t.kind==="visual"?".dmrec":".dmreplay",""]}function Nn(t=""){let e=new Map;for(let r of t.split(`
`)){let n=r.trimEnd(),o=n.lastIndexOf(" ");if(o<1)continue;let a=n.slice(0,o).split(";"),l=a.at(-1).trim();if(!l||l==="(vm_overhead)"||a[0]==="tick"&&a.length<=2)continue;let s=Number(n.slice(o+1));s>0&&Number.isFinite(s)&&e.set(l,(e.get(l)??0)+s)}return[...e].sort((r,n)=>n[1]-r[1]).slice(0,8)}function Un(t){let e=t?.next_round_standby??t?.warm_standby??t?.warmStandby??t?.prewarm_next_round??t?.next_round??t?.warm_standby_state,r=typeof e=="object"&&e?e.state??e.status??e.ready:e;return typeof r=="number"?["idle","warming","snapshotReady","liveReady","waitingVote"][r]??"missing":r==="waiting_vote"?"waitingVote":r==="snapshot"?"snapshotReady":r==="ready"?"liveReady":r===!0?"ready":r===!1?"idle":r||"missing"}function ue(t){if(t==null)return"—";if(t<1024)return t+" B";let e=t<1048576?1:t<1073741824?2:3;return(t/1024**e).toFixed(1)+[""," KiB"," MiB"," GiB"][e]}function Ft(t){let e=Math.floor((t.duration_ms??0)/1e3),r=t.duration_ms==null?"":Math.floor(e/60)+":"+String(e%60).padStart(2,"0");return[t.map_name||t.header?.map_name||t.world_name||t.header?.world_name,r,ue(t.size_bytes??t.byte_len)].filter(Boolean).join(" · ")}function jn(t,e){let r=encodeURIComponent(e.id??e.round_id??e.filename??""),n=new URL(t);n.pathname.endsWith("/")||(n.pathname+="/");let o=n.href,a=n.origin;function l(s,c){if(s)try{let i=s.startsWith("/")&&!s.startsWith("//")&&n.pathname!=="/"&&!s.startsWith(n.pathname)?s.slice(1):s,h=new URL(i,o);if(h.origin===a&&!h.username&&!h.password&&/^https?:$/.test(h.protocol))return h.href}catch{}return new URL(c,o).href}return{download:l(e.download_url||(e.path?.startsWith("/api/replays/")?e.path:void 0),"api/replays/"+r+"/file"),watch:l(e.watch_url,"?replay="+r)}}function yr(t){let e=0,r=f("div","phase-bar"),n=P();return Object.entries(t??{}).forEach(([o,a],l)=>{let s=typeof a=="number"?a:a.total_ms,c=f("i","phase-"+l),i=o+" "+s+" ms";e+=s,c.style.flex=String(s),c.title=i,r.append(c),n.append(f("span","phase-label phase-"+l,i))}),{total:e,bar:r,labels:n}}function Ye(t){return t instanceof he&&t.status===404?u("unsupportedRound"):t instanceof Error?t.message:u("error")}var ut=t=>+t.toFixed(3);function Ma(t){let{ticks:e,heap_summary:r}=t,n=G(),o=G();if(e?.length){let c=function(){let i=e[s.valueAsNumber],{bar:h,labels:d}=yr({VM:ut(i.vm_ms),GC:ut(i.gc_ms),View:ut(i.view_ms),Input:ut(i.input_ms)}),p=u("roundTick",{n:i.tick});s.setAttribute("aria-valuetext",p),o.replaceChildren(P(H(p),d),h)};var l=c;let s=Q("","range");s.setAttribute("aria-label",u("tickHistory")),s.min="0",s.max=String(e.length-1),s.value=s.max,s.oninput=c,c(),n.append(o),e.length>1&&n.append(f("label","tick-history",A(u("tickHistory")),s))}else n.append(A(u("missing")));let a=Nn(t.stacks_folded);return G(n,f("h4","",u("hotProcedures")+" · stacks.folded"),a.length?f("div","hot-procs",...a.map(([s,c])=>P(O(s),A(c/1e3+" ms")))):A(u("emptyStacks")),f("h4","",u("heapSummary")),r?P(H(u("objectsCount",{n:r.total_objs})),H(u("listsCount",{n:r.live_lists})),A(u("gcQueue",{pending:r.gc_pending,active:r.gc_collecting}))):A(u("missing")),r?.top_types?.length?P(...r.top_types.slice(0,5).map(([s,c])=>O(s+" × "+c))):null)}function Wt(t,e){let{capture:r,refresh:n,list:o,details:a}=Da(t,e);return J("",f("div","row panel-head",f("h3","",u("blackbox")),P(r,N("refresh",n,"text-btn"))),o,a)}function Da(t,e,r){let n=t+"/incidents",o=f("div","replay-list",A(u("loading"))),a=G();a.setAttribute("aria-live","polite");let l=0,s=0,c="",i="";function h(m){let g=new Date(m.captured_unix_ms).toLocaleString(),b=K("",async()=>{let _=++l;if(o.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),i===m.id){i="",a.replaceChildren();return}i=m.id,b.setAttribute("aria-expanded","true"),a.replaceChildren(A(u("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(m.id))throw Error(u("invalid"));let M=await S.request(n+"/"+m.id,{signal:e,wrap:"incident"});_===l&&a.replaceChildren(Ma(M))}catch(M){!e.aborted&&_===l&&a.replaceChildren(A(M instanceof he&&M.status===404?u("incidentGone"):Ye(M)))}},"incident");b.setAttribute("aria-expanded",String(i===m.id));let v=H(ut(m.spike_ms)+" / "+ut(m.budget_ms)+" ms",m.spike_ms>m.budget_ms?"amber":"");return v.title=u("spikeBudget"),b.append(O(g),O(u("roundTick",{n:m.tick})),v,f("span","",m.trigger_reason),A(u("clientsCount",{n:m.client_count}))),b}async function d(){let m=++s;try{let g=await S.request(n,{signal:e,wrap:"incidents"});if(m!==s)return;if(!Array.isArray(g))throw Error(u("missing"));p.hidden=!1,r?.(g.length);let b=g.map(v=>v.id).join(",")||"empty";if(c===b)return;i&&!g.some(v=>v.id===i)&&(++l,i="",a.replaceChildren()),g.sort((v,_)=>_.captured_unix_ms-v.captured_unix_ms),o.replaceChildren(...g.map(h)),g.length||o.append(A(u("none"))),c=b}catch(g){if(m!==s||e.aborted)return;c="",r?.(),p.hidden=g instanceof he&&g.status===404,o.replaceChildren(A(Ye(g)))}}let p=N("captureBlackbox",async()=>{try{await S.request(n+"/capture",{signal:e,method:"POST"}),F(u("roundQueued")),await new Promise(m=>setTimeout(m,500)),e.aborted||await d()}catch(m){e.aborted||F(m instanceof he&&m.status===503?u("captureUnavailable"):Ye(m),!0)}},"primary");return $(d),ot(e,15e3,async()=>{p.hidden||await d()}),{capture:p,refresh:d,list:o,details:a}}function Bn(t){let{total:e,bar:r,labels:n}=yr(t.phases_ms),o=typeof t.ticks=="object"?t.ticks.count:t.ticks,a=G(O((o??0)+" ticks · "+e.toFixed(2)+" ms"),r,n);for(let[l,s]of[["top_procs",t.top_procs],["top_natives",t.top_natives]])if(s?.length){a.append(f("h4","mono",u(l)));for(let c of[...s].sort((i,h)=>h.share_pct-i.share_pct)){let i=f("i");i.style.width=Math.max(0,Math.min(100,c.share_pct))+"%",a.append(f("div","flame",i,P(O(c.name),A(u("calls",{n:c.calls})+" · "+(c.self_ms??c.total_ms)+" ms · "+c.share_pct+"%"))))}}return a}async function Ea(t,e){let r=await S.request("dev/toolchain",{signal:e,wrap:"toolchain"});t.replaceChildren();for(let[n,o]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"]]){let a=r[o]??r[n],l=Array.isArray(a)?a.length>0:a?.available,s=H(`${n} · ${u(l?"detected":"missing")}`,l?"ok":"");s.title=Array.isArray(a)?a.join(`
`):a?.path??a?.version??"",t.append(s)}}function La(t,e,r){let n=f("div","replay-list"),o=G();o.setAttribute("role","status");let a=N("recoverPartial",async()=>{o.replaceChildren(A(u("loading")));try{let d=await S.request(e+"/replay/recover",{method:"POST",signal:t}),{recovered:p,skipped:m,errors:g}=d;o.replaceChildren(H(u("recoveryResult",{n:p.length,skip:m,errors:g.length}),g.length||m?"amber":"ok"),...p.map(b=>P(O(b.name),b.incomplete&&A(u("lostTail",{size:ue(b.discarded_tail_bytes)})))),...g.map(b=>f("span","bad mono",b.name+" · "+b.error))),await i()}catch(d){t.aborted||o.replaceChildren(f("span","bad",Ye(d)))}},"primary"),l=r?P(a,A(u("recoverTarget",{name:r}))):A(u("recoverOffline"));l.hidden=!0;function s(d){let p=d.kind==="visual",m=[p?Ft(d):ue(d.size_bytes)];d.markers_count!=null&&m.push(u(d.markers_count===1?"oneMarker":"markers",{n:d.markers_count}));let[g,b]=In(d),v=P(H(g,b),O(d.path),A(m.join(" · "))),_=G();return _.setAttribute("role","status"),d.error&&_.append(A(d.error)),p||v.append(N("verifyReplay",async()=>{_.replaceChildren(H(u("verifyingReplay"),"amber"));try{let M=await S.request("dev/replays/verify",{method:"POST",body:{path:d.path},signal:t,allowFailure:!0}),w=M.timed_out?"verifyTimeout":M.passed?"verifyPass":"verifyFail";_.replaceChildren(P(H(u(w),M.passed?"ok":"bad"),O(M.elapsed_ms+" ms · "+u("exitCode",{n:M.exit_code}))));let x=[M.stdout,M.stderr].filter(Boolean).join(`
`);x&&_.append(f("pre","",x))}catch(M){t.aborted||_.replaceChildren(f("span","bad",String(M)))}})),f("div","detail",v,_)}let c=0;async function i(){let d=++c;l.hidden=!0,n.replaceChildren(A(u("loading")));try{let p=await S.request("dev/replays",{signal:t,wrap:"replays"});if(d!==c)return;l.hidden=!p.some(m=>m.status==="partial"),n.replaceChildren(...p.map(s)),p.length||n.append(A(u("none")))}catch(p){!t.aborted&&d===c&&n.replaceChildren(A(String(p)))}}$(i);let h=J("",f("div","row panel-head",f("h3","",u("replays")),N("refresh",i,"text-btn")),l,o,n);return h.classList.add("span-full"),h}function zn(t){let{signal:e}=t,r=oe(t.instances.map(c=>[c.id,c.name]),t.selected);r.onchange=()=>t.navigate("developer",r.value);let n=t.instances.length>1?W("selectInstance",r):t.instances.length===1?H(t.instances[0].name,"ok"):"";t.embedded?n&&t.root.append(P(n)):t.root.append(P(f("h1","",u("developer")),n));let o=f("div","dev-grid"),a="instances/"+encodeURIComponent(t.selected);if(t.root.append(o),!t.selected)o.append(J("newInstance",A(u("emptyFleet")),Rr(t)));else{let c={instance:t.selected,instance_id:t.selected},i={instance_id:t.selected},h=G(),d=G(),p=H(u("waiting")),m=H(u("waiting")),g=!1;async function b(){let w=await S.request("dev/hot-reload",{signal:e,query:c,wrap:"status"});m.className="badge "+(w.enabled?"ok":""),m.textContent=u(w.enabled?"enabled":"disabled")+" · "+u("watch")+" "+u(w.watch?"enabled":"disabled");let x=f("div","stat-grid");for(let k of["watched_files","reload_count","failed_reload_count","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])x.append(f("div","stat",A(u(k)),O(w[k]??0)));let T=A(`rsc#${w.rsc_rev??0} · skin#${w.skin_rev??0} · client#${w.client_rev??0}`);h.replaceChildren(x,T);for(let[k,y]of[["changes",w.last_changed_files],["procs",w.recompiled_procs],["errors",w.errors]])y?.length&&h.append(f("div","detail",A(u(k)),f("pre",k==="errors"?"diagnostic":"",y.map(q=>typeof q=="string"?q:JSON.stringify(q)).join(`
`))))}async function v(){let w=await S.request("dev/profile/status",{signal:e,query:c,wrap:"status"});p.className="badge "+(w.active?"amber":"ok"),p.textContent=u(w.active?"sampling":"idle"),w.phases_ms&&!d.childElementCount&&d.append(Bn(w))}let _=w=>S.request("dev/profile/stop",{method:"POST",query:{format:w},body:i,signal:e,wrap:w==="json"?"summary":"trace"});o.append(J("",f("div","row panel-head",P(f("h3","",u("hot")),m),N("reload",async()=>{await S.request("dev/hot-reload",{method:"POST",body:i,signal:e}),await b(),F(u("reload")+" · "+u("done"))},"primary")),h),J("",f("div","row panel-head",P(f("h3","",u("profile")),p)),P(N("sample",async()=>{await S.request("dev/profile/start",{method:"POST",body:{...i,max_ticks:600,max_seconds:60},signal:e}),await v()},"primary"),N("analyze",async()=>{let w=await _("json");d.replaceChildren(Bn(w)),await v()}),N("trace",async()=>{let w=await _("chrome"),x=URL.createObjectURL(new Blob([JSON.stringify(w)],{type:"application/json"})),T=f("a");T.href=x,T.download="dmrun-trace.json",T.click(),setTimeout(()=>URL.revokeObjectURL(x),1e3),await v()})),d));async function M(){if(!g){g=!0;try{let w=await Promise.allSettled([b(),v()]);!e.aborted&&w[0].status==="rejected"&&h.replaceChildren(A(String(w[0].reason))),!e.aborted&&w[1].status==="rejected"&&(p.textContent=u("missing"))}finally{g=!1}}}$(M),ot(e,5e3,M)}let l=t.instances.find(c=>c.id===t.selected&&c.runtime.state==="running");if(l){let c=Wt(a,e);c.classList.add("span-full"),o.append(c)}o.append(La(e,a,l?.name));let s=f("div","toolchain-pills",A(u("loading")));t.root.append(f("div","toolchain-bar",P(f("strong","",u("tools")),s),N("vscode",()=>Ge(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),$(()=>Ea(s,e))}var Oa={playersTitle:["在线玩家实时列表","Live Online Players"],playersEmpty:["当前暂无在线玩家（或服务器尚未就绪）。","No players currently online (or server not ready)."],playersSearch:["搜索 ckey / 角色名 / 类型…","Search ckey / mob / type…"],playersCount:["{n} 人在线","{n} online"],inspectMob:["查看变量 (VV)","Inspect VV"],quickTitle:["快捷回合与世界管理","Quick Round & World Controls"],reboot:["优雅重启回合","Graceful Reboot"],rebootConfirm:["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。","Trigger graceful world reboot (/admin/reboot)? The current round will restart."],armUpgrade:["武装回合末热升级","Arm Round-End Upgrade"],armConfirm:["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。","Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],prewarmNext:["立即预热下一局","Prewarm Next Round"],captureIncident:["立即捕获性能事故包","Capture Incident"],snapshotName:["快照名称（可选）","Snapshot name (optional)"],snapshotSave:["保存世界快照","Save Snapshot"],snapshotRestore:["恢复世界快照","Restore Snapshot"],snapshotRestoreConfirm:["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。","Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],profilerTitle:["实时性能分析器 (Profiler)","Live Performance Profiler"],profTicks:["采样 Tick 数","Max ticks"],profSecs:["采样秒数","Max seconds"],profStart:["开始采样","Start Profiling"],profStop:["停止并查看热点","Stop & Inspect"],profChrome:["停止并导出 Chrome Trace","Stop & Export Chrome Trace"],profIdle:["未在采样","Idle"],profActive:["采样中…","Profiling…"],vvTitle:["实时变量检查器 (View Variables)","Live View Variables (VV)"],vvTileBtn:["查看格内对象","Inspect Tile"],vvObjBtn:["查看对象 ID","Inspect Object"],vvFilter:["筛选变量名 / 值…","Filter var name / value…"],vvSave:["修改","Set"],vvConfirm:["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？","Set var {key} on object #{id} to {val}?"],vvSaved:["已更新变量 {key}","Updated var {key}"],vvEmpty:["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。","Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],backupsTitle:["配置文件历史备份与回滚","Config Backup History & Restore"],backupsEmpty:["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。","No config backups yet (automatic backups are created on every config save)."],preview:["预览","Preview"],restore:["一键恢复","Restore"],restoreConfirm:["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。","Restore {target} from backup {name}? Current config will be backed up first."],restored:["已恢复 {path}","Restored {path}"],unavailable:["服务器未响应或接口未就绪：{msg}","Server unavailable or endpoint not ready: {msg}"]};function V(t,e){let r=S.desk&&u("lo_"+t,e);if(r&&r!=="lo_"+t)return r;let n=Oa[t];if(!n)return u(t,e);let a=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?n[0]:n[1];return e?a.replace(/\{(\w+)\}/g,(l,s)=>String(e[s]??l)):a}function Ia(t){if(!t)return"—";try{return new Date(t).toLocaleString()}catch{return String(t)}}function qn(t){if(Array.isArray(t))return t;if(t&&typeof t=="object"){let e=t;if(Array.isArray(e.clients))return e.clients;if(Array.isArray(e.players))return e.players;if(e.data&&typeof e.data=="object")return qn(e.data)}return[]}function Hn(t,e,r,n){let o=f("div","live-grid"),a=t.can("operate_instance"),l=t.can("capture_incidents"),c=t.can("inspect_vv")?qa(r,n,t.can("edit_vv")):void 0;if(a||l){let i=(p,m="")=>K(V(p),Ua(r,n,p),m),h=P();a&&h.append(i("armUpgrade","primary"),i("prewarmNext"),i("reboot","danger")),l&&h.append(i("captureIncident"));let d=J("",f("div","row panel-head",f("h3","",V("quickTitle")),a?ja(r,n):""),h);d.classList.add("span-full"),o.append(d)}if(t.can("view_players")){let i=H("0","ok"),{search:h,list:d,refresh:p}=Ba(r,n,({player:m,mobId:g,pos:b})=>f("div","live-player-row",P(f("strong","",String(m.key||m.ckey||"—")),m.ckey&&m.key&&m.ckey!==m.key?O(String(m.ckey)):"",m.mob_name?H(String(m.mob_name)):"",b?O(b):"",c&&g>0?K(V("inspectMob"),()=>c.load(g),"text-btn"):""),m.mob_type?A(String(m.mob_type)):""),m=>i.textContent=m===void 0?"—":V("playersCount",{n:m}));o.append(J("",f("div","row panel-head",P(f("h3","",V("playersTitle")),i),N("refresh",p,"text-btn")),h,d))}if(t.can("use_profiler")){let{status:i,refresh:h,limits:d,buttons:p,result:m}=za(e,r,n);o.append(J("",f("div","row panel-head",P(f("h3","",V("profilerTitle")),i),N("refresh",h,"text-btn")),d,p,m))}if(c){let i=J("",f("h3","",V("vvTitle")),c.controls,c.result);i.classList.add("span-full"),o.append(i)}if(t.can("read_configs")){let{list:i,refresh:h}=Ha(r,n,t.can("edit_configs"),m=>p.textContent=`${V("backupsTitle")}${m?` (${m})`:""}`),d=Dt(V("backupsTitle"),!1,P(N("refresh",h,"text-btn")),i);d.classList.add("span-full");let p=d.querySelector("summary");o.append(d)}return o}var Na={armUpgrade:{route:"/arm-upgrade",ask:"armConfirm",danger:!1},prewarmNext:{route:"/prewarm-next-round",ask:"",danger:!1},reboot:{route:"/reboot",ask:"rebootConfirm",danger:!0},captureIncident:{route:"/incidents/capture",ask:"",danger:!1}};function Ua(t,e,r){let{route:n,ask:o,danger:a}=Na[r];return async()=>{o&&!await ce(V(o),{danger:a,signal:e})||(await S.request(t+n,{method:"POST",signal:e}),F(u("done")))}}function ja(t,e){let r=Q("manual");return r.placeholder=V("snapshotName"),r.style.maxWidth="170px",P(r,K(V("snapshotSave"),async()=>{await S.request(t+"/snapshot/save",{method:"POST",body:{name:r.value.trim()||"manual"},signal:e}),F(u("done"))}),K(V("snapshotRestore"),async()=>{let n=r.value.trim()||"manual";await ce(V("snapshotRestoreConfirm",{name:n}),{danger:!0,signal:e})&&(await S.request(t+"/snapshot/restore",{method:"POST",body:{name:n},signal:e}),F(u("done")))},"danger"))}function Ba(t,e,r,n){let o=Q("","search");o.placeholder=V("playersSearch");let a=f("div","stack vv-list"),l=[];function s(){let i=o.value.trim().toLowerCase(),h=i?l.filter(d=>[d.ckey,d.key,d.mob_name,d.mob_type].some(p=>String(p??"").toLowerCase().includes(i))):l;if(n(l.length),!h.length){a.replaceChildren(A(V("playersEmpty")));return}a.replaceChildren(...h.map(d=>{let p=typeof d.mob_id=="number"?d.mob_id:Number(d.mob_id??0),m=d.x!=null&&d.y!=null?`(${d.x}, ${d.y}, ${d.z??1})`:"";return r({player:d,mobId:p,pos:m})}))}async function c(){try{let i=await S.request(t+"/players",{signal:e});if(e.aborted)return;l=qn(i),s()}catch(i){if(e.aborted)return;n(),a.replaceChildren(A(V("unavailable",{msg:i instanceof Error?i.message:String(i)})))}}return o.oninput=s,$(c),ot(e,8e3,c),{search:o,list:a,refresh:c}}function za(t,e,r){let n=H(V("profIdle")),o=ne(200,1,1e4),a=ne(15,1,300),l=G();async function s(){try{let d=await S.request(e+"/profile/status",{signal:r});if(r.aborted)return;n.textContent=V(d.active?"profActive":"profIdle"),n.className="badge "+(d.active?"amber":"ok")}catch{n.textContent="—"}}function c(d){let p=[];if(d.ticks&&typeof d.ticks=="object"&&p.push(O(`Ticks: ${d.ticks.count} · Mean: ${Number(d.ticks.mean_ms??0).toFixed(2)} ms`)),d.phases_ms&&typeof d.phases_ms=="object"){let m=Object.entries(d.phases_ms).map(([g,b])=>{let v=typeof b=="number"?b:b.total_ms,_=typeof b=="object"&&b.pct!=null?` (${b.pct.toFixed(1)}%)`:"";return H(`${g}: ${Number(v??0).toFixed(1)}ms${_}`)});p.push(P(...m))}if(d.top_procs?.length)for(let m of d.top_procs.slice(0,20))p.push(f("div","vv-row",O(m.name),O(`${m.calls}× · ${Number(m.total_ms??0).toFixed(2)} ms (${Number(m.share_pct??0).toFixed(1)}%)`)));l.replaceChildren(...p.length?p:[A(u("done"))])}let i=ye(f("label","field",f("span","",V("profTicks")),o),f("label","field",f("span","",V("profSecs")),a)),h=P(K(V("profStart"),async()=>{await S.request(e+"/profile/start",{method:"POST",body:{max_ticks:o.valueAsNumber||200,max_seconds:a.valueAsNumber||15},signal:r}),F(u("done")),await s()},"primary"),K(V("profStop"),async()=>{let d=await S.request(e+"/profile/stop",{method:"POST",body:{format:"json"},signal:r});c(d),await s()}),K(V("profChrome"),async()=>{let d=await S.request(e+"/profile/stop",{method:"POST",body:{format:"chrome"},signal:r}),p=typeof d=="string"?d:JSON.stringify(d),m=new Blob([p],{type:"application/json"}),g=URL.createObjectURL(m),b=f("a");b.href=g,b.download=`${t.id}-profile-trace.json`,b.click(),setTimeout(()=>URL.revokeObjectURL(g),5e3),F(u("done")),await s()}));return $(s),{status:n,refresh:s,limits:i,buttons:h,result:l}}function qa(t,e,r){let n=ne(1,1,999),o=ne(1,1,999),a=ne(1,1,64),l=ne("",1,999999999),s=Q("","search");s.placeholder=V("vvFilter");let c=f("div","stack vv-list",A(V("vvEmpty"))),i=0,h=[],d="";function p(){let x=s.value.trim().toLowerCase(),T=x?h.filter(k=>k.key.toLowerCase().includes(x)||k.value.toLowerCase().includes(x)):h;c.replaceChildren(f("div","row",f("strong","",d),O(`${T.length}/${h.length}`)),...T.slice(0,120).map(k=>{if(!r)return f("div","vv-row",O(k.key),O(k.value));let y=Q(k.value);return f("div","vv-row vv-row-edit",O(k.key),y,K(V("vvSave"),async()=>{await ce(V("vvConfirm",{id:i,key:k.key,val:y.value}),{signal:e})&&(await S.request(t+"/vv/set",{method:"POST",body:{id:i,key:k.key,value:y.value},signal:e}),k.value=y.value,F(V("vvSaved",{key:k.key})))}))}))}async function m(x){l.value=String(x),c.replaceChildren(A(u("loading")));let T=await S.request(t+"/vv/obj",{query:{id:x},signal:e});if(e.aborted)return;i=x;let k=T.obj&&typeof T.obj=="object"?T.obj:T;d=`#${x} ${String(k.type??k.path??"")} ${String(k.name??"")}`.trim();let y=k.vars;Array.isArray(y)?h=y.map(q=>{if(Array.isArray(q))return{key:String(q[0]??""),value:String(q[1]??"")};let L=q;return{key:String(L.key??L.name??""),value:String(L.value??"")}}):y&&typeof y=="object"?h=Object.entries(y).map(([q,L])=>({key:q,value:typeof L=="string"?L:JSON.stringify(L)})):h=[],p(),c.scrollIntoView({behavior:"smooth",block:"nearest"})}s.oninput=()=>{i>0&&p()};let g=f("label","field vv-coord",f("span","","X"),n),b=f("label","field vv-coord",f("span","","Y"),o),v=f("label","field vv-coord",f("span","","Z"),a),_=f("label","field vv-oid",f("span","","Object ID"),l),M=f("div","vv-search",s);return{controls:f("div","vv-controls",g,b,v,K(V("vvTileBtn"),async()=>{c.replaceChildren(A(u("loading")));let x=await S.request(t+"/vv/tile",{query:{x:n.valueAsNumber||1,y:o.valueAsNumber||1,z:a.valueAsNumber||1},signal:e});if(e.aborted)return;let T=[];for(let k of["turf","area"])x[k]&&typeof x[k]=="object"&&T.push(x[k]);for(let k of["contents","atoms","objs","mobs","items"])if(Array.isArray(x[k]))for(let y of x[k])T.push(y);if(!T.length){c.replaceChildren(O(JSON.stringify(x,null,2)));return}c.replaceChildren(...T.map(k=>{let y=Number(k.id??k.ref_id??0);return f("div","record",P(O(`#${y}`),f("strong","",String(k.name??"")),O(String(k.type??k.path??"")),y>0?K(V("vvObjBtn"),()=>m(y),"text-btn"):""))}))}),_,K(V("vvObjBtn"),()=>{if(l.valueAsNumber>0)return m(l.valueAsNumber)},"primary"),M),result:c,load:m}}function Ha(t,e,r,n,o=()=>{}){let a=G(A(u("loading")));async function l(){let s=await S.request(t+"/configs/backups",{signal:e});if(e.aborted)return;let c=s.backups??[];if(n(c.length),!c.length){a.replaceChildren(A(V("backupsEmpty")));return}a.replaceChildren(...c.slice(0,40).map(i=>f("div","record",P(f("strong","",i.target_path||i.name),O(ue(i.size_bytes)),A(Ia(i.modified_ms))),P(O(i.name),K(V("preview"),async()=>{let h=await S.request(t+"/configs/backups/read",{query:{name:i.name},signal:e}),d=f("pre","diff",h.raw),p=Ae(h.target_path||i.name,d,N("cancel",()=>p.close()))}),r?K(V("restore"),async()=>{let h=i.target_path||i.name;if(!await ce(V("restoreConfirm",{name:i.name,target:h}),{danger:!0,signal:e}))return;let d=await S.request(t+"/configs/backups/restore",{method:"POST",body:{name:i.name},signal:e});F(V("restored",{path:d.path||h})),o(),await l()},"primary"):""))))}return $(l),{list:a,refresh:l}}var Ct=(t,e,r=0,n=1/0)=>Math.min(n,Math.max(r,Math.round(Number(t)||e))),Fn=t=>Ct(t,500,250,1e4);function vr(t){return!Number.isFinite(t)||t<=0?["0","GiB"]:t%1024===0?[String(t/1024),"GiB"]:[String(t),"MiB"]}function Wn(t,e){let r=Number(t);return!Number.isFinite(r)||r<=0?0:Math.round(r*(e==="GiB"?1024:1))}var Fa={replaySettings:["整局回放配置","Full-round replay settings"],replayHz:["采样频率 (Hz，1–100)","Sample rate (Hz, 1–100)"],replayKeyframeSecs:["关键帧间隔 (秒)","Keyframe interval (s)"],replayMaxDisk:["磁盘配额（0 = 不限制）","Disk quota (0 = unlimited)"],replayMaxRounds:["最大保留回合数（0 = 不限制）","Max archived rounds (0 = unlimited)"],hotWatchIntervalMs:["轮询间隔 (ms，250–10000)","Poll interval (ms, 250–10000)"],saveReplayConfig:["保存并实时生效","Save & apply live"],replayConfigSaved:["回放配置已保存并实时生效","Replay settings saved & applied"],replayStorage:["回放存储占用","Replay storage usage"],storageSummary:["已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}"],storageSummaryNoQuota:["已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}"],chatMessages:["{n} 条聊天","{n} chat"],statSnapshots:["{n} 次状态栏","{n} stats"],deleteReplay:["删除回放","Delete replay"],confirmDeleteReplay:["确定永久删除回放存档 {id} 吗？","Permanently delete replay archive {id}?"],replayDeleted:["已删除回放 {id}","Deleted replay {id}"],unpublishedBadge:["未公开","Private"],recoveredBadge:["恢复档","Recovered"],adminTrackBadge:["管理轨","Admin"],exportClipBtn:["导出视频","Export clip"],recoveredStoragePart:[" · 恢复档 {count} 个 ({size})"," · {count} recovered ({size})"],unlimited:["不限制","Unlimited"],hotReloadConfig:["热更新配置（服主台）","Hot-reload configuration"],hotWatchAuto:["自动监听文件变更","Auto-watch source files"],hotWatchClient:["监听网页前端资源","Watch web client assets"],saveHotReload:["保存热更新配置","Save & apply hot-reload"],hotReloadSaved:["热更新配置已保存并实时生效","Hot-reload configuration updated"],reloadClientNow:["热刷新网页客户端","Reload web client"],hotReloadDisabledHint:["实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。","Hot reload was disabled at boot; enable it and restart to activate live reload."],waitingVote:["等待地图投票…","Waiting for map vote…"],standbyRoundEndHint:["穿梭机返航 / 回合结束自动预热","Auto-prewarms on shuttle / round-end"],standbyReasonShuttle:["穿梭机返航触发","Shuttle departure"],standbyReasonVoted:["投票选图完成触发","Map vote finalized"],standbyReasonCountdown:["回合结束倒计时触发","Round-end countdown"],standbyReasonChanged:["地图变更自动重预热","Re-warming after map change"],standbyReasonManual:["手动触发","Manual"]};function te(t,e){let r=S.desk&&u("rt_"+t,e);if(r&&r!=="rt_"+t)return r;let n=Fa[t];if(!n)return u(t,e);let a=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?n[0]:n[1];return e?a.replace(/\{(\w+)\}/g,(l,s)=>String(e[s]??l)):a}function Rt(t,e){return f("label","field",f("span","",te(t)),e)}function Vn(t,e,r){let n=Q("","checkbox");return n.checked=e,n.onchange=()=>r?.(n.checked),f("label","check",n,te(t))}function wr(t,e,r=""){return K(te(t),e,r)}function Wa(t,e){t.value=e,t.dispatchEvent(new Event("change",{bubbles:!1}))}function mt(t,e){let r=t.querySelector("input");r&&(r.checked=e)}function Qe(t){return!!t.querySelector("input")?.checked}function Va(t){if(!t||t<1e3)return"";let e=Math.floor(t/1e3),r=Math.floor(e/3600),n=Math.floor(e%3600/60),o=e%60;return r>0?`${r}:${String(n).padStart(2,"0")}:${String(o).padStart(2,"0")}`:`${n}:${String(o).padStart(2,"0")}`}function $n(t,e,r,n={}){let{standby:o,recording:a,archives:l,storage:s,replaySettings:c,hotReload:i,refresh:h,update:d}=$a(t,e,r,n),p=(n.can??(()=>!0))("manage_hot_reload");return{card:G(J("roundControls",G(o,a),s,P(f("h4","",u("archives")),N("refresh",h,"text-btn")),l,c),f("div",p?"rounds-grid":"stack",i.panel,Wt(t,r))),update:d}}function $a(t,e,r,n={}){let o=n.instance,a=n.can??(()=>!0),l=a("operate_instance"),s=a("operate_replays"),c=a("manage_replays"),i=a("manage_hot_reload"),h=H(""),d=A(""),p=H(u("waiting")),m=O(""),g=Q();g.placeholder=u("bookmarkName"),g.setAttribute("aria-label",g.placeholder),g.maxLength=120;let b=f("div","replay-list",A(u("loading"))),v=[],_=f("div","storage-fill");_.style.width="0%";let M=A(u("waiting")),w=O(""),x=f("div","storage-meter",P(f("strong","",te("replayStorage")),w),f("div","storage-bar",_),M);x.hidden=!0;function T(C){if(!C){x.hidden=!0;return}x.hidden=!1,w.textContent=C.dir||"data/replays";let I=C.max_disk_mib>0?C.max_disk_mib*1024*1024:0,z=I>0?Math.min(100,Math.round(C.total_bytes/I*100)):0;_.style.width=(I>0?Math.max(z,C.total_bytes>0?2:0):0)+"%",_.className="storage-fill"+(z>=90?" full":z>=70?" warn":"");let X=C.disk_available_bytes!=null?ue(C.disk_available_bytes):"—",B=C.pending_bytes>0?ue(C.pending_bytes):"0 B",Z=C.recovered_count>0?te("recoveredStoragePart",{count:C.recovered_count,size:ue(C.recovered_bytes)}):"";M.textContent=(I>0?te("storageSummary",{used:ue(C.total_bytes),quota:ue(I),archives:C.archive_count,pending:B,free:X}):te("storageSummaryNoQuota",{used:ue(C.total_bytes),archives:C.archive_count,pending:B,free:X}))+Z,$t.hidden=C.pending_count===0}let k=!1,y=()=>{k=!0},q=_e("replayEnabled",o?.replay_enabled??!0,y),L=_e("replayPublish",o?.replay_publish??!0,y),Y=_e("replayIncludeChat",o?.replay_include_chat??!0,y),de=_e("replayIncludeStatpanel",o?.replay_include_statpanel??!0,y),D=ne(o?.replay_record_hz??2,1,100);D.step="1";let U=ne(o?.replay_keyframe_secs??180,1);U.step="1";let[ee,ie]=vr(o?.replay_max_disk_mib??4096),le=ne(ee,0);le.step="any";let se=oe([["GiB","GiB"],["MiB","MiB"]],ie),ve=P(le,se),ke=ne(o?.replay_max_rounds??50,0);ke.step="1";for(let C of[D,U,le,ke])C.addEventListener("input",y),C.addEventListener("change",y);se.addEventListener("change",y);function Xe(C){if(!C||k)return;mt(q,C.enabled),mt(L,C.publish_after_round_end),mt(Y,C.include_chat),mt(de,C.include_statpanel),D.value=String(C.record_hz),U.value=String(C.keyframe_secs);let[I,z]=vr(C.max_disk_mib);le.value=I,Wa(se,z),ke.value=String(C.max_rounds),k=!1}let Pe=wr("saveReplayConfig",async()=>{let C=Qe(q),I=Qe(L),z=Qe(Y),X=Qe(de),B=Ct(D.value,2,1,100),Z=Ct(U.value,180,1),me=Wn(le.value,se.value),we=Ct(ke.value,0);D.value=String(B),U.value=String(Z),ke.value=String(we),await S.request(t,{method:"PUT",signal:r,body:{replay_enabled:C,replay_publish:I,replay_include_chat:z,replay_include_statpanel:X,replay_record_hz:B,replay_keyframe_secs:Z,replay_max_disk_mib:me,replay_max_rounds:we}}),await Ga(t,{enabled:C,publish_after_round_end:I,include_chat:z,include_statpanel:X,record_hz:B,keyframe_secs:Z,max_disk_mib:me,max_rounds:we},r),k=!1,await n.onInstanceUpdated?.(),F(te("replayConfigSaved")),await Promise.allSettled([Vt(),Re()])},"primary"),Ze=Dt(te("replaySettings"),!1,f("div","toggle-row",q,L,Y,de),ye(Rt("replayHz",D),Rt("replayKeyframeSecs",U),Rt("replayMaxDisk",ve),Rt("replayMaxRounds",ke)),P(Pe)),Ie=!1,ft=0,Fe=!1,We=!!(o?.hot_reload??!0),Me=()=>{Ie=!0},ge=H(u("waiting")),Ne=O(""),Ue=A(te("hotReloadDisabledHint"));Ue.hidden=!0;let je=f("pre","diagnostic");je.hidden=!0;let Se=_e("flag_hot_reload",o?.hot_reload??!0,Me),Ve=Vn("hotWatchAuto",o?.hot_reload_watch??!0,Me),et=Vn("hotWatchClient",!0,Me),Ce=ne(o?.hot_reload_interval_ms??500,250,1e4);Ce.step="50",Ce.addEventListener("input",Me),Ce.addEventListener("change",Me);async function Be(){if(!(Fe||r.aborted)){Fe=!0,ft=Date.now();try{let C=await S.request(t+"/hot-reload/status",{signal:r});if(r.aborted)return;We=!!C.enabled,n.onHot?.(C),ge.className="badge "+(C.enabled?C.watch?"ok":"amber":""),ge.textContent=C.enabled?u("enabled")+" · "+u("watch")+" "+u(C.watch?"enabled":"disabled"):u("disabled"),Ue.hidden=C.enabled;let I=Array.isArray(C.watched_files)?C.watched_files.length:C.watched_files??0;if(Ne.textContent=[u("watched_files")+" "+I,u("reload_count")+" "+(C.reload_count??0),C.failed_reload_count?u("failed_reload_count")+" "+C.failed_reload_count:"",C.last_reload_ms!=null?u("last_reload_ms")+" "+C.last_reload_ms+" ms":"","rsc#"+(C.rsc_rev??0)+" · client#"+(C.client_rev??0)].filter(Boolean).join(" · "),!Ie&&C.enabled){mt(Ve,!!C.watch),typeof C.watch_client=="boolean"&&mt(et,C.watch_client);let X=C.configured_interval_ms??C.interval_ms;typeof X=="number"&&X>0&&(Ce.value=String(X)),Ie=!1}let z=(C.errors??[]).map(X=>typeof X=="string"?X:JSON.stringify(X)).filter(Boolean);je.hidden=!z.length,je.textContent=z.join(`
`),ze.hidden=$e.hidden=!C.enabled}catch{if(r.aborted)return;n.onHot?.(),ge.className="badge",ge.textContent=u("stopped"),Ne.textContent="",je.hidden=!0,ze.hidden=$e.hidden=!0}finally{Fe=!1}}}let At=wr("saveHotReload",async()=>{let C=Qe(Se),I=Qe(Ve),z=Qe(et),X=Fn(Ce.value);Ce.value=String(X),await S.request(t,{method:"PUT",signal:r,body:{hot_reload:C,hot_reload_watch:I,hot_reload_interval_ms:X}}),We&&await Ka(t,{watch:I,watch_client:z,interval_ms:X},r),Ie=!1,await n.onInstanceUpdated?.(),F(te("hotReloadSaved")),await Be()},"primary"),ze=N("reload",async()=>{await S.request(t+"/hot-reload/trigger",{method:"POST",signal:r,body:{}}),F(u("reload")+" · "+u("done")),await Be()}),$e=wr("reloadClientNow",async()=>{await S.request(t+"/hot-reload/reload-client",{method:"POST",signal:r}),F(te("reloadClientNow")+" · "+u("done")),await Be()});ze.hidden=$e.hidden=!0;let ht=f("section","panel stack",f("h3","",te("hotReloadConfig")),P(ge,Ne),Ue,f("div","toggle-row",Se,Ve,et),ye(Rt("hotWatchIntervalMs",Ce)),P(At,ze,$e),je);function R(C){return C instanceof Error&&C.message==="warm standby disabled"?u("standbyDisabled"):Ye(C)}let E=0,re=0,fe=!1,ae=!1,pe=0,be;async function Re(){let C=++re;pe=Date.now();try{let I;try{let B=await S.request(t+"/replay/archives",{signal:r});if(C!==re)return;I=B.items,B.storage&&T(B.storage),B.config&&Xe(B.config)}catch(B){if(!(B instanceof he)||![404,405].includes(B.status))throw B;let Z=await S.request(t+"/replays",{signal:r,wrap:"replays"});if(C!==re)return;I=Array.isArray(Z)?Z:Z.items}if(!Array.isArray(I))throw Error(u("missing"));let z=new Set(I.map(B=>String(B.id??B.round_id??B.filename??"").replace(/\.dmrec$/,""))),X=[...I];for(let B of v){let Z=String(B.id??B.filename??"").replace(/\.dmrec$/,"");Z&&!z.has(Z)&&(z.add(Z),X.push({...B,id:Z,recovered:!0,published:!1}))}b.replaceChildren(...X.map(B=>{let Z=String(B.id??B.round_id??B.filename??"").replace(/\.dmrec$/,""),me=!!(B.recovered||Z.endsWith(".recovered")),we=jn(e,B),De=!me&&B.published!==!1,bt=Ar(Sr(t+"/replay/archives/"+encodeURIComponent(Z)+"/file",S.token?{token:S.token}:void 0)),Jn=De?we.download:bt,yt=f("a","button",u("downloadReplay"));yt.href=Jn,yt.download=B.filename||Z+".dmrec";let rt=f("a","button",u("watchReplay"));rt.href=De?we.watch:bt;let xr="";if(De||n.embedded&&parent!==window){let Ee=f("a","button",te("exportClipBtn"));if(n.embedded&&parent!==window)Ee.href=De?we.watch:bt,Ee.onclick=Le=>{Le.preventDefault();let Pt=De?we.download:new URL(bt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Pt,assetBase:e,title:B.map_name||Z,export:!0},location.origin)};else{let Le=new URL(we.watch);Le.searchParams.set("export","1"),Ee.href=Le.href,Ee.target="_blank",Ee.rel="noopener noreferrer"}xr=Ee}n.embedded&&parent!==window?rt.onclick=Ee=>{Ee.preventDefault();let Le=De?we.download:new URL(bt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Le,assetBase:e,title:B.map_name||Z},location.origin)}:(rt.target="_blank",rt.rel="noopener noreferrer",De||(rt.hidden=!0)),yt.target="_blank",yt.rel="noopener noreferrer";let Yn=c?N("remove",async()=>{if(!await ce(te("confirmDeleteReplay",{id:Z}),{title:"remove",danger:!0,signal:r}))return;let Le=await S.request(t+"/replay/delete",{method:"POST",signal:r,body:{id:Z}});Le.storage&&T(Le.storage),v=v.filter(Pt=>String(Pt.id??Pt.filename??"").replace(/\.dmrec$/,"")!==Z),F(te("replayDeleted",{id:Z})),await Re()},"danger"):"";return P(O(Z),me&&H(te("recoveredBadge"),"amber"),!De&&!me&&H(te("unpublishedBadge"),"amber"),B.admin_track&&H(te("adminTrackBadge"),""),A(Ft(B)),rt,xr,yt,De&&N("copyReplay",()=>Ge(we.watch),"text-btn"),Yn)})),X.length||b.append(A(u("none"))),n.onArchives?.(X.length)}catch(I){C===re&&!r.aborted&&b.replaceChildren(A(I instanceof he&&I.status===404?u("unpublished"):R(I)))}}async function Vt(){let C=++E;ae=!0;try{let I=await S.request(t+"/replay/status",{signal:r});if(C!==E)return;if(typeof I.recording!="boolean")throw Error(u("missing"));let z=I.recording;v=(I.recovered??[]).map(me=>({...me,id:String(me.name??me.id??"").replace(/\.dmrec$/,""),filename:me.name??me.filename,recovered:!0,published:!1})),p.className="badge "+(z?"ok":""),p.textContent=u(z?"recording":"idle");let X=I.ticks??I.total_ticks,B=I.bytes??I.bytes_written??I.size_bytes,Z=Va(I.duration_ms);m.textContent=[X!=null?X+" ticks":be!=null?u("roundTick",{n:be}):"— ticks",Z,B==null?"— B":ue(B),I.chat_count?te("chatMessages",{n:I.chat_count}):"",I.stat_snapshots?te("statSnapshots",{n:I.stat_snapshots}):"",I.dropped&&u("replayDropped",{n:I.dropped})].filter(Boolean).join(" · "),gt.hidden=!s,gt.textContent=u(z?"stopReplay":"startReplay"),tt.hidden=!z||!s,I.config&&Xe(I.config),I.storage&&T(I.storage)}catch(I){if(C!==E||r.aborted)return;p.className="muted",p.textContent=R(I),m.textContent="",gt.hidden=tt.hidden=!0}finally{C===E&&(ae=!1)}}async function Tt(C,I){if(!fe){fe=Gt.inert=Kt.inert=!0,++E;try{let z=await S.request(t+"/"+C,{method:"POST",signal:r,body:I});I&&(g.value=""),(C==="replay/stop"||C==="replay/recover")&&$(Re),F(z.message||u("roundQueued")),(C==="replay/start"||C==="replay/stop")&&await new Promise(X=>setTimeout(X,250))}catch(z){r.aborted||F(R(z),!0)}finally{r.aborted||await Vt(),fe=Gt.inert=Kt.inert=!1}}}let gt=N("startReplay",()=>Tt(tt.hidden?"replay/start":"replay/stop")),$t=N("recoverPartial",()=>Tt("replay/recover"));$t.hidden=!0;let _r=N("addBookmark",()=>{if(g.value.trim())return Tt("replay/bookmark",{label:g.value.trim()});g.focus()});g.onkeydown=C=>{C.key==="Enter"&&!C.isComposing&&_r.click()};let tt=P(g,_r);tt.classList.add("bookmark"),gt.hidden=tt.hidden=!0,Ze.hidden=!c,ht.hidden=!i;let Gt=P(A(u("standby")),h,d,l&&N("warmNext",()=>Tt("prewarm-next-round"),"primary")),Kt=P(A(u("liveReplay")),p,m,gt,c&&$t,tt);function Kn(C){let I=C?.raw_status,z=typeof I?.warm_standby=="object"&&I.warm_standby?I.warm_standby:void 0,X=I?.warm_standby_bytes??z?.bytes;be=C?.tick;let B=Un(I);h.textContent=te(B)+(X?" · "+ue(X):""),h.className="badge "+(B==="warming"||B==="waitingVote"?"amber":/ready/i.test(B)?"ok":"");let Z={shuttle_escape:te("standbyReasonShuttle"),shuttle_map_voted:te("standbyReasonVoted"),round_end_countdown:te("standbyReasonCountdown"),map_changed:te("standbyReasonChanged"),manual:te("standbyReasonManual")},me=[z?.map_name?`🗺 ${z.map_name}`:"",z?.reason?Z[z.reason]??z.reason:z?.mode==="round-end"&&B==="idle"?te("standbyRoundEndHint"):"",z?.build_ms&&/ready/i.test(B)?`${(z.build_ms/1e3).toFixed(1)}s`:"",z?.swaps_total?`×${z.swaps_total}`:"",z?.last_error?`⚠ ${z.last_error}`:""].filter(Boolean);d.textContent=me.join(" · "),!fe&&!ae&&$(Vt),Date.now()-pe>3e4&&$(Re),Date.now()-ft>5e3&&$(Be)}return{standby:Gt,recording:Kt,archives:b,storage:x,replaySettings:Ze,hotReload:{panel:ht,state:ge,metrics:Ne,hint:Ue,errors:je,buttons:[ze,$e]},refresh:Re,update:Kn}}async function Ga(t,e,r){await Gn(t+"/replay/config",{...e,apply_now:!0},r)}async function Ka(t,e,r){await Gn(t+"/hot-reload/config",e,r)}async function Gn(t,e,r){try{await S.request(t,{method:"POST",signal:r,body:e})}catch(n){if(!(n instanceof he)||![404,409,502,503].includes(n.status))throw n}}Mt(Pr);document.head.append(f("style","",Tr));nt.tools={access:Kr,atelier:Dn,configPanel:On,developer:zn,liveOps:Hn,roundControls:$n,demoTransport:$r};})();
