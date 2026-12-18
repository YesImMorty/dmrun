//! Multi-language UI localization (`zh-Hans`, `zh-Hant`, `en`, `ja`, `ko`, `ru`, `es`)
//! for the DMRun Native Desktop Client.

/// Active UI display language synchronized with `AppConfig.locale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLocale {
    ZhHans,
    ZhHant,
    En,
    Ja,
    Ko,
    Ru,
    Es,
}

impl UiLocale {
    /// All 7 supported UI locales in display order.
    pub const ALL: [Self; 7] = [
        Self::ZhHans,
        Self::ZhHant,
        Self::En,
        Self::Ja,
        Self::Ko,
        Self::Ru,
        Self::Es,
    ];

    pub fn from_code(code: &str) -> Self {
        let norm = code.trim().to_ascii_lowercase().replace('_', "-");
        if norm == "zh-hant"
            || norm.starts_with("zh-hant-")
            || norm == "zh-tw"
            || norm == "zh-hk"
            || norm == "zh-mo"
        {
            Self::ZhHant
        } else if norm == "zh" || norm.starts_with("zh-") {
            Self::ZhHans
        } else if norm == "en" || norm.starts_with("en-") {
            Self::En
        } else if norm == "ja" || norm.starts_with("ja-") || norm == "jp" {
            Self::Ja
        } else if norm == "ko" || norm.starts_with("ko-") || norm == "kr" {
            Self::Ko
        } else if norm == "ru" || norm.starts_with("ru-") {
            Self::Ru
        } else if norm == "es" || norm.starts_with("es-") {
            Self::Es
        } else {
            Self::ZhHans
        }
    }

    pub fn as_code(self) -> &'static str {
        match self {
            Self::ZhHans => "zh-Hans",
            Self::ZhHant => "zh-Hant",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::Ru => "ru",
            Self::Es => "es",
        }
    }

    /// Returns true for Chinese locales (`zh-Hans`, `zh-Hant`).
    #[inline]
    pub fn is_zh(self) -> bool {
        matches!(self, Self::ZhHans | Self::ZhHant)
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::ZhHans => Self::ZhHant,
            Self::ZhHant => Self::En,
            Self::En => Self::Ja,
            Self::Ja => Self::Ko,
            Self::Ko => Self::Ru,
            Self::Ru => Self::Es,
            Self::Es => Self::ZhHans,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::ZhHans => "简中",
            Self::ZhHant => "繁中",
            Self::En => "EN",
            Self::Ja => "JA",
            Self::Ko => "KO",
            Self::Ru => "RU",
            Self::Es => "ES",
        }
    }

    pub fn full_label(self) -> &'static str {
        match self {
            Self::ZhHans => "简体中文",
            Self::ZhHant => "繁體中文",
            Self::En => "English",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
            Self::Ru => "Русский",
            Self::Es => "Español",
        }
    }

    /// Prefer a localized label and retain the supplied English for new or dynamic copy.
    #[inline]
    pub fn tr<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        let index = match self {
            Self::ZhHans | Self::ZhHant => return zh,
            Self::En => return en,
            Self::Ja => 0,
            Self::Ko => 1,
            Self::Ru => 2,
            Self::Es => 3,
        };
        label(en).map_or(en, |labels| labels[index])
    }
}

