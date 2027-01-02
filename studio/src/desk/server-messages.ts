export const serverMessages = `srv_new|新建服务器|New server|新增伺服器|新しいサーバー|새 서버|Новый сервер|Servidor nuevo
srv_none|还没有服务器|No servers yet|還沒有伺服器|サーバーはまだありません|아직 서버가 없습니다|Серверов пока нет|Aún no hay servidores
srv_noneHint|从模板或你自己的仓库创建服务器。|Create one from a template or from your own repository.|從範本或你自己的儲存庫建立伺服器。|テンプレートまたは自分のリポジトリから作成できます。|템플릿이나 자신의 저장소로 만들 수 있습니다.|Создайте сервер из шаблона или из своего репозитория.|Crea uno desde una plantilla o desde tu propio repositorio.
srv_discardAsk|放弃 {name} 未保存的更改？|Discard the unsaved changes of {name}?|放棄 {name} 未儲存的變更？|{name} の未保存の変更を破棄しますか？|{name}의 저장하지 않은 변경 사항을 버릴까요?|Отменить несохранённые изменения {name}?|¿Descartar los cambios sin guardar de {name}?
srv_power|重启、停止等|Restart, stop and more|重新啟動、停止等|再起動、停止など|재시작, 중지 등|Перезапуск, остановка и другое|Reiniciar, detener y más
srv_do_restart|立即重启|Restart now|立即重新啟動|今すぐ再起動|지금 재시작|Перезапустить сейчас|Reiniciar ahora
srv_do_stop|正常停止|Graceful stop|正常停止|正常に停止|정상 중지|Плавная остановка|Detener con orden
srv_do_prepare|离线准备新版本|Prepare a new version offline|離線準備新版本|オフラインで新しい版を準備|오프라인으로 새 버전 준비|Подготовить новую версию офлайн|Preparar una versión nueva sin conexión
srv_do_cancel|取消部署|Cancel deployment|取消部署|デプロイを取り消す|배포 취소|Отменить развёртывание|Cancelar el despliegue
srv_do_armUpgrade|回合结束时升级|Upgrade when the round ends|回合結束時升級|ラウンド終了時に更新|라운드 종료 시 업그레이드|Обновить в конце раунда|Actualizar al terminar la ronda
srv_do_reboot|重启回合|Restart the round|重新開始回合|ラウンドを再起動|라운드 재시작|Перезапустить раунд|Reiniciar la ronda
srv_do_remove|删除服务器|Delete server|刪除伺服器|サーバーを削除|서버 삭제|Удалить сервер|Eliminar servidor
srv_since|自 {time} 起运行|Running since {time}|自 {time} 起執行|{time} から稼働中|{time}부터 실행 중|Работает с {time}|En marcha desde {time}
srv_players|玩家：{n}|players: {n}|玩家：{n}|プレイヤー: {n}|플레이어: {n}|игроков: {n}|jugadores: {n}
srv_target|目标 tick {n} ms|target tick {n} ms|目標 tick {n} ms|目標 tick {n} ms|목표 틱 {n} ms|целевой тик {n} мс|tick objetivo {n} ms
srv_ms|{n} ms|{n} ms|{n} ms|{n} ms|{n} ms|{n} мс|{n} ms
srv_prTitle|标题（可选）|Title (optional)|標題（可選）|タイトル（任意）|제목(선택)|Название (необяз.)|Título (opcional)
srv_external|由 systemd 管理（{unit}）|run by systemd ({unit})|由 systemd 管理（{unit}）|systemd が管理（{unit}）|systemd가 관리({unit})|управляется systemd ({unit})|gestionado por systemd ({unit})
srv_sampled|采样于 {time}|Sampled {time}|取樣於 {time}|取得時刻 {time}|수집 시각 {time}|Данные на {time}|Datos de las {time}
srv_version|版本|Version|版本|版|버전|Версия|Versión
srv_commit|提交|Commit|提交|コミット|커밋|Коммит|Commit
srv_state|状态|State|狀態|状態|상태|Состояние|Estado
srv_next|下一个|Next|下一個|次|다음|Следующая|Siguiente
srv_noNext|没有新版本在等待|No new version is waiting|沒有新版本在等待|待機中の新しい版はありません|대기 중인 새 버전이 없습니다|Новой версии нет|No hay una versión nueva en espera
srv_rollbackLater|回合结束时，服务器将回到 {commit}。|The server goes back to {commit} when the round ends.|回合結束時，伺服器將回到 {commit}。|ラウンド終了時にサーバーは {commit} に戻ります。|라운드가 끝나면 서버가 {commit}(으)로 돌아갑니다.|В конце раунда сервер вернётся к {commit}.|Al terminar la ronda, el servidor volverá a {commit}.
srv_rollbackNow|服务器文件将立即回到 {commit}。|The server files go back to {commit} right away.|伺服器檔案將立即回到 {commit}。|サーバーのファイルはすぐに {commit} に戻ります。|서버 파일이 즉시 {commit}(으)로 돌아갑니다.|Файлы сервера сразу вернутся к {commit}.|Los archivos del servidor volverán a {commit} de inmediato.
srv_ticks|Tick 数|Ticks|Tick 數|Tick 数|틱|Тики|Ticks
srv_inputWait|输入等待|Input wait|輸入等待|入力待ち|입력 대기|Ожидание ввода|Espera de entrada
srv_first|0 到 60 秒|0 to 60 s|0 到 60 秒|0～60 秒|0~60초|0-60 с|0 a 60 s
srv_second|60 到 120 秒|60 to 120 s|60 到 120 秒|60～120 秒|60~120초|60-120 с|60 a 120 s
srv_noMetrics|没有回合指标|No round metrics|沒有回合指標|ラウンドの指標はありません|라운드 지표가 없습니다|Показателей раунда нет|No hay métricas de la ronda
srv_off|服务器未运行|The server is not running|伺服器未執行|サーバーは稼働していません|서버가 실행 중이 아닙니다|Сервер не запущен|El servidor no está en marcha
srv_tab_console|控制台|Console|主控台|コンソール|콘솔|Консоль|Consola
srv_tab_players|玩家|Players|玩家|プレイヤー|플레이어|Игроки|Jugadores
srv_tab_profiler|性能分析|Profiler|效能分析|プロファイラー|프로파일러|Профайлер|Perfilador
srv_tab_charts|图表|Charts|圖表|グラフ|차트|Графики|Gráficas
srv_tab_incidents|事故|Incidents|事故|インシデント|사고|Инциденты|Incidentes
srv_tab_recordings|录像|Recordings|錄影|記録|녹화|Записи|Grabaciones
srv_tab_round|回合|Round|回合|ラウンド|라운드|Раунд|Ronda
srv_tab_files|配置文件|Configuration files|設定檔|設定ファイル|설정 파일|Файлы настроек|Archivos de configuración
srv_filter|筛选|Filter|篩選|絞り込み|필터|Фильтр|Filtrar
srv_allStreams|所有来源|All streams|所有來源|すべての出力|모든 출력|Все потоки|Todas las salidas
srv_allLevels|所有级别|All levels|所有層級|すべてのレベル|모든 수준|Все уровни|Todos los niveles
srv_clear|清空显示的日志|Clear the shown lines|清除顯示的記錄|表示中の行を消去|표시된 줄 지우기|Очистить показанные строки|Limpiar las líneas mostradas
srv_player|玩家|Player|玩家|プレイヤー|플레이어|Игрок|Jugador
srv_character|角色|Character|角色|キャラクター|캐릭터|Персонаж|Personaje
srv_place|位置|Position|位置|位置|위치|Место|Posición
srv_type|类型|Type|類型|型|타입|Тип|Tipo
srv_variables|变量|Variables|變數|変数|변수|Переменные|Variables
srv_live|实时变量|Live variables|即時變數|実行中の変数|실시간 변수|Переменные в игре|Variables en vivo
srv_nextRound|下一回合|Next round|下一回合|次のラウンド|다음 라운드|Следующий раунд|Próxima ronda
srv_snapshot|世界快照|World snapshot|世界快照|ワールドのスナップショット|월드 스냅샷|Снимок мира|Instantánea del mundo
srv_backups|备份|Backups|備份|バックアップ|백업|Резервные копии|Copias de seguridad
srv_notThere|尚未创建|Not created|尚未建立|未作成|만들지 않음|Не создан|Sin crear
srv_settings|设置|Settings|設定|設定|설정|Настройки|Ajustes
srv_findSetting|查找设置|Find a setting|尋找設定|設定を検索|설정 찾기|Найти настройку|Buscar un ajuste
srv_saved|已保存|Saved|已儲存|保存済み|저장됨|Сохранено|Guardado
srv_savedLive|已保存并实时同步到运行中的服务器|Saved and synced live to running server|已儲存並即時同步到執行中的伺服器|保存し、稼働中のサーバーへリアルタイム同期しました|저장하고 실행 중인 서버에 실시간 동기화했습니다|Сохранено и применено на работающем сервере|Guardado y sincronizado en vivo con el servidor en marcha
srv_savedRestart|已保存，需下次换局或重启后生效|Saved — takes effect on next round or restart|已儲存，需下次換局或重新啟動後生效|保存しました（次のラウンドまたは再起動後に反映されます）|저장됨 — 다음 라운드 또는 재시작 후 적용됩니다|Сохранено — вступит в силу в следующем раунде или после перезапуска|Guardado — se aplicará en la próxima ronda o al reiniciar
srv_saving|正在保存|Saving|正在儲存|保存中|저장 중|Сохранение|Guardando
srv_unsaved|未保存的更改：{n}|Unsaved changes: {n}|未儲存的變更：{n}|未保存の変更: {n}|저장하지 않은 변경: {n}|Не сохранено изменений: {n}|Cambios sin guardar: {n}
srv_notSaved|未保存：{parts}|Not saved: {parts}|未儲存：{parts}|保存されていません: {parts}|저장되지 않음: {parts}|Не сохранено: {parts}|Sin guardar: {parts}
srv_notApplied|已保存，但运行中的服务器尚未应用：{parts}|Saved, but not applied to the running server: {parts}|已儲存，但執行中的伺服器尚未套用：{parts}|保存しましたが、稼働中のサーバーには未適用です: {parts}|저장했지만 실행 중인 서버에 적용되지 않음: {parts}|Сохранено, но не применено на работающем сервере: {parts}|Guardado, pero sin aplicar en el servidor en marcha: {parts}
srv_locked|现在无法保存|Saving is not possible right now|現在無法儲存|今は保存できません|지금은 저장할 수 없습니다|Сейчас сохранить нельзя|Ahora no se puede guardar
srv_saveCancels|保存会取消等待中的部署|Saving cancels the waiting deployment|儲存會取消等待中的部署|保存すると待機中のデプロイは取り消されます|저장하면 대기 중인 배포가 취소됩니다|Сохранение отменит ожидающее развёртывание|Al guardar se cancela el despliegue en espera
srv_part_settings|设置|settings|設定|設定|설정|настройки|ajustes
srv_part_merges|测试合并|test merges|測試合併|テストマージ|테스트 병합|тестовые слияния|fusiones de prueba
srv_part_replay|录像设置|recording settings|錄影設定|記録の設定|녹화 설정|настройки записи|ajustes de grabación
srv_part_hot|热重载设置|hot reload settings|熱重載設定|ホットリロードの設定|핫 리로드 설정|настройки горячей перезагрузки|ajustes de recarga en caliente
srv_sec_repository|仓库|Repository|儲存庫|リポジトリ|저장소|Репозиторий|Repositorio
srv_sec_deployment|部署|Deployment|部署|デプロイ|배포|Развёртывание|Despliegue
srv_sec_merges|测试合并|Test merges|測試合併|テストマージ|테스트 병합|Тестовые слияния|Fusiones de prueba
srv_sec_webhook|Webhook|Webhook|Webhook|Webhook|웹훅|Вебхук|Webhook
srv_sec_start|启动|Start|啟動|起動|시작|Запуск|Inicio
srv_sec_hot|热重载|Hot reload|熱重載|ホットリロード|핫 리로드|Горячая перезагрузка|Recarga en caliente
srv_sec_recordings|录像|Recordings|錄影|記録|녹화|Записи|Grabaciones
srv_sec_network|网络|Network|網路|ネットワーク|네트워크|Сеть|Red
srv_sec_byond_hub|BYOND Hub|BYOND Hub|BYOND Hub|BYOND Hub|BYOND Hub|BYOND Hub|BYOND Hub
srv_sec_ss14|SS14 / OpenDream|SS14 / OpenDream|SS14 / OpenDream|SS14 / OpenDream|SS14 / OpenDream|SS14 / OpenDream|SS14 / OpenDream
srv_sec_runtime|运行|Runtime|執行|実行環境|런타임|Среда выполнения|Ejecución
srv_sec_community|社区|Community|社群|コミュニティ|커뮤니티|Сообщество|Comunidad
srv_never|尚未同步|Not synced yet|尚未同步|まだ同期していません|아직 동기화하지 않음|Ещё не было|Aún sin sincronizar
srv_changedFiles|更改的文件：{n}|Changed files: {n}|變更的檔案：{n}|変更されたファイル: {n}|변경된 파일: {n}|Изменено файлов: {n}|Archivos cambiados: {n}
srv_merged|已合并：{n}|Merged: {n}|已合併：{n}|マージ済み: {n}|병합됨: {n}|Слито: {n}|Fusionadas: {n}
srv_keep|保留此合并|Keep this merge|保留此合併|このマージを残す|이 병합 유지|Оставить слияние|Conservar esta fusión
srv_addVariable|添加变量|Add a variable|新增變數|変数を追加|변수 추가|Добавить переменную|Añadir una variable
srv_f_repo_url|地址|Address|位址|アドレス|주소|Адрес|Dirección
srv_f_branch|分支|Branch|分支|ブランチ|브랜치|Ветка|Rama
srv_f_auto_pull_interval_mins|拉取间隔（分钟）|Pull interval (min)|拉取間隔（分鐘）|取得間隔（分）|가져오기 간격(분)|Интервал (мин)|Intervalo (min)
srv_f_pull_mode|拉取触发方式|Pull trigger|拉取觸發方式|取得トリガー|가져오기 트리거|Способ обновления|Disparador de pull
srv_pullMode_manual|仅手动|Manual only|僅手動|手動のみ|수동만|Только вручную|Solo manual
srv_pullMode_poll|定时轮询|Scheduled polling|定時輪詢|定期ポーリング|주기적 폴링|По расписанию|Sondeo programado
srv_pullMode_webhook|Webhook 触发|Webhook trigger|Webhook 觸發|Webhook トリガー|웹훅 트리거|По Webhook|Por Webhook
srv_pullMode_webhook_poll|Webhook + 兜底轮询|Webhook + fallback poll|Webhook + 備援輪詢|Webhook + 予備ポーリング|웹훅 + 예비 폴링|Webhook + резервный опрос|Webhook + sondeo de respaldo
srv_webhookHint|在 GitHub 仓库 Webhooks 中填写上方地址与密钥，Content type 选 application/json，勾选 Just the push event（如需测试合并同步可再勾选 Pull requests）。|Set the URL and secret above in GitHub Webhooks with Content type application/json and the push event (plus pull_request if using test merges).|在 GitHub 儲存庫 Webhooks 中填寫上方位址與密鑰，Content type 選 application/json，勾選 Just the push event（如需測試合併同步可再勾選 Pull requests）。|GitHub の Webhooks に上の URL とシークレットを設定し、Content type は application/json、push イベントを有効にしてください。|GitHub 웹훅에 위 주소와 비밀 키를 입력하고 Content type을 application/json, push 이벤트를 선택하세요.|Укажите URL и секрет в GitHub Webhooks (application/json, событие push).|Configura la URL y el secreto en GitHub Webhooks (application/json, evento push).
srv_f_auto_deploy_mode|方式|Mode|方式|方式|방식|Режим|Modo
srv_f_webhook|地址|Address|位址|アドレス|주소|Адрес|Dirección
srv_f_webhook_secret|密钥|Secret|密鑰|シークレット|비밀 키|Секрет|Secreto
srv_f_auto_start|随 Studio 启动|With Studio|隨 Studio 啟動|Studio と同時に|Studio와 함께|Вместе со Studio|Con Studio
srv_f_auto_restart|崩溃后|After a crash|當機後|クラッシュ後|충돌 후|После сбоя|Tras un fallo
srv_f_hot_reload|启用|Enabled|啟用|有効|사용|Включена|Activada
srv_f_hot_reload_watch|监视文件|Watch files|監看檔案|ファイルを監視|파일 감시|Следить за файлами|Vigilar archivos
srv_f_hot_reload_interval_ms|检查间隔（毫秒）|Check every, ms|檢查間隔（毫秒）|確認間隔、ms|확인 간격, ms|Проверять, мс|Comprobar cada, ms
srv_f_watch_client|监视网页客户端|Watch web client|監看網頁用戶端|Web クライアントを監視|웹 클라이언트 감시|Следить за веб-клиентом|Vigilar el cliente web
srv_f_replay_enabled|录制回合|Record rounds|錄製回合|ラウンドを記録|라운드 녹화|Записывать раунды|Grabar rondas
srv_f_replay_publish|向玩家公开|Publish to players|向玩家公開|プレイヤーに公開|플레이어에게 공개|Открывать игрокам|Publicar a jugadores
srv_f_replay_include_chat|包含聊天|Include chat|包含聊天|チャットを含める|채팅 포함|Включать чат|Incluir el chat
srv_f_replay_include_statpanel|包含状态栏|Include status panel|包含狀態欄|ステータスパネルを含める|상태 패널 포함|Включать панель статуса|Incluir panel de estado
srv_f_replay_record_hz|采样率（Hz）|Rate, Hz|取樣率（Hz）|記録頻度、Hz|기록 빈도, Hz|Частота, Гц|Frecuencia, Hz
srv_f_replay_keyframe_secs|关键帧间隔（秒）|Keyframe every, s|關鍵影格間隔（秒）|キーフレーム間隔、秒|키프레임 간격, 초|Ключевой кадр, с|Fotograma clave, s
srv_f_replay_max_disk_mib|磁盘配额（0 为不限）|Disk quota (0: no limit)|磁碟配額（0 為不限）|ディスク上限（0 は無制限）|디스크 한도(0은 무제한)|Место на диске (0 - без предела)|Cuota de disco (0 es sin límite)
srv_f_replay_max_rounds|保留回合数（0 为不限）|Rounds kept (0 is all)|保留回合數（0 為不限）|保存ラウンド数（0 は無制限）|보관 라운드 수(0은 전부)|Хранить раундов (0 - все)|Rondas guardadas (0 es todas)
srv_f_bind_addr|绑定地址|Bind address|繫結位址|バインドアドレス|바인드 주소|Адрес привязки|Dirección de enlace
srv_f_http_port|HTTP 端口|HTTP port|HTTP 連接埠|HTTP ポート|HTTP 포트|Порт HTTP|Puerto HTTP
srv_f_byond_native_port|BYOND 端口|BYOND port|BYOND 連接埠|BYOND ポート|BYOND 포트|Порт BYOND|Puerto BYOND
srv_f_byond_topic_port|BYOND Topic 端口|BYOND Topic port|BYOND Topic 連接埠|BYOND Topic ポート|BYOND Topic 포트|Порт BYOND Topic|Puerto BYOND Topic
srv_f_public_url|公开网址|Public address|公開網址|公開 URL|공개 주소|Публичный адрес|Dirección pública
srv_f_byond_hub|Hub 路径|Hub path|Hub 路徑|Hub パス|Hub 경로|Путь Hub|Ruta de Hub
srv_f_byond_hub_visibility|可见性|Visibility|可見性|公開設定|공개 여부|Видимость|Visibilidad
srv_f_byond_hub_address|公开地址覆盖|Public address override|公開位址覆寫|公開アドレス上書き|공개 주소 재정의|Публичный адрес|Dirección pública
srv_f_byond_hub_password|Hub 密码|Hub password|Hub 密碼|Hub パスワード|Hub 비밀번호|Пароль Hub|Contraseña de Hub
srv_f_clear_byond_hub_password|清除已保存的密码|Clear stored password|清除已儲存的密碼|保存済みパスワードを消去|저장된 비밀번호 삭제|Очистить сохранённый пароль|Borrar contraseña guardada
srv_byondVis_auto|自动（跟随 world.visibility）|Auto (follow world.visibility)|自動（跟隨 world.visibility）|自動（world.visibility に従う）|자동(world.visibility 따름)|Авто (как в world.visibility)|Auto (según world.visibility)
srv_byondVis_visible|公开（强制显示）|Visible (force public)|公開（強制顯示）|公開（強制表示）|공개(강제 표시)|Видимый (показывать)|Visible (forzar público)
srv_byondVis_hidden|隐藏（不列出）|Hidden (do not list)|隱藏（不列出）|非公開（掲載しない）|숨김(목록 제외)|Скрытый (не публиковать)|Oculto (no listar)
srv_byondHub_pwConfigured|已配置（留空以保留）|Configured (leave blank to keep)|已設定（留空以保留）|設定済み（空欄で維持）|설정됨(비워두면 유지)|Задан (оставьте пустым)|Configurada (dejar vacío para mantener)
srv_byondHub_pwUnset|可选的 Hub 密码|Optional Hub password|可選的 Hub 密碼|任意の Hub パスワード|선택적 Hub 비밀번호|Необязательный пароль Hub|Contraseña opcional de Hub
srv_byondHub_status|BYOND Hub|BYOND Hub|BYOND Hub|BYOND Hub|BYOND Hub|BYOND Hub|BYOND Hub
srv_byondHub_registered|已注册|Registered|已註冊|登録済み|등록됨|Зарегистрирован|Registrado
srv_byondHub_hidden|已隐藏|Hidden|已隱藏|非公開|숨김|Скрыт|Oculto
srv_byondHub_pending|等待注册|Pending|等待註冊|登録待ち|등록 대기|Ожидание|Pendiente
srv_byondHub_error|注册错误|Error|註冊錯誤|エラー|오류|Ошибка|Error
srv_byondHub_disabled|未启用|Disabled|未啟用|無効|비활성화|Отключён|Desactivado
srv_byondHub_configured|已配置|Configured|已設定|設定済み|설정됨|Настроен|Configurado
srv_byondHub_heartbeat|{n} 秒前心跳|Heartbeat {n}s ago|{n} 秒前心跳|{n} 秒前にハートビート|{n}초 전 하트비트|Отклик {n} с назад|Latido hace {n} s
srv_f_ss14_port|SS14 端口|SS14 port|SS14 連接埠|SS14 ポート|SS14 포트|Порт SS14|Puerto SS14
srv_f_ss14_auth|认证模式|Auth mode|認證模式|認証モード|인증 모드|Режим авторизации|Modo de autenticación
srv_f_ss14_client_pack|客户端包路径|Client pack path|用戶端封包路徑|クライアントパックパス|클라이언트 팩 경로|Путь к пакету клиента|Ruta del paquete de cliente
srv_f_ss14_public_address|公开地址|Public address|公開位址|公開アドレス|공개 주소|Публичный адрес|Dirección pública
srv_f_ss14_hub_urls|SS14 Hub 地址（每行一个）|SS14 Hub URLs (one per line)|SS14 Hub 位址（每行一個）|SS14 Hub URL（1 行に 1 件）|SS14 Hub URL(한 줄에 하나)|URL SS14 Hub (по одному на строку)|URLs de SS14 Hub (una por línea)
srv_f_ss14_tags|Hub 标签|Hub tags|Hub 標籤|Hub タグ|Hub 태그|Теги Hub|Etiquetas de Hub
srv_f_ss14_desc|Hub 服务器简介|Hub description|Hub 伺服器簡介|Hub サーバー説明|Hub 서버 설명|Описание для Hub|Descripción para Hub
srv_ss14Auth_optional|可选（账号与访客）|Optional (accounts & guests)|可選（帳號與訪客）|任意（アカウントとゲスト）|선택(계정 및 게스트)|Опционально (аккаунты и гости)|Opcional (cuentas e invitados)
srv_ss14Auth_required|强制（仅已验证 SS14 账号）|Required (verified SS14 accounts)|強制（僅已驗證 SS14 帳號）|必須（認証済み SS14 アカウント）|필수(인증된 SS14 계정만)|Обязательно (только аккаунты SS14)|Obligatoria (solo cuentas SS14)
srv_ss14Auth_disabled|关闭（仅访客）|Disabled (guests only)|停用（僅訪客）|無効（ゲストのみ）|비활성화(게스트만)|Отключена (только гости)|Desactivada (solo invitados)
srv_f_name|在 Studio 中的名称|Name in Studio|在 Studio 中的名稱|Studio での名前|Studio에서의 이름|Имя в Studio|Nombre en Studio
srv_f_dme_path|.dme 文件|.dme file|.dme 檔案|.dme ファイル|.dme 파일|Файл .dme|Archivo .dme
srv_f_worktree_dir|工作目录|Working folder|工作目錄|作業フォルダー|작업 폴더|Рабочая папка|Carpeta de trabajo
srv_f_lenient|宽松模式|Lenient mode|寬鬆模式|寛容モード|관대한 모드|Нестрогий режим|Modo tolerante
srv_f_fast_init|快速初始化|Fast init|快速初始化|高速初期化|빠른 초기화|Быстрый запуск мира|Inicio rápido
srv_f_no_cache|禁用解析缓存|No parse cache|停用解析快取|解析キャッシュなし|구문 캐시 끄기|Без кэша разбора|Sin caché de análisis
srv_f_auth_mode|玩家认证|Player sign-in|玩家認證|プレイヤー認証|플레이어 인증|Вход игроков|Acceso de jugadores
srv_f_defines|编译宏（-D）|Defines (-D)|編譯巨集（-D）|定義（-D）|정의(-D)|Определения (-D)|Definiciones (-D)
srv_f_extra_args|额外参数，每行一个|Extra arguments, one per line|額外參數，每行一個|追加の引数、1 行に 1 つ|추가 인수, 한 줄에 하나|Доп. аргументы, по одному на строку|Argumentos extra, uno por línea
srv_f_build_command|构建命令，每行一个参数|Build command, one argument per line|建構命令，每行一個參數|ビルドコマンド、1 行に 1 引数|빌드 명령, 한 줄에 인수 하나|Команда сборки, по аргументу на строку|Comando de compilación, un argumento por línea
srv_f_build_triggers|构建触发路径（每行一条，留空则每次变更均构建）|Build trigger paths (one per line, empty = always)|建構觸發路徑（每行一條，留空則每次變更皆建構）|ビルド対象パス（1 行に 1 件、空なら毎回実行）|빌드 트리거 경로 (한 줄에 하나, 비어 있으면 항상 실행)|Пути запуска сборки (по одному на строку, пусто — всегда)|Rutas de compilación (una por línea, vacío = siempre)
srv_f_extra_env|环境变量|Environment variables|環境變數|環境変数|환경 변수|Переменные окружения|Variables de entorno
srv_f_server_name|名称|Name|名稱|名前|이름|Название|Nombre
srv_f_server_desc|简介|Description|簡介|説明|설명|Описание|Descripción
srv_f_server_codebase|代码库|Codebase|程式碼庫|コードベース|코드베이스|Кодовая база|Código base
srv_f_server_region|地区|Region|地區|地域|지역|Регион|Región
srv_f_server_tags|标签|Tags|標籤|タグ|태그|Метки|Etiquetas
srv_communityConflictTitle|检测到社区信息覆盖冲突|Community branding conflict detected|偵測到社群資訊覆寫衝突|コミュニティ情報の競合を検出しました|커뮤니티 브랜딩 충돌이 감지되었습니다|Обнаружен конфликт настроек сообщества|Se detectó un conflicto de marca de la comunidad
srv_communityConflictCli|额外参数中的 --server-name ({value}) 会覆盖上方名称设置。|--server-name ({value}) in Extra arguments overrides the Name field above.|額外參數中的 --server-name ({value}) 會覆寫上方名稱設定。|追加引数の --server-name ({value}) が上の名前設定を上書きします。|추가 인수의 --server-name ({value})이(가) 위의 이름 설정을 덮어씁니다.|Аргумент --server-name ({value}) в доп. аргументах переопределяет поле «Название».|El argumento --server-name ({value}) en Argumentos extra sobrescribe el campo Nombre.
srv_communityConflictEnvActive|环境变量 {keys} 当前生效（因上方对应字段为空）。|Environment variable(s) {keys} are active because the corresponding field above is empty.|環境變數 {keys} 目前生效（因上方對應欄位為空）。|環境変数 {keys} が有効です（上の対応項目が空のため）。|위의 해당 필드가 비어 있어 환경 변수 {keys}이(가) 적용 중입니다.|Переменные окружения {keys} активны, так как соответствующее поле выше пусто.|Las variables de entorno {keys} están activas porque el campo correspondiente está vacío.
srv_communityConflictEnvShadowed|环境变量 {keys} 与上方字段重复（已被上方表单值覆盖）。|Environment variable(s) {keys} duplicate fields above (overridden by the form values).|環境變數 {keys} 與上方欄位重複（已被上方表單值覆寫）。|環境変数 {keys} は上の項目と重複しています（フォーム値が優先されます）。|환경 변수 {keys}이(가) 위 필드와 중복됩니다(폼 값이 우선 적용됨).|Переменные окружения {keys} дублируют поля выше (переопределены значениями формы).|Las variables de entorno {keys} duplican los campos de arriba (prevalecen los valores del formulario).
srv_communityConflictClean|清理冲突项|Clean up conflicts|清理衝突項|競合を整理|충돌 정리|Очистить конфликты|Limpiar conflictos
srv_communityConflictBadge|冲突 {n}|Conflicts: {n}|衝突 {n}|競合 {n}|충돌 {n}|Конфликты: {n}|Conflictos: {n}
srv_f_hub_url|Hub 地址|Hub address|Hub 位址|Hub のアドレス|허브 주소|Адрес хаба|Dirección del hub
srv_f_hub_public_key|Hub 公钥|Hub public key|Hub 公鑰|Hub の公開鍵|허브 공개 키|Открытый ключ хаба|Clave pública del hub
srv_f_admin_token|管理令牌|Admin token|管理權杖|管理トークン|관리자 토큰|Токен админа|Token de administración
lo_playersEmpty|没有在线玩家|No players online|沒有線上玩家|オンラインのプレイヤーはいません|접속한 플레이어가 없습니다|Игроков нет|No hay jugadores conectados
lo_playersSearch|查找玩家|Find a player|尋找玩家|プレイヤーを検索|플레이어 찾기|Найти игрока|Buscar un jugador
lo_armConfirm|本回合结束时服务器将升级。继续？|The server will upgrade when this round ends. Continue?|本回合結束時伺服器將升級。繼續？|このラウンドの終了時にサーバーを更新します。続けますか？|이번 라운드가 끝나면 서버를 업그레이드합니다. 계속할까요?|Сервер обновится в конце этого раунда. Продолжить?|El servidor se actualizará al terminar esta ronda. ¿Continuar?
lo_rebootConfirm|当前回合将重新开始。继续？|The current round will restart. Continue?|目前回合將重新開始。繼續？|現在のラウンドを再起動します。続けますか？|현재 라운드가 재시작됩니다. 계속할까요?|Текущий раунд начнётся заново. Продолжить?|La ronda actual se reiniciará. ¿Continuar?
lo_snapshotName|快照名称|Snapshot name|快照名稱|スナップショット名|스냅샷 이름|Название снимка|Nombre de la instantánea
lo_snapshotSave|保存|Save|儲存|保存|저장|Сохранить|Guardar
lo_snapshotRestore|恢复|Restore|還原|復元|복원|Восстановить|Restaurar
lo_snapshotRestoreConfirm|从快照 {name} 恢复世界？当前世界将被替换。|Restore the world from snapshot {name}? The current world will be replaced.|從快照 {name} 還原世界？目前世界將被取代。|スナップショット {name} からワールドを復元しますか？現在のワールドは置き換えられます。|스냅샷 {name}에서 월드를 복원할까요? 현재 월드는 교체됩니다.|Восстановить мир из снимка {name}? Текущий мир будет заменён.|¿Restaurar el mundo desde la instantánea {name}? El mundo actual se reemplazará.
lo_profTicks|最多 tick 数|Max ticks|最多 tick 數|最大 tick 数|최대 틱|Тиков не больше|Máximo de ticks
lo_profSecs|最多秒数|Max seconds|最多秒數|最大秒数|최대 초|Секунд не больше|Máximo de segundos
lo_profStart|开始采样|Start profiling|開始取樣|計測を開始|측정 시작|Начать замер|Empezar a medir
lo_profStop|停止并显示结果|Stop and show the result|停止並顯示結果|停止して結果を表示|중지하고 결과 보기|Остановить и показать|Parar y ver el resultado
lo_profChrome|停止并下载 Chrome 跟踪|Stop and download a Chrome trace|停止並下載 Chrome 追蹤|停止して Chrome トレースを保存|중지하고 Chrome 추적 받기|Остановить и скачать трассу Chrome|Parar y descargar una traza de Chrome
lo_profIdle|未在采样|Not running|未在取樣|停止中|측정 안 함|Замер не идёт|Sin medir
lo_profActive|正在采样|Running|正在取樣|計測中|측정 중|Идёт замер|Midiendo
lo_vvTileBtn|显示此格|Show the tile|顯示此格|タイルを表示|타일 보기|Показать клетку|Ver la casilla
lo_vvObjBtn|打开对象|Open the object|開啟物件|オブジェクトを開く|객체 열기|Открыть объект|Abrir el objeto
lo_vvFilter|查找变量|Find a variable|尋找變數|変数を検索|변수 찾기|Найти переменную|Buscar una variable
lo_vvSave|设置|Set|設定|設定|설정|Задать|Fijar
lo_vvConfirm|将对象 #{id} 的 {key} 设为 {val}？|Set {key} of object #{id} to {val}?|將物件 #{id} 的 {key} 設為 {val}？|オブジェクト #{id} の {key} を {val} にしますか？|객체 #{id}의 {key}을(를) {val}(으)로 바꿀까요?|Задать {key} объекта #{id} равным {val}?|¿Fijar {key} del objeto #{id} en {val}?
lo_vvSaved|已设置 {key}|{key} is set|已設定 {key}|{key} を設定しました|{key} 설정됨|{key} изменена|{key} cambiada
lo_vvEmpty|从列表打开玩家，或输入格子坐标或对象编号|Open a player from the list, or enter a tile or an object number|從列表開啟玩家，或輸入格子座標或物件編號|一覧からプレイヤーを開くか、タイルまたはオブジェクト番号を入力してください|목록에서 플레이어를 열거나 타일 또는 객체 번호를 입력하세요|Откройте игрока из списка или введите клетку или номер объекта|Abre un jugador de la lista o escribe una casilla o un número de objeto
lo_backupsEmpty|还没有备份，保存已有文件时会创建|No backups yet, saving an existing file creates one|還沒有備份，儲存既有檔案時會建立|バックアップはまだありません。既存のファイルを保存すると作成されます|아직 백업이 없습니다. 기존 파일을 저장하면 만들어집니다|Копий пока нет, копия создаётся при сохранении существующего файла|Aún no hay copias, se crea una al guardar un archivo existente
lo_preview|查看|View|檢視|表示|보기|Посмотреть|Ver
lo_restore|恢复|Restore|還原|復元|복원|Восстановить|Restaurar
lo_restoreConfirm|用备份 {name} 恢复 {target}？当前文件会先备份。|Restore {target} from backup {name}? The current file is backed up first.|用備份 {name} 還原 {target}？目前檔案會先備份。|バックアップ {name} から {target} を復元しますか？現在のファイルは先にバックアップされます。|백업 {name}(으)로 {target}을(를) 복원할까요? 현재 파일은 먼저 백업됩니다.|Восстановить {target} из копии {name}? Текущий файл сначала будет скопирован.|¿Restaurar {target} desde la copia {name}? Antes se copia el archivo actual.
lo_restored|已恢复 {path}|Restored {path}|已還原 {path}|{path} を復元しました|{path} 복원됨|Файл {path} восстановлен|{path} restaurado
lo_unavailable|无法读取玩家：{msg}|Could not read the players: {msg}|無法讀取玩家：{msg}|プレイヤーを取得できませんでした: {msg}|플레이어를 읽지 못했습니다: {msg}|Не удалось получить игроков: {msg}|No se pudieron leer los jugadores: {msg}
rt_replayStorage|录像占用空间|Space used by recordings|錄影佔用空間|記録の使用容量|녹화 사용 공간|Место под записи|Espacio de las grabaciones
rt_storageSummary|已用 {used}，配额 {quota}；回合 {archives}；录制中 {pending}；磁盘剩余 {free}|{used} of {quota}, rounds: {archives}, being recorded: {pending}, free on disk: {free}|已用 {used}，配額 {quota}；回合 {archives}；錄製中 {pending}；磁碟剩餘 {free}|{used} / {quota}、ラウンド: {archives}、記録中: {pending}、ディスクの空き: {free}|{used} / {quota}, 라운드: {archives}, 녹화 중: {pending}, 디스크 여유: {free}|{used} из {quota}, раундов: {archives}, пишется: {pending}, свободно на диске: {free}|{used} de {quota}, rondas: {archives}, grabándose: {pending}, libre en disco: {free}
rt_storageSummaryNoQuota|已用 {used}；回合 {archives}；录制中 {pending}；磁盘剩余 {free}|{used}, rounds: {archives}, being recorded: {pending}, free on disk: {free}|已用 {used}；回合 {archives}；錄製中 {pending}；磁碟剩餘 {free}|{used}、ラウンド: {archives}、記録中: {pending}、ディスクの空き: {free}|{used}, 라운드: {archives}, 녹화 중: {pending}, 디스크 여유: {free}|{used}, раундов: {archives}, пишется: {pending}, свободно на диске: {free}|{used}, rondas: {archives}, grabándose: {pending}, libre en disco: {free}
rt_recoveredStoragePart|；已恢复 {count}（{size}）|, recovered: {count} ({size})|；已復原 {count}（{size}）|、復旧分: {count}（{size}）|, 복구: {count}({size})|, восстановлено: {count} ({size})|, recuperadas: {count} ({size})
rt_chatMessages|聊天 {n}|chat lines: {n}|聊天 {n}|チャット {n}|채팅 {n}|строк чата: {n}|líneas de chat: {n}
rt_statSnapshots|状态栏 {n}|status panels: {n}|狀態欄 {n}|ステータス {n}|상태 {n}|панелей статуса: {n}|paneles de estado: {n}
rt_confirmDeleteReplay|永久删除录像 {id}？|Delete recording {id} for good?|永久刪除錄影 {id}？|記録 {id} を完全に削除しますか？|녹화 {id}을(를) 영구 삭제할까요?|Удалить запись {id} навсегда?|¿Eliminar la grabación {id} para siempre?
rt_replayDeleted|已删除录像 {id}|Recording {id} deleted|已刪除錄影 {id}|記録 {id} を削除しました|녹화 {id} 삭제됨|Запись {id} удалена|Grabación {id} eliminada
rt_unpublishedBadge|未公开|Not published|未公開|非公開|비공개|Не открыта игрокам|Sin publicar
rt_recoveredBadge|已恢复|Recovered|已復原|復旧|복구됨|Восстановлена|Recuperada
rt_adminTrackBadge|含管理轨道|With admin track|含管理軌道|管理トラック付き|관리자 트랙 포함|С дорожкой админов|Con pista de administración
rt_exportClipBtn|导出视频|Export a clip|匯出影片|動画を書き出す|영상 내보내기|Выгрузить видео|Exportar un vídeo
rt_hotReloadDisabledHint|此服务器启动时未启用热重载。请在设置中启用并重启服务器。|Hot reload was off when this server started. Turn it on in the settings and restart the server.|此伺服器啟動時未啟用熱重載。請在設定中啟用並重新啟動伺服器。|このサーバーの起動時、ホットリロードは無効でした。設定で有効にして再起動してください。|이 서버가 시작될 때 핫 리로드가 꺼져 있었습니다. 설정에서 켜고 서버를 재시작하세요.|Горячая перезагрузка была выключена при запуске. Включите её в настройках и перезапустите сервер.|La recarga en caliente estaba apagada al iniciar. Actívala en los ajustes y reinicia el servidor.
rt_reloadClientNow|重新加载网页客户端|Reload the web client|重新載入網頁用戶端|Web クライアントを再読み込み|웹 클라이언트 다시 불러오기|Перезагрузить веб-клиент|Recargar el cliente web
rt_waitingVote|等待地图投票|Waiting for the map vote|等待地圖投票|マップ投票を待っています|지도 투표 대기 중|Ждёт выбора карты|Esperando la votación del mapa
rt_standbyRoundEndHint|回合结束时准备|Prepared when the round ends|回合結束時準備|ラウンド終了時に準備します|라운드가 끝날 때 준비|Готовится в конце раунда|Se prepara al terminar la ronda
rt_standbyReasonShuttle|穿梭机离开时|after the shuttle left|太空梭離開時|シャトル出発後|셔틀 출발 후|после отлёта шаттла|tras salir la lanzadera
rt_standbyReasonVoted|地图投票后|after the map vote|地圖投票後|マップ投票後|지도 투표 후|после выбора карты|tras la votación del mapa
rt_standbyReasonCountdown|回合结束倒计时时|at the end of round countdown|回合結束倒數時|ラウンド終了のカウントダウン時|라운드 종료 카운트다운 때|на отсчёте конца раунда|en la cuenta atrás final
rt_standbyReasonChanged|地图更改后|after a map change|地圖變更後|マップ変更後|지도 변경 후|после смены карты|tras cambiar el mapa
rt_standbyReasonManual|手动|by hand|手動|手動|수동|вручную|a mano`;
