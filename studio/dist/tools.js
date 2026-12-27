"use strict";(()=>{var st=document.currentScript,{action:K,addMessages:Et,api:R,area:lr,badge:W,btn:O,buildApiUrl:dr,buildAtelierImageUrl:cr,copy:Ze,disclosure:Lt,el:m,field:G,form:kt,grid:we,HttpError:Ie,imports:pr,input:Z,modal:je,mono:D,muted:T,numeric:se,panel:J,poll:lt,row:P,run:Y,scoped:xt,segment:St,select:de,stack:$,t:p,toast:Q,toggle:ke,withBridgeToken:ur,withBrowse:ia}=st.services;function fe(e,t={}){return t.signal?.aborted?Promise.resolve(!1):new Promise(r=>{let a=!1,i=c=>{a||(a=!0,r(c))},n=m("button","",t.cancelLabel||p("cancel"));n.type="button",n.dataset.confirmCancel="true";let l=m("button",t.danger?"danger":"primary",t.confirmLabel||p("confirm"));l.type="button",l.dataset.confirmOk="true";let s=m("p","confirm-modal-msg",e),d=m("div","row confirm-modal-actions",n,l),o=je(t.title||"confirm",s,d);o.classList.add("confirm-modal"),o.dataset.confirmModal="true";let h=()=>{i(!1),o.open&&o.close()};t.signal?.addEventListener("abort",h,{once:!0}),n.onclick=()=>{i(!1),o.close()},l.onclick=()=>{i(!0),o.close()},o.addEventListener("cancel",()=>i(!1),{once:!0}),o.addEventListener("close",()=>{t.signal?.removeEventListener("abort",h),i(!1)},{once:!0}),(t.danger?n:l).focus()})}var mr=`/* Workbench & Tool Views (loaded lazily with tools.js) */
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
`;var fr=`editRegion|在此建造|Build here|在此建造|ここで建築|여기서 건축|Строить здесь|Construir aquí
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
partialPush|文件已保存，热推失败 · {error}|File saved, hot-push failed · {error}|文件已保存，熱推失败 · {error}`;var hr={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var Ct=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];var gr=`brand|DMRun Studio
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
externalGitHint|外部托管实例：拉取更新后将直接原地同步并触发实时热更新，不会等待回合结束或重启进程。|External systemd instance: pulls fast-forward in place and trigger live hot reload without waiting for round end or restarting.|外部託管實例：拉取更新後將直接原地同步並觸發即時熱更新，不會等待回合結束或重啟進程。|||Внешний сервер под systemd: обновления подтягиваются fast-forward на месте и сразу применяются горячей перезагрузкой, без ожидания конца раунда и перезапуска.`;var br=["zh-Hans","zh-Hant","en","ja","ko","ru","es"];var Be=Object.fromEntries(br.map(e=>[e,Object.create(null)]));Be.zh=Be["zh-Hans"];function wn(e){for(let t of e.split(`
`)){if(!t)continue;let[r,a,i,n,...l]=t.split("|");Be.zh[r]=a,Be.en[r]=i||a,Be["zh-Hant"][r]=n||a,br.slice(3).forEach((s,d)=>Be[s][r]=l[d]||Be.en[r])}}wn(gr);var _n="zh-Hans";function Ge(e,t={}){return(Be[_n][e]??Be.en[e]??e).replace(/\{(\w+)\}/g,(r,a)=>String(t[a]??r))}var Ce=new Map,yr="icons/objects/maintenance_drone.dmi",vr="greyscale/configs/maintenance_drone.json",kn="_maps/station/orbital.dmm";function Nt(e,t=1,r=1){return{name:e,dirs:t,frames:r,delays:Array(r).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function Gt(e,t){let r=document.createElement("canvas");return r.width=e,r.height=t,r}function kr(e,t,r,a,i,n){let l=r+(i%3===1?1:0),s=(d,o,h,c,u)=>{e.fillStyle=u,e.fillRect(t+d,l+o,h,c)};s(6,9,20,14,"#192735"),s(4,12,24,8,n[0]),s(8,7,16,16,n[0]),s(7,10,18,8,n[1]),s(9,11,14,5,"#153144"),s(10+a%3,12,4,2,n[2]),s(19,12,2,2,n[2]),s(5,21,6,4,"#52657b"),s(21,21,6,4,"#52657b"),s(7,25,2,1+i%3,n[2]),s(23,25,2,1+i%3,n[2]),s(13,18,6,2,"#334155"),s(18,4,2,4,"#8795a4"),s(17,3,3,2,n[2])}function wr(e,t,r,a,i=!1){let n=Gt(t*a.dirs,r*a.frames),l=n.getContext("2d");if(i)for(let d=0;d<a.frames;d++)for(let o=0;o<a.dirs;o++)kr(l,o*t,d*r,o,d,["#c17825","#efd395","#5eead4"]);let s={path:e,width:t,height:r,cols:a.dirs,rows:a.frames,sheet_width:n.width,sheet_height:n.height,states:[a],png_base64:n.toDataURL().split(",")[1]};return Ce.set(e,s),s}function xr(e){return"data:image/png;base64,"+Ce.get(e).png_base64}var Ot=[["space","#131e30"],["hallway","#527385"],["engineering","#ce9340"],["medical","#66afa7"],["bridge","#7589ab"]],Xe=64,$e=40;function Sr(e,t,r){return e<4||e>60||t<5||t>35?0:t>=18&&t<=21||e>=30&&e<=33?1:t<8||t>32||e%14<2?0:2+(Math.floor(e/14)+Math.floor(t/20)+r)%3}function _r(e,t,r){let a=Sr(e,t,r),i=[{path:"/area/"+Ot[a][0],kind:"area",vars:[]},{path:a?"/turf/open/floor/plating":"/turf/open/space",kind:"turf",vars:[]}];return a&&e%7===0&&t%5===0&&i.push({path:"/obj/machinery/light",kind:"obj",vars:[{key:"dir",value:"2"}]}),a&&e%19===0&&t%11===0&&i.push({path:"/mob/living/silicon/robot",kind:"mob",vars:[]}),{x:e,y:t,z:r,key:"a"+a,prefabs:i}}function Cr(e,t,r){!Ce.size&&e.startsWith("dmi/")&&wr(yr,32,32,Nt("hover",4,4),!0);let a=String(t.path??r.path??""),i=Number(t.z??1),n=String(t.q??"").toLowerCase(),l=s=>s.filter(d=>d.toLowerCase().includes(n)).map(d=>({path:d,name:d.split("/").pop(),size:Ce.get(d)?.png_base64.length??2048}));switch(e){case"dmi/tree":return{files:l([...Ce.keys()]),total:Ce.size};case"dmi/meta":return structuredClone(Ce.get(a));case"dmi/create":if(Ce.has(a))throw Error(Ge("duplicate"));return wr(a,Number(r.width),Number(r.height),Nt(String(r.initial_state),Number(r.dirs),Number(r.frames)));case"dmi/save":{let s=Ce.get(a),d=structuredClone(r.states),o=d.reduce((g,b)=>g+b.frames*b.dirs,0),h=atob(String(r.png_base64).slice(0,32)),c=g=>[0,1,2,3].reduce((b,_)=>b*256+h.charCodeAt(g+_),0),u=c(16),f=c(20);return Ce.set(a,{...s,states:d,cols:u/s.width,rows:f/s.height,sheet_width:u,sheet_height:f,png_base64:String(r.png_base64)}),{path:a,state_count:d.length,slots:o}}case"gags/list":return{configs:l([vr]),total:1};case"gags/config":return{path:vr,name:"maintenance_drone",states:["hover","alert"],color_slots:3,color_ids:[1,2,3],inferred_icon_path:yr,raw_config:{}};case"gags/render":{let s=Gt(32,32),d=r.colors;return kr(s.getContext("2d"),0,0,Number(r.dir),r.icon_state==="alert"?1:0,d),{width:32,height:32,png_base64:s.toDataURL().split(",")[1],layers:d.map((o,h)=>({layer_type:"icon_state",icon_state:["body","shell","visor"][h],applied_color:o,blend_mode:"multiply",found:!0}))}}case"dmm/list":return{files:l([kn]),total:1};case"dmm/summary":{let s=Gt(Xe,$e),d=s.getContext("2d"),o=Ot.map(()=>0),h=0,c=0;for(let u=1;u<=$e;u++)for(let f=1;f<=Xe;f++){let g=Sr(f,u,i);o[g]++,d.fillStyle=Ot[g][1],d.fillRect(f-1,$e-u,1,1),g&&f%7===0&&u%5===0&&h++,g&&f%19===0&&u%11===0&&c++}return{width:Xe,height:$e,z_levels:[1,2],z_level:i,areas:Xe*$e,unique_areas:5,total_keys:5,turfs:Xe*$e,objs:h,mobs:c,minimap_width:Xe,minimap_height:$e,scale:1,minimap_png_base64:s.toDataURL().split(",")[1],legend:Ot.map(([u,f],g)=>({id:u,label:"/area/"+u,color:f,count:o[g]}))}}case"dmm/tile":return _r(Number(t.x),Number(t.y),i);case"dmm/search":{let s=[];for(let d of[1,2])for(let o=1;o<=$e;o++)for(let h=1;h<=Xe;h++){let c=_r(h,o,d);for(let u of c.prefabs)u.path.includes(n)&&s.push({x:h,y:o,z:d,path:u.path,kind:u.kind,key:c.key})}return{matches:s.slice(0,200),total_matches:s.length,truncated:s.length>200}}default:throw Error(Ge("missing"))}}function Mr(e,t){return{id:e,name:t,repo_url:hr.nova.repo,branch:"master",dme_path:"tgstation.dme",worktree_dir:null,auto_pull_interval_mins:15,auto_deploy_mode:"round_end",webhook_secret:"preview-hook-"+e,http_port:8390,bind_addr:"127.0.0.1",byond_native_port:8392,byond_topic_port:8392,lenient:!0,fast_init:!0,no_cache:!1,hot_reload:!0,hot_reload_watch:!0,defines:["CBT"],auth_mode:"legacy",server_name:t,server_desc:"",server_region:"APAC",server_tags:["SS13"],public_url:"",hub_url:"",hub_public_key:"",admin_token:"",auto_start:!0,auto_restart:!0,extra_args:[],extra_env:{},build_command:[],test_merges:[],resolved_worktree_dir:"worktrees/"+e,webhook_path:"/api/v1/instances/"+e+"/webhook",runtime:{state:"stopped",git_commit:"8b27a4f",previous_commit:"a65d7bc",git_dirty:!1,pending_deploy:!1,crash_count:0}}}var xe=Mr("nova-sector","NovaSector");xe.runtime.state="running";xe.runtime.started_at_ms=Date.now()-724e4;xe.runtime.last_pull_at_ms=Date.now()-26e4;xe.runtime.deployment={phase:"active",last_success_ms:xe.runtime.started_at_ms,active_sha256:"abc4a1bdef",previous_sha256:"9c616ff240",rollback_count:0};xe.test_merges.push({pr_number:516,title:"Engineering shuttle lighting",enabled:!0,commit_sha:"2dc8a91",last_status:"merged",last_message:"Fast-forward"});var dt=[xe],ct=new Map,Qt=new Set,Rt={round_id:"42",map_name:"MetaStation",duration_ms:382e4,size_bytes:34078720,markers_count:3,kind:"visual",status:"final",path:"data/replays/42.dmrec"},Ar={kind:"visual",status:"partial",round_id:"43",map_name:"Delta",size_bytes:131072,path:"data/replays/.pending/43.dmrec.partial"},$t={...Ar,status:"recovered",path:"data/replays/.recovered/43.recovered.dmrec",name:"43.recovered.dmrec",duration_ms:25e3},It=!1,Rr=new Map([[xe.id,[{id:"1",captured_unix_ms:Date.now()-45e3,tick:139800,spike_ms:99,budget_ms:50,trigger_reason:"lag_spike",client_count:26}]]]),Kt=1;function xn(e){let t=Math.floor((Date.now()-(e.runtime.started_at_ms??Date.now()))/1e3),r=e.runtime.state==="running";e.runtime.telemetry={raw_status:{next_round_standby:Qt.has(e.id)},online:r,ready:r,phase:r?"playing":"offline",players:r?26+Math.round(3*Math.sin(t/33)):0,tick:r?t*20:0,tick_lag_ms:r?+(12.5+2*Math.sin(t/8)).toFixed(2):0,uptime_secs:r?t:0,boot:1,world_name:e.name,sampled_at_ms:Date.now(),save_warnings:0,runtime_errors:0,round:r?{first_view_ms:870,fast_init:{ticks:42,overruns:1,max_ms:56,input_wait_ms:0},first:{ticks:1200,overruns:6,max_ms:62,input_wait_ms:26},second:{ticks:1200,overruns:0,max_ms:20,input_wait_ms:7},steady:{ticks:122500,overruns:0,max_ms:13.4,input_wait_ms:6.5}}:void 0}}var Pr=new Map,Sn=[`{
  "defines": ["CBT"],
  "hot_reload": true
}
`,`SERVERNAME NovaSector
ALLOW_WEBCLIENT
`,`VOTE_DELAY 60
`,`preview_admin = Host
`,`Welcome aboard NovaSector.
`],Jt=new Map;function Tt(e){return Jt.has(e)||Jt.set(e,{files:new Set(Ct),folders:new Set(["config/title_music"])}),Jt.get(e)}var Yt=(e,t)=>Pr.get(e+"/"+t)??Sn[Ct.indexOf(t)]??"";function Cn(e,t){return t?Object.entries(JSON.parse(e)).map(([r,a],i)=>({line:i+1,key:r,value:typeof a=="string"?a:JSON.stringify(a),kind:typeof a,comment:""})):e.trimEnd().split(`
`).map((r,a)=>{let[i,...n]=r.split(/\s+/);return{line:a+1,key:i,value:n.join(" "),kind:i?i.startsWith("#")?"comment":"string":"blank",comment:r.slice(1)}})}var Tr={enabled:!0,watch:!0,watch_client:!0,interval_ms:500,configured_interval_ms:500,watched_files:148,rsc_rev:12,skin_rev:3,client_rev:7,reload_count:6,failed_reload_count:0,last_reload_ms:18,last_changed_files:["code/modules/shuttle/engine.dm"],recompiled_procs:["/obj/machinery/shuttle/engine/process"],total_procs_reloaded:14,total_assets_reloaded:3,errors:[]},pt=new Map,Rn={ticks:{count:120,mean_ms:12.8},phases_ms:{vm:71,gc:8,view:16,input:4,hot_reload:1},top_procs:[{name:"/datum/controller/master/Loop",calls:120,self_ms:520,total_ms:780,share_pct:54},{name:"/datum/controller/subsystem/atmos/fire",calls:60,self_ms:310,total_ms:385,share_pct:32}],top_natives:[{name:"view",calls:2160,total_ms:48,share_pct:62},{name:"get_dist",calls:5490,total_ms:16,share_pct:21}]},Dr=(e,{method:t="GET",query:r={},body:a={}})=>{let i=a;if(e.startsWith("atelier/"))return Cr(e.slice(8),r,i);if(e==="instances"){if(t==="POST"){let o=Object.assign(Mr("preview-"+ ++Kt,String(i.name)),i);return dt.push(o),o}return dt.forEach(xn),structuredClone(dt)}if(e.startsWith("dev/")){if(e==="dev/replays")return[Rt,It?$t:Ar,{kind:"deterministic",status:"final",path:"audit.dmreplay",size_bytes:2048}];if(e==="dev/replays/verify")return{passed:!0,elapsed_ms:47,exit_code:0,stderr:"[demo] 40 checkpoints"};let o=String(r.instance??i.instance_id??xe.id);pt.has(o)||pt.set(o,{hot:structuredClone(Tr),active:!1});let h=pt.get(o);if(e.endsWith("toolchain"))return Object.fromEntries(["dmrun-lsp","dmrun-dap","dmrun-pack","./dm"].map(c=>[c,{available:!0}]));if(e.endsWith("hot-reload"))return t==="POST"&&(h.hot.reload_count++,h.hot.total_procs_reloaded++,h.hot.rsc_rev++),h.hot;if(e.endsWith("/start")&&(h.active=!0),e.endsWith("/stop")&&(h.active=!1),r.format==="chrome")return{traceEvents:[{ph:"X",name:"world.tick",pid:1,tid:1,ts:0,dur:12800}]};if(e.includes("/profile/"))return{...Rn,active:h.active}}let[,n,...l]=e.split("/"),s=l.join("/"),d=dt.find(o=>o.id===decodeURIComponent(n));if(!d)throw Error(Ge("missing"));if(l[0]==="incidents"){let o=Rr.get(n)??[];if(!l[1])return o.slice();if(l[1]==="capture"&&t==="POST")return o.unshift({id:String(++Kt),captured_unix_ms:Date.now(),tick:d.runtime.telemetry?.tick??0,spike_ms:99,budget_ms:50,trigger_reason:"manual",client_count:26}),Rr.set(n,o),{ok:!0};let h=o.find(c=>c.id===l[1]);if(!h)throw Error(Ge("missing"));return{manifest:h,ticks:[{tick:h.tick-1,vm_ms:22,gc_ms:1,view_ms:9,input_ms:0},{tick:h.tick,vm_ms:71,gc_ms:8,view_ms:16,input_ms:4}],heap_summary:{total_objs:24910,live_lists:1506,gc_pending:47,gc_collecting:9,top_types:[["/turf/open/floor",10481],["/obj/item",3245]]},stacks_folded:`tick;vm;/mob/Life 52000
tick;vm;/datum/controller/subsystem/atmos/fire 19000`}}if(s==="replay/recover"&&t==="POST"){let o=!It&&d===xe;return o&&(It=!0),{recovered:o?[{name:$t.name,incomplete:!0,discarded_tail_bytes:38}]:[],skipped:0,errors:[]}}if(s==="replays")return[Rt];if(/^replay\/(archives|config|delete)$/.test(s)){let o=d._rc??={enabled:!0,record_hz:5,keyframe_secs:15,max_disk_mib:4096,max_rounds:50,publish_after_round_end:!0,include_chat:!0,include_statpanel:!0};s==="replay/config"&&t==="POST"&&Object.assign(o,i);let h={archive_count:1,archive_bytes:Rt.size_bytes,pending_count:0,pending_bytes:0,total_bytes:Rt.size_bytes,max_disk_mib:o.max_disk_mib,max_rounds:o.max_rounds,disk_available_bytes:336e9};return s==="replay/archives"?{items:[{...Rt,published:o.publish_after_round_end}],storage:h,config:o}:s==="replay/delete"?{deleted:!0,id:i.id,storage:h}:{recording:ct.has(n),ticks:0,bytes:0,config:o,storage:h}}if(s.startsWith("hot-reload/")){let o=pt.get(n)??(pt.set(n,{hot:structuredClone(Tr),active:!1}),pt.get(n));return s==="hot-reload/config"&&t==="POST"?Object.assign(o.hot,i):s==="hot-reload/trigger"?o.hot.reload_count++:s==="hot-reload/reload-client"&&o.hot.client_rev++,{...o.hot,enabled:d.hot_reload}}if(s==="prewarm-next-round"&&Qt.add(n),s==="replay/start"&&ct.set(n,Date.now()),s==="replay/stop"&&ct.delete(n),s==="replay/status"){let o=Math.floor((Date.now()-(ct.get(n)??Date.now()))/50);return{recording:ct.has(n),ticks:o,bytes:o*128,recovered:It&&d===xe?[$t]:[]}}if(!s)return t==="DELETE"?dt.splice(dt.indexOf(d),1):t==="PUT"&&Object.assign(d,i),d;if(["start","restart","stop"].includes(s)){Qt.delete(n),ct.delete(n);let o=d.runtime.deployment;s==="start"&&o?.phase==="prepared_offline"&&(d.runtime.previous_commit=d.runtime.git_commit,d.runtime.git_commit=o.candidate_commit,d.runtime.deployment={...o,phase:"active",candidate_commit:void 0,last_success_ms:Date.now()}),d.runtime.state=s==="stop"?"stopped":"running",d.runtime.started_at_ms=Date.now(),d.runtime.pending_deploy=!1}else if(s==="deploy"&&d.runtime.state==="stopped"&&i.mode==="manual")d.runtime.deployment={rollback_count:0,...d.runtime.deployment,phase:"prepared_offline",blocked:void 0,candidate_commit:"f41d313"};else if(s==="deploy-round-end"||s==="cancel-deploy"){let o=s==="deploy-round-end";d.runtime.pending_deploy=o,d.runtime.deployment={rollback_count:0,...d.runtime.deployment,phase:o?"waiting":"cancelled",blocked:o?"players":void 0,candidate_commit:o?"f41d313":void 0}}else if(s==="git/sync"||s==="git/rollback"){let o=d.runtime,h=o.git_commit;return o.git_commit=s.endsWith("sync")?(++Kt*745693).toString(16).padStart(7,"0"):o.previous_commit,o.previous_commit=h,o.last_pull_at_ms=Date.now(),d.test_merges.filter(c=>c.enabled).forEach(c=>{c.last_status="merged",c.commit_sha=o.git_commit}),{commit:o.git_commit,previous_commit:h,branch:d.branch,changed_files:["code/world.dm"],message:Ge("done"),has_conflicts:!1}}else if(s.startsWith("test-merges")){let o=Number(l[1]??i.pr_number),h=d.test_merges.find(c=>c.pr_number===o);if(t==="DELETE"&&h)d.test_merges.splice(d.test_merges.indexOf(h),1);else if(t==="PATCH"&&h)Object.assign(h,i);else{if(h)throw Error(Ge("duplicate"));d.test_merges.push({pr_number:o,title:String(i.title??""),enabled:!0,last_status:"pending",last_message:""})}}else if(s==="configs"){let{files:o,folders:h}=Tt(n);return{files:[...o].map(c=>({path:c,exists:!0,writable:!0,size_bytes:new Blob([Yt(n,c)]).size})),folders:[...h]}}else{if(s==="configs/folder")return Tt(n).folders[t==="DELETE"?"delete":"add"](String(r.path)),{ok:!0};if(s==="configs/upload")return Tt(n).files.add(String(r.path)),{ok:!0};if(s==="configs/download")return new Blob([Yt(n,String(r.path))]);if(s==="configs/file"&&t==="DELETE")return Tt(n).files.delete(String(r.path)),{ok:!0};if(s==="configs/file"){let o=String(r.path??i.path),h=n+"/"+o,c=o.endsWith(".json"),u=String(i.raw??Yt(n,o)),f={path:o,raw:u,entries:Cn(u,c),format:c?"json":"ss13_txt",size_bytes:new TextEncoder().encode(u).length,modified_ms:Date.now()};return t==="PUT"?(Pr.set(h,u),Tt(n).files.add(o),{...f,backup_path:"backups/"+h+".bak"}):f}else if(s==="logs")return[{ts:Date.now(),stream:"stdout",line:"[world] NovaSector station initialized"},{ts:Date.now(),stream:"runtime.log",line:"[INFO] Round controller ready"}]}return d};var Tn={title:["权限、多令牌与审计日志","Access Tokens & Audit Log"],identity:["当前登录身份","Current Session Identity"],roleOwner:["服主 (Owner)","Owner"],roleOperator:["运维 / 副服主 (Operator)","Operator"],roleModerator:["管理 / 巡查 (Moderator)","Moderator"],roleDeveloper:["开发 / 美工 (Developer)","Developer"],roleViewer:["只读观察 (Viewer)","Viewer"],descOwner:["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。","Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],descOperator:["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。","Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],descModerator:["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。","Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],descDeveloper:["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。","Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],descViewer:["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。","Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],issueTitle:["签发新访问令牌","Issue New Access Token"],label:["令牌名称 / 成员备注","Token label / member"],labelPh:["例如：副服主-小明 / 巡查组-回放","e.g. Co-Host Alice / Mod Team"],role:["角色权限","Role"],expiry:["有效期（小时，0 = 永不过期）","Expiration (hours, 0 = never)"],expNever:["永不过期","Never expires"],exp24h:["24 小时","24 hours"],exp7d:["7 天","7 days"],exp30d:["30 天","30 days"],exp90d:["90 天","90 days"],scope:["实例访问范围（不勾选 = 全部实例）","Instance scope (unchecked = all instances)"],allInstances:["全部实例","All instances"],issueBtn:["生成令牌","Generate Token"],secretTitle:["新令牌已生成（仅展示这一次，请立即复制保存）","Token Created (Shown Once — Copy Now)"],tokenSecret:["访问令牌 (Token)","Access Token"],directLogin:["网页一键直登链接","One-Click Web Login URL"],clientHint:["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。","Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],dismiss:["我已保存","Done"],tokensTitle:["已签发令牌列表","Issued Access Tokens"],emptyTokens:["尚未签发子令牌。当前仅使用主服主令牌（root）。","No scoped tokens issued yet. Only the master root token is active."],statusActive:["有效","Active"],statusRevoked:["已吊销","Revoked"],statusExpired:["已过期","Expired"],rotate:["轮换密钥","Rotate"],revoke:["吊销","Revoke"],restore:["恢复启用","Re-enable"],remove:["删除","Delete"],confirmRevoke:["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。","Revoke token '{label}' immediately? Existing sessions using it will be blocked."],confirmRotate:["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。","Rotate secret for '{label}'? The previous token will stop working immediately."],confirmDelete:["确定永久删除令牌记录「{label}」吗？","Permanently delete token record '{label}'?"],usageInfo:["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}","{n} uses · last IP: {ip} · last used: {at}"],neverUsed:["尚未使用","Never used"],expiresAt:["到期: {at}","Expires: {at}"],auditTitle:["操作审计日志","Audit Log"],auditEmpty:["暂无符合条件的审计记录。","No matching audit entries."],filterRole:["按角色筛选","Role"],filterInst:["按实例筛选","Instance"],filterQuery:["搜索操作 / 人员 / 路径","Search action / actor / path"],allRoles:["全部角色","All roles"],noAccess:["当前角色无权查看令牌或审计日志。","Your role does not have access to tokens or audit logs."],demoNote:["演示模式下权限管理为本地模拟预览。","Access control is read-only in demo mode."],copied:["已复制到剪贴板","Copied to clipboard"]};function j(e,t){let r=Tn[e];if(!r)return p(e,t);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?i.replace(/\{(\w+)\}/g,(n,l)=>String(t[l]??n)):i}var Er=["owner","operator","moderator","developer","viewer"];function ut(e){switch(e){case"owner":return j("roleOwner");case"operator":return j("roleOperator");case"moderator":return j("roleModerator");case"developer":return j("roleDeveloper");case"viewer":return j("roleViewer");default:return e||"—"}}function Zt(e){let t="desc"+e.slice(0,1).toUpperCase()+e.slice(1);return j(t)}function jt(e){return e==="owner"||e==="operator"?"ok":e==="moderator"||e==="developer"?"amber":""}function Xt(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Lr(e){let t=e.can("manage_access"),r=e.can("view_audit"),a=$();e.root.append(a);let i=e.info.principal;if(i){let u=i.allowed_instances?.length?i.allowed_instances.join(", "):j("allInstances");a.append(J("",P(m("h2","",j("identity")),W(ut(i.role),jt(i.role)),D(i.label+" ("+i.token_id+")")),T(Zt(i.role)),P(T(j("scope").split("（")[0]+":"),D(u))))}if(!t&&!r){a.append(J("",T(j("noAccess"))));return}if(R.demo){a.append(J("",T(j("demoNote"))));return}let n=m("div","access-reveal-wrap");n.hidden=!0,a.append(n);function l(u,f){let b=`${location.origin+location.pathname}?token=${encodeURIComponent(u)}`,_=Z(u);_.readOnly=!0;let C=Z(b);C.readOnly=!0,n.hidden=!1,n.replaceChildren(m("section","panel access-secret-card",P(m("strong","",j("secretTitle")),W(ut(f.role),jt(f.role)),D(f.label)),G(j("tokenSecret"),P(_,K(p("copy"),()=>{Ze(u),Q(j("copied"))},"primary"))),G(j("directLogin"),P(C,K(p("copy"),()=>{Ze(b),Q(j("copied"))}))),T(j("clientHint")),P(K(j("dismiss"),()=>{n.hidden=!0,n.replaceChildren()})))),n.scrollIntoView({behavior:"smooth",block:"nearest"})}if(t){let u=Z();u.placeholder=j("labelPh"),u.maxLength=80;let f=de(Er.map(A=>[A,ut(A)]),"operator"),g=T(Zt(f.value));f.onchange=()=>{g.textContent=Zt(f.value)};let b=se(720,0);b.step="1";let _=new Set,C=P();for(let A of e.instances){let x=Z("","checkbox");x.onchange=()=>{x.checked?_.add(A.id):_.delete(A.id)},C.append(m("label","check",x,`${A.name} (${A.id})`))}e.instances.length||C.append(T(j("allInstances")));let E=$(),k=K(j("issueBtn"),async()=>{let A=u.value.trim();if(!A){u.focus();return}let x=Math.max(0,Math.round(Number(b.value)||0)),y=await R.request("access/tokens",{method:"POST",body:{label:A,role:f.value,allowed_instances:[..._],expires_in_hours:x>0?x:null},signal:e.signal});u.value="",l(y.token,y.record),Q(p("done")),await w(),r&&await c()},"primary");a.append(m("div","access-grid",J("",m("h3","",j("issueTitle")),we(m("label","field",m("span","",j("label")),u),m("label","field",m("span","",j("role")),f),m("label","field",m("span","",j("expiry")),b)),g,m("div","field",m("span","",j("scope")),C),P(k)),J("",m("div","row panel-head",m("h3","",j("tokensTitle")),O("refresh",w,"text-btn")),E)));async function w(){let A=await R.request("access/tokens",{signal:e.signal});if(e.signal.aborted)return;let x=A.tokens??[];if(!x.length){E.replaceChildren(T(j("emptyTokens")));return}E.replaceChildren(...x.map(y=>{let V=y.status==="active"?"statusActive":y.status==="revoked"?"statusRevoked":"statusExpired",N=y.status==="active"?"ok":y.status==="revoked"?"bad":"amber",ae=y.allowed_instances.length?y.allowed_instances.join(", "):j("allInstances"),ce=y.use_count>0?j("usageInfo",{n:y.use_count,ip:y.last_used_ip||"—",at:Xt(y.last_used_at_ms)}):j("neverUsed"),I=y.expires_at_ms?j("expiresAt",{at:Xt(y.expires_at_ms)}):j("expNever"),z=K(j("rotate"),async()=>{if(!await fe(j("confirmRotate",{label:y.label}),{signal:e.signal}))return;let le=await R.request("access/tokens/"+encodeURIComponent(y.id)+"/rotate",{method:"POST",signal:e.signal});l(le.token,le.record),Q(p("done")),await w(),r&&await c()}),q=y.revoked?K(j("restore"),async()=>{await R.request("access/tokens/"+encodeURIComponent(y.id),{method:"PATCH",body:{revoked:!1},signal:e.signal}),Q(p("done")),await w(),r&&await c()}):K(j("revoke"),async()=>{await fe(j("confirmRevoke",{label:y.label}),{danger:!0,signal:e.signal})&&(await R.request("access/tokens/"+encodeURIComponent(y.id)+"/revoke",{method:"POST",signal:e.signal}),Q(p("done")),await w(),r&&await c())},"danger"),ne=K(j("remove"),async()=>{await fe(j("confirmDelete",{label:y.label}),{danger:!0,signal:e.signal})&&(await R.request("access/tokens/"+encodeURIComponent(y.id),{method:"DELETE",signal:e.signal}),Q(p("done")),await w(),r&&await c())},"text-btn");return m("div","record access-token-row",P(m("strong","",y.label),W(ut(y.role),jt(y.role)),W(j(V),N),D(y.token_prefix),D(ae)),T(`${ce} · ${I}`),P(z,q,ne))}))}Y(w)}let s=m("div","stack audit-scroll"),d=de([["",j("allRoles")],...Er.map(u=>[u,ut(u)])],""),o=de([["",j("allInstances")],...e.instances.map(u=>[u.id,u.name])],""),h=Z("","search");h.placeholder=j("filterQuery");async function c(){if(!r)return;let u=await R.request("access/audit",{query:{limit:150,role:d.value||void 0,instance:o.value||void 0,action:h.value.trim()||void 0},signal:e.signal});if(e.signal.aborted)return;let f=u.entries??[];if(!f.length){s.replaceChildren(T(j("auditEmpty")));return}s.replaceChildren(...f.map(g=>{let b=g.status>=500?"bad":g.status===403?"amber":g.status>=400?"bad":"ok";return m("div","audit-row",P(D(Xt(g.ts_ms)),W(String(g.status),b),W(ut(g.role),jt(g.role)),m("strong","",g.actor_label),D(g.ip),D(`${g.method} ${g.action}`),g.instance_id&&W(g.instance_id)),T(g.path+(g.detail?` — ${g.detail}`:"")))}))}r&&(d.onchange=()=>Y(c),o.onchange=()=>Y(c),h.onkeydown=u=>{u.key==="Enter"&&Y(c)},a.append(J("",m("div","row panel-head",m("h3","",j("auditTitle")),O("refresh",c,"text-btn")),m("div","form-grid-3",m("label","field",m("span","",j("filterRole")),d),m("label","field",m("span","",j("filterInst")),o),m("label","field",m("span","",j("filterQuery")),h)),s)),Y(c))}function mt(e){let t=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(t)&&!/^[a-z]:/i.test(t))return t;let r=t.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(r.startsWith("//")?"/":"")+r.replace(/\/{2,}/g,"/")}var Mn=[2],An=[2,1,4,8],Pn=[2,1,4,8,6,10,5,9];function zt(e){return e===8?Pn:e===4?An:Mn}function Or(e,t,r,a){return e+a*t+r}function er(e,t,r,a){return{x:e%t*r,y:Math.floor(e/t)*a,width:r,height:a}}function Nr(e,t,r){let a=Array.from({length:e},(i,n)=>n);return r&&a.push(...a.slice(1,-1).reverse()),a.map(i=>({frame:i,ms:(t[i]>0?t[i]:1)*100}))}function tr(e,t,r,a,i,n){if(a<0||a>=t||i<0||i>=r)return 0;let l=i*t+a,s=e.slice(l*4,l*4+4);if(s.every((c,u)=>c===n[u]))return 0;let d=[l];e.set(n,l*4);let o=0;function h(c){s.every((u,f)=>u===e[c*4+f])&&(e.set(n,c*4),d.push(c))}for(;d.length;){let c=d.pop();o++,c%t&&h(c-1),c%t<t-1&&h(c+1),c>=t&&h(c-t),c<t*(r-1)&&h(c+t)}return o}function Ir(e,t,r,a){let i=[],n=Math.abs(r-e),l=-Math.abs(a-t),s=Math.sign(r-e),d=Math.sign(a-t),o=n+l;for(;;){if(i.push([e,t]),e===r&&t===a)return i;let h=o*2;h>=l&&(o+=l,e+=s),h<=n&&(o+=n,t+=d)}}var Bt=class{past=[];future=[];get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(t){this.past.push(t),this.past.length>30&&this.past.shift(),this.future=[]}undo(t){if(this.past.length)return this.future.push(t),this.past.pop()}redo(t){if(this.future.length)return this.past.push(t),this.future.pop()}};function jr(e,t,r,a){let i=(n,l)=>Math.max(0,Math.min(l-1,Math.floor(n*l)));return{x:1+i(e,r),y:a-i(t,a)}}function Br(e,t,r,a){return{left:100*(e-.5)/r,top:100*(a-t+.5)/a}}function zr(e,t){let r=e?e.split(`
`):[],a=t?t.split(`
`):[],i=[],n=0,l=0,s=r.length,d=a.length;for(;n<s&&l<d&&r[n]===a[l];)i.push({kind:"same",text:r[n++]}),l++;for(;s>n&&d>l&&r[s-1]===a[d-1];)s--,d--;let o=s-n,h=d-l,c=h+1,u=n,f=l,g=o*h<=1e6?new Uint32Array((o+1)*c):null;if(g)for(let b=o-1;b>=0;b--)for(let _=h-1;_>=0;_--){let C=b*c+_;g[C]=r[u+b]===a[f+_]?1+g[C+c+1]:Math.max(g[C+1],g[C+c])}for(;n<s||l<d;){let b=(n-u)*c+l-f;n<s&&l<d&&r[n]===a[l]?(i.push({kind:"same",text:r[n++]}),l++):n<s&&(l===d||!g||g[b+c]>=g[b+1])?i.push({kind:"remove",text:r[n++]}):i.push({kind:"add",text:a[l++]})}for(;n<r.length;n++)i.push({kind:"same",text:r[n]});return i}function rr(e,t,r){let{x:a,y:i,width:n,height:l}=er(r,e.cols,e.width,e.height),s=new Uint8ClampedArray(n*l*4);for(let d=0;d<l;d++){let o=((i+d)*t.width+a)*4;s.set(t.data.subarray(o,o+n*4),d*n*4)}return{data:s,width:n,height:l}}function qt(e,t,r,a){let{x:i,y:n,width:l,height:s}=er(r,e.cols,e.width,e.height);for(let d=0;d<s;d++)t.data.set(a.data.subarray(d*l*4,(d+1)*l*4),((n+d)*t.width+i)*4)}function qr(e,t,r,a){let i=0,n=r.map(h=>{let c=i;return i+=h.dirs*h.frames,{...h,first_slot:c}}),l=Math.min(Math.max(1,e.cols),i),s=Math.ceil(i/l),d={...e,states:n,cols:l,rows:s,sheet_width:l*e.width,sheet_height:s*e.height},o={width:d.sheet_width,height:d.sheet_height,data:new Uint8ClampedArray(d.sheet_width*d.sheet_height*4)};return d.states.forEach((h,c)=>{let u=e.states[c];if(u)for(let f=0;f<h.frames;f++)for(let g=0;g<Math.min(u.dirs,h.dirs);g++){let b=f+ +(a?.state===c&&f>=a.frame);b<u.frames&&qt(d,o,h.first_slot+f*h.dirs+g,rr(e,t,u.first_slot+b*u.dirs+g))}}),{sheet:d,pixels:o}}function ft(e,t){let r=m("canvas");return r.width=e,r.height=t,r.getContext("2d").imageSmoothingEnabled=!1,r}function Ke(e,t){let r=e.getContext("2d"),a=r.createImageData(t.width,t.height);a.data.set(t.data),r.putImageData(a,0,0)}function Dn(e){let t=r=>parseInt(e.slice(r,r+2),16);return[t(1),t(3),t(5),255]}function Hr(e,t,r=3){return"#"+Array.from(e.subarray(t,t+r),a=>a.toString(16).padStart(2,"0")).join("")}var Ur=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],nr=new Map;function Wr(e,t){let r=Z("icons/new.dmi"),a=Z("idle"),i=se(32,1,512),n=se(32,1,512),l=de(["1","4","8"]),s=se(1,1,128);r.required=i.required=n.required=s.required=!0,r.pattern=".+\\.[dD][mM][iI]";let d=je("newDmi",kt("create",[G("path",r),G("stateName",a),we(G("width",i),G("height",n),G("dirs",l),G("frames",s))],async()=>{if(i.valueAsNumber*n.valueAsNumber*Number(l.value)*s.valueAsNumber>16777216)throw Error(p("invalid"));let o=mt(r.value);if((await R.request("atelier/dmi/tree",{query:{q:o,limit:500},wrap:"files",signal:t})).some(c=>mt(c.path).toLowerCase()===o.toLowerCase()))throw Error(p("duplicate"));await R.request("atelier/dmi/create",{method:"POST",signal:t,body:{path:o,width:i.valueAsNumber,height:n.valueAsNumber,initial_state:a.value,dirs:Number(l.value),frames:s.valueAsNumber}}),d.close(),await e(o)}))}async function En(e,t){let r=await R.request("atelier/dmi/meta",{query:{path:e},signal:t,wrap:"meta"}),a=new Image;a.src=R.demo?xr(e):cr(e,R.token),await a.decode(),t.throwIfAborted();let i=ft(a.naturalWidth,a.naturalHeight),n=i.getContext("2d");return n.drawImage(a,0,0),{sheet:r,pixels:n.getImageData(0,0,i.width,i.height),history:new Bt,state:0,frame:0,dir:0,dirty:!1}}async function Fr(e,t,r,a){let i=(R.demo?"demo:":"live:")+r,n=nr.get(i)??await En(r,a);a.throwIfAborted();let{width:l,height:s}=n.sheet,d=()=>n.sheet.states[n.state],o=(v=n.frame)=>Or(d().first_slot,d().dirs,n.dir,v),h=(v=n.frame)=>rr(n.sheet,n.pixels,o(v)),c=()=>{n.dirty=!0,nr.set(i,n),u.textContent=r+" *"},u=D(r),f=P(),g=P(),b=$(),_=m("div","frames"),C=ft(l,s),E=m("div","pixel-layers"),k=m("div","pixel-board"),w=ft(l,s),A=ft(l,s),x=m("div","pixel-grid"),y=D("—"),V=$(),N=$(),ae=new Map,ce=Z(Ur[0],"color"),I=se(8,1,24);I.type="range",I.setAttribute("aria-label",p("zoom"));let z=D("8×"),q=()=>d(),ne="pencil",le=!1,ue=!1,Je=!0,be=!0,Re=0,bt=0,rt=0,me;C.tabIndex=0,C.setAttribute("aria-label",p("editor")),w.setAttribute("aria-label",p("animation"));function yt(v=!1){return{state:n.state,dir:n.dir,frame:n.frame,cell:v?{...n.pixels,width:n.pixels.width,height:n.pixels.height,data:n.pixels.data.slice()}:h(),sheet:v?structuredClone(n.sheet):void 0}}function ze(v=!1){n.history.push(yt(v)),c()}function nt(v){let M=v?n.history.redoTarget:n.history.undoTarget;if(!M)return;M.sheet||(n.state=M.state,n.frame=M.frame,n.dir=M.dir);let H=yt(!!M.sheet),oe=v?n.history.redo(H):n.history.undo(H);n.state=oe.state,n.frame=oe.frame,n.dir=oe.dir,oe.sheet?(n.sheet=oe.sheet,n.pixels=oe.cell):qt(n.sheet,n.pixels,o(),oe.cell),c(),ye()}function Te(v){ne=v;for(let[M,H]of ae)H.classList.toggle("selected",M===ne),H.setAttribute("aria-pressed",String(M===ne))}for(let v of["pencil","eraser","fill","dropper"]){let M=O(v,()=>Te(v));g.append(M),ae.set(v,M)}let Me=ke("mirror",!1,v=>{le=v});Te(ne),g.append(Me,O("undo",()=>nt(!1)),O("redo",()=>nt(!0)));function qe(){let v=Number(I.value);E.style.width=l*v+"px",E.style.height=s*v+"px",x.style.backgroundSize=v+"px "+v+"px",x.hidden=!Je||v<3,z.textContent=v+"×"}I.oninput=qe;let Ae=255;ce.oninput=()=>{Ae=255},E.append(A,C,x),k.append(E);function Se(v=!1){if(Ke(C,h()),A.hidden=!ue||q().frames<2,A.hidden||Ke(A,h((n.frame+q().frames-1)%q().frames)),v){let M=_.children[n.frame]?.querySelector("canvas");M&&Ke(M,h())}else for(let[M,H]of Array.from(_.querySelectorAll("canvas")).entries())Ke(H,h(M));be||Ke(w,h())}function He(){if(clearTimeout(bt),a.aborted)return;if(!be){Ke(w,h());return}let v=Nr(q().frames,q().delays,q().rewind),M=v[Re%v.length];Ke(w,h(M.frame)),bt=window.setTimeout(()=>{if(Re=(Re+1)%v.length,!Re&&++rt>=q().loop_count&&q().loop_count>0){be=!1,Ye.textContent=p("play");return}He()},M.ms)}let Ye=O("stopPlay",()=>{be=!be,rt=0,Ye.textContent=p(be?"stopPlay":"play"),He()});a.addEventListener("abort",()=>clearTimeout(bt),{once:!0});function Ue(v,M){ze(!0),Object.assign(n,qr(n.sheet,n.pixels,v,M)),n.dir=Math.min(n.dir,q().dirs-1),n.frame=Math.min(n.frame,q().frames-1),ye()}function Pe(){let v=Z(),M=de(["1","4","8"]),H=je("newState",kt("add",[G("stateName",v),G("dirs",M)],()=>{if(n.sheet.states.some(oe=>oe.name===v.value))throw Error(p("duplicate"));Ue([...n.sheet.states,Nt(v.value,Number(M.value))]),n.state=n.sheet.states.length-1,n.dir=n.frame=0,ye(),H.close()}))}function ye(){f.replaceChildren(...n.sheet.states.map((te,ie)=>{let pe=(te.name||p("blankState"))+" · "+te.dirs+"×"+te.frames,ve=K(pe,()=>{n.state=ie,n.frame=n.dir=0,ye()},ie===n.state?"selected":"");return ve.title=pe,ve}),O("newState",Pe));let v=de(["1","4","8"],String(q().dirs)),M=se(q().delays[n.frame]??1,.01);M.step="any",v.onchange=()=>{let te=structuredClone(n.sheet.states);te[n.state].dirs=Number(v.value),Ue(te)},M.onchange=()=>{!M.value||!M.reportValidity()||(ze(!0),q().delays[n.frame]=M.valueAsNumber,He())};let H={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};b.replaceChildren(G("dirs",v),P(...zt(q().dirs).map((te,ie)=>K(H[te]+" "+te,()=>{n.dir=ie,ye()},ie===n.dir?"selected":"")))),_.replaceChildren(...Array.from({length:q().frames},(te,ie)=>{let pe=K("",()=>{n.frame=ie,ye()},ie===n.frame?"selected":""),ve=ft(l,s);return pe.title=p("frame",{n:ie+1}),pe.setAttribute("aria-label",pe.title),pe.append(ve,D(ie+1)),pe}));let oe=O("delFrame",()=>{let te=structuredClone(n.sheet.states),ie=te[n.state];ie.frames--,ie.delays.splice(n.frame,1),Ue(te,{state:n.state,frame:n.frame})});oe.disabled=q().frames===1,N.replaceChildren(G("delay",M),ke("rewind",q().rewind,te=>{ze(!0),q().rewind=te,Re=0,He()}),P(O("addFrame",()=>{let te=structuredClone(n.sheet.states);te[n.state].frames++,te[n.state].delays.push(1),Ue(te)}),oe)),Re=n.frame,rt=0,Se(),He(),qe()}function Pt(v){let M=C.getBoundingClientRect();return{x:Math.min(l-1,Math.max(0,Math.floor((v.clientX-M.left)*l/M.width))),y:Math.min(s-1,Math.max(0,Math.floor((v.clientY-M.top)*s/M.height)))}}function De(v,M,H){y.textContent="("+M+", "+H+")  "+Hr(v.data,(H*l+M)*4,4).toUpperCase()}function We(v,M){if(!me)return;let{cell:H}=me,[oe,te,ie]=Dn(ce.value),pe=ne==="eraser"?[0,0,0,0]:[oe,te,ie,Ae];if(ne==="fill")tr(H.data,l,s,v,M,pe),le&&tr(H.data,l,s,l-1-v,M,pe);else for(let[ve,Ee]of Ir(me.x,me.y,v,M))H.data.set(pe,(Ee*l+ve)*4),le&&H.data.set(pe,(Ee*l+l-1-ve)*4);me.x=v,me.y=M,qt(n.sheet,n.pixels,o(),H),Se(!0),De(H,v,M)}C.onpointerdown=v=>{if(v.button!==0||me)return;let{x:M,y:H}=Pt(v),oe=h();if(C.focus(),De(oe,M,H),ne==="dropper"){ce.value=Hr(oe.data,(H*l+M)*4),Ae=oe.data[(H*l+M)*4+3];return}ze(),C.setPointerCapture(v.pointerId),me={id:v.pointerId,x:M,y:H,cell:oe},We(M,H)},C.onpointermove=v=>{let{x:M,y:H}=Pt(v);me?.id===v.pointerId&&ne!=="fill"?We(M,H):De(me?.cell??h(),M,H)},C.onlostpointercapture=()=>{me=void 0},C.onpointerup=v=>{C.hasPointerCapture(v.pointerId)&&C.releasePointerCapture(v.pointerId)},window.addEventListener("keydown",v=>{if(document.querySelector("dialog[open]")||v.target instanceof Element&&v.target.closest("input,textarea,select,[contenteditable]"))return;let M=v.key.toLowerCase();if(v.ctrlKey||v.metaKey){(M==="z"||M==="y")&&(v.preventDefault(),nt(M==="y"||v.shiftKey));return}let H={b:"pencil",e:"eraser",g:"fill",i:"dropper"};H[M]&&Te(H[M]),M==="m"&&Me.querySelector("input").click()},{signal:a}),V.append(w,Ye,_,N);let vt=e.instances.filter(v=>v.runtime.state==="running"),Fe=de(vt.map(v=>[v.id,v.name]));async function Ve(v){let M=ft(n.pixels.width,n.pixels.height);Ke(M,n.pixels);let H={path:r,width:l,height:s,states:n.sheet.states,png_base64:M.toDataURL("image/png").split(",")[1],...v&&{live_push_target:Fe.value}},oe=n.history.undoTarget,te=Fe.value,ie=Fe.selectedOptions[0]?.text,pe=await R.request("atelier/dmi/save",{method:"POST",body:H,signal:a,wrap:"result"});if(n.history.undoTarget===oe&&(nr.delete(i),n.dirty=!1,u.textContent=r),Q(p("saved")+" · "+r),v)try{pe.live_push||await R.request("dev/hot-reload",{method:"POST",body:{instance_id:te,paths:[r]},signal:a}),Q(p("pushSent",{name:ie}))}catch(ve){throw Error(p("partialPush",{error:String(ve)}))}}let Qe=O("push",()=>Ve(!0));Qe.disabled=!vt.length;let at=P(...Ur.map(v=>{let M=K("",()=>{ce.value=v,Ae=255},"swatch");return M.style.backgroundColor=v,M.title=p("color")+" "+v,M.setAttribute("aria-label",M.title),M})),ot=J("states",f);e.root.querySelector(".rail")?.append(ot),a.addEventListener("abort",()=>ot.remove(),{once:!0}),t.append(u,m("div","pixel-layout",J("editor",g,k,P(G("zoom",I),z,ke("grid",!0,v=>{Je=v,qe()}),ke("onion",!1,v=>{ue=v,Se()})),P(G("color",ce),at),y),J("animation",b,V)),P(O("saveDmi",()=>Ve(!1),"primary"),G("selectInstance",Fe),Qe)),n.dirty&&(u.textContent+=" *"),ye()}var Vr=(e,t)=>Math.max(1,Math.min(t,e));function Gr(e,t,r,a,i,n){let l=Math.min(i,35),s=Math.min(n,23);return{path:e,z:a,width:l,height:s,x:Vr(t-Math.floor(l/2),i-l+1),y:Vr(r-Math.floor(s/2),n-s+1)}}async function $r(e,t,r,a){let i=await R.request("atelier/gags/config",{query:{path:r},wrap:"config",signal:a}),n=de(i.states.map(k=>[k,k||p("blankState")])),l=de(zt(8).map(k=>String(k))),s=de(["4","8","12"].map(k=>[k,k+"×"]),"8"),d=Z(i.inferred_icon_path??""),o=se(0),h=m("img","pixel-image"),c=$(),u=T("");h.alt=p("preview");let f=m("div","gags-stage",h),g=32,b=0;function _(){h.style.width=g*Number(s.value)+"px"}let C=Array.from({length:i.color_slots},(k,w)=>Z(["#d19345","#f5d6a0","#65e6d3","#7099ba"][w%4],"color"));async function E(){let k=++b,w=await R.request("atelier/gags/render",{method:"POST",signal:a,wrap:"result",body:{config_path:r,icon_state:n.value,dir:Number(l.value),frame:o.valueAsNumber||0,icon_path:d.value||void 0,colors:C.map(A=>A.value)}});k!==b||a.aborted||(g=w.width,h.src="data:image/png;base64,"+w.png_base64,_(),u.textContent=w.missing_icon??"",c.replaceChildren(...w.layers.map(A=>P(W(p(A.found?"detected":"missing"),A.found?"ok":"bad"),D(A.layer_type),D(A.icon_state),D(A.blend_mode),D(A.applied_color)))))}for(let k of[n,l,d,o,...C])k.onchange=()=>Y(E);s.onchange=_,t.append(D(r),m("div","inspector-grid",J("palette",G("path",d),we(G("states",n),G("dirs",l),G("frames",o),G("zoom",s)),P(...C.map((k,w)=>G(p("color")+" "+(i.color_ids[w]??w+1),k))),O("random",async()=>{for(let k of C)k.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await E()})),J("preview",f,u)),J("layers",c)),await E()}async function Kr(e,t,r,a,i){let n=de(["1"]),l=de(["1","2","4","8"].map(I=>[I,I+"×"])),s=$(),d=D(""),o=$(T(p("tileHint"))),h=m("div","hit-list"),c=Z("","search"),u=m("img","map-image"),f=m("div","map-pins"),g=m("div","map-sheet",u,f),b=m("div","map-viewport",g);u.draggable=!1,u.alt=p("dmm"),b.tabIndex=0;let _,C,E=[],k=0,w=0;function A(I,z,q,ne){let le=Br(I,z,_.width,_.height),ue=K("",()=>y(I,z),"pin"+(ne?" focus":""));return ue.style.left=le.left+"%",ue.style.top=le.top+"%",ue.title=q,ue.setAttribute("aria-label",q),ue}function x(){if(!_)return;let I=Number(n.value);f.replaceChildren(...E.filter(z=>z.z===I).map(z=>A(z.x,z.y,z.path+" ("+[z.x,z.y,z.z].join(",")+")",!1))),C?.z===I&&f.append(A(C.x,C.y,p("tile")+" "+[C.x,C.y,I].join(","),!0))}async function y(I,z,q=Number(n.value)){let ne=++w;if(q!==Number(n.value)&&(n.value=String(q),await V(q)),ne!==w||a.aborted)return;C={x:I,y:z,z:q},x();let le=await R.request("atelier/dmm/tile",{query:{path:r,x:I,y:z,z:q},signal:a,wrap:"tile"});ne!==w||a.aborted||o.replaceChildren(D("("+[I,z,q].join(", ")+") · "+(le.key??"—")),...le.prefabs.map(ue=>m("div","record",P(W(p(ue.kind)),D(ue.path)),...(ue.vars??[]).map(Je=>D(Je.key+" = "+Je.value)))))}async function V(I){let z=++k,q=await R.request("atelier/dmm/summary",{query:{path:r,z:I},wrap:"summary",signal:a});z!==k||a.aborted||(_=q,n.replaceChildren(..._.z_levels.map(ne=>new Option(String(ne),String(ne)))),n.value=String(_.z_level),u.src="data:image/png;base64,"+_.minimap_png_base64,d.textContent=_.width+" × "+_.height+" · Z "+_.z_level,s.replaceChildren(..._.legend.map(ne=>{let le=m("i","legend-color");return le.style.backgroundColor=ne.color,P(le,D(ne.label),W(String(ne.count)))})),x())}n.onchange=()=>{w++,C=void 0,o.replaceChildren(T(p("tileHint"))),Y(()=>V(Number(n.value)))},l.onchange=()=>{g.style.width=Number(l.value)*100+"%"};let N;g.onpointerdown=I=>{I.button!==0||I.target.closest("button")||!_||(g.setPointerCapture(I.pointerId),N={x:I.clientX,y:I.clientY,left:b.scrollLeft,top:b.scrollTop,moved:!1})},g.onpointermove=I=>{if(!N)return;let z=I.clientX-N.x,q=I.clientY-N.y;Math.hypot(z,q)>4&&(N.moved=!0),N.moved&&(b.scrollLeft=N.left-z,b.scrollTop=N.top-q)},g.onpointerup=I=>{if(!N)return;let z=N.moved;if(N=void 0,!z){let q=g.getBoundingClientRect(),ne=jr((I.clientX-q.left)/q.width,(I.clientY-q.top)/q.height,_.width,_.height);Y(()=>y(ne.x,ne.y))}},g.onpointercancel=()=>{N=void 0},b.onkeydown=I=>{if(!_||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(I.key))return;I.preventDefault();let z=(C?.x??1)+ +(I.key==="ArrowRight")-+(I.key==="ArrowLeft"),q=(C?.y??1)+ +(I.key==="ArrowUp")-+(I.key==="ArrowDown");Y(()=>y(Math.max(1,Math.min(_.width,z)),Math.max(1,Math.min(_.height,q))))};let ae=T(""),ce=kt("search",[G("mapSearch",c)],async()=>{if(!c.value.trim()){E=[],h.replaceChildren(),ae.textContent="",x();return}let I=await R.request("atelier/dmm/search",{query:{path:r,q:c.value,limit:200},signal:a,wrap:"result"});E=I.matches,ae.textContent=p("hits",{n:I.total_matches})+(I.truncated?" · "+E.length:""),x(),h.replaceChildren(...E.map(z=>K("("+[z.x,z.y,z.z].join(", ")+") "+z.path,async()=>{await y(z.x,z.y,z.z),f.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});t.append(D(r),J("dmm",P(G("level",n),G("zoom",l),d,!R.demo&&O("editRegion",()=>{_&&i(Gr(r,C?.x??Math.ceil(_.width/2),C?.y??Math.ceil(_.height/2),_.z_level,_.width,_.height))},"primary")),b),we(J("tile",o),J("legend",s)),J("mapSearch",ce,ae,h)),await V(1)}function Jr(e,t){let r;return()=>r??=new Promise((a,i)=>{let n=document.createElement("script");n.services=st.services,n.src=st.services.withBridgeToken(`./${e}${t?`?v=${t}`:""}`),n.onload=n.onerror=()=>{n.remove(),n.mount?a(n.mount):(r=void 0,i(Error(p("error"))))},document.head.append(n)})}var Ln=Jr("world.js","3644760350");async function Yr(e,t,r){let a=T(p("loading"));e.replaceChildren(a);try{let i=await Ln();t.aborted||i(e,t,r)}finally{a.remove()}}var Ht="world",Qr={};function Zr(e){e.initialTool&&(Ht=e.initialTool);let t=m("div",e.embedded?"embed-subtabs":""),r=m("div","atelier-layout"),a=e.embedded?null:m("h1","",p("atelier"));e.desk?e.root.append(r):e.root.append(m("div","atelier-top row",a,t),r);let i=xt(e.signal);window.addEventListener("dmrun-studio-lang-changed",()=>{a&&(a.textContent=p("atelier")),t.replaceChildren(St(["world","dmm","dmi","gags"],Ht,n))},{signal:e.signal});function n(l,s){i.abort(),i=xt(e.signal),Ht=l;let d=i.signal;if(t.replaceChildren(St(["world","dmm","dmi","gags"],l,n)),r.className=l==="world"?"world-root":"atelier-layout",l==="world"){Y(()=>Yr(r,d,s));return}let o=m("aside","rail stack"),h=m("div","atelier-editor stack"),c=$(),u=Z("","search");r.replaceChildren(o,h),o.append(m("h3","",p("paths")),G("search",u),c);let f=xt(i.signal),g=0,b="",_=0;function C(k){f.abort(),f=xt(i.signal),h.replaceChildren(),b=Qr[l]=k,e.desk?.opened(k);for(let w of c.querySelectorAll("button"))w.classList.toggle("current",w.dataset.path===k);Y(()=>l==="dmm"?Kr(e,h,k,f.signal,w=>e.desk?e.desk.openMap(w):n("world",w)):(l==="dmi"?Fr:$r)(e,h,k,f.signal))}async function E(){let k=++g,w=l==="dmi"?"dmi/tree":l+"/list",A=await R.request("atelier/"+w,{query:{q:mt(u.value),limit:500},wrap:l==="gags"?"configs":"files",signal:d});if(!(k!==g||d.aborted)){for(let x of A)x.path=mt(x.path);if(c.replaceChildren(...A.map(x=>{let y=O(x.name,()=>C(x.path),"file-choice");return y.title=x.path,y.dataset.path=x.path,y.classList.toggle("current",x.path===b),y})),!A.length){c.append(T(p("noAssets")));return}b||C(e.desk?.path??A.find(x=>x.path===Qr[l])?.path??A[0].path)}}l==="dmi"&&o.append(O("newDmi",()=>Wr(async k=>{u.value="",await E(),C(k)},i.signal))),u.oninput=()=>{clearTimeout(_),g++,_=window.setTimeout(()=>Y(E),150)},i.signal.addEventListener("abort",()=>clearTimeout(_),{once:!0}),Y(E)}n(Ht)}Et(`cfg_newFile|新建文件|New file|新增檔案|新しいファイル|새 파일|Новый файл|Archivo nuevo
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
cfg_allow|允许此文件夹|Allow this folder|允許此資料夾|このフォルダーを許可|이 폴더 허용|Разрешить эту папку|Permitir esta carpeta`);var On=16*1024*1024;function tn(e,t,r){let a=new Map,i=$(),n=J("files",i),l="",s=async d=>{let o=await Nn(t,r),h=o.folders.map(w=>w+"/");if(r.aborted)return;let c=[...In(o),...h].sort((w,A)=>+(A==="dmrun.json")-+(w==="dmrun.json")||w.localeCompare(A));l=[d,l,"config/config.txt"].find(w=>w&&c.includes(w))??c[0];let u=de(c.map(w=>[w,w]),l),f=P(),g=$(),b=zn(t,r,o,a,s),{body:_,load:C}=qn(e,t,o.files,r,a),E=async()=>{l=u.value;let w=o.files.find(y=>y.path===l),A=l.replace(/\/?[^/]*$/,"")||"config",x=e.can("edit_configs")&&o.undeclared_link===void 0;f.replaceChildren(...[x&&O("cfg_newFile",()=>b.newFile(A)),x&&O("cfg_newFolder",()=>b.newFolder(A)),x&&O("cfg_upload",()=>b.upload(A)),w?.exists&&O("cfg_download",()=>b.download(l)),x&&(l.endsWith("/")?Xr(o,A):jn(w,e.can("manage_access")))&&O("cfg_delete",()=>l.endsWith("/")?b.removeFolder(A):b.remove(l),"danger")].filter(y=>y instanceof HTMLElement)),l.endsWith("/")?g.replaceChildren(T(p(Xr(o,A)?"cfg_folderEmpty":"cfg_folderFull"))):(g.replaceChildren(_),await C(l))};u.onchange=()=>Y(E);let k=Bn(e,t,o,r,s);i.replaceChildren(...k?[k]:[],G("file",u),f,g),await E()};return Y(()=>s()),n}async function Nn(e,t){let r=await R.request(e+"/configs",{signal:t});return{...r,files:r.files??[],folders:r.folders??[]}}function In({files:e,undeclared_link:t}){let r=[...new Set([...Ct,...e.map(a=>a.path)])];return t===void 0?r:r.filter(a=>!a.startsWith("config/"))}var Xr=({files:e,folders:t},r)=>!e.some(a=>a.exists!==!1&&a.path.startsWith(r+"/"))&&!t.some(a=>a.startsWith(r+"/")),jn=(e,t=!0)=>!!e&&e.exists!==!1&&e.writable!==!1&&e.path!=="dmrun.json"&&(t||!e.path.toLowerCase().includes("dbconfig"));function Bn(e,t,r,a,i){let n=r.undeclared_link;if(n!==void 0)return!n||!e.can("manage_instances")?m("p","muted",p("cfg_linkOther")):$(m("p","",p("cfg_linkOwner",{path:n})),P(O("cfg_allow",async()=>{let{external_storage:l}=await R.request(t,{signal:a,wrap:"instance"});await R.request(t,{method:"PATCH",body:{external_storage:{...l,config:n}},signal:a}),await i()},"primary")))}function zn(e,t,r,a,i){let n=u=>r.files.some(f=>f.path===u&&f.exists!==!1);return{newFile:l,newFolder:s,upload:d,download:o,remove:h,removeFolder:c};function l(u){en("cfg_newFile",u,async f=>{if(n(f))throw Error(p("cfg_exists",{name:f}));await R.request(e+"/configs/file",{method:"PUT",body:{path:f,raw:f.endsWith(".json")?`{}
`:"",create:!0},signal:t}),await i(f)})}function s(u){en("cfg_newFolder",u,async f=>{await R.request(e+"/configs/folder",{method:"POST",query:{path:f},signal:t}),await i(f+"/")})}function d(u){let f=Z("","file");f.multiple=!0,f.onchange=()=>Y(async()=>{let g=[...f.files??[]],b=g.find(k=>k.size>On);if(b)throw Error(p("cfg_tooLarge",{name:b.name}));let _=g.filter(k=>n(u+"/"+k.name)),C=_.map(k=>k.name).join(", ");if(_.length&&!await fe(p("cfg_replaceAsk",{names:C}),{confirmLabel:p("cfg_replace"),danger:!0,signal:t}))return;let E;try{for(let k of g){let w=u+"/"+k.name;await R.request(e+"/configs/upload",{method:"PUT",query:{path:w,replace:_.includes(k)?1:void 0},upload:k,signal:t}),a.delete(w),E=w}Q(p("done"))}finally{E&&await i(E)}}),f.click()}async function o(u){let f=await R.request(e+"/configs/download",{query:{path:u},download:!0,signal:t}),g=m("a"),b=URL.createObjectURL(f);g.href=b,g.download=u.split("/").pop(),g.click(),setTimeout(()=>URL.revokeObjectURL(b),1e3)}async function h(u){await fe(p("cfg_deleteAsk",{name:u}),{confirmLabel:p("cfg_delete"),danger:!0,signal:t})&&(await R.request(e+"/configs/file",{method:"DELETE",query:{path:u},signal:t}),a.delete(u),await i())}async function c(u){await fe(p("cfg_folderAsk",{name:u}),{confirmLabel:p("cfg_delete"),danger:!0,signal:t})&&(await R.request(e+"/configs/folder",{method:"DELETE",query:{path:u},signal:t}),await i())}}function en(e,t,r){let a=Z(t+"/"),i=O("cfg_create",async()=>{await r(a.value.trim().replace(/\/+$/,"")),n.close()},"primary");a.onkeydown=l=>{l.key!=="Enter"||l.isComposing||(l.preventDefault(),i.click())};let n=je(e,G("cfg_path",a),P(i));a.focus(),a.setSelectionRange(a.value.length,a.value.length)}function qn(e,t,r,a,i=new Map,n=()=>{}){let l=$(),s=0;async function d(o){let h=++s;l.replaceChildren(T(p("loading")));let c=r.find(x=>x.path===o),u=e.can("edit_configs")&&c?.writable!==!1,f=!c||c.exists===!1?{raw:"",entries:[],format:o.endsWith(".json")?"json":"ss13_txt"}:await R.request(t+"/configs/file",{query:{path:o},wrap:"file",signal:a});if(h!==s||a.aborted)return;if(f.format==="binary"){l.replaceChildren(m("p","muted",p("cfg_binary")));return}let g=()=>u?i.get(o)??f.raw:f.raw,b=x=>{u&&(x===f.raw?i.delete(o):i.set(o,x))},_=f.format==="text"?"raw":"visual",C=$(),E=m("div"),k=Z("","search");k.placeholder=p("search")+"…",k.style.maxWidth="260px";function w(){let x=k.value.trim().toLowerCase();for(let y of C.children){if(!(y instanceof HTMLElement))continue;let V=(y.dataset.cfgKey||y.textContent||"").toLowerCase();y.hidden=!!x&&!V.includes(x)}}k.oninput=w;function A(x){if(_=x,f.format!=="text"&&E.replaceChildren(St(["visual","raw"],_,A)),k.hidden=_==="raw",C.replaceChildren(),_==="raw"){let y=lr(g());y.setAttribute("aria-label",p("raw")),y.style.minHeight="260px",y.readOnly=!u,u&&(y.oninput=()=>{b(y.value)}),C.append(y);return}if(f.format==="json"){let y;try{if(y=JSON.parse(g()||"{}"),!y||typeof y!="object"||Array.isArray(y))throw Error()}catch{A("raw");return}for(let[V,N]of Object.entries(y)){let ae=Z(typeof N=="string"?N:JSON.stringify(N));ae.readOnly=!u,u&&(ae.oninput=()=>{try{y[V]=typeof N=="string"?ae.value:JSON.parse(ae.value),ae.setCustomValidity(""),b(JSON.stringify(y,null,2)+`
`)}catch{ae.setCustomValidity(p("invalid"))}});let ce=G(V,ae);ce.dataset.cfgKey=V,C.append(ce)}Object.keys(y).length?w():A("raw")}else{let y=g().split(`
`);for(let V=0;V<y.length;V++){let N=/^(\s*)([^#\s]\S*)(\s*)(.*)$/.exec(y[V]);if(!N)continue;let ae=Z(N[4]);ae.readOnly=!u,u&&(ae.oninput=()=>{y[V]=N[1]+N[2]+(ae.value?(N[3]||" ")+ae.value:""),b(y.join(`
`))});let ce=G(N[2],ae);ce.dataset.cfgKey=N[2]+" "+N[4],C.append(ce)}C.children.length?w():A("raw")}}l.replaceChildren(P(E,k),C,...u?[O("previewDiff",()=>{for(let N of C.querySelectorAll("input"))if(!N.reportValidity())return;let x=zr(f.raw,g()),y=m("pre","diff",...x.map(N=>m("div",N.kind,(N.kind==="add"?"+":N.kind==="remove"?"-":" ")+" "+N.text))),V=je("previewDiff",y,T(p("backupHint")),O("save",async()=>{let N=await R.request(t+"/configs/file",{method:"PUT",body:{path:o,raw:g()},wrap:"result",signal:a});V.close(),Q(N.backup_path?p("backup",{path:N.backup_path}):p("saved")),c?c.exists=!0:r.push({path:o,exists:!0}),i.delete(o),n(),await d(o)},"primary"))},"primary")]:[]),A(_)}return{body:l,load:d}}function rn(e){return e.status==="partial"?[".dmrec.partial","amber"]:e.status==="recovered"?[".recovered.dmrec","ok"]:[e.kind==="visual"?".dmrec":".dmreplay",""]}function nn(e=""){let t=new Map;for(let r of e.split(`
`)){let a=r.trimEnd(),i=a.lastIndexOf(" ");if(i<1)continue;let n=a.slice(0,i).split(";"),l=n.at(-1).trim();if(!l||l==="(vm_overhead)"||n[0]==="tick"&&n.length<=2)continue;let s=Number(a.slice(i+1));s>0&&Number.isFinite(s)&&t.set(l,(t.get(l)??0)+s)}return[...t].sort((r,a)=>a[1]-r[1]).slice(0,8)}function an(e){let t=e?.next_round_standby??e?.warm_standby??e?.warmStandby??e?.prewarm_next_round??e?.next_round??e?.warm_standby_state,r=typeof t=="object"&&t?t.state??t.status??t.ready:t;return typeof r=="number"?["idle","warming","snapshotReady","liveReady","waitingVote"][r]??"missing":r==="waiting_vote"?"waitingVote":r==="snapshot"?"snapshotReady":r==="ready"?"liveReady":r===!0?"ready":r===!1?"idle":r||"missing"}function he(e){if(e==null)return"—";if(e<1024)return e+" B";let t=e<1048576?1:e<1073741824?2:3;return(e/1024**t).toFixed(1)+[""," KiB"," MiB"," GiB"][t]}function Ut(e){let t=Math.floor((e.duration_ms??0)/1e3),r=e.duration_ms==null?"":Math.floor(t/60)+":"+String(t%60).padStart(2,"0");return[e.map_name||e.header?.map_name||e.world_name||e.header?.world_name,r,he(e.size_bytes??e.byte_len)].filter(Boolean).join(" · ")}function on(e,t){let r=encodeURIComponent(t.id??t.round_id??t.filename??""),a=new URL(e);a.pathname.endsWith("/")||(a.pathname+="/");let i=a.href,n=a.origin;function l(s,d){if(s)try{let o=s.startsWith("/")&&!s.startsWith("//")&&a.pathname!=="/"&&!s.startsWith(a.pathname)?s.slice(1):s,h=new URL(o,i);if(h.origin===n&&!h.username&&!h.password&&/^https?:$/.test(h.protocol))return h.href}catch{}return new URL(d,i).href}return{download:l(t.download_url||(t.path?.startsWith("/api/replays/")?t.path:void 0),"api/replays/"+r+"/file"),watch:l(t.watch_url,"?replay="+r)}}function ar(e){let t=0,r=m("div","phase-bar"),a=P();return Object.entries(e??{}).forEach(([i,n],l)=>{let s=typeof n=="number"?n:n.total_ms,d=m("i","phase-"+l),o=i+" "+s+" ms";t+=s,d.style.flex=String(s),d.title=o,r.append(d),a.append(m("span","phase-label phase-"+l,o))}),{total:t,bar:r,labels:a}}function et(e){return e instanceof Ie&&e.status===404?p("unsupportedRound"):e instanceof Error?e.message:p("error")}var ht=e=>+e.toFixed(3);function Hn(e){let{ticks:t,heap_summary:r}=e,a=$(),i=$();if(t?.length){let d=function(){let o=t[s.valueAsNumber],{bar:h,labels:c}=ar({VM:ht(o.vm_ms),GC:ht(o.gc_ms),View:ht(o.view_ms),Input:ht(o.input_ms)}),u=p("roundTick",{n:o.tick});s.setAttribute("aria-valuetext",u),i.replaceChildren(P(W(u),c),h)};var l=d;let s=Z("","range");s.setAttribute("aria-label",p("tickHistory")),s.min="0",s.max=String(t.length-1),s.value=s.max,s.oninput=d,d(),a.append(i),t.length>1&&a.append(m("label","tick-history",T(p("tickHistory")),s))}else a.append(T(p("missing")));let n=nn(e.stacks_folded);return $(a,m("h4","",p("hotProcedures")+" · stacks.folded"),n.length?m("div","hot-procs",...n.map(([s,d])=>P(D(s),T(d/1e3+" ms")))):T(p("emptyStacks")),m("h4","",p("heapSummary")),r?P(W(p("objectsCount",{n:r.total_objs})),W(p("listsCount",{n:r.live_lists})),T(p("gcQueue",{pending:r.gc_pending,active:r.gc_collecting}))):T(p("missing")),r?.top_types?.length?P(...r.top_types.slice(0,5).map(([s,d])=>D(s+" × "+d))):null)}function Wt(e,t){let{capture:r,refresh:a,list:i,details:n}=Un(e,t);return J("",m("div","row panel-head",m("h3","",p("blackbox")),P(r,O("refresh",a,"text-btn"))),i,n)}function Un(e,t,r){let a=e+"/incidents",i=m("div","replay-list",T(p("loading"))),n=$();n.setAttribute("aria-live","polite");let l=0,s=0,d="",o="";function h(f){let g=new Date(f.captured_unix_ms).toLocaleString(),b=K("",async()=>{let C=++l;if(i.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),o===f.id){o="",n.replaceChildren();return}o=f.id,b.setAttribute("aria-expanded","true"),n.replaceChildren(T(p("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(f.id))throw Error(p("invalid"));let E=await R.request(a+"/"+f.id,{signal:t,wrap:"incident"});C===l&&n.replaceChildren(Hn(E))}catch(E){!t.aborted&&C===l&&n.replaceChildren(T(E instanceof Ie&&E.status===404?p("incidentGone"):et(E)))}},"incident");b.setAttribute("aria-expanded",String(o===f.id));let _=W(ht(f.spike_ms)+" / "+ht(f.budget_ms)+" ms",f.spike_ms>f.budget_ms?"amber":"");return _.title=p("spikeBudget"),b.append(D(g),D(p("roundTick",{n:f.tick})),_,m("span","",f.trigger_reason),T(p("clientsCount",{n:f.client_count}))),b}async function c(){let f=++s;try{let g=await R.request(a,{signal:t,wrap:"incidents"});if(f!==s)return;if(!Array.isArray(g))throw Error(p("missing"));u.hidden=!1,r?.(g.length);let b=g.map(_=>_.id).join(",")||"empty";if(d===b)return;o&&!g.some(_=>_.id===o)&&(++l,o="",n.replaceChildren()),g.sort((_,C)=>C.captured_unix_ms-_.captured_unix_ms),i.replaceChildren(...g.map(h)),g.length||i.append(T(p("none"))),d=b}catch(g){if(f!==s||t.aborted)return;d="",r?.(),u.hidden=g instanceof Ie&&g.status===404,i.replaceChildren(T(et(g)))}}let u=O("captureBlackbox",async()=>{try{await R.request(a+"/capture",{signal:t,method:"POST"}),Q(p("roundQueued")),await new Promise(f=>setTimeout(f,500)),t.aborted||await c()}catch(f){t.aborted||Q(f instanceof Ie&&f.status===503?p("captureUnavailable"):et(f),!0)}},"primary");return Y(c),lt(t,15e3,async()=>{u.hidden||await c()}),{capture:u,refresh:c,list:i,details:n}}function sn(e){let{total:t,bar:r,labels:a}=ar(e.phases_ms),i=typeof e.ticks=="object"?e.ticks.count:e.ticks,n=$(D((i??0)+" ticks · "+t.toFixed(2)+" ms"),r,a);for(let[l,s]of[["top_procs",e.top_procs],["top_natives",e.top_natives]])if(s?.length){n.append(m("h4","mono",p(l)));for(let d of[...s].sort((o,h)=>h.share_pct-o.share_pct)){let o=m("i");o.style.width=Math.max(0,Math.min(100,d.share_pct))+"%",n.append(m("div","flame",o,P(D(d.name),T(p("calls",{n:d.calls})+" · "+(d.self_ms??d.total_ms)+" ms · "+d.share_pct+"%"))))}}return n}async function Wn(e,t){let r=await R.request("dev/toolchain",{signal:t,wrap:"toolchain"});e.replaceChildren();for(let[a,i]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"]]){let n=r[i]??r[a],l=Array.isArray(n)?n.length>0:n?.available,s=W(`${a} · ${p(l?"detected":"missing")}`,l?"ok":"");s.title=Array.isArray(n)?n.join(`
`):n?.path??n?.version??"",e.append(s)}}function Fn(e,t,r){let a=m("div","replay-list"),i=$();i.setAttribute("role","status");let n=O("recoverPartial",async()=>{i.replaceChildren(T(p("loading")));try{let c=await R.request(t+"/replay/recover",{method:"POST",signal:e}),{recovered:u,skipped:f,errors:g}=c;i.replaceChildren(W(p("recoveryResult",{n:u.length,skip:f,errors:g.length}),g.length||f?"amber":"ok"),...u.map(b=>P(D(b.name),b.incomplete&&T(p("lostTail",{size:he(b.discarded_tail_bytes)})))),...g.map(b=>m("span","bad mono",b.name+" · "+b.error))),await o()}catch(c){e.aborted||i.replaceChildren(m("span","bad",et(c)))}},"primary"),l=r?P(n,T(p("recoverTarget",{name:r}))):T(p("recoverOffline"));l.hidden=!0;function s(c){let u=c.kind==="visual",f=[u?Ut(c):he(c.size_bytes)];c.markers_count!=null&&f.push(p(c.markers_count===1?"oneMarker":"markers",{n:c.markers_count}));let[g,b]=rn(c),_=P(W(g,b),D(c.path),T(f.join(" · "))),C=$();return C.setAttribute("role","status"),c.error&&C.append(T(c.error)),u||_.append(O("verifyReplay",async()=>{C.replaceChildren(W(p("verifyingReplay"),"amber"));try{let E=await R.request("dev/replays/verify",{method:"POST",body:{path:c.path},signal:e,allowFailure:!0}),k=E.timed_out?"verifyTimeout":E.passed?"verifyPass":"verifyFail";C.replaceChildren(P(W(p(k),E.passed?"ok":"bad"),D(E.elapsed_ms+" ms · "+p("exitCode",{n:E.exit_code}))));let w=[E.stdout,E.stderr].filter(Boolean).join(`
`);w&&C.append(m("pre","",w))}catch(E){e.aborted||C.replaceChildren(m("span","bad",String(E)))}})),m("div","detail",_,C)}let d=0;async function o(){let c=++d;l.hidden=!0,a.replaceChildren(T(p("loading")));try{let u=await R.request("dev/replays",{signal:e,wrap:"replays"});if(c!==d)return;l.hidden=!u.some(f=>f.status==="partial"),a.replaceChildren(...u.map(s)),u.length||a.append(T(p("none")))}catch(u){!e.aborted&&c===d&&a.replaceChildren(T(String(u)))}}Y(o);let h=J("",m("div","row panel-head",m("h3","",p("replays")),O("refresh",o,"text-btn")),l,i,a);return h.classList.add("span-full"),h}function ln(e){let{signal:t}=e,r=de(e.instances.map(d=>[d.id,d.name]),e.selected);r.onchange=()=>e.navigate("developer",r.value);let a=e.instances.length>1?G("selectInstance",r):e.instances.length===1?W(e.instances[0].name,"ok"):"";e.embedded?a&&e.root.append(P(a)):e.root.append(P(m("h1","",p("developer")),a));let i=m("div","dev-grid"),n="instances/"+encodeURIComponent(e.selected);if(e.root.append(i),!e.selected)i.append(J("newInstance",T(p("emptyFleet")),pr(e)));else{let d={instance:e.selected,instance_id:e.selected},o={instance_id:e.selected},h=$(),c=$(),u=W(p("waiting")),f=W(p("waiting")),g=!1;async function b(){let k=await R.request("dev/hot-reload",{signal:t,query:d,wrap:"status"});f.className="badge "+(k.enabled?"ok":""),f.textContent=p(k.enabled?"enabled":"disabled")+" · "+p("watch")+" "+p(k.watch?"enabled":"disabled");let w=m("div","stat-grid");for(let x of["watched_files","reload_count","failed_reload_count","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])w.append(m("div","stat",T(p(x)),D(k[x]??0)));let A=T(`rsc#${k.rsc_rev??0} · skin#${k.skin_rev??0} · client#${k.client_rev??0}`);h.replaceChildren(w,A);for(let[x,y]of[["changes",k.last_changed_files],["procs",k.recompiled_procs],["errors",k.errors]])y?.length&&h.append(m("div","detail",T(p(x)),m("pre",x==="errors"?"diagnostic":"",y.map(V=>typeof V=="string"?V:JSON.stringify(V)).join(`
`))))}async function _(){let k=await R.request("dev/profile/status",{signal:t,query:d,wrap:"status"});u.className="badge "+(k.active?"amber":"ok"),u.textContent=p(k.active?"sampling":"idle"),k.phases_ms&&!c.childElementCount&&c.append(sn(k))}let C=k=>R.request("dev/profile/stop",{method:"POST",query:{format:k},body:o,signal:t,wrap:k==="json"?"summary":"trace"});i.append(J("",m("div","row panel-head",P(m("h3","",p("hot")),f),O("reload",async()=>{await R.request("dev/hot-reload",{method:"POST",body:o,signal:t}),await b(),Q(p("reload")+" · "+p("done"))},"primary")),h),J("",m("div","row panel-head",P(m("h3","",p("profile")),u)),P(O("sample",async()=>{await R.request("dev/profile/start",{method:"POST",body:{...o,max_ticks:600,max_seconds:60},signal:t}),await _()},"primary"),O("analyze",async()=>{let k=await C("json");c.replaceChildren(sn(k)),await _()}),O("trace",async()=>{let k=await C("chrome"),w=URL.createObjectURL(new Blob([JSON.stringify(k)],{type:"application/json"})),A=m("a");A.href=w,A.download="dmrun-trace.json",A.click(),setTimeout(()=>URL.revokeObjectURL(w),1e3),await _()})),c));async function E(){if(!g){g=!0;try{let k=await Promise.allSettled([b(),_()]);!t.aborted&&k[0].status==="rejected"&&h.replaceChildren(T(String(k[0].reason))),!t.aborted&&k[1].status==="rejected"&&(u.textContent=p("missing"))}finally{g=!1}}}Y(E),lt(t,5e3,E)}let l=e.instances.find(d=>d.id===e.selected&&d.runtime.state==="running");if(l){let d=Wt(n,t);d.classList.add("span-full"),i.append(d)}i.append(Fn(t,n,l?.name));let s=m("div","toolchain-pills",T(p("loading")));e.root.append(m("div","toolchain-bar",P(m("strong","",p("tools")),s),O("vscode",()=>Ze(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),Y(()=>Wn(s,t))}var Vn={playersTitle:["在线玩家实时列表","Live Online Players"],playersEmpty:["当前暂无在线玩家（或服务器尚未就绪）。","No players currently online (or server not ready)."],playersSearch:["搜索 ckey / 角色名 / 类型…","Search ckey / mob / type…"],playersCount:["{n} 人在线","{n} online"],inspectMob:["查看变量 (VV)","Inspect VV"],quickTitle:["快捷回合与世界管理","Quick Round & World Controls"],reboot:["优雅重启回合","Graceful Reboot"],rebootConfirm:["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。","Trigger graceful world reboot (/admin/reboot)? The current round will restart."],armUpgrade:["武装回合末热升级","Arm Round-End Upgrade"],armConfirm:["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。","Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],prewarmNext:["立即预热下一局","Prewarm Next Round"],captureIncident:["立即捕获性能事故包","Capture Incident"],snapshotName:["快照名称（可选）","Snapshot name (optional)"],snapshotSave:["保存世界快照","Save Snapshot"],snapshotRestore:["恢复世界快照","Restore Snapshot"],snapshotRestoreConfirm:["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。","Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],profilerTitle:["实时性能分析器 (Profiler)","Live Performance Profiler"],profTicks:["采样 Tick 数","Max ticks"],profSecs:["采样秒数","Max seconds"],profStart:["开始采样","Start Profiling"],profStop:["停止并查看热点","Stop & Inspect"],profChrome:["停止并导出 Chrome Trace","Stop & Export Chrome Trace"],profIdle:["未在采样","Idle"],profActive:["采样中…","Profiling…"],vvTitle:["实时变量检查器 (View Variables)","Live View Variables (VV)"],vvTileBtn:["查看格内对象","Inspect Tile"],vvObjBtn:["查看对象 ID","Inspect Object"],vvFilter:["筛选变量名 / 值…","Filter var name / value…"],vvSave:["修改","Set"],vvConfirm:["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？","Set var {key} on object #{id} to {val}?"],vvSaved:["已更新变量 {key}","Updated var {key}"],vvEmpty:["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。","Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],backupsTitle:["配置文件历史备份与回滚","Config Backup History & Restore"],backupsEmpty:["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。","No config backups yet (automatic backups are created on every config save)."],preview:["预览","Preview"],restore:["一键恢复","Restore"],restoreConfirm:["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。","Restore {target} from backup {name}? Current config will be backed up first."],restored:["已恢复 {path}","Restored {path}"],unavailable:["服务器未响应或接口未就绪：{msg}","Server unavailable or endpoint not ready: {msg}"]};function F(e,t){let r=R.desk&&p("lo_"+e,t);if(r&&r!=="lo_"+e)return r;let a=Vn[e];if(!a)return p(e,t);let n=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?a[0]:a[1];return t?n.replace(/\{(\w+)\}/g,(l,s)=>String(t[s]??l)):n}function Gn(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function dn(e){if(Array.isArray(e))return e;if(e&&typeof e=="object"){let t=e;if(Array.isArray(t.clients))return t.clients;if(Array.isArray(t.players))return t.players;if(t.data&&typeof t.data=="object")return dn(t.data)}return[]}function cn(e,t,r,a){let i=m("div","live-grid"),n=e.can("operate_instance"),l=e.can("capture_incidents"),d=e.can("inspect_vv")?Zn(r,a,e.can("edit_vv")):void 0;if(n||l){let o=(u,f="")=>K(F(u),Kn(r,a,u),f),h=P();n&&h.append(o("armUpgrade","primary"),o("prewarmNext"),o("reboot","danger")),l&&h.append(o("captureIncident"));let c=J("",m("div","row panel-head",m("h3","",F("quickTitle")),n?Jn(r,a):""),h);c.classList.add("span-full"),i.append(c)}if(e.can("view_players")){let o=W("0","ok"),{search:h,list:c,refresh:u}=Yn(r,a,({player:f,mobId:g,pos:b})=>m("div","live-player-row",P(m("strong","",String(f.key||f.ckey||"—")),f.ckey&&f.key&&f.ckey!==f.key?D(String(f.ckey)):"",f.mob_name?W(String(f.mob_name)):"",b?D(b):"",d&&g>0?K(F("inspectMob"),()=>d.load(g),"text-btn"):""),f.mob_type?T(String(f.mob_type)):""),f=>o.textContent=f===void 0?"—":F("playersCount",{n:f}));i.append(J("",m("div","row panel-head",P(m("h3","",F("playersTitle")),o),O("refresh",u,"text-btn")),h,c))}if(e.can("use_profiler")){let{status:o,refresh:h,limits:c,buttons:u,result:f}=Qn(t,r,a);i.append(J("",m("div","row panel-head",P(m("h3","",F("profilerTitle")),o),O("refresh",h,"text-btn")),c,u,f))}if(d){let o=J("",m("h3","",F("vvTitle")),d.controls,d.result);o.classList.add("span-full"),i.append(o)}if(e.can("read_configs")){let{list:o,refresh:h}=Xn(r,a,e.can("edit_configs"),f=>u.textContent=`${F("backupsTitle")}${f?` (${f})`:""}`),c=Lt(F("backupsTitle"),!1,P(O("refresh",h,"text-btn")),o);c.classList.add("span-full");let u=c.querySelector("summary");i.append(c)}return i}var $n={armUpgrade:{route:"/arm-upgrade",ask:"armConfirm",danger:!1},prewarmNext:{route:"/prewarm-next-round",ask:"",danger:!1},reboot:{route:"/reboot",ask:"rebootConfirm",danger:!0},captureIncident:{route:"/incidents/capture",ask:"",danger:!1}};function Kn(e,t,r){let{route:a,ask:i,danger:n}=$n[r];return async()=>{i&&!await fe(F(i),{danger:n,signal:t})||(await R.request(e+a,{method:"POST",signal:t}),Q(p("done")))}}function Jn(e,t){let r=Z("manual");return r.placeholder=F("snapshotName"),r.style.maxWidth="170px",P(r,K(F("snapshotSave"),async()=>{await R.request(e+"/snapshot/save",{method:"POST",body:{name:r.value.trim()||"manual"},signal:t}),Q(p("done"))}),K(F("snapshotRestore"),async()=>{let a=r.value.trim()||"manual";await fe(F("snapshotRestoreConfirm",{name:a}),{danger:!0,signal:t})&&(await R.request(e+"/snapshot/restore",{method:"POST",body:{name:a},signal:t}),Q(p("done")))},"danger"))}function Yn(e,t,r,a){let i=Z("","search");i.placeholder=F("playersSearch");let n=m("div","stack vv-list"),l=[];function s(){let o=i.value.trim().toLowerCase(),h=o?l.filter(c=>[c.ckey,c.key,c.mob_name,c.mob_type].some(u=>String(u??"").toLowerCase().includes(o))):l;if(a(l.length),!h.length){n.replaceChildren(T(F("playersEmpty")));return}n.replaceChildren(...h.map(c=>{let u=typeof c.mob_id=="number"?c.mob_id:Number(c.mob_id??0),f=c.x!=null&&c.y!=null?`(${c.x}, ${c.y}, ${c.z??1})`:"";return r({player:c,mobId:u,pos:f})}))}async function d(){try{let o=await R.request(e+"/players",{signal:t});if(t.aborted)return;l=dn(o),s()}catch(o){if(t.aborted)return;a(),n.replaceChildren(T(F("unavailable",{msg:o instanceof Error?o.message:String(o)})))}}return i.oninput=s,Y(d),lt(t,8e3,d),{search:i,list:n,refresh:d}}function Qn(e,t,r){let a=W(F("profIdle")),i=se(200,1,1e4),n=se(15,1,300),l=$();async function s(){try{let c=await R.request(t+"/profile/status",{signal:r});if(r.aborted)return;a.textContent=F(c.active?"profActive":"profIdle"),a.className="badge "+(c.active?"amber":"ok")}catch{a.textContent="—"}}function d(c){let u=[];if(c.ticks&&typeof c.ticks=="object"&&u.push(D(`Ticks: ${c.ticks.count} · Mean: ${Number(c.ticks.mean_ms??0).toFixed(2)} ms`)),c.phases_ms&&typeof c.phases_ms=="object"){let f=Object.entries(c.phases_ms).map(([g,b])=>{let _=typeof b=="number"?b:b.total_ms,C=typeof b=="object"&&b.pct!=null?` (${b.pct.toFixed(1)}%)`:"";return W(`${g}: ${Number(_??0).toFixed(1)}ms${C}`)});u.push(P(...f))}if(c.top_procs?.length)for(let f of c.top_procs.slice(0,20))u.push(m("div","vv-row",D(f.name),D(`${f.calls}× · ${Number(f.total_ms??0).toFixed(2)} ms (${Number(f.share_pct??0).toFixed(1)}%)`)));l.replaceChildren(...u.length?u:[T(p("done"))])}let o=we(m("label","field",m("span","",F("profTicks")),i),m("label","field",m("span","",F("profSecs")),n)),h=P(K(F("profStart"),async()=>{await R.request(t+"/profile/start",{method:"POST",body:{max_ticks:i.valueAsNumber||200,max_seconds:n.valueAsNumber||15},signal:r}),Q(p("done")),await s()},"primary"),K(F("profStop"),async()=>{let c=await R.request(t+"/profile/stop",{method:"POST",body:{format:"json"},signal:r});d(c),await s()}),K(F("profChrome"),async()=>{let c=await R.request(t+"/profile/stop",{method:"POST",body:{format:"chrome"},signal:r}),u=typeof c=="string"?c:JSON.stringify(c),f=new Blob([u],{type:"application/json"}),g=URL.createObjectURL(f),b=m("a");b.href=g,b.download=`${e.id}-profile-trace.json`,b.click(),setTimeout(()=>URL.revokeObjectURL(g),5e3),Q(p("done")),await s()}));return Y(s),{status:a,refresh:s,limits:o,buttons:h,result:l}}function Zn(e,t,r){let a=se(1,1,999),i=se(1,1,999),n=se(1,1,64),l=se("",1,999999999),s=Z("","search");s.placeholder=F("vvFilter");let d=m("div","stack vv-list",T(F("vvEmpty"))),o=0,h=[],c="";function u(){let w=s.value.trim().toLowerCase(),A=w?h.filter(x=>x.key.toLowerCase().includes(w)||x.value.toLowerCase().includes(w)):h;d.replaceChildren(m("div","row",m("strong","",c),D(`${A.length}/${h.length}`)),...A.slice(0,120).map(x=>{if(!r)return m("div","vv-row",D(x.key),D(x.value));let y=Z(x.value);return m("div","vv-row vv-row-edit",D(x.key),y,K(F("vvSave"),async()=>{await fe(F("vvConfirm",{id:o,key:x.key,val:y.value}),{signal:t})&&(await R.request(e+"/vv/set",{method:"POST",body:{id:o,key:x.key,value:y.value},signal:t}),x.value=y.value,Q(F("vvSaved",{key:x.key})))}))}))}async function f(w){l.value=String(w),d.replaceChildren(T(p("loading")));let A=await R.request(e+"/vv/obj",{query:{id:w},signal:t});if(t.aborted)return;o=w;let x=A.obj&&typeof A.obj=="object"?A.obj:A;c=`#${w} ${String(x.type??x.path??"")} ${String(x.name??"")}`.trim();let y=x.vars;Array.isArray(y)?h=y.map(V=>{if(Array.isArray(V))return{key:String(V[0]??""),value:String(V[1]??"")};let N=V;return{key:String(N.key??N.name??""),value:String(N.value??"")}}):y&&typeof y=="object"?h=Object.entries(y).map(([V,N])=>({key:V,value:typeof N=="string"?N:JSON.stringify(N)})):h=[],u(),d.scrollIntoView({behavior:"smooth",block:"nearest"})}s.oninput=()=>{o>0&&u()};let g=m("label","field vv-coord",m("span","","X"),a),b=m("label","field vv-coord",m("span","","Y"),i),_=m("label","field vv-coord",m("span","","Z"),n),C=m("label","field vv-oid",m("span","","Object ID"),l),E=m("div","vv-search",s);return{controls:m("div","vv-controls",g,b,_,K(F("vvTileBtn"),async()=>{d.replaceChildren(T(p("loading")));let w=await R.request(e+"/vv/tile",{query:{x:a.valueAsNumber||1,y:i.valueAsNumber||1,z:n.valueAsNumber||1},signal:t});if(t.aborted)return;let A=[];for(let x of["turf","area"])w[x]&&typeof w[x]=="object"&&A.push(w[x]);for(let x of["contents","atoms","objs","mobs","items"])if(Array.isArray(w[x]))for(let y of w[x])A.push(y);if(!A.length){d.replaceChildren(D(JSON.stringify(w,null,2)));return}d.replaceChildren(...A.map(x=>{let y=Number(x.id??x.ref_id??0);return m("div","record",P(D(`#${y}`),m("strong","",String(x.name??"")),D(String(x.type??x.path??"")),y>0?K(F("vvObjBtn"),()=>f(y),"text-btn"):""))}))}),C,K(F("vvObjBtn"),()=>{if(l.valueAsNumber>0)return f(l.valueAsNumber)},"primary"),E),result:d,load:f}}function Xn(e,t,r,a,i=()=>{}){let n=$(T(p("loading")));async function l(){let s=await R.request(e+"/configs/backups",{signal:t});if(t.aborted)return;let d=s.backups??[];if(a(d.length),!d.length){n.replaceChildren(T(F("backupsEmpty")));return}n.replaceChildren(...d.slice(0,40).map(o=>m("div","record",P(m("strong","",o.target_path||o.name),D(he(o.size_bytes)),T(Gn(o.modified_ms))),P(D(o.name),K(F("preview"),async()=>{let h=await R.request(e+"/configs/backups/read",{query:{name:o.name},signal:t}),c=m("pre","diff",h.raw),u=je(h.target_path||o.name,c,O("cancel",()=>u.close()))}),r?K(F("restore"),async()=>{let h=o.target_path||o.name;if(!await fe(F("restoreConfirm",{name:o.name,target:h}),{danger:!0,signal:t}))return;let c=await R.request(e+"/configs/backups/restore",{method:"POST",body:{name:o.name},signal:t});Q(F("restored",{path:c.path||h})),i(),await l()},"primary"):""))))}return Y(l),{list:n,refresh:l}}var Mt=(e,t,r=0,a=1/0)=>Math.min(a,Math.max(r,Math.round(Number(e)||t))),pn=e=>Mt(e,500,250,1e4);function or(e){return!Number.isFinite(e)||e<=0?["0","GiB"]:e%1024===0?[String(e/1024),"GiB"]:[String(e),"MiB"]}function un(e,t){let r=Number(e);return!Number.isFinite(r)||r<=0?0:Math.round(r*(t==="GiB"?1024:1))}var ea={replaySettings:["整局回放配置","Full-round replay settings"],replayHz:["采样频率 (Hz，1–100)","Sample rate (Hz, 1–100)"],replayKeyframeSecs:["关键帧间隔 (秒)","Keyframe interval (s)"],replayMaxDisk:["磁盘配额（0 = 不限制）","Disk quota (0 = unlimited)"],replayMaxRounds:["最大保留回合数（0 = 不限制）","Max archived rounds (0 = unlimited)"],hotWatchIntervalMs:["轮询间隔 (ms，250–10000)","Poll interval (ms, 250–10000)"],saveReplayConfig:["保存并实时生效","Save & apply live"],replayConfigSaved:["回放配置已保存并实时生效","Replay settings saved & applied"],replayStorage:["回放存储占用","Replay storage usage"],storageSummary:["已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}"],storageSummaryNoQuota:["已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}"],chatMessages:["{n} 条聊天","{n} chat"],statSnapshots:["{n} 次状态栏","{n} stats"],deleteReplay:["删除回放","Delete replay"],confirmDeleteReplay:["确定永久删除回放存档 {id} 吗？","Permanently delete replay archive {id}?"],replayDeleted:["已删除回放 {id}","Deleted replay {id}"],unpublishedBadge:["未公开","Private"],recoveredBadge:["恢复档","Recovered"],adminTrackBadge:["管理轨","Admin"],exportClipBtn:["导出视频","Export clip"],recoveredStoragePart:[" · 恢复档 {count} 个 ({size})"," · {count} recovered ({size})"],unlimited:["不限制","Unlimited"],hotReloadConfig:["热更新配置（服主台）","Hot-reload configuration"],hotWatchAuto:["自动监听文件变更","Auto-watch source files"],hotWatchClient:["监听网页前端资源","Watch web client assets"],saveHotReload:["保存热更新配置","Save & apply hot-reload"],hotReloadSaved:["热更新配置已保存并实时生效","Hot-reload configuration updated"],reloadClientNow:["热刷新网页客户端","Reload web client"],hotReloadDisabledHint:["实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。","Hot reload was disabled at boot; enable it and restart to activate live reload."],waitingVote:["等待地图投票…","Waiting for map vote…"],standbyRoundEndHint:["穿梭机返航 / 回合结束自动预热","Auto-prewarms on shuttle / round-end"],standbyReasonShuttle:["穿梭机返航触发","Shuttle departure"],standbyReasonVoted:["投票选图完成触发","Map vote finalized"],standbyReasonCountdown:["回合结束倒计时触发","Round-end countdown"],standbyReasonChanged:["地图变更自动重预热","Re-warming after map change"],standbyReasonManual:["手动触发","Manual"]};function re(e,t){let r=R.desk&&p("rt_"+e,t);if(r&&r!=="rt_"+e)return r;let a=ea[e];if(!a)return p(e,t);let n=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?a[0]:a[1];return t?n.replace(/\{(\w+)\}/g,(l,s)=>String(t[s]??l)):n}function At(e,t){return m("label","field",m("span","",re(e)),t)}function mn(e,t,r){let a=Z("","checkbox");return a.checked=t,a.onchange=()=>r?.(a.checked),m("label","check",a,re(e))}function ir(e,t,r=""){return K(re(e),t,r)}function ta(e,t){e.value=t,e.dispatchEvent(new Event("change",{bubbles:!1}))}function gt(e,t){let r=e.querySelector("input");r&&(r.checked=t)}function tt(e){return!!e.querySelector("input")?.checked}function ra(e){if(!e||e<1e3)return"";let t=Math.floor(e/1e3),r=Math.floor(t/3600),a=Math.floor(t%3600/60),i=t%60;return r>0?`${r}:${String(a).padStart(2,"0")}:${String(i).padStart(2,"0")}`:`${a}:${String(i).padStart(2,"0")}`}function fn(e,t,r,a={}){let{standby:i,recording:n,archives:l,storage:s,replaySettings:d,hotReload:o,refresh:h,update:c}=na(e,t,r,a),u=(a.can??(()=>!0))("manage_hot_reload");return{card:$(J("roundControls",$(i,n),s,P(m("h4","",p("archives")),O("refresh",h,"text-btn")),l,d),m("div",u?"rounds-grid":"stack",o.panel,Wt(e,r))),update:c}}function na(e,t,r,a={}){let i=a.instance,n=a.can??(()=>!0),l=n("operate_instance"),s=n("operate_replays"),d=n("manage_replays"),o=n("manage_hot_reload"),h=W(""),c=T(""),u=W(p("waiting")),f=D(""),g=Z();g.placeholder=p("bookmarkName"),g.setAttribute("aria-label",g.placeholder),g.maxLength=120;let b=m("div","replay-list",T(p("loading"))),_=[],C=m("div","storage-fill");C.style.width="0%";let E=T(p("waiting")),k=D(""),w=m("div","storage-meter",P(m("strong","",re("replayStorage")),k),m("div","storage-bar",C),E);w.hidden=!0;function A(S){if(!S){w.hidden=!0;return}w.hidden=!1,k.textContent=S.dir||"data/replays";let L=S.max_disk_mib>0?S.max_disk_mib*1024*1024:0,U=L>0?Math.min(100,Math.round(S.total_bytes/L*100)):0;C.style.width=(L>0?Math.max(U,S.total_bytes>0?2:0):0)+"%",C.className="storage-fill"+(U>=90?" full":U>=70?" warn":"");let X=S.disk_available_bytes!=null?he(S.disk_available_bytes):"—",B=S.pending_bytes>0?he(S.pending_bytes):"0 B",ee=S.recovered_count>0?re("recoveredStoragePart",{count:S.recovered_count,size:he(S.recovered_bytes)}):"";E.textContent=(L>0?re("storageSummary",{used:he(S.total_bytes),quota:he(L),archives:S.archive_count,pending:B,free:X}):re("storageSummaryNoQuota",{used:he(S.total_bytes),archives:S.archive_count,pending:B,free:X}))+ee,pe.hidden=S.pending_count===0}let x=!1,y=()=>{x=!0},V=ke("replayEnabled",i?.replay_enabled??!0,y),N=ke("replayPublish",i?.replay_publish??!0,y),ae=ke("replayIncludeChat",i?.replay_include_chat??!0,y),ce=ke("replayIncludeStatpanel",i?.replay_include_statpanel??!0,y),I=se(i?.replay_record_hz??2,1,100);I.step="1";let z=se(i?.replay_keyframe_secs??180,1);z.step="1";let[q,ne]=or(i?.replay_max_disk_mib??4096),le=se(q,0);le.step="any";let ue=de([["GiB","GiB"],["MiB","MiB"]],ne),Je=P(le,ue),be=se(i?.replay_max_rounds??50,0);be.step="1";for(let S of[I,z,le,be])S.addEventListener("input",y),S.addEventListener("change",y);ue.addEventListener("change",y);function Re(S){if(!S||x)return;gt(V,S.enabled),gt(N,S.publish_after_round_end),gt(ae,S.include_chat),gt(ce,S.include_statpanel),I.value=String(S.record_hz),z.value=String(S.keyframe_secs);let[L,U]=or(S.max_disk_mib);le.value=L,ta(ue,U),be.value=String(S.max_rounds),x=!1}let bt=ir("saveReplayConfig",async()=>{let S=tt(V),L=tt(N),U=tt(ae),X=tt(ce),B=Mt(I.value,2,1,100),ee=Mt(z.value,180,1),ge=un(le.value,ue.value),_e=Mt(be.value,0);I.value=String(B),z.value=String(ee),be.value=String(_e),await R.request(e,{method:"PUT",signal:r,body:{replay_enabled:S,replay_publish:L,replay_include_chat:U,replay_include_statpanel:X,replay_record_hz:B,replay_keyframe_secs:ee,replay_max_disk_mib:ge,replay_max_rounds:_e}}),await aa(e,{enabled:S,publish_after_round_end:L,include_chat:U,include_statpanel:X,record_hz:B,keyframe_secs:ee,max_disk_mib:ge,max_rounds:_e},r),x=!1,await a.onInstanceUpdated?.(),Q(re("replayConfigSaved")),await Promise.allSettled([oe(),H()])},"primary"),rt=Lt(re("replaySettings"),!1,m("div","toggle-row",V,N,ae,ce),we(At("replayHz",I),At("replayKeyframeSecs",z),At("replayMaxDisk",Je),At("replayMaxRounds",be)),P(bt)),me=!1,yt=0,ze=!1,nt=!!(i?.hot_reload??!0),Te=()=>{me=!0},Me=W(p("waiting")),qe=D(""),Ae=T(re("hotReloadDisabledHint"));Ae.hidden=!0;let Se=m("pre","diagnostic");Se.hidden=!0;let He=ke("flag_hot_reload",i?.hot_reload??!0,Te),Ye=mn("hotWatchAuto",i?.hot_reload_watch??!0,Te),Ue=mn("hotWatchClient",!0,Te),Pe=se(i?.hot_reload_interval_ms??500,250,1e4);Pe.step="50",Pe.addEventListener("input",Te),Pe.addEventListener("change",Te);async function ye(){if(!(ze||r.aborted)){ze=!0,yt=Date.now();try{let S=await R.request(e+"/hot-reload/status",{signal:r});if(r.aborted)return;nt=!!S.enabled,a.onHot?.(S),Me.className="badge "+(S.enabled?S.watch?"ok":"amber":""),Me.textContent=S.enabled?p("enabled")+" · "+p("watch")+" "+p(S.watch?"enabled":"disabled"):p("disabled"),Ae.hidden=S.enabled;let L=Array.isArray(S.watched_files)?S.watched_files.length:S.watched_files??0;if(qe.textContent=[p("watched_files")+" "+L,p("reload_count")+" "+(S.reload_count??0),S.failed_reload_count?p("failed_reload_count")+" "+S.failed_reload_count:"",S.last_reload_ms!=null?p("last_reload_ms")+" "+S.last_reload_ms+" ms":"","rsc#"+(S.rsc_rev??0)+" · client#"+(S.client_rev??0)].filter(Boolean).join(" · "),!me&&S.enabled){gt(Ye,!!S.watch),typeof S.watch_client=="boolean"&&gt(Ue,S.watch_client);let X=S.configured_interval_ms??S.interval_ms;typeof X=="number"&&X>0&&(Pe.value=String(X)),me=!1}let U=(S.errors??[]).map(X=>typeof X=="string"?X:JSON.stringify(X)).filter(Boolean);Se.hidden=!U.length,Se.textContent=U.join(`
`),De.hidden=We.hidden=!S.enabled}catch{if(r.aborted)return;a.onHot?.(),Me.className="badge",Me.textContent=p("stopped"),qe.textContent="",Se.hidden=!0,De.hidden=We.hidden=!0}finally{ze=!1}}}let Pt=ir("saveHotReload",async()=>{let S=tt(He),L=tt(Ye),U=tt(Ue),X=pn(Pe.value);Pe.value=String(X),await R.request(e,{method:"PUT",signal:r,body:{hot_reload:S,hot_reload_watch:L,hot_reload_interval_ms:X}}),nt&&await oa(e,{watch:L,watch_client:U,interval_ms:X},r),me=!1,await a.onInstanceUpdated?.(),Q(re("hotReloadSaved")),await ye()},"primary"),De=O("reload",async()=>{await R.request(e+"/hot-reload/trigger",{method:"POST",signal:r,body:{}}),Q(p("reload")+" · "+p("done")),await ye()}),We=ir("reloadClientNow",async()=>{await R.request(e+"/hot-reload/reload-client",{method:"POST",signal:r}),Q(re("reloadClientNow")+" · "+p("done")),await ye()});De.hidden=We.hidden=!0;let vt=m("section","panel stack",m("h3","",re("hotReloadConfig")),P(Me,qe),Ae,m("div","toggle-row",He,Ye,Ue),we(At("hotWatchIntervalMs",Pe)),P(Pt,De,We),Se);function Fe(S){return S instanceof Error&&S.message==="warm standby disabled"?p("standbyDisabled"):et(S)}let Ve=0,Qe=0,at=!1,ot=!1,v=0,M;async function H(){let S=++Qe;v=Date.now();try{let L;try{let B=await R.request(e+"/replay/archives",{signal:r});if(S!==Qe)return;L=B.items,B.storage&&A(B.storage),B.config&&Re(B.config)}catch(B){if(!(B instanceof Ie)||![404,405].includes(B.status))throw B;let ee=await R.request(e+"/replays",{signal:r,wrap:"replays"});if(S!==Qe)return;L=Array.isArray(ee)?ee:ee.items}if(!Array.isArray(L))throw Error(p("missing"));let U=new Set(L.map(B=>String(B.id??B.round_id??B.filename??"").replace(/\.dmrec$/,""))),X=[...L];for(let B of _){let ee=String(B.id??B.filename??"").replace(/\.dmrec$/,"");ee&&!U.has(ee)&&(U.add(ee),X.push({...B,id:ee,recovered:!0,published:!1}))}b.replaceChildren(...X.map(B=>{let ee=String(B.id??B.round_id??B.filename??"").replace(/\.dmrec$/,""),ge=!!(B.recovered||ee.endsWith(".recovered")),_e=on(t,B),Le=!ge&&B.published!==!1,wt=ur(dr(e+"/replay/archives/"+encodeURIComponent(ee)+"/file",R.token?{token:R.token}:void 0)),bn=Le?_e.download:wt,_t=m("a","button",p("downloadReplay"));_t.href=bn,_t.download=B.filename||ee+".dmrec";let it=m("a","button",p("watchReplay"));it.href=Le?_e.watch:wt;let sr="";if(Le||a.embedded&&parent!==window){let Oe=m("a","button",re("exportClipBtn"));if(a.embedded&&parent!==window)Oe.href=Le?_e.watch:wt,Oe.onclick=Ne=>{Ne.preventDefault();let Dt=Le?_e.download:new URL(wt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Dt,assetBase:t,title:B.map_name||ee,export:!0},location.origin)};else{let Ne=new URL(_e.watch);Ne.searchParams.set("export","1"),Oe.href=Ne.href,Oe.target="_blank",Oe.rel="noopener noreferrer"}sr=Oe}a.embedded&&parent!==window?it.onclick=Oe=>{Oe.preventDefault();let Ne=Le?_e.download:new URL(wt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Ne,assetBase:t,title:B.map_name||ee},location.origin)}:(it.target="_blank",it.rel="noopener noreferrer",Le||(it.hidden=!0)),_t.target="_blank",_t.rel="noopener noreferrer";let yn=d?O("remove",async()=>{if(!await fe(re("confirmDeleteReplay",{id:ee}),{title:"remove",danger:!0,signal:r}))return;let Ne=await R.request(e+"/replay/delete",{method:"POST",signal:r,body:{id:ee}});Ne.storage&&A(Ne.storage),_=_.filter(Dt=>String(Dt.id??Dt.filename??"").replace(/\.dmrec$/,"")!==ee),Q(re("replayDeleted",{id:ee})),await H()},"danger"):"";return P(D(ee),ge&&W(re("recoveredBadge"),"amber"),!Le&&!ge&&W(re("unpublishedBadge"),"amber"),B.admin_track&&W(re("adminTrackBadge"),""),T(Ut(B)),it,sr,_t,Le&&O("copyReplay",()=>Ze(_e.watch),"text-btn"),yn)})),X.length||b.append(T(p("none"))),a.onArchives?.(X.length)}catch(L){S===Qe&&!r.aborted&&b.replaceChildren(T(L instanceof Ie&&L.status===404?p("unpublished"):Fe(L)))}}async function oe(){let S=++Ve;ot=!0;try{let L=await R.request(e+"/replay/status",{signal:r});if(S!==Ve)return;if(typeof L.recording!="boolean")throw Error(p("missing"));let U=L.recording;_=(L.recovered??[]).map(ge=>({...ge,id:String(ge.name??ge.id??"").replace(/\.dmrec$/,""),filename:ge.name??ge.filename,recovered:!0,published:!1})),u.className="badge "+(U?"ok":""),u.textContent=p(U?"recording":"idle");let X=L.ticks??L.total_ticks,B=L.bytes??L.bytes_written??L.size_bytes,ee=ra(L.duration_ms);f.textContent=[X!=null?X+" ticks":M!=null?p("roundTick",{n:M}):"— ticks",ee,B==null?"— B":he(B),L.chat_count?re("chatMessages",{n:L.chat_count}):"",L.stat_snapshots?re("statSnapshots",{n:L.stat_snapshots}):"",L.dropped&&p("replayDropped",{n:L.dropped})].filter(Boolean).join(" · "),ie.hidden=!s,ie.textContent=p(U?"stopReplay":"startReplay"),Ee.hidden=!U||!s,L.config&&Re(L.config),L.storage&&A(L.storage)}catch(L){if(S!==Ve||r.aborted)return;u.className="muted",u.textContent=Fe(L),f.textContent="",ie.hidden=Ee.hidden=!0}finally{S===Ve&&(ot=!1)}}async function te(S,L){if(!at){at=Ft.inert=Vt.inert=!0,++Ve;try{let U=await R.request(e+"/"+S,{method:"POST",signal:r,body:L});L&&(g.value=""),(S==="replay/stop"||S==="replay/recover")&&Y(H),Q(U.message||p("roundQueued")),(S==="replay/start"||S==="replay/stop")&&await new Promise(X=>setTimeout(X,250))}catch(U){r.aborted||Q(Fe(U),!0)}finally{r.aborted||await oe(),at=Ft.inert=Vt.inert=!1}}}let ie=O("startReplay",()=>te(Ee.hidden?"replay/start":"replay/stop")),pe=O("recoverPartial",()=>te("replay/recover"));pe.hidden=!0;let ve=O("addBookmark",()=>{if(g.value.trim())return te("replay/bookmark",{label:g.value.trim()});g.focus()});g.onkeydown=S=>{S.key==="Enter"&&!S.isComposing&&ve.click()};let Ee=P(g,ve);Ee.classList.add("bookmark"),ie.hidden=Ee.hidden=!0,rt.hidden=!d,vt.hidden=!o;let Ft=P(T(p("standby")),h,c,l&&O("warmNext",()=>te("prewarm-next-round"),"primary")),Vt=P(T(p("liveReplay")),u,f,ie,d&&pe,Ee);function gn(S){let L=S?.raw_status,U=typeof L?.warm_standby=="object"&&L.warm_standby?L.warm_standby:void 0,X=L?.warm_standby_bytes??U?.bytes;M=S?.tick;let B=an(L);h.textContent=re(B)+(X?" · "+he(X):""),h.className="badge "+(B==="warming"||B==="waitingVote"?"amber":/ready/i.test(B)?"ok":"");let ee={shuttle_escape:re("standbyReasonShuttle"),shuttle_map_voted:re("standbyReasonVoted"),round_end_countdown:re("standbyReasonCountdown"),map_changed:re("standbyReasonChanged"),manual:re("standbyReasonManual")},ge=[U?.map_name?`🗺 ${U.map_name}`:"",U?.reason?ee[U.reason]??U.reason:U?.mode==="round-end"&&B==="idle"?re("standbyRoundEndHint"):"",U?.build_ms&&/ready/i.test(B)?`${(U.build_ms/1e3).toFixed(1)}s`:"",U?.swaps_total?`×${U.swaps_total}`:"",U?.last_error?`⚠ ${U.last_error}`:""].filter(Boolean);c.textContent=ge.join(" · "),!at&&!ot&&Y(oe),Date.now()-v>3e4&&Y(H),Date.now()-yt>5e3&&Y(ye)}return{standby:Ft,recording:Vt,archives:b,storage:w,replaySettings:rt,hotReload:{panel:vt,state:Me,metrics:qe,hint:Ae,errors:Se,buttons:[De,We]},refresh:H,update:gn}}async function aa(e,t,r){await hn(e+"/replay/config",{...t,apply_now:!0},r)}async function oa(e,t,r){await hn(e+"/hot-reload/config",t,r)}async function hn(e,t,r){try{await R.request(e,{method:"POST",signal:r,body:t})}catch(a){if(!(a instanceof Ie)||![404,409,502,503].includes(a.status))throw a}}Et(fr);document.head.append(m("style","",mr));st.tools={access:Lr,atelier:Zr,configPanel:tn,developer:ln,liveOps:cn,roundControls:fn,demoTransport:Dr};})();
