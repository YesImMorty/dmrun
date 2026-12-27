export const toolsMessages = `editRegion|在此建造|Build here|在此建造|ここで建築|여기서 건축|Строить здесь|Construir aquí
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
verifyReplay|验证确定性|Verify Determinism||決定性を検証|결정성 검증|Проверить детерминизм|Verificar determinismo
verifyingReplay|正在验证…|Verifying…||検証中…|검증 중…|Проверка…|Verificando…
verifyPass|验证通过|Passed||合格|통과|Пройдено|Superado
verifyFail|验证失败|Failed||不合格|실패|Не пройдено|Fallido
verifyTimeout|验证超时|Timed out||時間切れ|시간 초과|Время истекло|Tiempo agotado
selectInstance|目标实例|Target instance|目標實例
detected|已检测到|Detected
roundTick|回合 Tick {n}|Round tick {n}||ラウンドの tick {n}|라운드 틱 {n}|Тик раунда {n}|Tick de la ronda {n}
roundQueued|已提交请求|Request accepted||受け付けました|요청을 받았습니다|Запрос принят|Solicitud aceptada
unsupportedRound|此功能需要更新版本的 dmrun 服务器。|Upgrade the dmrun server to use this feature.||この機能には新しい dmrun サーバーが必要です。|이 기능을 쓰려면 dmrun 서버를 업데이트하세요.|Для этого обновите сервер dmrun.|Actualiza el servidor dmrun para usar esta función.
recoverPartial|恢复中断录制|Recover Partial|恢復中斷錄製|途中の記録を復旧|미완성 녹화 복구|Восстановить незаконченные|Recuperar incompletas
recoverTarget|恢复 {name} 中所有未锁定的录制|Recover all unlocked recordings on {name}||{name} のロックされていない記録をすべて復旧|{name}의 잠기지 않은 녹화를 모두 복구|Восстановит все незанятые записи сервера {name}|Recupera todas las grabaciones libres de {name}
recoverOffline|请选择运行中的实例来恢复录制。|Select a running instance to recover recordings.||記録を復旧するには稼働中のサーバーを選んでください。|녹화를 복구하려면 실행 중인 서버를 선택하세요.|Чтобы восстановить записи, выберите работающий сервер.|Elige un servidor en marcha para recuperar grabaciones.
recoveryResult|已恢复 {n} · 已跳过 {skip} · 失败 {errors}|Recovered {n} · Skipped {skip} · Failed {errors}||復旧 {n} · スキップ {skip} · 失敗 {errors}|복구 {n} · 건너뜀 {skip} · 실패 {errors}|Восстановлено: {n} · Пропущено: {skip} · Ошибок: {errors}|Recuperadas: {n} · Omitidas: {skip} · Fallidas: {errors}
lostTail|录制不完整，丢弃末尾 {size}|Incomplete recording, discarded {size} at the end||不完全な記録、末尾の {size} を破棄|불완전한 녹화, 끝부분 {size} 버림|Запись неполная, в конце отброшено {size}|Grabación incompleta, se descartaron {size} del final
blackbox|飞行记录器 · 黑匣子|Flight Recorder · Blackbox|飛行記錄器 · 黑匣子
captureBlackbox|捕获黑匣子|Capture Blackbox|擷取黑匣子|今すぐ取得|지금 기록|Снять сейчас|Capturar ahora
captureUnavailable|飞行记录器已停用或正在捕获。|Flight recorder is disabled or a capture is pending.||フライトレコーダーが無効か、取得を待っています。|플라이트 레코더가 꺼져 있거나 기록을 기다리는 중입니다.|Самописец выключен или снимок уже ожидается.|El registrador está desactivado o hay una captura pendiente.
incidentGone|事件已不可用，请刷新列表。|Incident unavailable. Refresh the list.||インシデントを取得できません。一覧を更新してください。|사고를 불러올 수 없습니다. 목록을 새로 고치세요.|Инцидент недоступен. Обновите список.|Incidente no disponible. Actualiza la lista.
emptyStacks|无调用栈。捕获时需开启性能采样。|No stacks recorded. Start profiling before capture.||スタックの記録がありません。先にプロファイリングを開始してください。|기록된 스택이 없습니다. 먼저 프로파일링을 시작하세요.|Стеков нет. Сначала запустите профилирование.|No hay pilas. Inicia el perfilado antes de capturar.
clientsCount|{n} 个客户端|{n} clients|{n} 個用戶端|クライアント: {n}|클라이언트: {n}|Клиентов: {n}|Clientes: {n}
spikeBudget|耗时 / 预算|Spike / budget|耗時 / 預算|実測 / 予算|급증 / 예산|Скачок / бюджет|Pico / presupuesto
tickHistory|历史 Tick|Tick history|歷史 Tick|tick の履歴|틱 기록|История тиков|Historial de ticks
objectsCount|{n} 个对象|{n} objects||オブジェクト: {n}|객체: {n}|Объектов: {n}|Objetos: {n}
listsCount|{n} 个列表|{n} lists||リスト: {n}|리스트: {n}|Списков: {n}|Listas: {n}
gcQueue|GC 待处理 {pending} · 回收中 {active}|GC pending {pending} · collecting {active}||GC 待機 {pending} · 回収中 {active}|GC 대기 {pending} · 수집 중 {active}|GC ожидает: {pending} · собирает: {active}|GC pendiente: {pending} · recogiendo: {active}
heapSummary|堆内存摘要|Heap summary|堆記憶體摘要|ヒープの概要|힙 요약|Сводка кучи|Resumen del heap
hotProcedures|热点过程|Hot procedures|熱點程序|負荷の高いプロシージャ|부하가 큰 프로시저|Самые нагруженные процедуры|Procesos más costosos
markers|{n} 个标记|{n} markers||マーカー: {n}|마커: {n}|Меток: {n}|Marcas: {n}
oneMarker|1 个标记|1 marker||マーカー: 1|마커: 1|1 метка|1 marca
exitCode|退出码 {n}|Exit code {n}||終了コード {n}|종료 코드 {n}|Код выхода {n}|Código de salida {n}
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
sampling|正在采样|Recording||記録中|기록 중|Идёт запись|Grabando
calls|{n} 次调用|{n} calls|{n} 次調用|呼び出し {n} 回|호출 {n}회|Вызовов: {n}|Llamadas: {n}
vscode|复制 VS Code 配置|Copy VS Code settings|復制 VS Code 配置
newDmi|新建 DMI|Create DMI
newState|新增状态|Add state|新增状態
stateName|状态名|State name|状態名
zoom|缩放|Zoom||拡大率|확대|Масштаб|Zoom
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
mapSearch|查找预制体路径|Search prefab paths|查找預制体路径|プレハブのパスを検索|프리팹 경로 검색|Поиск по путям типов|Buscar rutas de prefabs
hits|匹配 {n} 项|{n} matches|匹配 {n} 項|{n} 件|{n}개 일치|Найдено: {n}|Resultados: {n}
noAssets|没有匹配的资源|No matching assets
tileHint|点击地图或搜索结果查看图块。|Select a tile or a search result.|点击地圖或搜索结果查看圖块。|タイルまたは検索結果を選んでください。|타일이나 검색 결과를 선택하세요.|Выберите тайл или результат поиска.|Elige una casilla o un resultado.
duplicate|名称已存在|Name already exists
blankState|默认状态|Default state|默认状態|既定の状態|기본 상태|Состояние по умолчанию|Estado predeterminado
top_procs|DM 过程|DM procs||DM プロシージャ|DM 프로시저|Процедуры DM|Procesos DM
top_natives|原生调用|Native calls|原生調用|ネイティブ呼び出し|네이티브 호출|Встроенные вызовы|Llamadas nativas
partialPush|文件已保存，热推失败 · {error}|File saved, hot-push failed · {error}|文件已保存，熱推失败 · {error}`;
