export const pageMessages = `pg_tools|工具|Tools|工具|ツール|도구|Инструменты|Herramientas
pg_vscode|复制 VS Code 设置|Copy VS Code settings|複製 VS Code 設定|VS Code の設定をコピー|VS Code 설정 복사|Скопировать настройки VS Code|Copiar ajustes de VS Code
pg_notFound|未找到|not found|未找到|見つかりません|없음|не найден|no encontrado
pg_found|已找到|found|已找到|あり|있음|найден|encontrado
pg_noProfile|录制后点击分析，查看哪些过程最耗时。|Record and then analyze to see which procs take the most time.|錄製後點選分析，查看哪些程序最耗時。|記録して分析すると、時間のかかるプロシージャが分かります。|기록한 뒤 분석하면 시간이 오래 걸리는 프로시저를 볼 수 있습니다.|Запишите и нажмите "Разобрать", чтобы увидеть самые долгие процедуры.|Graba y analiza para ver qué procesos tardan más.
pg_analyze|停止并分析|Stop and analyze|停止並分析|停止して分析|중지하고 분석|Остановить и разобрать|Detener y analizar
pg_trace|下载 Chrome 跟踪|Chrome trace|下載 Chrome 追蹤|Chrome トレース|Chrome 추적|Трасса для Chrome|Traza de Chrome
pg_hotOff|已关闭|Off|已關閉|オフ|꺼짐|Выключена|Desactivada
pg_hotOn|已开启，手动重载|On, reload by hand|已開啟，手動重載|オン、手動で再読み込み|켜짐, 수동 리로드|Включена, вручную|Activada, a mano
pg_hotWatch|已开启，监视文件|On, watching files|已開啟，監看檔案|オン、ファイルを監視中|켜짐, 파일 감시 중|Включена, следит за файлами|Activada, vigila los archivos
pg_watched_files|监视的文件|Watched files|監看的檔案|監視中のファイル|감시 중인 파일|Файлов под наблюдением|Archivos vigilados
pg_reload_count|重载次数|Reloads|重載次數|再読み込み|리로드|Перезагрузок|Recargas
pg_failed_reload_count|失败的重载|Failed reloads|失敗的重載|失敗した再読み込み|실패한 리로드|Неудачных|Recargas fallidas
pg_last_reload_ms|上次重载用时|Last reload took|上次重載用時|前回の所要時間|마지막 리로드 시간|Последняя заняла|La última tardó
pg_total_procs_reloaded|重载的过程|Procs reloaded|重載的程序|再読み込みしたプロシージャ|리로드한 프로시저|Процедур обновлено|Procesos recargados
pg_total_assets_reloaded|重载的资源|Assets reloaded|重載的資源|再読み込みしたアセット|리로드한 리소스|Ресурсов обновлено|Recursos recargados
pg_changes|最近更改的文件|Last changed files|最近變更的檔案|最近変更されたファイル|최근 변경된 파일|Последние изменённые файлы|Últimos archivos cambiados
pg_procs|重新编译的过程|Recompiled procs|重新編譯的程序|再コンパイルしたプロシージャ|다시 컴파일한 프로시저|Пересобранные процедуры|Procesos recompilados
pg_errors|错误|Errors|錯誤|エラー|오류|Ошибки|Errores
pg_token|令牌|Token|權杖|トークン|토큰|Токен|Token
pg_tokens|令牌|Tokens|權杖|トークン|토큰|Токены|Tokens
pg_newToken|新令牌|New token|新權杖|新しいトークン|새 토큰|Новый токен|Token nuevo
pg_createToken|创建令牌|Create token|建立權杖|トークンを作成|토큰 만들기|Создать токен|Crear token
pg_role|角色|Role|角色|役割|역할|Роль|Rol
pg_never|从未|never|從未|なし|없음|никогда|nunca
pg_forever|永不过期|never|永不過期|無期限|무기한|бессрочный|nunca
pg_result|结果|Result|結果|結果|결과|Итог|Resultado
pg_name|名称|Name|名稱|名前|이름|Название|Nombre
pg_you|你：{name}，{role}，{servers}|You: {name}, {role}, {servers}|你：{name}，{role}，{servers}|あなた: {name}、{role}、{servers}|나: {name}, {role}, {servers}|Вы: {name}, {role}, {servers}|Tú: {name}, {role}, {servers}
pg_allServers|所有服务器|All servers|所有伺服器|すべてのサーバー|모든 서버|Все серверы|Todos los servidores
pg_allRoles|所有角色|All roles|所有角色|すべての役割|모든 역할|Все роли|Todos los roles
pg_lastUsed|上次使用|Last used|上次使用|最終使用|마지막 사용|Использован|Último uso
pg_expires|到期|Expires|到期|有効期限|만료|Истекает|Caduca
pg_created|创建于|Created|建立於|作成|생성|Создан|Creado
pg_uses|使用次数|Uses|使用次數|使用回数|사용 횟수|Использований|Usos
pg_begins|开头|Begins with|開頭|先頭|시작 부분|Начинается с|Empieza por
pg_day|{n} 天|{n} day|{n} 天|{n} 日|{n}일|{n} день|{n} día
pg_days|{n} 天|{n} days|{n} 天|{n} 日|{n}일|{n} дней|{n} días
pg_ownTime|其他时长|Other time|其他時長|その他|다른 기간|Другой срок|Otro plazo
pg_hours|小时|Hours|小時|時間|시간|Часов|Horas
pg_scopeHint|不选择则可访问所有服务器|Without a choice the token works for all servers|不選擇則可存取所有伺服器|選ばない場合はすべてのサーバーで使えます|선택하지 않으면 모든 서버에서 쓸 수 있습니다|Если не выбрать, токен подойдёт ко всем серверам|Si no eliges ninguno, vale para todos
pg_can_owner|所有权限，包括令牌、机密以及创建和删除服务器|Everything, including tokens, secrets and adding or deleting servers|所有權限，包括權杖、機密以及建立和刪除伺服器|トークン、機密情報、サーバーの追加と削除を含むすべて|토큰, 비밀 값, 서버 추가와 삭제를 포함한 모든 권한|Всё, включая токены, секреты, создание и удаление серверов|Todo, incluidos tokens, secretos y crear o eliminar servidores
pg_can_operator|启动和停止服务器、更新、配置文件、录像、变量，查看日志|Starts and stops servers, updates, configuration files, recordings, variables, reads the audit log|啟動和停止伺服器、更新、設定檔、錄影、變數，查看記錄|サーバーの起動と停止、更新、設定ファイル、記録、変数、監査ログの閲覧|서버 시작과 중지, 업데이트, 설정 파일, 녹화, 변수, 감사 기록 보기|Запуск и остановка серверов, обновления, файлы настроек, записи, переменные, просмотр журнала|Inicia y detiene servidores, actualiza, configura, graba, cambia variables y lee el registro
pg_can_moderator|查看玩家、变量和录像，记录事故|Sees players, variables and recordings, captures incidents|查看玩家、變數和錄影，記錄事故|プレイヤー、変数、記録の閲覧とインシデントの取得|플레이어, 변수, 녹화 보기와 사고 기록|Видит игроков, переменные и записи, снимает инциденты|Ve jugadores, variables y grabaciones, captura incidentes
pg_can_developer|地图和精灵编辑器、热重载、性能分析，只读变量和配置|Map and sprite editors, hot reload, profiler, reads variables and configuration|地圖和精靈編輯器、熱重載、效能分析，唯讀變數和設定|マップとスプライトの編集、ホットリロード、プロファイラー、変数と設定の閲覧|맵과 스프라이트 편집기, 핫 리로드, 프로파일러, 변수와 설정 읽기|Редакторы карт и спрайтов, горячая перезагрузка, профайлер, чтение переменных и настроек|Editores de mapas y sprites, recarga en caliente, perfilador, lee variables y configuración
pg_can_viewer|仅查看服务器、玩家、事故和录像|Only sees servers, players, incidents and recordings|僅查看伺服器、玩家、事故和錄影|サーバー、プレイヤー、インシデント、記録の閲覧のみ|서버, 플레이어, 사고, 녹화 보기만 가능|Только видит серверы, игроков, инциденты и записи|Solo ve servidores, jugadores, incidentes y grabaciones
pg_is_active|有效|Active|有效|有効|사용 중|Действует|Activo
pg_is_revoked|已吊销|Revoked|已撤銷|取り消し済み|취소됨|Отозван|Revocado
pg_is_expired|已过期|Expired|已過期|期限切れ|만료됨|Истёк|Caducado
pg_rotate|更换密钥|Replace secret|更換密鑰|シークレットを交換|비밀 값 교체|Сменить секрет|Cambiar el secreto
pg_revoke|吊销|Revoke|撤銷|取り消す|취소|Отозвать|Revocar
pg_restore|重新启用|Enable again|重新啟用|再び有効にする|다시 사용|Вернуть|Reactivar
pg_remove|删除|Delete|刪除|削除|삭제|Удалить|Eliminar
pg_rotateAsk|更换 {name} 的密钥？旧令牌立即失效。|Replace the secret of {name}? The old token stops working right away.|更換 {name} 的密鑰？舊權杖立即失效。|{name} のシークレットを交換しますか？古いトークンはすぐに使えなくなります。|{name}의 비밀 값을 교체할까요? 이전 토큰은 바로 쓸 수 없게 됩니다.|Сменить секрет {name}? Старый токен сразу перестанет работать.|¿Cambiar el secreto de {name}? El token anterior deja de funcionar al momento.
pg_revokeAsk|吊销 {name}？使用它的人会立即失去访问权限。|Revoke {name}? Whoever uses it loses access right away.|撤銷 {name}？使用它的人會立即失去存取權。|{name} を取り消しますか？使用中の人はすぐにアクセスできなくなります。|{name}을(를) 취소할까요? 사용 중인 사람은 바로 접근할 수 없게 됩니다.|Отозвать {name}? Тот, кто им пользуется, сразу потеряет доступ.|¿Revocar {name}? Quien lo use pierde el acceso al momento.
pg_removeAsk|删除令牌 {name}？此操作无法撤消。|Delete the token {name}? This cannot be undone.|刪除權杖 {name}？此操作無法復原。|トークン {name} を削除しますか？元に戻せません。|{name} 토큰을 삭제할까요? 되돌릴 수 없습니다.|Удалить токен {name}? Это нельзя отменить.|¿Eliminar el token {name}? No se puede deshacer.
pg_once|立即复制，令牌只显示这一次|Copy it now, the token is shown only once|立即複製，權杖只顯示這一次|今すぐコピーしてください。トークンは一度しか表示されません|지금 복사하세요. 토큰은 한 번만 표시됩니다|Скопируйте сейчас, токен показывается один раз|Cópialo ahora, el token se muestra una sola vez
pg_loginLink|登录链接|Login link|登入連結|ログインリンク|로그인 링크|Ссылка для входа|Enlace de acceso
pg_clientHint|在桌面程序中，将此 Studio 的地址和令牌填入远程 Studio。|In the desktop app, enter the address of this Studio and the token under remote Studio.|在桌面程式中，將此 Studio 的位址和權杖填入遠端 Studio。|デスクトップアプリでは、リモート Studio にこの Studio のアドレスとトークンを入力します。|데스크톱 앱에서는 원격 Studio에 이 Studio의 주소와 토큰을 입력하세요.|В приложении введите адрес этой Studio и токен в разделе удалённой Studio.|En la aplicación, escribe la dirección de este Studio y el token en Studio remoto.
pg_noTokens|还没有令牌，只有主令牌有效|No tokens yet, only the master token works|還沒有權杖，只有主權杖有效|トークンはまだありません。マスタートークンだけが有効です|아직 토큰이 없습니다. 마스터 토큰만 작동합니다|Токенов пока нет, работает только главный|Aún no hay tokens, solo funciona el maestro
pg_audit|操作日志|Audit log|操作記錄|監査ログ|감사 기록|Журнал действий|Registro de acciones
pg_noAudit|没有匹配的记录|Nothing found|沒有符合的記錄|該当する記録はありません|일치하는 기록이 없습니다|Записей не найдено|No se encontró nada
pg_findAudit|查找操作|Find an action|尋找操作|操作を検索|작업 찾기|Найти действие|Buscar una acción
pg_time|时间|Time|時間|時刻|시간|Время|Hora
pg_who|人员|Who|人員|実行者|사용자|Кто|Quién
pg_what|操作|Action|操作|操作|작업|Действие|Acción
pg_address|IP|IP|IP|IP|IP|IP|IP
pg_noAccess|你的角色无法查看令牌和日志|Your role cannot see tokens or the audit log|你的角色無法查看權杖和記錄|この役割ではトークンと監査ログを表示できません|현재 역할로는 토큰과 감사 기록을 볼 수 없습니다|Ваша роль не видит токены и журнал|Tu rol no puede ver los tokens ni el registro
pg_accessDemo|演示模式没有令牌|The demo has no tokens|示範模式沒有權杖|デモにはトークンがありません|데모에는 토큰이 없습니다|В демо токенов нет|La demo no tiene tokens
pg_choose|在左侧选择文件|Choose a file on the left|在左側選擇檔案|左側でファイルを選んでください|왼쪽에서 파일을 고르세요|Выберите файл слева|Elige un archivo a la izquierda
pg_properties|属性|Properties|屬性|プロパティ|속성|Свойства|Propiedades
pg_colors|颜色|Colors|顏色|色|색상|Цвета|Colores
pg_random|随机颜色|Random colors|隨機顏色|ランダムな色|무작위 색상|Случайные цвета|Colores al azar
pg_picture|图像|Picture|圖像|画像|그림|Картинка|Imagen
pg_state|状态|Icon state|狀態|アイコンの状態|아이콘 상태|Состояние|Estado del icono
pg_dir|方向|Direction|方向|向き|방향|Направление|Dirección
pg_frame|帧|Frame|影格|フレーム|프레임|Кадр|Fotograma
pg_icon|图标文件|Icon file|圖示檔案|アイコンファイル|아이콘 파일|Файл иконки|Archivo del icono
pg_blend|混合|Blend|混合|合成|혼합|Наложение|Mezcla
pg_dir_1|北|North|北|北|북|Север|Norte
pg_dir_2|南|South|南|南|남|Юг|Sur
pg_dir_4|东|East|東|東|동|Восток|Este
pg_dir_8|西|West|西|西|서|Запад|Oeste
pg_dir_5|东北|Northeast|東北|北東|북동|Северо-восток|Noreste
pg_dir_6|东南|Southeast|東南|南東|남동|Юго-восток|Sureste
pg_dir_9|西北|Northwest|西北|北西|북서|Северо-запад|Noroeste
pg_dir_10|西南|Southwest|西南|南西|남서|Юго-запад|Suroeste
pg_openRegion|在地图编辑器中打开|Open in the map editor|在地圖編輯器中開啟|マップエディターで開く|맵 편집기에서 열기|Открыть в редакторе карт|Abrir en el editor de mapas
pg_tile|地块|Tile|地塊|タイル|타일|Тайл|Casilla
pg_legend|图例|Legend|圖例|凡例|범례|Легенда|Leyenda
pg_templates|从模板创建|Start from a template|從範本建立|テンプレートから作成|템플릿으로 시작|Создать из шаблона|Crear desde una plantilla
pg_port|端口|Port|連接埠|ポート|포트|Порт|Puerto
pg_running|运行中：{n}/{all}，玩家：{players}|running: {n} of {all}, players: {players}|執行中：{n}/{all}，玩家：{players}|稼働中: {n}/{all}、プレイヤー: {players}|실행 중: {n}/{all}, 플레이어: {players}|работает: {n} из {all}, игроков: {players}|en marcha: {n} de {all}, jugadores: {players}`;