fn label(en: &str) -> Option<[&'static str; 4]> {
    Some(match en {
        "Original" => ["オリジナル", "기본", "Исходное", "Original"],
        "High" => ["高画質", "높음", "Высокое", "Alta"],
        "Ultra" => ["最高画質", "최고", "Ультра", "Ultra"],
        "Custom" => ["カスタム", "사용자 지정", "Своё", "Personalizada"],
        "Performance" => ["性能優先", "성능 우선", "Скорость", "Rendimiento"],
        "Off" => ["オフ", "끄기", "Выкл.", "Desactivado"],
        "Map scaling" => [
            "マップ拡大縮小",
            "지도 크기 조절",
            "Масштаб карты",
            "Escala del mapa",
        ],
        "Fit" => ["画面に合わせる", "맞춤", "Вписать", "Ajustar"],
        "Pixel" => ["ピクセル", "픽셀", "Пиксели", "Píxel"],
        "Integer" => ["整数倍", "정수 배율", "Целый", "Entera"],
        "Stretch" => ["引き伸ばす", "늘이기", "Растянуть", "Estirar"],
        "Subtle" => ["弱", "약하게", "Слабое", "Leve"],
        "Medium" => ["中", "중간", "Среднее", "Medio"],
        "Bloom" => ["光彩", "블룸", "Свечение", "Resplandor"],
        "Tone mapping" => [
            "トーンマッピング",
            "톤 매핑",
            "Тональная коррекция",
            "Mapeo de tonos",
        ],
        "Sharp bilinear" => [
            "シャープバイリニア",
            "선명한 쌍선형",
            "Чёткий билинейный",
            "Bilineal nítido",
        ],
        "xBR-Lite" => ["xBR-Lite", "xBR-Lite", "xBR-Lite", "xBR-Lite"],
        "SMAA" => ["SMAA", "SMAA", "SMAA", "SMAA"],
        "ACES Filmic" => [
            "ACES フィルミック",
            "ACES 필름",
            "ACES (кино)",
            "ACES fílmico",
        ],
        "CAS Sharpening" => [
            "CAS シャープ化",
            "CAS 선명화",
            "Резкость CAS",
            "Nitidez CAS",
        ],
        "GI Intensity" => [
            "GI 強度",
            "전역 조명 강도",
            "Интенсивность GI",
            "Intensidad de GI",
        ],
        "Round replay" => [
            "ラウンドリプレイ",
            "라운드 리플레이",
            "Повтор раунда",
            "Repetición de ronda",
        ],
        "Round replays" => [
            "ラウンドリプレイ",
            "라운드 리플레이",
            "Повторы раундов",
            "Repeticiones de ronda",
        ],
        "POV clips" => [
            "POV クリップ",
            "POV 클립",
            "POV-клипы",
            "Clips POV",
        ],
        "Record POV · 3 min / 32 MiB" => [
            "POV 録画 · 3 分 / 32 MiB",
            "POV 녹화 · 3분 / 32 MiB",
            "Запись POV · 3 мин / 32 МиБ",
            "Grabar POV · 3 min / 32 MiB",
        ],
        "Save clip (.dmrec) · F9" => [
            "クリップを保存 (.dmrec) · F9",
            "클립 저장 (.dmrec) · F9",
            "Сохранить клип (.dmrec) · F9",
            "Guardar clip (.dmrec) · F9",
        ],
        "Open a .dmrec path, a replay URL, or enter a server address" => [
            ".dmrec パス、リプレイ URL、またはサーバーアドレスを入力",
            ".dmrec 경로, 리플레이 URL 또는 서버 주소를 입력하세요",
            "Укажите путь к .dmrec, URL повтора или адрес сервера",
            "Introduce una ruta .dmrec, URL de repetición o dirección del servidor",
        ],
        "Optional asset server for local rounds" => [
            "任意：ローカル再生用のアセットサーバー",
            "선택 사항: 로컬 재생용 에셋 서버",
            "Необязательно: сервер ассетов для локальных записей",
            "Opcional: servidor de recursos para rondas locales",
        ],
        "Local clips" => [
            "ローカルクリップ",
            "로컬 클립",
            "Локальные клипы",
            "Clips locales",
        ],
        "Server rounds" => [
            "サーバーアーカイブ",
            "서버 라운드",
            "Архивы сервера",
            "Rondas del servidor",
        ],
        "Open" => ["開く", "열기", "Открыть", "Abrir"],
        "Tick" => ["ティック", "틱", "Тик", "Tick"],
        "Play" => ["再生", "재생", "Воспроизвести", "Reproducir"],
        "Pause" => ["一時停止", "일시정지", "Пауза", "Pausar"],
        "Follow mob" => [
            "キャラクター追尾",
            "캐릭터 추적",
            "Следовать за мобом",
            "Seguir personaje",
        ],
        "Free camera" => [
            "フリーカメラ",
            "자유 카메라",
            "Свободная камера",
            "Cámara libre",
        ],
        "WASD / drag" => [
            "WASD / ドラッグ",
            "WASD / 드래그",
            "WASD / перетаскивание",
            "WASD / arrastrar",
        ],
        "Replay" => ["リプレイ", "리플레이", "Повтор", "Repetición"],
        "Opening replay…" => [
            "リプレイを開いています…",
            "리플레이를 여는 중…",
            "Открытие повтора…",
            "Abriendo repetición…",
        ],
        "Enter a DMRun server address" => [
            "DMRun サーバーアドレスを入力してください",
            "DMRun 서버 주소를 입력하세요",
            "Введите адрес сервера DMRun",
            "Introduce una dirección de servidor DMRun",
        ],
        "POV recording is off or busy" => [
            "POV 録画がオフか処理中です",
            "POV 녹화가 꺼져 있거나 처리 중입니다",
            "Запись POV выключена или занята",
            "La grabación POV está desactivada u ocupada",
        ],
        "Choose a .dmrec file or replay URL" => [
            ".dmrec ファイルまたはリプレイ URL を選択してください",
            ".dmrec 파일 또는 리플레이 URL을 선택하세요",
            "Выберите файл .dmrec или URL повтора",
            "Elige un archivo .dmrec o una URL de repetición",
        ],
        "No asset server in archive. Reopen with the original server address to load sprites and audio." => [
            "アーカイブにアセットサーバー情報がありません。元のサーバーアドレスを指定して開き直すとスプライトと音声を読み込めます。",
            "아카이브에 에셋 서버 정보가 없습니다. 원래 서버 주소와 함께 다시 열면 스프라이트와 오디오를 불러올 수 있습니다.",
            "В архиве нет адреса сервера ассетов. Откройте повтор снова, указав адрес исходного сервера, чтобы загрузить спрайты и звуки.",
            "El archivo no incluye servidor de recursos. Ábrelo de nuevo con la dirección del servidor original para cargar sprites y audio.",
        ],
        "UI scale" => return label("UI Scale"),
        "Movement prediction" => return label("Movement Prediction"),
        "Language" => ["言語", "언어", "Язык", "Idioma"],
        "Language · 中文" => ["言語", "언어", "Язык", "Idioma"],
        "Game Settings" => [
            "ゲーム設定",
            "게임 설정",
            "Настройки игры",
            "Ajustes del juego",
        ],
        "Settings & Telemetry" => [
            "設定と統計",
            "설정 및 통계",
            "Настройки и статистика",
            "Ajustes y estadísticas",
        ],
        "Quick settings" => [
            "クイック設定",
            "빠른 설정",
            "Быстрые настройки",
            "Ajustes rápidos",
        ],
        "All settings" => [
            "すべての設定",
            "모든 설정",
            "Все настройки",
            "Todos los ajustes",
        ],
        "System & General" => [
            "システムと一般",
            "시스템 및 일반",
            "Система и общие настройки",
            "Sistema y general",
        ],
        "System" => ["システム", "시스템", "Система", "Sistema"],
        "Graphics & audio" => [
            "グラフィックと音声",
            "그래픽 및 오디오",
            "Графика и звук",
            "Gráficos y sonido",
        ],
        "Graphics preset" => [
            "画質設定",
            "그래픽 프리셋",
            "Профиль графики",
            "Calidad gráfica",
        ],
        "Advanced graphics" => [
            "詳細な描画設定",
            "고급 그래픽",
            "Дополнительная графика",
            "Gráficos avanzados",
        ],
        "Renderer & Network" => [
            "描画とネットワーク",
            "렌더링 및 네트워크",
            "Графика и сеть",
            "Renderizado y red",
        ],
        "GPU Preference" => ["GPU 設定", "GPU 설정", "Выбор GPU", "Preferencia de GPU"],
        "High Performance (dGPU)" => [
            "高性能 (dGPU)",
            "고성능 (dGPU)",
            "Высокая производительность (dGPU)",
            "Alto rendimiento (dGPU)",
        ],
        "Low Power (iGPU)" => [
            "省電力 (iGPU)",
            "절전 (iGPU)",
            "Энергосбережение (iGPU)",
            "Ahorro de energía (iGPU)",
        ],
        "Vertical Sync" => [
            "垂直同期",
            "수직 동기화",
            "Вертикальная синхронизация",
            "Sincronización vertical",
        ],
        "Resolution Scale" => [
            "解像度スケール",
            "해상도 배율",
            "Масштаб разрешения",
            "Escala de resolución",
        ],
        "Anti-Aliasing" => [
            "アンチエイリアス",
            "안티앨리어싱",
            "Сглаживание",
            "Suavizado",
        ],
        "Smooth lighting" => [
            "滑らかな照明",
            "부드러운 조명",
            "Плавное освещение",
            "Iluminación suave",
        ],
        "Smooth Movement" => [
            "滑らかな移動",
            "부드러운 이동",
            "Плавное движение",
            "Movimiento suave",
        ],
        "Movement Prediction" => [
            "移動予測",
            "이동 예측",
            "Прогноз движения",
            "Predicción de movimiento",
        ],
        "Global Illumination" => [
            "大域照明",
            "전역 조명",
            "Глобальное освещение",
            "Iluminación global",
        ],
        "Global illumination (GI)" => [
            "大域照明 (GI)",
            "전역 조명 (GI)",
            "Глобальное освещение (GI)",
            "Iluminación global (GI)",
        ],
        "Reduce Plane Filters" => [
            "プレーンフィルターを削減",
            "평면 필터 줄이기",
            "Упростить фильтры слоёв",
            "Reducir filtros de plano",
        ],
        "Soft Ray Shadows" => [
            "柔らかい影",
            "부드러운 그림자",
            "Мягкие тени",
            "Sombras suaves",
        ],
        "FPS Limit" => ["FPS 制限", "FPS 제한", "Ограничение FPS", "Límite de FPS"],
        "Unlimited" => ["無制限", "무제한", "Без ограничений", "Sin límite"],
        "Match Display Refresh" => [
            "画面の更新頻度に合わせる",
            "화면 주사율에 맞춤",
            "По частоте монитора",
            "Igualar al monitor",
        ],
        "Auto" => ["自動", "자동", "Авто", "Automático"],
        "Theme" => ["テーマ", "테마", "Тема", "Tema"],
        "Dark" => ["ダーク", "어둡게", "Тёмная", "Oscuro"],
        "Light" => ["ライト", "밝게", "Светлая", "Claro"],
        "UI Scale" => [
            "UI スケール",
            "UI 배율",
            "Масштаб интерфейса",
            "Escala de interfaz",
        ],
        "Developer Mode" => [
            "開発者モード",
            "개발자 모드",
            "Режим разработчика",
            "Modo de desarrollador",
        ],
        "Master" => ["全体音量", "주 음량", "Общая громкость", "Volumen general"],
        "Music" => ["音楽", "음악", "Музыка", "Música"],
        "Ambience" => ["環境音", "환경음", "Звуки окружения", "Ambiente"],
        "SFX" => ["効果音", "효과음", "Звуковые эффекты", "Efectos"],
        "Mute All" => [
            "すべて消音",
            "모두 음소거",
            "Отключить звук",
            "Silenciar todo",
        ],
        "Spatial Audio" => ["立体音響", "공간 음향", "Объёмный звук", "Sonido espacial"],
        "Wall Occlusion" => [
            "壁による遮音",
            "벽 차음",
            "Заглушение стенами",
            "Oclusión por paredes",
        ],
        "Hallway Reverb" => [
            "廊下の反響",
            "복도 잔향",
            "Эхо в коридорах",
            "Reverberación en pasillos",
        ],
        "Restore defaults" => [
            "初期設定に戻す",
            "기본값 복원",
            "Сбросить настройки",
            "Restaurar valores",
        ],
        "Quit" => ["終了", "종료", "Выйти", "Salir"],
        "Close" => ["閉じる", "닫기", "Закрыть", "Cerrar"],
        "Cancel" => ["キャンセル", "취소", "Отмена", "Cancelar"],
        "Remove" => ["削除", "삭제", "Удалить", "Eliminar"],
        "Refresh" => ["更新", "새로 고침", "Обновить", "Actualizar"],
        "Resume" => ["再開", "계속", "Продолжить", "Continuar"],
        "Submit" => ["送信", "제출", "Отправить", "Enviar"],
        "Send" => ["送信", "보내기", "Отправить", "Enviar"],
        "Verify" => ["確認", "확인", "Проверить", "Verificar"],
        "Chat" => ["チャット", "채팅", "Чат", "Chat"],
        "Status" => ["状態", "상태", "Статус", "Estado"],
        "Verbs" => ["アクション", "행동", "Действия", "Acciones"],
        "Whisper" => ["ささやく", "속삭이기", "Шептать", "Susurrar"],
        "Say" => ["話す", "말하기", "Сказать", "Hablar"],
        "No matching verbs" => [
            "一致する操作がありません",
            "일치하는 행동 없음",
            "Нет подходящих действий",
            "No hay acciones coincidentes",
        ],
        "Search verbs or categories..." => [
            "操作や分類を検索…",
            "행동 또는 분류 검색…",
            "Поиск действий или категорий…",
            "Buscar acciones o categorías…",
        ],
        "Launcher" => ["ランチャー", "런처", "Запуск", "Inicio"],
        "Station browser" => [
            "ステーション一覧",
            "정거장 목록",
            "Список станций",
            "Lista de estaciones",
        ],
        "Station directory" => [
            "ステーション案内",
            "정거장 디렉터리",
            "Каталог станций",
            "Directorio de estaciones",
        ],
        "Browse stations" => [
            "ステーションを探す",
            "정거장 찾기",
            "Обзор станций",
            "Explorar estaciones",
        ],
        "Choose a station" => [
            "ステーションを選択",
            "정거장 선택",
            "Выберите станцию",
            "Elige una estación",
        ],
        "Add station" => [
            "ステーションを追加",
            "정거장 추가",
            "Добавить станцию",
            "Añadir estación",
        ],
        "Enter Station" => [
            "ステーションに入る",
            "정거장 입장",
            "Войти на станцию",
            "Entrar en la estación",
        ],
        "Station name" => [
            "ステーション名",
            "정거장 이름",
            "Название станции",
            "Nombre de la estación",
        ],
        "Server address" => [
            "サーバーアドレス",
            "서버 주소",
            "Адрес сервера",
            "Dirección del servidor",
        ],
        "Connect" => ["接続", "연결", "Подключиться", "Conectar"],
        "Direct connect" => [
            "直接接続",
            "직접 연결",
            "Прямое подключение",
            "Conexión directa",
        ],
        "Quick connect" => [
            "クイック接続",
            "빠른 연결",
            "Быстрое подключение",
            "Conexión rápida",
        ],
        "Recent connections" => [
            "最近の接続",
            "최근 연결",
            "Недавние подключения",
            "Conexiones recientes",
        ],
        "Reconnect" => ["再接続", "다시 연결", "Переподключиться", "Reconectar"],
        "Reconnecting" => [
            "再接続中",
            "다시 연결 중",
            "Переподключение",
            "Reconectando",
        ],
        "Online" => ["オンライン", "온라인", "В сети", "En línea"],
        "Offline" => ["オフライン", "오프라인", "Не в сети", "Sin conexión"],
        "Failed" => ["失敗", "실패", "Ошибка", "Error"],
        "Saved" => ["保存済み", "저장됨", "Сохранено", "Guardado"],
        "players" => ["プレイヤー", "플레이어", "игроков", "jugadores"],
        "Rules" => ["ルール", "규칙", "Правила", "Reglas"],
        "Lobby" => ["ロビー", "로비", "Лобби", "Sala"],
        "Sign in" => ["ログイン", "로그인", "Войти", "Iniciar sesión"],
        "Sign out" => [
            "ログアウト",
            "로그아웃",
            "Выйти из аккаунта",
            "Cerrar sesión",
        ],
        "Email Address" => [
            "メールアドレス",
            "이메일 주소",
            "Адрес почты",
            "Correo electrónico",
        ],
        "Password" => ["パスワード", "비밀번호", "Пароль", "Contraseña"],
        "Send Code" => [
            "コードを送信",
            "코드 보내기",
            "Отправить код",
            "Enviar código",
        ],
        "Reset Password" => [
            "パスワードを再設定",
            "비밀번호 재설정",
            "Сбросить пароль",
            "Restablecer contraseña",
        ],
        "Please enter a valid email." => [
            "有効なメールアドレスを入力してください。",
            "유효한 이메일을 입력하세요.",
            "Введите верный адрес почты.",
            "Introduce un correo válido.",
        ],
        "Please enter your password." => [
            "パスワードを入力してください。",
            "비밀번호를 입력하세요.",
            "Введите пароль.",
            "Introduce tu contraseña.",
        ],
        "Invalid email or password. Please check and try again." => [
            "メールアドレスまたはパスワードが違います。",
            "이메일 또는 비밀번호가 틀렸습니다.",
            "Неверная почта или пароль.",
            "Correo o contraseña incorrectos.",
        ],
        "Verification code is invalid or expired. Please request a new code." => [
            "コードが無効か期限切れです。再発行してください。",
            "코드가 유효하지 않거나 만료되었습니다. 새 코드를 요청하세요.",
            "Код недействителен или истёк. Запросите новый.",
            "El código no es válido o ha caducado. Solicita otro.",
        ],
        "Password is too short. Please use at least 8 characters." => [
            "8文字以上のパスワードを入力してください。",
            "비밀번호는 8자 이상이어야 합니다.",
            "Пароль должен содержать не менее 8 символов.",
            "La contraseña debe tener al menos 8 caracteres.",
        ],
        "Too many attempts. Please wait 60 seconds and try again." => [
            "60秒後にもう一度お試しください。",
            "60초 후에 다시 시도하세요.",
            "Повторите попытку через 60 секунд.",
            "Vuelve a intentarlo en 60 segundos.",
        ],
        "Your session has expired or is missing. Please sign in again." => [
            "再度ログインしてください。",
            "다시 로그인하세요.",
            "Сеанс истёк. Войдите снова.",
            "La sesión ha caducado. Vuelve a iniciar sesión.",
        ],
        "You are banned from this station." => [
            "このステーションへの接続は禁止されています。",
            "이 정거장에서 차단되었습니다.",
            "Вам запрещён доступ на эту станцию.",
            "Se te ha prohibido el acceso a esta estación.",
        ],
        "Could not reach the server authentication endpoint. Check your network connection." => [
            "認証サーバーに接続できません。ネットワークを確認してください。",
            "인증 서버에 연결할 수 없습니다. 네트워크를 확인하세요.",
            "Сервер авторизации недоступен. Проверьте сеть.",
            "No se pudo conectar al servidor de autenticación. Comprueba la red.",
        ],
        _ => return None,
    })
}

