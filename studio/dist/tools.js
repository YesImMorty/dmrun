"use strict";(()=>{var it=document.currentScript,{action:V,addMessages:ar,api:_,area:Gn,badge:U,btn:j,buildApiUrl:or,buildAtelierImageUrl:ir,copy:Qe,disclosure:At,el:c,field:$,form:kt,grid:ve,HttpError:Ne,imports:sr,input:re,modal:st,mono:D,muted:k,numeric:ie,panel:G,poll:lt,row:C,run:K,scoped:xt,segment:Ut,select:de,stack:Y,t:u,toast:F,toggle:_e,withBridgeToken:lr,withBrowse:Fn}=it.services;function ke(e,t={}){return t.signal?.aborted?Promise.resolve(!1):new Promise(r=>{let a=!1,i=d=>{a||(a=!0,r(d))},n=c("button","",t.cancelLabel||u("cancel"));n.type="button",n.dataset.confirmCancel="true";let p=c("button",t.danger?"danger":"primary",t.confirmLabel||u("confirm"));p.type="button",p.dataset.confirmOk="true";let s=c("p","confirm-modal-msg",e),l=c("div","row confirm-modal-actions",n,p),o=st(t.title||"confirm",s,l);o.classList.add("confirm-modal"),o.dataset.confirmModal="true";let m=()=>{i(!1),o.open&&o.close()};t.signal?.addEventListener("abort",m,{once:!0}),n.onclick=()=>{i(!1),o.close()},p.onclick=()=>{i(!0),o.close()},o.addEventListener("cancel",()=>i(!1),{once:!0}),o.addEventListener("close",()=>{t.signal?.removeEventListener("abort",m),i(!1)},{once:!0}),(t.danger?n:p).focus()})}var dr=`/* Workbench & Tool Views (loaded lazily with tools.js) */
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
`;var cr=`editRegion|在此建造|Build here|在此建造|ここで建築|여기서 건축|Строить здесь|Construir aquí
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
partialPush|文件已保存，热推失败 · {error}|File saved, hot-push failed · {error}|文件已保存，熱推失败 · {error}`;var pr={nova:{name:"NovaSector",repo:"https://github.com/NovaSector/NovaSector.git"},splurt:{name:"tgstation",repo:"https://github.com/tgstation/tgstation.git"},custom:{name:"",repo:""}};var Wt=["dmrun.json","config/config.txt","config/game_options.txt","config/admins.txt","config/motd.txt"];var ur=`brand|DMRun Studio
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
externalGitHint|外部托管实例：拉取更新后将直接原地同步并触发实时热更新，不会等待回合结束或重启进程。|External systemd instance: pulls fast-forward in place and trigger live hot reload without waiting for round end or restarting.|外部託管實例：拉取更新後將直接原地同步並觸發即時熱更新，不會等待回合結束或重啟進程。|||Внешний сервер под systemd: обновления подтягиваются fast-forward на месте и сразу применяются горячей перезагрузкой, без ожидания конца раунда и перезапуска.`;var mr=["zh-Hans","zh-Hant","en","ja","ko","ru","es"];var je=Object.fromEntries(mr.map(e=>[e,Object.create(null)]));je.zh=je["zh-Hans"];function un(e){for(let t of e.split(`
`)){if(!t)continue;let[r,a,i,n,...p]=t.split("|");je.zh[r]=a,je.en[r]=i||a,je["zh-Hant"][r]=n||a,mr.slice(3).forEach((s,l)=>je[s][r]=p[l]||je.en[r])}}un(ur);var mn="zh-Hans";function Ge(e,t={}){return(je[mn][e]??je.en[e]??e).replace(/\{(\w+)\}/g,(r,a)=>String(t[a]??r))}var Ce=new Map,fr="icons/objects/maintenance_drone.dmi",hr="greyscale/configs/maintenance_drone.json",fn="_maps/station/orbital.dmm";function Dt(e,t=1,r=1){return{name:e,dirs:t,frames:r,delays:Array(r).fill(2),rewind:!1,loop_count:0,movement:!1,hotspot:null,first_slot:0}}function Vt(e,t){let r=document.createElement("canvas");return r.width=e,r.height=t,r}function yr(e,t,r,a,i,n){let p=r+(i%3===1?1:0),s=(l,o,m,d,f)=>{e.fillStyle=f,e.fillRect(t+l,p+o,m,d)};s(6,9,20,14,"#192735"),s(4,12,24,8,n[0]),s(8,7,16,16,n[0]),s(7,10,18,8,n[1]),s(9,11,14,5,"#153144"),s(10+a%3,12,4,2,n[2]),s(19,12,2,2,n[2]),s(5,21,6,4,"#52657b"),s(21,21,6,4,"#52657b"),s(7,25,2,1+i%3,n[2]),s(23,25,2,1+i%3,n[2]),s(13,18,6,2,"#334155"),s(18,4,2,4,"#8795a4"),s(17,3,3,2,n[2])}function gr(e,t,r,a,i=!1){let n=Vt(t*a.dirs,r*a.frames),p=n.getContext("2d");if(i)for(let l=0;l<a.frames;l++)for(let o=0;o<a.dirs;o++)yr(p,o*t,l*r,o,l,["#c17825","#efd395","#5eead4"]);let s={path:e,width:t,height:r,cols:a.dirs,rows:a.frames,sheet_width:n.width,sheet_height:n.height,states:[a],png_base64:n.toDataURL().split(",")[1]};return Ce.set(e,s),s}function vr(e){return"data:image/png;base64,"+Ce.get(e).png_base64}var Pt=[["space","#131e30"],["hallway","#527385"],["engineering","#ce9340"],["medical","#66afa7"],["bridge","#7589ab"]],Ze=64,Fe=40;function wr(e,t,r){return e<4||e>60||t<5||t>35?0:t>=18&&t<=21||e>=30&&e<=33?1:t<8||t>32||e%14<2?0:2+(Math.floor(e/14)+Math.floor(t/20)+r)%3}function br(e,t,r){let a=wr(e,t,r),i=[{path:"/area/"+Pt[a][0],kind:"area",vars:[]},{path:a?"/turf/open/floor/plating":"/turf/open/space",kind:"turf",vars:[]}];return a&&e%7===0&&t%5===0&&i.push({path:"/obj/machinery/light",kind:"obj",vars:[{key:"dir",value:"2"}]}),a&&e%19===0&&t%11===0&&i.push({path:"/mob/living/silicon/robot",kind:"mob",vars:[]}),{x:e,y:t,z:r,key:"a"+a,prefabs:i}}function _r(e,t,r){!Ce.size&&e.startsWith("dmi/")&&gr(fr,32,32,Dt("hover",4,4),!0);let a=String(t.path??r.path??""),i=Number(t.z??1),n=String(t.q??"").toLowerCase(),p=s=>s.filter(l=>l.toLowerCase().includes(n)).map(l=>({path:l,name:l.split("/").pop(),size:Ce.get(l)?.png_base64.length??2048}));switch(e){case"dmi/tree":return{files:p([...Ce.keys()]),total:Ce.size};case"dmi/meta":return structuredClone(Ce.get(a));case"dmi/create":if(Ce.has(a))throw Error(Ge("duplicate"));return gr(a,Number(r.width),Number(r.height),Dt(String(r.initial_state),Number(r.dirs),Number(r.frames)));case"dmi/save":{let s=Ce.get(a),l=structuredClone(r.states),o=l.reduce((g,v)=>g+v.frames*v.dirs,0),m=atob(String(r.png_base64).slice(0,32)),d=g=>[0,1,2,3].reduce((v,x)=>v*256+m.charCodeAt(g+x),0),f=d(16),h=d(20);return Ce.set(a,{...s,states:l,cols:f/s.width,rows:h/s.height,sheet_width:f,sheet_height:h,png_base64:String(r.png_base64)}),{path:a,state_count:l.length,slots:o}}case"gags/list":return{configs:p([hr]),total:1};case"gags/config":return{path:hr,name:"maintenance_drone",states:["hover","alert"],color_slots:3,color_ids:[1,2,3],inferred_icon_path:fr,raw_config:{}};case"gags/render":{let s=Vt(32,32),l=r.colors;return yr(s.getContext("2d"),0,0,Number(r.dir),r.icon_state==="alert"?1:0,l),{width:32,height:32,png_base64:s.toDataURL().split(",")[1],layers:l.map((o,m)=>({layer_type:"icon_state",icon_state:["body","shell","visor"][m],applied_color:o,blend_mode:"multiply",found:!0}))}}case"dmm/list":return{files:p([fn]),total:1};case"dmm/summary":{let s=Vt(Ze,Fe),l=s.getContext("2d"),o=Pt.map(()=>0),m=0,d=0;for(let f=1;f<=Fe;f++)for(let h=1;h<=Ze;h++){let g=wr(h,f,i);o[g]++,l.fillStyle=Pt[g][1],l.fillRect(h-1,Fe-f,1,1),g&&h%7===0&&f%5===0&&m++,g&&h%19===0&&f%11===0&&d++}return{width:Ze,height:Fe,z_levels:[1,2],z_level:i,areas:Ze*Fe,unique_areas:5,total_keys:5,turfs:Ze*Fe,objs:m,mobs:d,minimap_width:Ze,minimap_height:Fe,scale:1,minimap_png_base64:s.toDataURL().split(",")[1],legend:Pt.map(([f,h],g)=>({id:f,label:"/area/"+f,color:h,count:o[g]}))}}case"dmm/tile":return br(Number(t.x),Number(t.y),i);case"dmm/search":{let s=[];for(let l of[1,2])for(let o=1;o<=Fe;o++)for(let m=1;m<=Ze;m++){let d=br(m,o,l);for(let f of d.prefabs)f.path.includes(n)&&s.push({x:m,y:o,z:l,path:f.path,kind:f.kind,key:d.key})}return{matches:s.slice(0,200),total_matches:s.length,truncated:s.length>200}}default:throw Error(Ge("missing"))}}function Cr(e,t){return{id:e,name:t,repo_url:pr.nova.repo,branch:"master",dme_path:"tgstation.dme",worktree_dir:null,auto_pull_interval_mins:15,auto_deploy_mode:"round_end",webhook_secret:"preview-hook-"+e,http_port:8390,bind_addr:"127.0.0.1",byond_native_port:8392,byond_topic_port:8392,lenient:!0,fast_init:!0,no_cache:!1,hot_reload:!0,hot_reload_watch:!0,defines:["CBT"],auth_mode:"legacy",server_name:t,server_desc:"",server_region:"APAC",server_tags:["SS13"],public_url:"",hub_url:"",hub_public_key:"",admin_token:"",auto_start:!0,auto_restart:!0,extra_args:[],extra_env:{},build_command:[],test_merges:[],resolved_worktree_dir:"worktrees/"+e,webhook_path:"/api/v1/instances/"+e+"/webhook",runtime:{state:"stopped",git_commit:"8b27a4f",previous_commit:"a65d7bc",git_dirty:!1,pending_deploy:!1,crash_count:0}}}var xe=Cr("nova-sector","NovaSector");xe.runtime.state="running";xe.runtime.started_at_ms=Date.now()-724e4;xe.runtime.last_pull_at_ms=Date.now()-26e4;xe.runtime.deployment={phase:"active",last_success_ms:xe.runtime.started_at_ms,active_sha256:"abc4a1bdef",previous_sha256:"9c616ff240",rollback_count:0};xe.test_merges.push({pr_number:516,title:"Engineering shuttle lighting",enabled:!0,commit_sha:"2dc8a91",last_status:"merged",last_message:"Fast-forward"});var dt=[xe],ct=new Map,$t=new Set,St={round_id:"42",map_name:"MetaStation",duration_ms:382e4,size_bytes:34078720,markers_count:3,kind:"visual",status:"final",path:"data/replays/42.dmrec"},Rr={kind:"visual",status:"partial",round_id:"43",map_name:"Delta",size_bytes:131072,path:"data/replays/.pending/43.dmrec.partial"},Gt={...Rr,status:"recovered",path:"data/replays/.recovered/43.recovered.dmrec",name:"43.recovered.dmrec",duration_ms:25e3},Et=!1,kr=new Map([[xe.id,[{id:"1",captured_unix_ms:Date.now()-45e3,tick:139800,spike_ms:99,budget_ms:50,trigger_reason:"lag_spike",client_count:26}]]]),Ft=1;function hn(e){let t=Math.floor((Date.now()-(e.runtime.started_at_ms??Date.now()))/1e3),r=e.runtime.state==="running";e.runtime.telemetry={raw_status:{next_round_standby:$t.has(e.id)},online:r,ready:r,phase:r?"playing":"offline",players:r?26+Math.round(3*Math.sin(t/33)):0,tick:r?t*20:0,tick_lag_ms:r?+(12.5+2*Math.sin(t/8)).toFixed(2):0,uptime_secs:r?t:0,boot:1,world_name:e.name,sampled_at_ms:Date.now(),save_warnings:0,runtime_errors:0,round:r?{first_view_ms:870,fast_init:{ticks:42,overruns:1,max_ms:56,input_wait_ms:0},first:{ticks:1200,overruns:6,max_ms:62,input_wait_ms:26},second:{ticks:1200,overruns:0,max_ms:20,input_wait_ms:7},steady:{ticks:122500,overruns:0,max_ms:13.4,input_wait_ms:6.5}}:void 0}}var xr=new Map,gn=[`{
  "defines": ["CBT"],
  "hot_reload": true
}
`,`SERVERNAME NovaSector
ALLOW_WEBCLIENT
`,`VOTE_DELAY 60
`,`preview_admin = Host
`,`Welcome aboard NovaSector.
`];function bn(e,t){return t?Object.entries(JSON.parse(e)).map(([r,a],i)=>({line:i+1,key:r,value:typeof a=="string"?a:JSON.stringify(a),kind:typeof a,comment:""})):e.trimEnd().split(`
`).map((r,a)=>{let[i,...n]=r.split(/\s+/);return{line:a+1,key:i,value:n.join(" "),kind:i?i.startsWith("#")?"comment":"string":"blank",comment:r.slice(1)}})}var Sr={enabled:!0,watch:!0,watch_client:!0,interval_ms:500,configured_interval_ms:500,watched_files:148,rsc_rev:12,skin_rev:3,client_rev:7,reload_count:6,failed_reload_count:0,last_reload_ms:18,last_changed_files:["code/modules/shuttle/engine.dm"],recompiled_procs:["/obj/machinery/shuttle/engine/process"],total_procs_reloaded:14,total_assets_reloaded:3,errors:[]},pt=new Map,yn={ticks:{count:120,mean_ms:12.8},phases_ms:{vm:71,gc:8,view:16,input:4,hot_reload:1},top_procs:[{name:"/datum/controller/master/Loop",calls:120,self_ms:520,total_ms:780,share_pct:54},{name:"/datum/controller/subsystem/atmos/fire",calls:60,self_ms:310,total_ms:385,share_pct:32}],top_natives:[{name:"view",calls:2160,total_ms:48,share_pct:62},{name:"get_dist",calls:5490,total_ms:16,share_pct:21}]},Tr=(e,{method:t="GET",query:r={},body:a={}})=>{let i=a;if(e.startsWith("atelier/"))return _r(e.slice(8),r,i);if(e==="instances"){if(t==="POST"){let o=Object.assign(Cr("preview-"+ ++Ft,String(i.name)),i);return dt.push(o),o}return dt.forEach(hn),structuredClone(dt)}if(e.startsWith("dev/")){if(e==="dev/replays")return[St,Et?Gt:Rr,{kind:"deterministic",status:"final",path:"audit.dmreplay",size_bytes:2048}];if(e==="dev/replays/verify")return{passed:!0,elapsed_ms:47,exit_code:0,stderr:"[demo] 40 checkpoints"};let o=String(r.instance??i.instance_id??xe.id);pt.has(o)||pt.set(o,{hot:structuredClone(Sr),active:!1});let m=pt.get(o);if(e.endsWith("toolchain"))return Object.fromEntries(["dmrun-lsp","dmrun-dap","dmrun-pack","./dm"].map(d=>[d,{available:!0}]));if(e.endsWith("hot-reload"))return t==="POST"&&(m.hot.reload_count++,m.hot.total_procs_reloaded++,m.hot.rsc_rev++),m.hot;if(e.endsWith("/start")&&(m.active=!0),e.endsWith("/stop")&&(m.active=!1),r.format==="chrome")return{traceEvents:[{ph:"X",name:"world.tick",pid:1,tid:1,ts:0,dur:12800}]};if(e.includes("/profile/"))return{...yn,active:m.active}}let[,n,...p]=e.split("/"),s=p.join("/"),l=dt.find(o=>o.id===decodeURIComponent(n));if(!l)throw Error(Ge("missing"));if(p[0]==="incidents"){let o=kr.get(n)??[];if(!p[1])return o.slice();if(p[1]==="capture"&&t==="POST")return o.unshift({id:String(++Ft),captured_unix_ms:Date.now(),tick:l.runtime.telemetry?.tick??0,spike_ms:99,budget_ms:50,trigger_reason:"manual",client_count:26}),kr.set(n,o),{ok:!0};let m=o.find(d=>d.id===p[1]);if(!m)throw Error(Ge("missing"));return{manifest:m,ticks:[{tick:m.tick-1,vm_ms:22,gc_ms:1,view_ms:9,input_ms:0},{tick:m.tick,vm_ms:71,gc_ms:8,view_ms:16,input_ms:4}],heap_summary:{total_objs:24910,live_lists:1506,gc_pending:47,gc_collecting:9,top_types:[["/turf/open/floor",10481],["/obj/item",3245]]},stacks_folded:`tick;vm;/mob/Life 52000
tick;vm;/datum/controller/subsystem/atmos/fire 19000`}}if(s==="replay/recover"&&t==="POST"){let o=!Et&&l===xe;return o&&(Et=!0),{recovered:o?[{name:Gt.name,incomplete:!0,discarded_tail_bytes:38}]:[],skipped:0,errors:[]}}if(s==="replays")return[St];if(/^replay\/(archives|config|delete)$/.test(s)){let o=l._rc??={enabled:!0,record_hz:5,keyframe_secs:15,max_disk_mib:4096,max_rounds:50,publish_after_round_end:!0,include_chat:!0,include_statpanel:!0};s==="replay/config"&&t==="POST"&&Object.assign(o,i);let m={archive_count:1,archive_bytes:St.size_bytes,pending_count:0,pending_bytes:0,total_bytes:St.size_bytes,max_disk_mib:o.max_disk_mib,max_rounds:o.max_rounds,disk_available_bytes:336e9};return s==="replay/archives"?{items:[{...St,published:o.publish_after_round_end}],storage:m,config:o}:s==="replay/delete"?{deleted:!0,id:i.id,storage:m}:{recording:ct.has(n),ticks:0,bytes:0,config:o,storage:m}}if(s.startsWith("hot-reload/")){let o=pt.get(n)??(pt.set(n,{hot:structuredClone(Sr),active:!1}),pt.get(n));return s==="hot-reload/config"&&t==="POST"?Object.assign(o.hot,i):s==="hot-reload/trigger"?o.hot.reload_count++:s==="hot-reload/reload-client"&&o.hot.client_rev++,{...o.hot,enabled:l.hot_reload}}if(s==="prewarm-next-round"&&$t.add(n),s==="replay/start"&&ct.set(n,Date.now()),s==="replay/stop"&&ct.delete(n),s==="replay/status"){let o=Math.floor((Date.now()-(ct.get(n)??Date.now()))/50);return{recording:ct.has(n),ticks:o,bytes:o*128,recovered:Et&&l===xe?[Gt]:[]}}if(!s)return t==="DELETE"?dt.splice(dt.indexOf(l),1):t==="PUT"&&Object.assign(l,i),l;if(["start","restart","stop"].includes(s)){$t.delete(n),ct.delete(n);let o=l.runtime.deployment;s==="start"&&o?.phase==="prepared_offline"&&(l.runtime.previous_commit=l.runtime.git_commit,l.runtime.git_commit=o.candidate_commit,l.runtime.deployment={...o,phase:"active",candidate_commit:void 0,last_success_ms:Date.now()}),l.runtime.state=s==="stop"?"stopped":"running",l.runtime.started_at_ms=Date.now(),l.runtime.pending_deploy=!1}else if(s==="deploy"&&l.runtime.state==="stopped"&&i.mode==="manual")l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:"prepared_offline",blocked:void 0,candidate_commit:"f41d313"};else if(s==="deploy-round-end"||s==="cancel-deploy"){let o=s==="deploy-round-end";l.runtime.pending_deploy=o,l.runtime.deployment={rollback_count:0,...l.runtime.deployment,phase:o?"waiting":"cancelled",blocked:o?"players":void 0,candidate_commit:o?"f41d313":void 0}}else if(s==="git/sync"||s==="git/rollback"){let o=l.runtime,m=o.git_commit;return o.git_commit=s.endsWith("sync")?(++Ft*745693).toString(16).padStart(7,"0"):o.previous_commit,o.previous_commit=m,o.last_pull_at_ms=Date.now(),l.test_merges.filter(d=>d.enabled).forEach(d=>{d.last_status="merged",d.commit_sha=o.git_commit}),{commit:o.git_commit,previous_commit:m,branch:l.branch,changed_files:["code/world.dm"],message:Ge("done"),has_conflicts:!1}}else if(s.startsWith("test-merges")){let o=Number(p[1]??i.pr_number),m=l.test_merges.find(d=>d.pr_number===o);if(t==="DELETE"&&m)l.test_merges.splice(l.test_merges.indexOf(m),1);else if(t==="PATCH"&&m)Object.assign(m,i);else{if(m)throw Error(Ge("duplicate"));l.test_merges.push({pr_number:o,title:String(i.title??""),enabled:!0,last_status:"pending",last_message:""})}}else{if(s==="configs")return Wt.map(o=>({path:o,exists:!0}));if(s==="configs/file"){let o=String(r.path??i.path),m=n+"/"+o,d=o.endsWith(".json"),f=String(i.raw??xr.get(m)??gn[Wt.indexOf(o)]??""),h={path:o,raw:f,entries:bn(f,d),format:d?"json":"ss13_txt",size_bytes:new TextEncoder().encode(f).length,modified_ms:Date.now()};return t==="PUT"?(xr.set(m,f),{...h,backup_path:"backups/"+m+".bak"}):h}else if(s==="logs")return[{ts:Date.now(),stream:"stdout",line:"[world] NovaSector station initialized"},{ts:Date.now(),stream:"runtime.log",line:"[INFO] Round controller ready"}]}return l};var vn={title:["权限、多令牌与审计日志","Access Tokens & Audit Log"],identity:["当前登录身份","Current Session Identity"],roleOwner:["服主 (Owner)","Owner"],roleOperator:["运维 / 副服主 (Operator)","Operator"],roleModerator:["管理 / 巡查 (Moderator)","Moderator"],roleDeveloper:["开发 / 美工 (Developer)","Developer"],roleViewer:["只读观察 (Viewer)","Viewer"],descOwner:["全部权限：管理令牌与成员权限、增删实例、修改密钥与全套运维工具。","Full control: issue/revoke tokens, create/delete instances, edit secrets & all tools."],descOperator:["服务器运维：启停重启、Git/PR 部署、配置修改与备份回滚、回放管理、热更新、VV、审计查看。","Server ops: lifecycle, Git/PR deploy, configs & backups, replays, hot-reload, VV, audit view."],descModerator:["管理与巡查：查看状态与日志、在线玩家、只读 VV、回放查看/播放/书签/启停录制、事故抓包。","Moderation: status, logs, live players, read-only VV, replays (no delete), incident capture."],descDeveloper:["开发与资产：Atelier 工坊、开发者工具、热更新、性能分析、只读 VV 与回放查看。","Dev & assets: Atelier, Developer tools, hot-reload, profiler, read-only VV & replay viewing."],descViewer:["只读观察：查看授权实例状态、遥测、日志、在线玩家、事故与回放播放。","Read-only: view allowed instances, telemetry, logs, online players, incidents & replays."],issueTitle:["签发新访问令牌","Issue New Access Token"],label:["令牌名称 / 成员备注","Token label / member"],labelPh:["例如：副服主-小明 / 巡查组-回放","e.g. Co-Host Alice / Mod Team"],role:["角色权限","Role"],expiry:["有效期（小时，0 = 永不过期）","Expiration (hours, 0 = never)"],expNever:["永不过期","Never expires"],exp24h:["24 小时","24 hours"],exp7d:["7 天","7 days"],exp30d:["30 天","30 days"],exp90d:["90 天","90 days"],scope:["实例访问范围（不勾选 = 全部实例）","Instance scope (unchecked = all instances)"],allInstances:["全部实例","All instances"],issueBtn:["生成令牌","Generate Token"],secretTitle:["新令牌已生成（仅展示这一次，请立即复制保存）","Token Created (Shown Once — Copy Now)"],tokenSecret:["访问令牌 (Token)","Access Token"],directLogin:["网页一键直登链接","One-Click Web Login URL"],clientHint:["客户端连接方式：客户端 → 服主台 → 连接远程 VPS 服主台 → 填入当前站点地址与上方令牌。","Client setup: Launcher → Operator → Remote VPS Studio → enter this Studio URL + token above."],dismiss:["我已保存","Done"],tokensTitle:["已签发令牌列表","Issued Access Tokens"],emptyTokens:["尚未签发子令牌。当前仅使用主服主令牌（root）。","No scoped tokens issued yet. Only the master root token is active."],statusActive:["有效","Active"],statusRevoked:["已吊销","Revoked"],statusExpired:["已过期","Expired"],rotate:["轮换密钥","Rotate"],revoke:["吊销","Revoke"],restore:["恢复启用","Re-enable"],remove:["删除","Delete"],confirmRevoke:["确定立即吊销令牌「{label}」吗？原持有人将立刻失去访问权限。","Revoke token '{label}' immediately? Existing sessions using it will be blocked."],confirmRotate:["确定轮换令牌「{label}」的密钥吗？旧令牌会立刻失效。","Rotate secret for '{label}'? The previous token will stop working immediately."],confirmDelete:["确定永久删除令牌记录「{label}」吗？","Permanently delete token record '{label}'?"],usageInfo:["使用 {n} 次 · 最近 IP: {ip} · 最近使用: {at}","{n} uses · last IP: {ip} · last used: {at}"],neverUsed:["尚未使用","Never used"],expiresAt:["到期: {at}","Expires: {at}"],auditTitle:["操作审计日志","Audit Log"],auditEmpty:["暂无符合条件的审计记录。","No matching audit entries."],filterRole:["按角色筛选","Role"],filterInst:["按实例筛选","Instance"],filterQuery:["搜索操作 / 人员 / 路径","Search action / actor / path"],allRoles:["全部角色","All roles"],noAccess:["当前角色无权查看令牌或审计日志。","Your role does not have access to tokens or audit logs."],demoNote:["演示模式下权限管理为本地模拟预览。","Access control is read-only in demo mode."],copied:["已复制到剪贴板","Copied to clipboard"]};function I(e,t){let r=vn[e];if(!r)return u(e,t);let i=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?r[0]:r[1];return t?i.replace(/\{(\w+)\}/g,(n,p)=>String(t[p]??n)):i}var Mr=["owner","operator","moderator","developer","viewer"];function ut(e){switch(e){case"owner":return I("roleOwner");case"operator":return I("roleOperator");case"moderator":return I("roleModerator");case"developer":return I("roleDeveloper");case"viewer":return I("roleViewer");default:return e||"—"}}function Kt(e){let t="desc"+e.slice(0,1).toUpperCase()+e.slice(1);return I(t)}function Lt(e){return e==="owner"||e==="operator"?"ok":e==="moderator"||e==="developer"?"amber":""}function Jt(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function Ar(e){let t=e.can("manage_access"),r=e.can("view_audit"),a=Y();e.root.append(a);let i=e.info.principal;if(i){let f=i.allowed_instances?.length?i.allowed_instances.join(", "):I("allInstances");a.append(G("",C(c("h2","",I("identity")),U(ut(i.role),Lt(i.role)),D(i.label+" ("+i.token_id+")")),k(Kt(i.role)),C(k(I("scope").split("（")[0]+":"),D(f))))}if(!t&&!r){a.append(G("",k(I("noAccess"))));return}if(_.demo){a.append(G("",k(I("demoNote"))));return}let n=c("div","access-reveal-wrap");n.hidden=!0,a.append(n);function p(f,h){let v=`${location.origin+location.pathname}?token=${encodeURIComponent(f)}`,x=re(f);x.readOnly=!0;let M=re(v);M.readOnly=!0,n.hidden=!1,n.replaceChildren(c("section","panel access-secret-card",C(c("strong","",I("secretTitle")),U(ut(h.role),Lt(h.role)),D(h.label)),$(I("tokenSecret"),C(x,V(u("copy"),()=>{Qe(f),F(I("copied"))},"primary"))),$(I("directLogin"),C(M,V(u("copy"),()=>{Qe(v),F(I("copied"))}))),k(I("clientHint")),C(V(I("dismiss"),()=>{n.hidden=!0,n.replaceChildren()})))),n.scrollIntoView({behavior:"smooth",block:"nearest"})}if(t){let f=re();f.placeholder=I("labelPh"),f.maxLength=80;let h=de(Mr.map(P=>[P,ut(P)]),"operator"),g=k(Kt(h.value));h.onchange=()=>{g.textContent=Kt(h.value)};let v=ie(720,0);v.step="1";let x=new Set,M=C();for(let P of e.instances){let S=re("","checkbox");S.onchange=()=>{S.checked?x.add(P.id):x.delete(P.id)},M.append(c("label","check",S,`${P.name} (${P.id})`))}e.instances.length||M.append(k(I("allInstances")));let O=Y(),T=V(I("issueBtn"),async()=>{let P=f.value.trim();if(!P){f.focus();return}let S=Math.max(0,Math.round(Number(v.value)||0)),R=await _.request("access/tokens",{method:"POST",body:{label:P,role:h.value,allowed_instances:[...x],expires_in_hours:S>0?S:null},signal:e.signal});f.value="",p(R.token,R.record),F(u("done")),await A(),r&&await d()},"primary");a.append(c("div","access-grid",G("",c("h3","",I("issueTitle")),ve(c("label","field",c("span","",I("label")),f),c("label","field",c("span","",I("role")),h),c("label","field",c("span","",I("expiry")),v)),g,c("div","field",c("span","",I("scope")),M),C(T)),G("",c("div","row panel-head",c("h3","",I("tokensTitle")),j("refresh",A,"text-btn")),O)));async function A(){let P=await _.request("access/tokens",{signal:e.signal});if(e.signal.aborted)return;let S=P.tokens??[];if(!S.length){O.replaceChildren(k(I("emptyTokens")));return}O.replaceChildren(...S.map(R=>{let ae=R.status==="active"?"statusActive":R.status==="revoked"?"statusRevoked":"statusExpired",Q=R.status==="active"?"ok":R.status==="revoked"?"bad":"amber",ge=R.allowed_instances.length?R.allowed_instances.join(", "):I("allInstances"),fe=R.use_count>0?I("usageInfo",{n:R.use_count,ip:R.last_used_ip||"—",at:Jt(R.last_used_at_ms)}):I("neverUsed"),L=R.expires_at_ms?I("expiresAt",{at:Jt(R.expires_at_ms)}):I("expNever"),z=V(I("rotate"),async()=>{if(!await ke(I("confirmRotate",{label:R.label}),{signal:e.signal}))return;let se=await _.request("access/tokens/"+encodeURIComponent(R.id)+"/rotate",{method:"POST",signal:e.signal});p(se.token,se.record),F(u("done")),await A(),r&&await d()}),B=R.revoked?V(I("restore"),async()=>{await _.request("access/tokens/"+encodeURIComponent(R.id),{method:"PATCH",body:{revoked:!1},signal:e.signal}),F(u("done")),await A(),r&&await d()}):V(I("revoke"),async()=>{await ke(I("confirmRevoke",{label:R.label}),{danger:!0,signal:e.signal})&&(await _.request("access/tokens/"+encodeURIComponent(R.id)+"/revoke",{method:"POST",signal:e.signal}),F(u("done")),await A(),r&&await d())},"danger"),te=V(I("remove"),async()=>{await ke(I("confirmDelete",{label:R.label}),{danger:!0,signal:e.signal})&&(await _.request("access/tokens/"+encodeURIComponent(R.id),{method:"DELETE",signal:e.signal}),F(u("done")),await A(),r&&await d())},"text-btn");return c("div","record access-token-row",C(c("strong","",R.label),U(ut(R.role),Lt(R.role)),U(I(ae),Q),D(R.token_prefix),D(ge)),k(`${fe} · ${L}`),C(z,B,te))}))}K(A)}let s=c("div","stack audit-scroll"),l=de([["",I("allRoles")],...Mr.map(f=>[f,ut(f)])],""),o=de([["",I("allInstances")],...e.instances.map(f=>[f.id,f.name])],""),m=re("","search");m.placeholder=I("filterQuery");async function d(){if(!r)return;let f=await _.request("access/audit",{query:{limit:150,role:l.value||void 0,instance:o.value||void 0,action:m.value.trim()||void 0},signal:e.signal});if(e.signal.aborted)return;let h=f.entries??[];if(!h.length){s.replaceChildren(k(I("auditEmpty")));return}s.replaceChildren(...h.map(g=>{let v=g.status>=500?"bad":g.status===403?"amber":g.status>=400?"bad":"ok";return c("div","audit-row",C(D(Jt(g.ts_ms)),U(String(g.status),v),U(ut(g.role),Lt(g.role)),c("strong","",g.actor_label),D(g.ip),D(`${g.method} ${g.action}`),g.instance_id&&U(g.instance_id)),k(g.path+(g.detail?` — ${g.detail}`:"")))}))}r&&(l.onchange=()=>K(d),o.onchange=()=>K(d),m.onkeydown=f=>{f.key==="Enter"&&K(d)},a.append(G("",c("div","row panel-head",c("h3","",I("auditTitle")),j("refresh",d,"text-btn")),c("div","form-grid-3",c("label","field",c("span","",I("filterRole")),l),c("label","field",c("span","",I("filterInst")),o),c("label","field",c("span","",I("filterQuery")),m)),s)),K(d))}function mt(e){let t=e.trim();if(/^[a-z][a-z0-9+.-]+:\/\//i.test(t)&&!/^[a-z]:/i.test(t))return t;let r=t.replaceAll("\\","/").replace(/^\/\/\?\/UNC\//i,"//").replace(/^\/\/\?\/(?=[a-z]:\/)/i,"");return(r.startsWith("//")?"/":"")+r.replace(/\/{2,}/g,"/")}var wn=[2],_n=[2,1,4,8],kn=[2,1,4,8,6,10,5,9];function Ot(e){return e===8?kn:e===4?_n:wn}function Pr(e,t,r,a){return e+a*t+r}function Yt(e,t,r,a){return{x:e%t*r,y:Math.floor(e/t)*a,width:r,height:a}}function Dr(e,t,r){let a=Array.from({length:e},(i,n)=>n);return r&&a.push(...a.slice(1,-1).reverse()),a.map(i=>({frame:i,ms:(t[i]>0?t[i]:1)*100}))}function Qt(e,t,r,a,i,n){if(a<0||a>=t||i<0||i>=r)return 0;let p=i*t+a,s=e.slice(p*4,p*4+4);if(s.every((d,f)=>d===n[f]))return 0;let l=[p];e.set(n,p*4);let o=0;function m(d){s.every((f,h)=>f===e[d*4+h])&&(e.set(n,d*4),l.push(d))}for(;l.length;){let d=l.pop();o++,d%t&&m(d-1),d%t<t-1&&m(d+1),d>=t&&m(d-t),d<t*(r-1)&&m(d+t)}return o}function Er(e,t,r,a){let i=[],n=Math.abs(r-e),p=-Math.abs(a-t),s=Math.sign(r-e),l=Math.sign(a-t),o=n+p;for(;;){if(i.push([e,t]),e===r&&t===a)return i;let m=o*2;m>=p&&(o+=p,e+=s),m<=n&&(o+=n,t+=l)}}var It=class{past=[];future=[];get undoTarget(){return this.past.at(-1)}get redoTarget(){return this.future.at(-1)}push(t){this.past.push(t),this.past.length>30&&this.past.shift(),this.future=[]}undo(t){if(this.past.length)return this.future.push(t),this.past.pop()}redo(t){if(this.future.length)return this.past.push(t),this.future.pop()}};function Lr(e,t,r,a){let i=(n,p)=>Math.max(0,Math.min(p-1,Math.floor(n*p)));return{x:1+i(e,r),y:a-i(t,a)}}function Ir(e,t,r,a){return{left:100*(e-.5)/r,top:100*(a-t+.5)/a}}function Zt(e,t,r){let{x:a,y:i,width:n,height:p}=Yt(r,e.cols,e.width,e.height),s=new Uint8ClampedArray(n*p*4);for(let l=0;l<p;l++){let o=((i+l)*t.width+a)*4;s.set(t.data.subarray(o,o+n*4),l*n*4)}return{data:s,width:n,height:p}}function Nt(e,t,r,a){let{x:i,y:n,width:p,height:s}=Yt(r,e.cols,e.width,e.height);for(let l=0;l<s;l++)t.data.set(a.data.subarray(l*p*4,(l+1)*p*4),((n+l)*t.width+i)*4)}function Or(e,t,r,a){let i=0,n=r.map(m=>{let d=i;return i+=m.dirs*m.frames,{...m,first_slot:d}}),p=Math.min(Math.max(1,e.cols),i),s=Math.ceil(i/p),l={...e,states:n,cols:p,rows:s,sheet_width:p*e.width,sheet_height:s*e.height},o={width:l.sheet_width,height:l.sheet_height,data:new Uint8ClampedArray(l.sheet_width*l.sheet_height*4)};return l.states.forEach((m,d)=>{let f=e.states[d];if(f)for(let h=0;h<m.frames;h++)for(let g=0;g<Math.min(f.dirs,m.dirs);g++){let v=h+ +(a?.state===d&&h>=a.frame);v<f.frames&&Nt(l,o,m.first_slot+h*m.dirs+g,Zt(e,t,f.first_slot+v*f.dirs+g))}}),{sheet:l,pixels:o}}function ft(e,t){let r=c("canvas");return r.width=e,r.height=t,r.getContext("2d").imageSmoothingEnabled=!1,r}function $e(e,t){let r=e.getContext("2d"),a=r.createImageData(t.width,t.height);a.data.set(t.data),r.putImageData(a,0,0)}function xn(e){let t=r=>parseInt(e.slice(r,r+2),16);return[t(1),t(3),t(5),255]}function Nr(e,t,r=3){return"#"+Array.from(e.subarray(t,t+r),a=>a.toString(16).padStart(2,"0")).join("")}var jr=["#f59e0b","#fcd594","#e7ebef","#64748b","#243347","#0b1018","#14b8a6","#79e4cc","#4d91cb","#e45b73"],Xt=new Map;function zr(e,t){let r=re("icons/new.dmi"),a=re("idle"),i=ie(32,1,512),n=ie(32,1,512),p=de(["1","4","8"]),s=ie(1,1,128);r.required=i.required=n.required=s.required=!0,r.pattern=".+\\.[dD][mM][iI]";let l=st("newDmi",kt("create",[$("path",r),$("stateName",a),ve($("width",i),$("height",n),$("dirs",p),$("frames",s))],async()=>{if(i.valueAsNumber*n.valueAsNumber*Number(p.value)*s.valueAsNumber>16777216)throw Error(u("invalid"));let o=mt(r.value);if((await _.request("atelier/dmi/tree",{query:{q:o,limit:500},wrap:"files",signal:t})).some(d=>mt(d.path).toLowerCase()===o.toLowerCase()))throw Error(u("duplicate"));await _.request("atelier/dmi/create",{method:"POST",signal:t,body:{path:o,width:i.valueAsNumber,height:n.valueAsNumber,initial_state:a.value,dirs:Number(p.value),frames:s.valueAsNumber}}),l.close(),await e(o)}))}async function Sn(e,t){let r=await _.request("atelier/dmi/meta",{query:{path:e},signal:t,wrap:"meta"}),a=new Image;a.src=_.demo?vr(e):ir(e,_.token),await a.decode(),t.throwIfAborted();let i=ft(a.naturalWidth,a.naturalHeight),n=i.getContext("2d");return n.drawImage(a,0,0),{sheet:r,pixels:n.getImageData(0,0,i.width,i.height),history:new It,state:0,frame:0,dir:0,dirty:!1}}async function Br(e,t,r,a){let i=(_.demo?"demo:":"live:")+r,n=Xt.get(i)??await Sn(r,a);a.throwIfAborted();let{width:p,height:s}=n.sheet,l=()=>n.sheet.states[n.state],o=(b=n.frame)=>Pr(l().first_slot,l().dirs,n.dir,b),m=(b=n.frame)=>Zt(n.sheet,n.pixels,o(b)),d=()=>{n.dirty=!0,Xt.set(i,n),f.textContent=r+" *"},f=D(r),h=C(),g=C(),v=Y(),x=c("div","frames"),M=ft(p,s),O=c("div","pixel-layers"),T=c("div","pixel-board"),A=ft(p,s),P=ft(p,s),S=c("div","pixel-grid"),R=D("—"),ae=Y(),Q=Y(),ge=new Map,fe=re(jr[0],"color"),L=ie(8,1,24);L.type="range",L.setAttribute("aria-label",u("zoom"));let z=D("8×"),B=()=>l(),te="pencil",se=!1,ce=!1,Ke=!0,he=!0,Re=0,bt=0,tt=0,pe;M.tabIndex=0,M.setAttribute("aria-label",u("editor")),A.setAttribute("aria-label",u("animation"));function yt(b=!1){return{state:n.state,dir:n.dir,frame:n.frame,cell:b?{...n.pixels,width:n.pixels.width,height:n.pixels.height,data:n.pixels.data.slice()}:m(),sheet:b?structuredClone(n.sheet):void 0}}function ze(b=!1){n.history.push(yt(b)),d()}function rt(b){let w=b?n.history.redoTarget:n.history.undoTarget;if(!w)return;w.sheet||(n.state=w.state,n.frame=w.frame,n.dir=w.dir);let H=yt(!!w.sheet),ne=b?n.history.redo(H):n.history.undo(H);n.state=ne.state,n.frame=ne.frame,n.dir=ne.dir,ne.sheet?(n.sheet=ne.sheet,n.pixels=ne.cell):Nt(n.sheet,n.pixels,o(),ne.cell),d(),be()}function Te(b){te=b;for(let[w,H]of ge)H.classList.toggle("selected",w===te),H.setAttribute("aria-pressed",String(w===te))}for(let b of["pencil","eraser","fill","dropper"]){let w=j(b,()=>Te(b));g.append(w),ge.set(b,w)}let Me=_e("mirror",!1,b=>{se=b});Te(te),g.append(Me,j("undo",()=>rt(!1)),j("redo",()=>rt(!0)));function Be(){let b=Number(L.value);O.style.width=p*b+"px",O.style.height=s*b+"px",S.style.backgroundSize=b+"px "+b+"px",S.hidden=!Ke||b<3,z.textContent=b+"×"}L.oninput=Be;let Ae=255;fe.oninput=()=>{Ae=255},O.append(P,M,S),T.append(O);function Se(b=!1){if($e(M,m()),P.hidden=!ce||B().frames<2,P.hidden||$e(P,m((n.frame+B().frames-1)%B().frames)),b){let w=x.children[n.frame]?.querySelector("canvas");w&&$e(w,m())}else for(let[w,H]of Array.from(x.querySelectorAll("canvas")).entries())$e(H,m(w));he||$e(A,m())}function He(){if(clearTimeout(bt),a.aborted)return;if(!he){$e(A,m());return}let b=Dr(B().frames,B().delays,B().rewind),w=b[Re%b.length];$e(A,m(w.frame)),bt=window.setTimeout(()=>{if(Re=(Re+1)%b.length,!Re&&++tt>=B().loop_count&&B().loop_count>0){he=!1,Je.textContent=u("play");return}He()},w.ms)}let Je=j("stopPlay",()=>{he=!he,tt=0,Je.textContent=u(he?"stopPlay":"play"),He()});a.addEventListener("abort",()=>clearTimeout(bt),{once:!0});function qe(b,w){ze(!0),Object.assign(n,Or(n.sheet,n.pixels,b,w)),n.dir=Math.min(n.dir,B().dirs-1),n.frame=Math.min(n.frame,B().frames-1),be()}function Pe(){let b=re(),w=de(["1","4","8"]),H=st("newState",kt("add",[$("stateName",b),$("dirs",w)],()=>{if(n.sheet.states.some(ne=>ne.name===b.value))throw Error(u("duplicate"));qe([...n.sheet.states,Dt(b.value,Number(w.value))]),n.state=n.sheet.states.length-1,n.dir=n.frame=0,be(),H.close()}))}function be(){h.replaceChildren(...n.sheet.states.map((X,oe)=>{let le=(X.name||u("blankState"))+" · "+X.dirs+"×"+X.frames,ye=V(le,()=>{n.state=oe,n.frame=n.dir=0,be()},oe===n.state?"selected":"");return ye.title=le,ye}),j("newState",Pe));let b=de(["1","4","8"],String(B().dirs)),w=ie(B().delays[n.frame]??1,.01);w.step="any",b.onchange=()=>{let X=structuredClone(n.sheet.states);X[n.state].dirs=Number(b.value),qe(X)},w.onchange=()=>{!w.value||!w.reportValidity()||(ze(!0),B().delays[n.frame]=w.valueAsNumber,He())};let H={1:"↑",2:"↓",4:"→",8:"←",5:"↗",6:"↘",9:"↖",10:"↙"};v.replaceChildren($("dirs",b),C(...Ot(B().dirs).map((X,oe)=>V(H[X]+" "+X,()=>{n.dir=oe,be()},oe===n.dir?"selected":"")))),x.replaceChildren(...Array.from({length:B().frames},(X,oe)=>{let le=V("",()=>{n.frame=oe,be()},oe===n.frame?"selected":""),ye=ft(p,s);return le.title=u("frame",{n:oe+1}),le.setAttribute("aria-label",le.title),le.append(ye,D(oe+1)),le}));let ne=j("delFrame",()=>{let X=structuredClone(n.sheet.states),oe=X[n.state];oe.frames--,oe.delays.splice(n.frame,1),qe(X,{state:n.state,frame:n.frame})});ne.disabled=B().frames===1,Q.replaceChildren($("delay",w),_e("rewind",B().rewind,X=>{ze(!0),B().rewind=X,Re=0,He()}),C(j("addFrame",()=>{let X=structuredClone(n.sheet.states);X[n.state].frames++,X[n.state].delays.push(1),qe(X)}),ne)),Re=n.frame,tt=0,Se(),He(),Be()}function Tt(b){let w=M.getBoundingClientRect();return{x:Math.min(p-1,Math.max(0,Math.floor((b.clientX-w.left)*p/w.width))),y:Math.min(s-1,Math.max(0,Math.floor((b.clientY-w.top)*s/w.height)))}}function De(b,w,H){R.textContent="("+w+", "+H+")  "+Nr(b.data,(H*p+w)*4,4).toUpperCase()}function Ue(b,w){if(!pe)return;let{cell:H}=pe,[ne,X,oe]=xn(fe.value),le=te==="eraser"?[0,0,0,0]:[ne,X,oe,Ae];if(te==="fill")Qt(H.data,p,s,b,w,le),se&&Qt(H.data,p,s,p-1-b,w,le);else for(let[ye,Ee]of Er(pe.x,pe.y,b,w))H.data.set(le,(Ee*p+ye)*4),se&&H.data.set(le,(Ee*p+p-1-ye)*4);pe.x=b,pe.y=w,Nt(n.sheet,n.pixels,o(),H),Se(!0),De(H,b,w)}M.onpointerdown=b=>{if(b.button!==0||pe)return;let{x:w,y:H}=Tt(b),ne=m();if(M.focus(),De(ne,w,H),te==="dropper"){fe.value=Nr(ne.data,(H*p+w)*4),Ae=ne.data[(H*p+w)*4+3];return}ze(),M.setPointerCapture(b.pointerId),pe={id:b.pointerId,x:w,y:H,cell:ne},Ue(w,H)},M.onpointermove=b=>{let{x:w,y:H}=Tt(b);pe?.id===b.pointerId&&te!=="fill"?Ue(w,H):De(pe?.cell??m(),w,H)},M.onlostpointercapture=()=>{pe=void 0},M.onpointerup=b=>{M.hasPointerCapture(b.pointerId)&&M.releasePointerCapture(b.pointerId)},window.addEventListener("keydown",b=>{if(document.querySelector("dialog[open]")||b.target instanceof Element&&b.target.closest("input,textarea,select,[contenteditable]"))return;let w=b.key.toLowerCase();if(b.ctrlKey||b.metaKey){(w==="z"||w==="y")&&(b.preventDefault(),rt(w==="y"||b.shiftKey));return}let H={b:"pencil",e:"eraser",g:"fill",i:"dropper"};H[w]&&Te(H[w]),w==="m"&&Me.querySelector("input").click()},{signal:a}),ae.append(A,Je,x,Q);let vt=e.instances.filter(b=>b.runtime.state==="running"),We=de(vt.map(b=>[b.id,b.name]));async function Ve(b){let w=ft(n.pixels.width,n.pixels.height);$e(w,n.pixels);let H={path:r,width:p,height:s,states:n.sheet.states,png_base64:w.toDataURL("image/png").split(",")[1],...b&&{live_push_target:We.value}},ne=n.history.undoTarget,X=We.value,oe=We.selectedOptions[0]?.text,le=await _.request("atelier/dmi/save",{method:"POST",body:H,signal:a,wrap:"result"});if(n.history.undoTarget===ne&&(Xt.delete(i),n.dirty=!1,f.textContent=r),F(u("saved")+" · "+r),b)try{le.live_push||await _.request("dev/hot-reload",{method:"POST",body:{instance_id:X,paths:[r]},signal:a}),F(u("pushSent",{name:oe}))}catch(ye){throw Error(u("partialPush",{error:String(ye)}))}}let Ye=j("push",()=>Ve(!0));Ye.disabled=!vt.length;let nt=C(...jr.map(b=>{let w=V("",()=>{fe.value=b,Ae=255},"swatch");return w.style.backgroundColor=b,w.title=u("color")+" "+b,w.setAttribute("aria-label",w.title),w})),at=G("states",h);e.root.querySelector(".rail")?.append(at),a.addEventListener("abort",()=>at.remove(),{once:!0}),t.append(f,c("div","pixel-layout",G("editor",g,T,C($("zoom",L),z,_e("grid",!0,b=>{Ke=b,Be()}),_e("onion",!1,b=>{ce=b,Se()})),C($("color",fe),nt),R),G("animation",v,ae)),C(j("saveDmi",()=>Ve(!1),"primary"),$("selectInstance",We),Ye)),n.dirty&&(f.textContent+=" *"),be()}var Hr=(e,t)=>Math.max(1,Math.min(t,e));function qr(e,t,r,a,i,n){let p=Math.min(i,35),s=Math.min(n,23);return{path:e,z:a,width:p,height:s,x:Hr(t-Math.floor(p/2),i-p+1),y:Hr(r-Math.floor(s/2),n-s+1)}}async function Ur(e,t,r,a){let i=await _.request("atelier/gags/config",{query:{path:r},wrap:"config",signal:a}),n=de(i.states.map(T=>[T,T||u("blankState")])),p=de(Ot(8).map(T=>String(T))),s=de(["4","8","12"].map(T=>[T,T+"×"]),"8"),l=re(i.inferred_icon_path??""),o=ie(0),m=c("img","pixel-image"),d=Y(),f=k("");m.alt=u("preview");let h=c("div","gags-stage",m),g=32,v=0;function x(){m.style.width=g*Number(s.value)+"px"}let M=Array.from({length:i.color_slots},(T,A)=>re(["#d19345","#f5d6a0","#65e6d3","#7099ba"][A%4],"color"));async function O(){let T=++v,A=await _.request("atelier/gags/render",{method:"POST",signal:a,wrap:"result",body:{config_path:r,icon_state:n.value,dir:Number(p.value),frame:o.valueAsNumber||0,icon_path:l.value||void 0,colors:M.map(P=>P.value)}});T!==v||a.aborted||(g=A.width,m.src="data:image/png;base64,"+A.png_base64,x(),f.textContent=A.missing_icon??"",d.replaceChildren(...A.layers.map(P=>C(U(u(P.found?"detected":"missing"),P.found?"ok":"bad"),D(P.layer_type),D(P.icon_state),D(P.blend_mode),D(P.applied_color)))))}for(let T of[n,p,l,o,...M])T.onchange=()=>K(O);s.onchange=x,t.append(D(r),c("div","inspector-grid",G("palette",$("path",l),ve($("states",n),$("dirs",p),$("frames",o),$("zoom",s)),C(...M.map((T,A)=>$(u("color")+" "+(i.color_ids[A]??A+1),T))),j("random",async()=>{for(let T of M)T.value="#"+Math.floor(Math.random()*16777216).toString(16).padStart(6,"0");await O()})),G("preview",h,f)),G("layers",d)),await O()}async function Wr(e,t,r,a,i){let n=de(["1"]),p=de(["1","2","4","8"].map(L=>[L,L+"×"])),s=Y(),l=D(""),o=Y(k(u("tileHint"))),m=c("div","hit-list"),d=re("","search"),f=c("img","map-image"),h=c("div","map-pins"),g=c("div","map-sheet",f,h),v=c("div","map-viewport",g);f.draggable=!1,f.alt=u("dmm"),v.tabIndex=0;let x,M,O=[],T=0,A=0;function P(L,z,B,te){let se=Ir(L,z,x.width,x.height),ce=V("",()=>R(L,z),"pin"+(te?" focus":""));return ce.style.left=se.left+"%",ce.style.top=se.top+"%",ce.title=B,ce.setAttribute("aria-label",B),ce}function S(){if(!x)return;let L=Number(n.value);h.replaceChildren(...O.filter(z=>z.z===L).map(z=>P(z.x,z.y,z.path+" ("+[z.x,z.y,z.z].join(",")+")",!1))),M?.z===L&&h.append(P(M.x,M.y,u("tile")+" "+[M.x,M.y,L].join(","),!0))}async function R(L,z,B=Number(n.value)){let te=++A;if(B!==Number(n.value)&&(n.value=String(B),await ae(B)),te!==A||a.aborted)return;M={x:L,y:z,z:B},S();let se=await _.request("atelier/dmm/tile",{query:{path:r,x:L,y:z,z:B},signal:a,wrap:"tile"});te!==A||a.aborted||o.replaceChildren(D("("+[L,z,B].join(", ")+") · "+(se.key??"—")),...se.prefabs.map(ce=>c("div","record",C(U(u(ce.kind)),D(ce.path)),...(ce.vars??[]).map(Ke=>D(Ke.key+" = "+Ke.value)))))}async function ae(L){let z=++T,B=await _.request("atelier/dmm/summary",{query:{path:r,z:L},wrap:"summary",signal:a});z!==T||a.aborted||(x=B,n.replaceChildren(...x.z_levels.map(te=>new Option(String(te),String(te)))),n.value=String(x.z_level),f.src="data:image/png;base64,"+x.minimap_png_base64,l.textContent=x.width+" × "+x.height+" · Z "+x.z_level,s.replaceChildren(...x.legend.map(te=>{let se=c("i","legend-color");return se.style.backgroundColor=te.color,C(se,D(te.label),U(String(te.count)))})),S())}n.onchange=()=>{A++,M=void 0,o.replaceChildren(k(u("tileHint"))),K(()=>ae(Number(n.value)))},p.onchange=()=>{g.style.width=Number(p.value)*100+"%"};let Q;g.onpointerdown=L=>{L.button!==0||L.target.closest("button")||!x||(g.setPointerCapture(L.pointerId),Q={x:L.clientX,y:L.clientY,left:v.scrollLeft,top:v.scrollTop,moved:!1})},g.onpointermove=L=>{if(!Q)return;let z=L.clientX-Q.x,B=L.clientY-Q.y;Math.hypot(z,B)>4&&(Q.moved=!0),Q.moved&&(v.scrollLeft=Q.left-z,v.scrollTop=Q.top-B)},g.onpointerup=L=>{if(!Q)return;let z=Q.moved;if(Q=void 0,!z){let B=g.getBoundingClientRect(),te=Lr((L.clientX-B.left)/B.width,(L.clientY-B.top)/B.height,x.width,x.height);K(()=>R(te.x,te.y))}},g.onpointercancel=()=>{Q=void 0},v.onkeydown=L=>{if(!x||!["ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter"].includes(L.key))return;L.preventDefault();let z=(M?.x??1)+ +(L.key==="ArrowRight")-+(L.key==="ArrowLeft"),B=(M?.y??1)+ +(L.key==="ArrowUp")-+(L.key==="ArrowDown");K(()=>R(Math.max(1,Math.min(x.width,z)),Math.max(1,Math.min(x.height,B))))};let ge=k(""),fe=kt("search",[$("mapSearch",d)],async()=>{if(!d.value.trim()){O=[],m.replaceChildren(),ge.textContent="",S();return}let L=await _.request("atelier/dmm/search",{query:{path:r,q:d.value,limit:200},signal:a,wrap:"result"});O=L.matches,ge.textContent=u("hits",{n:L.total_matches})+(L.truncated?" · "+O.length:""),S(),m.replaceChildren(...O.map(z=>V("("+[z.x,z.y,z.z].join(", ")+") "+z.path,async()=>{await R(z.x,z.y,z.z),h.querySelector(".focus")?.scrollIntoView({block:"nearest",inline:"nearest"})},"file-choice")))});t.append(D(r),G("dmm",C($("level",n),$("zoom",p),l,!_.demo&&j("editRegion",()=>{x&&i(qr(r,M?.x??Math.ceil(x.width/2),M?.y??Math.ceil(x.height/2),x.z_level,x.width,x.height))},"primary")),v),ve(G("tile",o),G("legend",s)),G("mapSearch",fe,ge,m)),await ae(1)}function Vr(e,t){let r;return()=>r??=new Promise((a,i)=>{let n=document.createElement("script");n.services=it.services,n.src=it.services.withBridgeToken(`./${e}${t?`?v=${t}`:""}`),n.onload=n.onerror=()=>{n.remove(),n.mount?a(n.mount):(r=void 0,i(Error(u("error"))))},document.head.append(n)})}var Cn=Vr("world.js","c480f3a8f5");async function Gr(e,t,r){let a=k(u("loading"));e.replaceChildren(a);try{let i=await Cn();t.aborted||i(e,t,r)}finally{a.remove()}}var jt="world",Fr={};function $r(e){e.initialTool&&(jt=e.initialTool);let t=c("div",e.embedded?"embed-subtabs":""),r=c("div","atelier-layout"),a=e.embedded?null:c("h1","",u("atelier"));e.desk?e.root.append(r):e.root.append(c("div","atelier-top row",a,t),r);let i=xt(e.signal);window.addEventListener("dmrun-studio-lang-changed",()=>{a&&(a.textContent=u("atelier")),t.replaceChildren(Ut(["world","dmm","dmi","gags"],jt,n))},{signal:e.signal});function n(p,s){i.abort(),i=xt(e.signal),jt=p;let l=i.signal;if(t.replaceChildren(Ut(["world","dmm","dmi","gags"],p,n)),r.className=p==="world"?"world-root":"atelier-layout",p==="world"){K(()=>Gr(r,l,s));return}let o=c("aside","rail stack"),m=c("div","atelier-editor stack"),d=Y(),f=re("","search");r.replaceChildren(o,m),o.append(c("h3","",u("paths")),$("search",f),d);let h=xt(i.signal),g=0,v="",x=0;function M(T){h.abort(),h=xt(i.signal),m.replaceChildren(),v=Fr[p]=T,e.desk?.opened(T);for(let A of d.querySelectorAll("button"))A.classList.toggle("current",A.dataset.path===T);K(()=>p==="dmm"?Wr(e,m,T,h.signal,A=>e.desk?e.desk.openMap(A):n("world",A)):(p==="dmi"?Br:Ur)(e,m,T,h.signal))}async function O(){let T=++g,A=p==="dmi"?"dmi/tree":p+"/list",P=await _.request("atelier/"+A,{query:{q:mt(f.value),limit:500},wrap:p==="gags"?"configs":"files",signal:l});if(!(T!==g||l.aborted)){for(let S of P)S.path=mt(S.path);if(d.replaceChildren(...P.map(S=>{let R=j(S.name,()=>M(S.path),"file-choice");return R.title=S.path,R.dataset.path=S.path,R.classList.toggle("current",S.path===v),R})),!P.length){d.append(k(u("noAssets")));return}v||M(e.desk?.path??P.find(S=>S.path===Fr[p])?.path??P[0].path)}}p==="dmi"&&o.append(j("newDmi",()=>zr(async T=>{f.value="",await O(),M(T)},i.signal))),f.oninput=()=>{clearTimeout(x),g++,x=window.setTimeout(()=>K(O),150)},i.signal.addEventListener("abort",()=>clearTimeout(x),{once:!0}),K(O)}n(jt)}function Kr(e){return e.status==="partial"?[".dmrec.partial","amber"]:e.status==="recovered"?[".recovered.dmrec","ok"]:[e.kind==="visual"?".dmrec":".dmreplay",""]}function Jr(e=""){let t=new Map;for(let r of e.split(`
`)){let a=r.trimEnd(),i=a.lastIndexOf(" ");if(i<1)continue;let n=a.slice(0,i).split(";"),p=n.at(-1).trim();if(!p||p==="(vm_overhead)"||n[0]==="tick"&&n.length<=2)continue;let s=Number(a.slice(i+1));s>0&&Number.isFinite(s)&&t.set(p,(t.get(p)??0)+s)}return[...t].sort((r,a)=>a[1]-r[1]).slice(0,8)}function Yr(e){let t=e?.next_round_standby??e?.warm_standby??e?.warmStandby??e?.prewarm_next_round??e?.next_round??e?.warm_standby_state,r=typeof t=="object"&&t?t.state??t.status??t.ready:t;return typeof r=="number"?["idle","warming","snapshotReady","liveReady","waitingVote"][r]??"missing":r==="waiting_vote"?"waitingVote":r==="snapshot"?"snapshotReady":r==="ready"?"liveReady":r===!0?"ready":r===!1?"idle":r||"missing"}function ue(e){if(e==null)return"—";if(e<1024)return e+" B";let t=e<1048576?1:e<1073741824?2:3;return(e/1024**t).toFixed(1)+[""," KiB"," MiB"," GiB"][t]}function zt(e){let t=Math.floor((e.duration_ms??0)/1e3),r=e.duration_ms==null?"":Math.floor(t/60)+":"+String(t%60).padStart(2,"0");return[e.map_name||e.header?.map_name||e.world_name||e.header?.world_name,r,ue(e.size_bytes??e.byte_len)].filter(Boolean).join(" · ")}function Qr(e,t){let r=encodeURIComponent(t.id??t.round_id??t.filename??""),a=new URL(e);a.pathname.endsWith("/")||(a.pathname+="/");let i=a.href,n=a.origin;function p(s,l){if(s)try{let o=s.startsWith("/")&&!s.startsWith("//")&&a.pathname!=="/"&&!s.startsWith(a.pathname)?s.slice(1):s,m=new URL(o,i);if(m.origin===n&&!m.username&&!m.password&&/^https?:$/.test(m.protocol))return m.href}catch{}return new URL(l,i).href}return{download:p(t.download_url||(t.path?.startsWith("/api/replays/")?t.path:void 0),"api/replays/"+r+"/file"),watch:p(t.watch_url,"?replay="+r)}}function er(e){let t=0,r=c("div","phase-bar"),a=C();return Object.entries(e??{}).forEach(([i,n],p)=>{let s=typeof n=="number"?n:n.total_ms,l=c("i","phase-"+p),o=i+" "+s+" ms";t+=s,l.style.flex=String(s),l.title=o,r.append(l),a.append(c("span","phase-label phase-"+p,o))}),{total:t,bar:r,labels:a}}function Xe(e){return e instanceof Ne&&e.status===404?u("unsupportedRound"):e instanceof Error?e.message:u("error")}var ht=e=>+e.toFixed(3);function Rn(e){let{ticks:t,heap_summary:r}=e,a=Y(),i=Y();if(t?.length){let l=function(){let o=t[s.valueAsNumber],{bar:m,labels:d}=er({VM:ht(o.vm_ms),GC:ht(o.gc_ms),View:ht(o.view_ms),Input:ht(o.input_ms)}),f=u("roundTick",{n:o.tick});s.setAttribute("aria-valuetext",f),i.replaceChildren(C(U(f),d),m)};var p=l;let s=re("","range");s.setAttribute("aria-label",u("tickHistory")),s.min="0",s.max=String(t.length-1),s.value=s.max,s.oninput=l,l(),a.append(i),t.length>1&&a.append(c("label","tick-history",k(u("tickHistory")),s))}else a.append(k(u("missing")));let n=Jr(e.stacks_folded);return Y(a,c("h4","",u("hotProcedures")+" · stacks.folded"),n.length?c("div","hot-procs",...n.map(([s,l])=>C(D(s),k(l/1e3+" ms")))):k(u("emptyStacks")),c("h4","",u("heapSummary")),r?C(U(u("objectsCount",{n:r.total_objs})),U(u("listsCount",{n:r.live_lists})),k(u("gcQueue",{pending:r.gc_pending,active:r.gc_collecting}))):k(u("missing")),r?.top_types?.length?C(...r.top_types.slice(0,5).map(([s,l])=>D(s+" × "+l))):null)}function Bt(e,t){let{capture:r,refresh:a,list:i,details:n}=Tn(e,t);return G("",c("div","row panel-head",c("h3","",u("blackbox")),C(r,j("refresh",a,"text-btn"))),i,n)}function Tn(e,t,r){let a=e+"/incidents",i=c("div","replay-list",k(u("loading"))),n=Y();n.setAttribute("aria-live","polite");let p=0,s=0,l="",o="";function m(h){let g=new Date(h.captured_unix_ms).toLocaleString(),v=V("",async()=>{let M=++p;if(i.querySelector('[aria-expanded="true"]')?.setAttribute("aria-expanded","false"),o===h.id){o="",n.replaceChildren();return}o=h.id,v.setAttribute("aria-expanded","true"),n.replaceChildren(k(u("loading")));try{if(!/^[a-zA-Z0-9_-]{1,128}$/.test(h.id))throw Error(u("invalid"));let O=await _.request(a+"/"+h.id,{signal:t,wrap:"incident"});M===p&&n.replaceChildren(Rn(O))}catch(O){!t.aborted&&M===p&&n.replaceChildren(k(O instanceof Ne&&O.status===404?u("incidentGone"):Xe(O)))}},"incident");v.setAttribute("aria-expanded",String(o===h.id));let x=U(ht(h.spike_ms)+" / "+ht(h.budget_ms)+" ms",h.spike_ms>h.budget_ms?"amber":"");return x.title=u("spikeBudget"),v.append(D(g),D(u("roundTick",{n:h.tick})),x,c("span","",h.trigger_reason),k(u("clientsCount",{n:h.client_count}))),v}async function d(){let h=++s;try{let g=await _.request(a,{signal:t,wrap:"incidents"});if(h!==s)return;if(!Array.isArray(g))throw Error(u("missing"));f.hidden=!1,r?.(g.length);let v=g.map(x=>x.id).join(",")||"empty";if(l===v)return;o&&!g.some(x=>x.id===o)&&(++p,o="",n.replaceChildren()),g.sort((x,M)=>M.captured_unix_ms-x.captured_unix_ms),i.replaceChildren(...g.map(m)),g.length||i.append(k(u("none"))),l=v}catch(g){if(h!==s||t.aborted)return;l="",r?.(),f.hidden=g instanceof Ne&&g.status===404,i.replaceChildren(k(Xe(g)))}}let f=j("captureBlackbox",async()=>{try{await _.request(a+"/capture",{signal:t,method:"POST"}),F(u("roundQueued")),await new Promise(h=>setTimeout(h,500)),t.aborted||await d()}catch(h){t.aborted||F(h instanceof Ne&&h.status===503?u("captureUnavailable"):Xe(h),!0)}},"primary");return K(d),lt(t,15e3,async()=>{f.hidden||await d()}),{capture:f,refresh:d,list:i,details:n}}function Zr(e){let{total:t,bar:r,labels:a}=er(e.phases_ms),i=typeof e.ticks=="object"?e.ticks.count:e.ticks,n=Y(D((i??0)+" ticks · "+t.toFixed(2)+" ms"),r,a);for(let[p,s]of[["top_procs",e.top_procs],["top_natives",e.top_natives]])if(s?.length){n.append(c("h4","mono",u(p)));for(let l of[...s].sort((o,m)=>m.share_pct-o.share_pct)){let o=c("i");o.style.width=Math.max(0,Math.min(100,l.share_pct))+"%",n.append(c("div","flame",o,C(D(l.name),k(u("calls",{n:l.calls})+" · "+(l.self_ms??l.total_ms)+" ms · "+l.share_pct+"%"))))}}return n}async function Mn(e,t){let r=await _.request("dev/toolchain",{signal:t,wrap:"toolchain"});e.replaceChildren();for(let[a,i]of[["dmrun-lsp","dmrun_lsp"],["dmrun-dap","dmrun_dap"],["dmrun-pack","dmrun_pack"],["./dm","dm_cli"]]){let n=r[i]??r[a],p=Array.isArray(n)?n.length>0:n?.available,s=U(`${a} · ${u(p?"detected":"missing")}`,p?"ok":"");s.title=Array.isArray(n)?n.join(`
`):n?.path??n?.version??"",e.append(s)}}function An(e,t,r){let a=c("div","replay-list"),i=Y();i.setAttribute("role","status");let n=j("recoverPartial",async()=>{i.replaceChildren(k(u("loading")));try{let d=await _.request(t+"/replay/recover",{method:"POST",signal:e}),{recovered:f,skipped:h,errors:g}=d;i.replaceChildren(U(u("recoveryResult",{n:f.length,skip:h,errors:g.length}),g.length||h?"amber":"ok"),...f.map(v=>C(D(v.name),v.incomplete&&k(u("lostTail",{size:ue(v.discarded_tail_bytes)})))),...g.map(v=>c("span","bad mono",v.name+" · "+v.error))),await o()}catch(d){e.aborted||i.replaceChildren(c("span","bad",Xe(d)))}},"primary"),p=r?C(n,k(u("recoverTarget",{name:r}))):k(u("recoverOffline"));p.hidden=!0;function s(d){let f=d.kind==="visual",h=[f?zt(d):ue(d.size_bytes)];d.markers_count!=null&&h.push(u(d.markers_count===1?"oneMarker":"markers",{n:d.markers_count}));let[g,v]=Kr(d),x=C(U(g,v),D(d.path),k(h.join(" · "))),M=Y();return M.setAttribute("role","status"),d.error&&M.append(k(d.error)),f||x.append(j("verifyReplay",async()=>{M.replaceChildren(U(u("verifyingReplay"),"amber"));try{let O=await _.request("dev/replays/verify",{method:"POST",body:{path:d.path},signal:e,allowFailure:!0}),T=O.timed_out?"verifyTimeout":O.passed?"verifyPass":"verifyFail";M.replaceChildren(C(U(u(T),O.passed?"ok":"bad"),D(O.elapsed_ms+" ms · "+u("exitCode",{n:O.exit_code}))));let A=[O.stdout,O.stderr].filter(Boolean).join(`
`);A&&M.append(c("pre","",A))}catch(O){e.aborted||M.replaceChildren(c("span","bad",String(O)))}})),c("div","detail",x,M)}let l=0;async function o(){let d=++l;p.hidden=!0,a.replaceChildren(k(u("loading")));try{let f=await _.request("dev/replays",{signal:e,wrap:"replays"});if(d!==l)return;p.hidden=!f.some(h=>h.status==="partial"),a.replaceChildren(...f.map(s)),f.length||a.append(k(u("none")))}catch(f){!e.aborted&&d===l&&a.replaceChildren(k(String(f)))}}K(o);let m=G("",c("div","row panel-head",c("h3","",u("replays")),j("refresh",o,"text-btn")),p,i,a);return m.classList.add("span-full"),m}function Xr(e){let{signal:t}=e,r=de(e.instances.map(l=>[l.id,l.name]),e.selected);r.onchange=()=>e.navigate("developer",r.value);let a=e.instances.length>1?$("selectInstance",r):e.instances.length===1?U(e.instances[0].name,"ok"):"";e.embedded?a&&e.root.append(C(a)):e.root.append(C(c("h1","",u("developer")),a));let i=c("div","dev-grid"),n="instances/"+encodeURIComponent(e.selected);if(e.root.append(i),!e.selected)i.append(G("newInstance",k(u("emptyFleet")),sr(e)));else{let l={instance:e.selected,instance_id:e.selected},o={instance_id:e.selected},m=Y(),d=Y(),f=U(u("waiting")),h=U(u("waiting")),g=!1;async function v(){let T=await _.request("dev/hot-reload",{signal:t,query:l,wrap:"status"});h.className="badge "+(T.enabled?"ok":""),h.textContent=u(T.enabled?"enabled":"disabled")+" · "+u("watch")+" "+u(T.watch?"enabled":"disabled");let A=c("div","stat-grid");for(let S of["watched_files","reload_count","failed_reload_count","last_reload_ms","total_procs_reloaded","total_assets_reloaded"])A.append(c("div","stat",k(u(S)),D(T[S]??0)));let P=k(`rsc#${T.rsc_rev??0} · skin#${T.skin_rev??0} · client#${T.client_rev??0}`);m.replaceChildren(A,P);for(let[S,R]of[["changes",T.last_changed_files],["procs",T.recompiled_procs],["errors",T.errors]])R?.length&&m.append(c("div","detail",k(u(S)),c("pre",S==="errors"?"diagnostic":"",R.map(ae=>typeof ae=="string"?ae:JSON.stringify(ae)).join(`
`))))}async function x(){let T=await _.request("dev/profile/status",{signal:t,query:l,wrap:"status"});f.className="badge "+(T.active?"amber":"ok"),f.textContent=u(T.active?"sampling":"idle"),T.phases_ms&&!d.childElementCount&&d.append(Zr(T))}let M=T=>_.request("dev/profile/stop",{method:"POST",query:{format:T},body:o,signal:t,wrap:T==="json"?"summary":"trace"});i.append(G("",c("div","row panel-head",C(c("h3","",u("hot")),h),j("reload",async()=>{await _.request("dev/hot-reload",{method:"POST",body:o,signal:t}),await v(),F(u("reload")+" · "+u("done"))},"primary")),m),G("",c("div","row panel-head",C(c("h3","",u("profile")),f)),C(j("sample",async()=>{await _.request("dev/profile/start",{method:"POST",body:{...o,max_ticks:600,max_seconds:60},signal:t}),await x()},"primary"),j("analyze",async()=>{let T=await M("json");d.replaceChildren(Zr(T)),await x()}),j("trace",async()=>{let T=await M("chrome"),A=URL.createObjectURL(new Blob([JSON.stringify(T)],{type:"application/json"})),P=c("a");P.href=A,P.download="dmrun-trace.json",P.click(),setTimeout(()=>URL.revokeObjectURL(A),1e3),await x()})),d));async function O(){if(!g){g=!0;try{let T=await Promise.allSettled([v(),x()]);!t.aborted&&T[0].status==="rejected"&&m.replaceChildren(k(String(T[0].reason))),!t.aborted&&T[1].status==="rejected"&&(f.textContent=u("missing"))}finally{g=!1}}}K(O),lt(t,5e3,O)}let p=e.instances.find(l=>l.id===e.selected&&l.runtime.state==="running");if(p){let l=Bt(n,t);l.classList.add("span-full"),i.append(l)}i.append(An(t,n,p?.name));let s=c("div","toolchain-pills",k(u("loading")));e.root.append(c("div","toolchain-bar",C(c("strong","",u("tools")),s),j("vscode",()=>Qe(JSON.stringify({"dmrun.studioUrl":location.protocol==="file:"?"http://127.0.0.1:8400":location.origin,"dmrun.lspPath":"dmrun-lsp","dmrun.defines":["CBT"]},null,2))))),K(()=>Mn(s,t))}var Pn={playersTitle:["在线玩家实时列表","Live Online Players"],playersEmpty:["当前暂无在线玩家（或服务器尚未就绪）。","No players currently online (or server not ready)."],playersSearch:["搜索 ckey / 角色名 / 类型…","Search ckey / mob / type…"],playersCount:["{n} 人在线","{n} online"],inspectMob:["查看变量 (VV)","Inspect VV"],quickTitle:["快捷回合与世界管理","Quick Round & World Controls"],reboot:["优雅重启回合","Graceful Reboot"],rebootConfirm:["确定通知游戏服执行优雅重启（/admin/reboot）吗？当前回合将平滑重启。","Trigger graceful world reboot (/admin/reboot)? The current round will restart."],armUpgrade:["武装回合末热升级","Arm Round-End Upgrade"],armConfirm:["确定武装回合末升级（/admin/arm-upgrade）吗？本局结束时服务器将自动切换新版本。","Arm round-end upgrade (/admin/arm-upgrade)? The server will upgrade on round end."],prewarmNext:["立即预热下一局","Prewarm Next Round"],captureIncident:["立即捕获性能事故包","Capture Incident"],snapshotName:["快照名称（可选）","Snapshot name (optional)"],snapshotSave:["保存世界快照","Save Snapshot"],snapshotRestore:["恢复世界快照","Restore Snapshot"],snapshotRestoreConfirm:["确定从快照「{name}」恢复世界状态吗？当前未保存状态会被覆盖。","Restore world state from snapshot '{name}'? Current unsaved state will be replaced."],profilerTitle:["实时性能分析器 (Profiler)","Live Performance Profiler"],profTicks:["采样 Tick 数","Max ticks"],profSecs:["采样秒数","Max seconds"],profStart:["开始采样","Start Profiling"],profStop:["停止并查看热点","Stop & Inspect"],profChrome:["停止并导出 Chrome Trace","Stop & Export Chrome Trace"],profIdle:["未在采样","Idle"],profActive:["采样中…","Profiling…"],vvTitle:["实时变量检查器 (View Variables)","Live View Variables (VV)"],vvTileBtn:["查看格内对象","Inspect Tile"],vvObjBtn:["查看对象 ID","Inspect Object"],vvFilter:["筛选变量名 / 值…","Filter var name / value…"],vvSave:["修改","Set"],vvConfirm:["确定将对象 #{id} 的变量 {key} 修改为 {val} 吗？","Set var {key} on object #{id} to {val}?"],vvSaved:["已更新变量 {key}","Updated var {key}"],vvEmpty:["输入坐标 (x, y, z)、对象 ID，或从上方玩家列表点击「查看变量」。","Enter coordinates (x, y, z), an object ID, or click 'Inspect VV' on an online player."],backupsTitle:["配置文件历史备份与回滚","Config Backup History & Restore"],backupsEmpty:["暂无配置备份记录（每次通过服主台保存配置文件时会自动生成原子备份）。","No config backups yet (automatic backups are created on every config save)."],preview:["预览","Preview"],restore:["一键恢复","Restore"],restoreConfirm:["确定用备份 {name} 覆盖恢复 {target} 吗？恢复前会自动再留一份当前配置备份。","Restore {target} from backup {name}? Current config will be backed up first."],restored:["已恢复 {path}","Restored {path}"],unavailable:["服务器未响应或接口未就绪：{msg}","Server unavailable or endpoint not ready: {msg}"]};function W(e,t){let r=_.desk&&u("lo_"+e,t);if(r&&r!=="lo_"+e)return r;let a=Pn[e];if(!a)return u(e,t);let n=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?a[0]:a[1];return t?n.replace(/\{(\w+)\}/g,(p,s)=>String(t[s]??p)):n}function Dn(e){if(!e)return"—";try{return new Date(e).toLocaleString()}catch{return String(e)}}function en(e){if(Array.isArray(e))return e;if(e&&typeof e=="object"){let t=e;if(Array.isArray(t.clients))return t.clients;if(Array.isArray(t.players))return t.players;if(t.data&&typeof t.data=="object")return en(t.data)}return[]}function tn(e,t,r,a){let i=c("div","live-grid"),n=e.can("operate_instance"),p=e.can("capture_incidents"),l=e.can("inspect_vv")?jn(r,a,e.can("edit_vv")):void 0;if(n||p){let o=(f,h="")=>V(W(f),Ln(r,a,f),h),m=C();n&&m.append(o("armUpgrade","primary"),o("prewarmNext"),o("reboot","danger")),p&&m.append(o("captureIncident"));let d=G("",c("div","row panel-head",c("h3","",W("quickTitle")),n?In(r,a):""),m);d.classList.add("span-full"),i.append(d)}if(e.can("view_players")){let o=U("0","ok"),{search:m,list:d,refresh:f}=On(r,a,({player:h,mobId:g,pos:v})=>c("div","live-player-row",C(c("strong","",String(h.key||h.ckey||"—")),h.ckey&&h.key&&h.ckey!==h.key?D(String(h.ckey)):"",h.mob_name?U(String(h.mob_name)):"",v?D(v):"",l&&g>0?V(W("inspectMob"),()=>l.load(g),"text-btn"):""),h.mob_type?k(String(h.mob_type)):""),h=>o.textContent=h===void 0?"—":W("playersCount",{n:h}));i.append(G("",c("div","row panel-head",C(c("h3","",W("playersTitle")),o),j("refresh",f,"text-btn")),m,d))}if(e.can("use_profiler")){let{status:o,refresh:m,limits:d,buttons:f,result:h}=Nn(t,r,a);i.append(G("",c("div","row panel-head",C(c("h3","",W("profilerTitle")),o),j("refresh",m,"text-btn")),d,f,h))}if(l){let o=G("",c("h3","",W("vvTitle")),l.controls,l.result);o.classList.add("span-full"),i.append(o)}if(e.can("read_configs")){let{list:o,refresh:m}=zn(r,a,e.can("edit_configs"),h=>f.textContent=`${W("backupsTitle")}${h?` (${h})`:""}`),d=At(W("backupsTitle"),!1,C(j("refresh",m,"text-btn")),o);d.classList.add("span-full");let f=d.querySelector("summary");i.append(d)}return i}var En={armUpgrade:{route:"/arm-upgrade",ask:"armConfirm",danger:!1},prewarmNext:{route:"/prewarm-next-round",ask:"",danger:!1},reboot:{route:"/reboot",ask:"rebootConfirm",danger:!0},captureIncident:{route:"/incidents/capture",ask:"",danger:!1}};function Ln(e,t,r){let{route:a,ask:i,danger:n}=En[r];return async()=>{i&&!await ke(W(i),{danger:n,signal:t})||(await _.request(e+a,{method:"POST",signal:t}),F(u("done")))}}function In(e,t){let r=re("manual");return r.placeholder=W("snapshotName"),r.style.maxWidth="170px",C(r,V(W("snapshotSave"),async()=>{await _.request(e+"/snapshot/save",{method:"POST",body:{name:r.value.trim()||"manual"},signal:t}),F(u("done"))}),V(W("snapshotRestore"),async()=>{let a=r.value.trim()||"manual";await ke(W("snapshotRestoreConfirm",{name:a}),{danger:!0,signal:t})&&(await _.request(e+"/snapshot/restore",{method:"POST",body:{name:a},signal:t}),F(u("done")))},"danger"))}function On(e,t,r,a){let i=re("","search");i.placeholder=W("playersSearch");let n=c("div","stack vv-list"),p=[];function s(){let o=i.value.trim().toLowerCase(),m=o?p.filter(d=>[d.ckey,d.key,d.mob_name,d.mob_type].some(f=>String(f??"").toLowerCase().includes(o))):p;if(a(p.length),!m.length){n.replaceChildren(k(W("playersEmpty")));return}n.replaceChildren(...m.map(d=>{let f=typeof d.mob_id=="number"?d.mob_id:Number(d.mob_id??0),h=d.x!=null&&d.y!=null?`(${d.x}, ${d.y}, ${d.z??1})`:"";return r({player:d,mobId:f,pos:h})}))}async function l(){try{let o=await _.request(e+"/players",{signal:t});if(t.aborted)return;p=en(o),s()}catch(o){if(t.aborted)return;a(),n.replaceChildren(k(W("unavailable",{msg:o instanceof Error?o.message:String(o)})))}}return i.oninput=s,K(l),lt(t,8e3,l),{search:i,list:n,refresh:l}}function Nn(e,t,r){let a=U(W("profIdle")),i=ie(200,1,1e4),n=ie(15,1,300),p=Y();async function s(){try{let d=await _.request(t+"/profile/status",{signal:r});if(r.aborted)return;a.textContent=W(d.active?"profActive":"profIdle"),a.className="badge "+(d.active?"amber":"ok")}catch{a.textContent="—"}}function l(d){let f=[];if(d.ticks&&typeof d.ticks=="object"&&f.push(D(`Ticks: ${d.ticks.count} · Mean: ${Number(d.ticks.mean_ms??0).toFixed(2)} ms`)),d.phases_ms&&typeof d.phases_ms=="object"){let h=Object.entries(d.phases_ms).map(([g,v])=>{let x=typeof v=="number"?v:v.total_ms,M=typeof v=="object"&&v.pct!=null?` (${v.pct.toFixed(1)}%)`:"";return U(`${g}: ${Number(x??0).toFixed(1)}ms${M}`)});f.push(C(...h))}if(d.top_procs?.length)for(let h of d.top_procs.slice(0,20))f.push(c("div","vv-row",D(h.name),D(`${h.calls}× · ${Number(h.total_ms??0).toFixed(2)} ms (${Number(h.share_pct??0).toFixed(1)}%)`)));p.replaceChildren(...f.length?f:[k(u("done"))])}let o=ve(c("label","field",c("span","",W("profTicks")),i),c("label","field",c("span","",W("profSecs")),n)),m=C(V(W("profStart"),async()=>{await _.request(t+"/profile/start",{method:"POST",body:{max_ticks:i.valueAsNumber||200,max_seconds:n.valueAsNumber||15},signal:r}),F(u("done")),await s()},"primary"),V(W("profStop"),async()=>{let d=await _.request(t+"/profile/stop",{method:"POST",body:{format:"json"},signal:r});l(d),await s()}),V(W("profChrome"),async()=>{let d=await _.request(t+"/profile/stop",{method:"POST",body:{format:"chrome"},signal:r}),f=typeof d=="string"?d:JSON.stringify(d),h=new Blob([f],{type:"application/json"}),g=URL.createObjectURL(h),v=c("a");v.href=g,v.download=`${e.id}-profile-trace.json`,v.click(),setTimeout(()=>URL.revokeObjectURL(g),5e3),F(u("done")),await s()}));return K(s),{status:a,refresh:s,limits:o,buttons:m,result:p}}function jn(e,t,r){let a=ie(1,1,999),i=ie(1,1,999),n=ie(1,1,64),p=ie("",1,999999999),s=re("","search");s.placeholder=W("vvFilter");let l=c("div","stack vv-list",k(W("vvEmpty"))),o=0,m=[],d="";function f(){let A=s.value.trim().toLowerCase(),P=A?m.filter(S=>S.key.toLowerCase().includes(A)||S.value.toLowerCase().includes(A)):m;l.replaceChildren(c("div","row",c("strong","",d),D(`${P.length}/${m.length}`)),...P.slice(0,120).map(S=>{if(!r)return c("div","vv-row",D(S.key),D(S.value));let R=re(S.value);return c("div","vv-row vv-row-edit",D(S.key),R,V(W("vvSave"),async()=>{await ke(W("vvConfirm",{id:o,key:S.key,val:R.value}),{signal:t})&&(await _.request(e+"/vv/set",{method:"POST",body:{id:o,key:S.key,value:R.value},signal:t}),S.value=R.value,F(W("vvSaved",{key:S.key})))}))}))}async function h(A){p.value=String(A),l.replaceChildren(k(u("loading")));let P=await _.request(e+"/vv/obj",{query:{id:A},signal:t});if(t.aborted)return;o=A;let S=P.obj&&typeof P.obj=="object"?P.obj:P;d=`#${A} ${String(S.type??S.path??"")} ${String(S.name??"")}`.trim();let R=S.vars;Array.isArray(R)?m=R.map(ae=>{if(Array.isArray(ae))return{key:String(ae[0]??""),value:String(ae[1]??"")};let Q=ae;return{key:String(Q.key??Q.name??""),value:String(Q.value??"")}}):R&&typeof R=="object"?m=Object.entries(R).map(([ae,Q])=>({key:ae,value:typeof Q=="string"?Q:JSON.stringify(Q)})):m=[],f(),l.scrollIntoView({behavior:"smooth",block:"nearest"})}s.oninput=()=>{o>0&&f()};let g=c("label","field vv-coord",c("span","","X"),a),v=c("label","field vv-coord",c("span","","Y"),i),x=c("label","field vv-coord",c("span","","Z"),n),M=c("label","field vv-oid",c("span","","Object ID"),p),O=c("div","vv-search",s);return{controls:c("div","vv-controls",g,v,x,V(W("vvTileBtn"),async()=>{l.replaceChildren(k(u("loading")));let A=await _.request(e+"/vv/tile",{query:{x:a.valueAsNumber||1,y:i.valueAsNumber||1,z:n.valueAsNumber||1},signal:t});if(t.aborted)return;let P=[];for(let S of["turf","area"])A[S]&&typeof A[S]=="object"&&P.push(A[S]);for(let S of["contents","atoms","objs","mobs","items"])if(Array.isArray(A[S]))for(let R of A[S])P.push(R);if(!P.length){l.replaceChildren(D(JSON.stringify(A,null,2)));return}l.replaceChildren(...P.map(S=>{let R=Number(S.id??S.ref_id??0);return c("div","record",C(D(`#${R}`),c("strong","",String(S.name??"")),D(String(S.type??S.path??"")),R>0?V(W("vvObjBtn"),()=>h(R),"text-btn"):""))}))}),M,V(W("vvObjBtn"),()=>{if(p.valueAsNumber>0)return h(p.valueAsNumber)},"primary"),O),result:l,load:h}}function zn(e,t,r,a){let i=Y(k(u("loading")));async function n(){let p=await _.request(e+"/configs/backups",{signal:t});if(t.aborted)return;let s=p.backups??[];if(a(s.length),!s.length){i.replaceChildren(k(W("backupsEmpty")));return}i.replaceChildren(...s.slice(0,40).map(l=>c("div","record",C(c("strong","",l.target_path||l.name),D(ue(l.size_bytes)),k(Dn(l.modified_ms))),C(D(l.name),V(W("preview"),async()=>{let o=await _.request(e+"/configs/backups/read",{query:{name:l.name},signal:t}),m=c("pre","diff",o.raw),d=st(o.target_path||l.name,m,j("cancel",()=>d.close()))}),r?V(W("restore"),async()=>{let o=l.target_path||l.name;if(!await ke(W("restoreConfirm",{name:l.name,target:o}),{danger:!0,signal:t}))return;let m=await _.request(e+"/configs/backups/restore",{method:"POST",body:{name:l.name},signal:t});F(W("restored",{path:m.path||o})),await n()},"primary"):""))))}return K(n),{list:i,refresh:n}}var Ct=(e,t,r=0,a=1/0)=>Math.min(a,Math.max(r,Math.round(Number(e)||t))),rn=e=>Ct(e,500,250,1e4);function tr(e){return!Number.isFinite(e)||e<=0?["0","GiB"]:e%1024===0?[String(e/1024),"GiB"]:[String(e),"MiB"]}function nn(e,t){let r=Number(e);return!Number.isFinite(r)||r<=0?0:Math.round(r*(t==="GiB"?1024:1))}var Bn={replaySettings:["整局回放配置","Full-round replay settings"],replayHz:["采样频率 (Hz，1–100)","Sample rate (Hz, 1–100)"],replayKeyframeSecs:["关键帧间隔 (秒)","Keyframe interval (s)"],replayMaxDisk:["磁盘配额（0 = 不限制）","Disk quota (0 = unlimited)"],replayMaxRounds:["最大保留回合数（0 = 不限制）","Max archived rounds (0 = unlimited)"],hotWatchIntervalMs:["轮询间隔 (ms，250–10000)","Poll interval (ms, 250–10000)"],saveReplayConfig:["保存并实时生效","Save & apply live"],replayConfigSaved:["回放配置已保存并实时生效","Replay settings saved & applied"],replayStorage:["回放存储占用","Replay storage usage"],storageSummary:["已用 {used} / 配额 {quota} · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} / {quota} · {archives} rounds · active {pending} · disk free {free}"],storageSummaryNoQuota:["已用 {used}（不限配额） · {archives} 局归档 · 录制中 {pending} · 磁盘可用 {free}","Used {used} (unlimited) · {archives} rounds · active {pending} · disk free {free}"],chatMessages:["{n} 条聊天","{n} chat"],statSnapshots:["{n} 次状态栏","{n} stats"],deleteReplay:["删除回放","Delete replay"],confirmDeleteReplay:["确定永久删除回放存档 {id} 吗？","Permanently delete replay archive {id}?"],replayDeleted:["已删除回放 {id}","Deleted replay {id}"],unpublishedBadge:["未公开","Private"],recoveredBadge:["恢复档","Recovered"],adminTrackBadge:["管理轨","Admin"],exportClipBtn:["导出视频","Export clip"],recoveredStoragePart:[" · 恢复档 {count} 个 ({size})"," · {count} recovered ({size})"],unlimited:["不限制","Unlimited"],hotReloadConfig:["热更新配置（服主台）","Hot-reload configuration"],hotWatchAuto:["自动监听文件变更","Auto-watch source files"],hotWatchClient:["监听网页前端资源","Watch web client assets"],saveHotReload:["保存热更新配置","Save & apply hot-reload"],hotReloadSaved:["热更新配置已保存并实时生效","Hot-reload configuration updated"],reloadClientNow:["热刷新网页客户端","Reload web client"],hotReloadDisabledHint:["实例启动未开启热更新；请勾选「启用热更新」并重启实例后热生效。","Hot reload was disabled at boot; enable it and restart to activate live reload."],waitingVote:["等待地图投票…","Waiting for map vote…"],standbyRoundEndHint:["穿梭机返航 / 回合结束自动预热","Auto-prewarms on shuttle / round-end"],standbyReasonShuttle:["穿梭机返航触发","Shuttle departure"],standbyReasonVoted:["投票选图完成触发","Map vote finalized"],standbyReasonCountdown:["回合结束倒计时触发","Round-end countdown"],standbyReasonChanged:["地图变更自动重预热","Re-warming after map change"],standbyReasonManual:["手动触发","Manual"]};function ee(e,t){let r=_.desk&&u("rt_"+e,t);if(r&&r!=="rt_"+e)return r;let a=Bn[e];if(!a)return u(e,t);let n=(document.documentElement.lang||"").toLowerCase().startsWith("zh")?a[0]:a[1];return t?n.replace(/\{(\w+)\}/g,(p,s)=>String(t[s]??p)):n}function Rt(e,t){return c("label","field",c("span","",ee(e)),t)}function an(e,t,r){let a=re("","checkbox");return a.checked=t,a.onchange=()=>r?.(a.checked),c("label","check",a,ee(e))}function rr(e,t,r=""){return V(ee(e),t,r)}function Hn(e,t){e.value=t,e.dispatchEvent(new Event("change",{bubbles:!1}))}function gt(e,t){let r=e.querySelector("input");r&&(r.checked=t)}function et(e){return!!e.querySelector("input")?.checked}function qn(e){if(!e||e<1e3)return"";let t=Math.floor(e/1e3),r=Math.floor(t/3600),a=Math.floor(t%3600/60),i=t%60;return r>0?`${r}:${String(a).padStart(2,"0")}:${String(i).padStart(2,"0")}`:`${a}:${String(i).padStart(2,"0")}`}function on(e,t,r,a={}){let{standby:i,recording:n,archives:p,storage:s,replaySettings:l,hotReload:o,refresh:m,update:d}=Un(e,t,r,a),f=(a.can??(()=>!0))("manage_hot_reload");return{card:Y(G("roundControls",Y(i,n),s,C(c("h4","",u("archives")),j("refresh",m,"text-btn")),p,l),c("div",f?"rounds-grid":"stack",o.panel,Bt(e,r))),update:d}}function Un(e,t,r,a={}){let i=a.instance,n=a.can??(()=>!0),p=n("operate_instance"),s=n("operate_replays"),l=n("manage_replays"),o=n("manage_hot_reload"),m=U(""),d=k(""),f=U(u("waiting")),h=D(""),g=re();g.placeholder=u("bookmarkName"),g.setAttribute("aria-label",g.placeholder),g.maxLength=120;let v=c("div","replay-list",k(u("loading"))),x=[],M=c("div","storage-fill");M.style.width="0%";let O=k(u("waiting")),T=D(""),A=c("div","storage-meter",C(c("strong","",ee("replayStorage")),T),c("div","storage-bar",M),O);A.hidden=!0;function P(y){if(!y){A.hidden=!0;return}A.hidden=!1,T.textContent=y.dir||"data/replays";let E=y.max_disk_mib>0?y.max_disk_mib*1024*1024:0,q=E>0?Math.min(100,Math.round(y.total_bytes/E*100)):0;M.style.width=(E>0?Math.max(q,y.total_bytes>0?2:0):0)+"%",M.className="storage-fill"+(q>=90?" full":q>=70?" warn":"");let J=y.disk_available_bytes!=null?ue(y.disk_available_bytes):"—",N=y.pending_bytes>0?ue(y.pending_bytes):"0 B",Z=y.recovered_count>0?ee("recoveredStoragePart",{count:y.recovered_count,size:ue(y.recovered_bytes)}):"";O.textContent=(E>0?ee("storageSummary",{used:ue(y.total_bytes),quota:ue(E),archives:y.archive_count,pending:N,free:J}):ee("storageSummaryNoQuota",{used:ue(y.total_bytes),archives:y.archive_count,pending:N,free:J}))+Z,le.hidden=y.pending_count===0}let S=!1,R=()=>{S=!0},ae=_e("replayEnabled",i?.replay_enabled??!0,R),Q=_e("replayPublish",i?.replay_publish??!0,R),ge=_e("replayIncludeChat",i?.replay_include_chat??!0,R),fe=_e("replayIncludeStatpanel",i?.replay_include_statpanel??!0,R),L=ie(i?.replay_record_hz??2,1,100);L.step="1";let z=ie(i?.replay_keyframe_secs??180,1);z.step="1";let[B,te]=tr(i?.replay_max_disk_mib??4096),se=ie(B,0);se.step="any";let ce=de([["GiB","GiB"],["MiB","MiB"]],te),Ke=C(se,ce),he=ie(i?.replay_max_rounds??50,0);he.step="1";for(let y of[L,z,se,he])y.addEventListener("input",R),y.addEventListener("change",R);ce.addEventListener("change",R);function Re(y){if(!y||S)return;gt(ae,y.enabled),gt(Q,y.publish_after_round_end),gt(ge,y.include_chat),gt(fe,y.include_statpanel),L.value=String(y.record_hz),z.value=String(y.keyframe_secs);let[E,q]=tr(y.max_disk_mib);se.value=E,Hn(ce,q),he.value=String(y.max_rounds),S=!1}let bt=rr("saveReplayConfig",async()=>{let y=et(ae),E=et(Q),q=et(ge),J=et(fe),N=Ct(L.value,2,1,100),Z=Ct(z.value,180,1),me=nn(se.value,ce.value),we=Ct(he.value,0);L.value=String(N),z.value=String(Z),he.value=String(we),await _.request(e,{method:"PUT",signal:r,body:{replay_enabled:y,replay_publish:E,replay_include_chat:q,replay_include_statpanel:J,replay_record_hz:N,replay_keyframe_secs:Z,replay_max_disk_mib:me,replay_max_rounds:we}}),await Wn(e,{enabled:y,publish_after_round_end:E,include_chat:q,include_statpanel:J,record_hz:N,keyframe_secs:Z,max_disk_mib:me,max_rounds:we},r),S=!1,await a.onInstanceUpdated?.(),F(ee("replayConfigSaved")),await Promise.allSettled([ne(),H()])},"primary"),tt=At(ee("replaySettings"),!1,c("div","toggle-row",ae,Q,ge,fe),ve(Rt("replayHz",L),Rt("replayKeyframeSecs",z),Rt("replayMaxDisk",Ke),Rt("replayMaxRounds",he)),C(bt)),pe=!1,yt=0,ze=!1,rt=!!(i?.hot_reload??!0),Te=()=>{pe=!0},Me=U(u("waiting")),Be=D(""),Ae=k(ee("hotReloadDisabledHint"));Ae.hidden=!0;let Se=c("pre","diagnostic");Se.hidden=!0;let He=_e("flag_hot_reload",i?.hot_reload??!0,Te),Je=an("hotWatchAuto",i?.hot_reload_watch??!0,Te),qe=an("hotWatchClient",!0,Te),Pe=ie(i?.hot_reload_interval_ms??500,250,1e4);Pe.step="50",Pe.addEventListener("input",Te),Pe.addEventListener("change",Te);async function be(){if(!(ze||r.aborted)){ze=!0,yt=Date.now();try{let y=await _.request(e+"/hot-reload/status",{signal:r});if(r.aborted)return;rt=!!y.enabled,a.onHot?.(y),Me.className="badge "+(y.enabled?y.watch?"ok":"amber":""),Me.textContent=y.enabled?u("enabled")+" · "+u("watch")+" "+u(y.watch?"enabled":"disabled"):u("disabled"),Ae.hidden=y.enabled;let E=Array.isArray(y.watched_files)?y.watched_files.length:y.watched_files??0;if(Be.textContent=[u("watched_files")+" "+E,u("reload_count")+" "+(y.reload_count??0),y.failed_reload_count?u("failed_reload_count")+" "+y.failed_reload_count:"",y.last_reload_ms!=null?u("last_reload_ms")+" "+y.last_reload_ms+" ms":"","rsc#"+(y.rsc_rev??0)+" · client#"+(y.client_rev??0)].filter(Boolean).join(" · "),!pe&&y.enabled){gt(Je,!!y.watch),typeof y.watch_client=="boolean"&&gt(qe,y.watch_client);let J=y.configured_interval_ms??y.interval_ms;typeof J=="number"&&J>0&&(Pe.value=String(J)),pe=!1}let q=(y.errors??[]).map(J=>typeof J=="string"?J:JSON.stringify(J)).filter(Boolean);Se.hidden=!q.length,Se.textContent=q.join(`
`),De.hidden=Ue.hidden=!y.enabled}catch{if(r.aborted)return;a.onHot?.(),Me.className="badge",Me.textContent=u("stopped"),Be.textContent="",Se.hidden=!0,De.hidden=Ue.hidden=!0}finally{ze=!1}}}let Tt=rr("saveHotReload",async()=>{let y=et(He),E=et(Je),q=et(qe),J=rn(Pe.value);Pe.value=String(J),await _.request(e,{method:"PUT",signal:r,body:{hot_reload:y,hot_reload_watch:E,hot_reload_interval_ms:J}}),rt&&await Vn(e,{watch:E,watch_client:q,interval_ms:J},r),pe=!1,await a.onInstanceUpdated?.(),F(ee("hotReloadSaved")),await be()},"primary"),De=j("reload",async()=>{await _.request(e+"/hot-reload/trigger",{method:"POST",signal:r,body:{}}),F(u("reload")+" · "+u("done")),await be()}),Ue=rr("reloadClientNow",async()=>{await _.request(e+"/hot-reload/reload-client",{method:"POST",signal:r}),F(ee("reloadClientNow")+" · "+u("done")),await be()});De.hidden=Ue.hidden=!0;let vt=c("section","panel stack",c("h3","",ee("hotReloadConfig")),C(Me,Be),Ae,c("div","toggle-row",He,Je,qe),ve(Rt("hotWatchIntervalMs",Pe)),C(Tt,De,Ue),Se);function We(y){return y instanceof Error&&y.message==="warm standby disabled"?u("standbyDisabled"):Xe(y)}let Ve=0,Ye=0,nt=!1,at=!1,b=0,w;async function H(){let y=++Ye;b=Date.now();try{let E;try{let N=await _.request(e+"/replay/archives",{signal:r});if(y!==Ye)return;E=N.items,N.storage&&P(N.storage),N.config&&Re(N.config)}catch(N){if(!(N instanceof Ne)||![404,405].includes(N.status))throw N;let Z=await _.request(e+"/replays",{signal:r,wrap:"replays"});if(y!==Ye)return;E=Array.isArray(Z)?Z:Z.items}if(!Array.isArray(E))throw Error(u("missing"));let q=new Set(E.map(N=>String(N.id??N.round_id??N.filename??"").replace(/\.dmrec$/,""))),J=[...E];for(let N of x){let Z=String(N.id??N.filename??"").replace(/\.dmrec$/,"");Z&&!q.has(Z)&&(q.add(Z),J.push({...N,id:Z,recovered:!0,published:!1}))}v.replaceChildren(...J.map(N=>{let Z=String(N.id??N.round_id??N.filename??"").replace(/\.dmrec$/,""),me=!!(N.recovered||Z.endsWith(".recovered")),we=Qr(t,N),Le=!me&&N.published!==!1,wt=lr(or(e+"/replay/archives/"+encodeURIComponent(Z)+"/file",_.token?{token:_.token}:void 0)),dn=Le?we.download:wt,_t=c("a","button",u("downloadReplay"));_t.href=dn,_t.download=N.filename||Z+".dmrec";let ot=c("a","button",u("watchReplay"));ot.href=Le?we.watch:wt;let nr="";if(Le||a.embedded&&parent!==window){let Ie=c("a","button",ee("exportClipBtn"));if(a.embedded&&parent!==window)Ie.href=Le?we.watch:wt,Ie.onclick=Oe=>{Oe.preventDefault();let Mt=Le?we.download:new URL(wt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Mt,assetBase:t,title:N.map_name||Z,export:!0},location.origin)};else{let Oe=new URL(we.watch);Oe.searchParams.set("export","1"),Ie.href=Oe.href,Ie.target="_blank",Ie.rel="noopener noreferrer"}nr=Ie}a.embedded&&parent!==window?ot.onclick=Ie=>{Ie.preventDefault();let Oe=Le?we.download:new URL(wt,location.href).href;parent.postMessage({type:"dmrun-studio-open-replay",url:Oe,assetBase:t,title:N.map_name||Z},location.origin)}:(ot.target="_blank",ot.rel="noopener noreferrer",Le||(ot.hidden=!0)),_t.target="_blank",_t.rel="noopener noreferrer";let cn=l?j("remove",async()=>{if(!await ke(ee("confirmDeleteReplay",{id:Z}),{title:"remove",danger:!0,signal:r}))return;let Oe=await _.request(e+"/replay/delete",{method:"POST",signal:r,body:{id:Z}});Oe.storage&&P(Oe.storage),x=x.filter(Mt=>String(Mt.id??Mt.filename??"").replace(/\.dmrec$/,"")!==Z),F(ee("replayDeleted",{id:Z})),await H()},"danger"):"";return C(D(Z),me&&U(ee("recoveredBadge"),"amber"),!Le&&!me&&U(ee("unpublishedBadge"),"amber"),N.admin_track&&U(ee("adminTrackBadge"),""),k(zt(N)),ot,nr,_t,Le&&j("copyReplay",()=>Qe(we.watch),"text-btn"),cn)})),J.length||v.append(k(u("none"))),a.onArchives?.(J.length)}catch(E){y===Ye&&!r.aborted&&v.replaceChildren(k(E instanceof Ne&&E.status===404?u("unpublished"):We(E)))}}async function ne(){let y=++Ve;at=!0;try{let E=await _.request(e+"/replay/status",{signal:r});if(y!==Ve)return;if(typeof E.recording!="boolean")throw Error(u("missing"));let q=E.recording;x=(E.recovered??[]).map(me=>({...me,id:String(me.name??me.id??"").replace(/\.dmrec$/,""),filename:me.name??me.filename,recovered:!0,published:!1})),f.className="badge "+(q?"ok":""),f.textContent=u(q?"recording":"idle");let J=E.ticks??E.total_ticks,N=E.bytes??E.bytes_written??E.size_bytes,Z=qn(E.duration_ms);h.textContent=[J!=null?J+" ticks":w!=null?u("roundTick",{n:w}):"— ticks",Z,N==null?"— B":ue(N),E.chat_count?ee("chatMessages",{n:E.chat_count}):"",E.stat_snapshots?ee("statSnapshots",{n:E.stat_snapshots}):"",E.dropped&&u("replayDropped",{n:E.dropped})].filter(Boolean).join(" · "),oe.hidden=!s,oe.textContent=u(q?"stopReplay":"startReplay"),Ee.hidden=!q||!s,E.config&&Re(E.config),E.storage&&P(E.storage)}catch(E){if(y!==Ve||r.aborted)return;f.className="muted",f.textContent=We(E),h.textContent="",oe.hidden=Ee.hidden=!0}finally{y===Ve&&(at=!1)}}async function X(y,E){if(!nt){nt=Ht.inert=qt.inert=!0,++Ve;try{let q=await _.request(e+"/"+y,{method:"POST",signal:r,body:E});E&&(g.value=""),(y==="replay/stop"||y==="replay/recover")&&K(H),F(q.message||u("roundQueued")),(y==="replay/start"||y==="replay/stop")&&await new Promise(J=>setTimeout(J,250))}catch(q){r.aborted||F(We(q),!0)}finally{r.aborted||await ne(),nt=Ht.inert=qt.inert=!1}}}let oe=j("startReplay",()=>X(Ee.hidden?"replay/start":"replay/stop")),le=j("recoverPartial",()=>X("replay/recover"));le.hidden=!0;let ye=j("addBookmark",()=>{if(g.value.trim())return X("replay/bookmark",{label:g.value.trim()});g.focus()});g.onkeydown=y=>{y.key==="Enter"&&!y.isComposing&&ye.click()};let Ee=C(g,ye);Ee.classList.add("bookmark"),oe.hidden=Ee.hidden=!0,tt.hidden=!l,vt.hidden=!o;let Ht=C(k(u("standby")),m,d,p&&j("warmNext",()=>X("prewarm-next-round"),"primary")),qt=C(k(u("liveReplay")),f,h,oe,l&&le,Ee);function ln(y){let E=y?.raw_status,q=typeof E?.warm_standby=="object"&&E.warm_standby?E.warm_standby:void 0,J=E?.warm_standby_bytes??q?.bytes;w=y?.tick;let N=Yr(E);m.textContent=ee(N)+(J?" · "+ue(J):""),m.className="badge "+(N==="warming"||N==="waitingVote"?"amber":/ready/i.test(N)?"ok":"");let Z={shuttle_escape:ee("standbyReasonShuttle"),shuttle_map_voted:ee("standbyReasonVoted"),round_end_countdown:ee("standbyReasonCountdown"),map_changed:ee("standbyReasonChanged"),manual:ee("standbyReasonManual")},me=[q?.map_name?`🗺 ${q.map_name}`:"",q?.reason?Z[q.reason]??q.reason:q?.mode==="round-end"&&N==="idle"?ee("standbyRoundEndHint"):"",q?.build_ms&&/ready/i.test(N)?`${(q.build_ms/1e3).toFixed(1)}s`:"",q?.swaps_total?`×${q.swaps_total}`:"",q?.last_error?`⚠ ${q.last_error}`:""].filter(Boolean);d.textContent=me.join(" · "),!nt&&!at&&K(ne),Date.now()-b>3e4&&K(H),Date.now()-yt>5e3&&K(be)}return{standby:Ht,recording:qt,archives:v,storage:A,replaySettings:tt,hotReload:{panel:vt,state:Me,metrics:Be,hint:Ae,errors:Se,buttons:[De,Ue]},refresh:H,update:ln}}async function Wn(e,t,r){await sn(e+"/replay/config",{...t,apply_now:!0},r)}async function Vn(e,t,r){await sn(e+"/hot-reload/config",t,r)}async function sn(e,t,r){try{await _.request(e,{method:"POST",signal:r,body:t})}catch(a){if(!(a instanceof Ne)||![404,409,502,503].includes(a.status))throw a}}ar(cr);document.head.append(c("style","",dr));it.tools={access:Ar,atelier:$r,developer:Xr,liveOps:tn,roundControls:on,demoTransport:Tr};})();