#[test]
fn translated_settings_and_login_errors() {
    for (locale, expected) in [
        (UiLocale::Ja, "言語"),
        (UiLocale::Ko, "언어"),
        (UiLocale::Ru, "Язык"),
        (UiLocale::Es, "Idioma"),
    ] {
        assert_eq!(locale.tr("语言", "Language"), expected);
        assert_ne!(
            localize_auth_error(locale, "invalid_credentials"),
            localize_auth_error(UiLocale::En, "invalid_credentials")
        );
    }
}

/// Translate DMRun server `/auth/*` error codes and HTTP errors into clear user-facing copy.
pub fn localize_auth_error(locale: UiLocale, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let code = if lower.contains("invalid_code") {
        Some(locale.tr(
            "验证码无效或已过期，请重新获取验证码。",
            "Verification code is invalid or expired. Please request a new code.",
        ))
    } else if lower.contains("invalid_credentials") {
        Some(locale.tr(
            "邮箱或密码错误，请检查后重试。",
            "Invalid email or password. Please check and try again.",
        ))
    } else if lower.contains("weak_password") {
        Some(locale.tr(
            "密码强度不足，请至少输入 8 位字符。",
            "Password is too short. Please use at least 8 characters.",
        ))
    } else if lower.contains("invalid_key") {
        Some(locale.tr(
            "游戏名 / ckey 格式无效（限 1-24 位字母、数字、空格、短横线或下划线，且不可为 guest）。",
            "Invalid game name / ckey (1-24 letters, digits, spaces, hyphens or underscores; cannot start with guest).",
        ))
    } else if lower.contains("account_unavailable") {
        Some(locale.tr(
            "该邮箱或游戏名已被占用或属于保留账号。若您已注册过，请切换「邮箱登录」或通过社区 SSO 登录。",
            "This email or game name is already taken or reserved. Try signing in or using community SSO.",
        ))
    } else if lower.contains("rate_limited") {
        Some(locale.tr(
            "请求过于频繁，请等待 60 秒后再试。",
            "Too many attempts. Please wait 60 seconds and try again.",
        ))
    } else if lower.contains("mail_unavailable") {
        Some(locale.tr(
            "服务器邮件发送服务暂时不可用，请稍后重试或使用社区 SSO 登录。",
            "Server email delivery is temporarily unavailable. Try again later or use community SSO.",
        ))
    } else if lower.contains("storage_unavailable") {
        Some(locale.tr(
            "服务器账号存储暂时不可用，请稍后重试。",
            "Account storage is temporarily unavailable. Please retry.",
        ))
    } else if lower.contains("invalid_input") {
        Some(locale.tr(
            "提交信息格式有误，请检查邮箱地址、6 位验证码、游戏名与密码。",
            "Invalid input. Please check your email, 6-digit code, game name, and password.",
        ))
    } else if lower.contains("session_expired") {
        Some(locale.tr(
            "登录凭证已过期或未登录，请重新登录账号。",
            "Your session has expired or is missing. Please sign in again.",
        ))
    } else if lower.contains("world_ban") {
        Some(locale.tr(
            "您已被该空间站禁止接入。",
            "You are banned from this station.",
        ))
    } else if lower.contains("invalid_setup_token") {
        Some(locale.tr(
            "邮箱验证已过期，请重新获取验证码。",
            "Email verification expired. Please request a new code.",
        ))
    } else if lower.contains("profile_already_completed") {
        Some(locale.tr(
            "该账号已设置过游戏名，请直接重新登录。",
            "This account already has a game name. Please sign in again.",
        ))
    } else if lower.contains("email_required") {
        Some(locale.tr(
            "请先绑定已验证的邮箱后再设置密码。",
            "Please bind a verified email before setting a password.",
        ))
    } else if lower.contains("taken") {
        Some(locale.tr(
            "该游戏名已被占用，请更换游戏名或使用原凭证登录。",
            "This game name is already in use. Choose another name or sign in with your existing token.",
        ))
    } else if lower.contains("network error") || lower.contains("failed:") {
        Some(locale.tr(
            "无法连接到服务器账号接口，请检查网络或代理设置。",
            "Could not reach the server authentication endpoint. Check your network connection.",
        ))
    } else {
        None
    };

    match code {
        Some(friendly) => friendly.to_string(),
        None => raw.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_locales_roundtrip_labels_and_fallback_translations() {
        let cases = [
            (
                "zh-Hans",
                UiLocale::ZhHans,
                "zh-Hans",
                "简中",
                "简体中文",
                true,
            ),
            (
                "zh-Hant",
                UiLocale::ZhHant,
                "zh-Hant",
                "繁中",
                "繁體中文",
                true,
            ),
            (
                "zh-TW",
                UiLocale::ZhHant,
                "zh-Hant",
                "繁中",
                "繁體中文",
                true,
            ),
            (
                "zh_HK",
                UiLocale::ZhHant,
                "zh-Hant",
                "繁中",
                "繁體中文",
                true,
            ),
            ("en", UiLocale::En, "en", "EN", "English", false),
            ("en-US", UiLocale::En, "en", "EN", "English", false),
            ("ja", UiLocale::Ja, "ja", "JA", "日本語", false),
            ("ja-JP", UiLocale::Ja, "ja", "JA", "日本語", false),
            ("ko", UiLocale::Ko, "ko", "KO", "한국어", false),
            ("ko-KR", UiLocale::Ko, "ko", "KO", "한국어", false),
            ("ru", UiLocale::Ru, "ru", "RU", "Русский", false),
            ("ru-RU", UiLocale::Ru, "ru", "RU", "Русский", false),
            ("es", UiLocale::Es, "es", "ES", "Español", false),
            ("es-419", UiLocale::Es, "es", "ES", "Español", false),
        ];

        for (raw, expected, code, short, full, is_zh) in cases {
            let parsed = UiLocale::from_code(raw);
            assert_eq!(parsed, expected, "raw={raw}");
            assert_eq!(parsed.as_code(), code);
            assert_eq!(parsed.short_label(), short);
            assert_eq!(parsed.full_label(), full);
            assert_eq!(parsed.is_zh(), is_zh);
            assert_eq!(
                parsed.tr("中文", "English"),
                if is_zh { "中文" } else { "English" }
            );
        }

        // Cycling toggle covers all 7 locales and returns to ZhHans.
        let mut cur = UiLocale::ZhHans;
        let mut seen = Vec::new();
        for _ in 0..UiLocale::ALL.len() {
            seen.push(cur);
            cur = cur.toggle();
        }
        assert_eq!(seen, UiLocale::ALL.to_vec());
        assert_eq!(cur, UiLocale::ZhHans);
    }
}
