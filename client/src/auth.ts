import { reloadGamePage } from './exit-confirmation.js';
// Email sessions are scoped to the server mount. A bridge and a second world
// hosted under another path on the same origin have separate credentials.
import { serverPath } from './server-path.js';
import { normalizeLocale, resolveLocaleDict, type Locale } from './i18n-locales.js';
import {
  clearDesktopSso, getDesktopSso, initLoginBackdrop, onLocaleChange, store,
  takeDesktopSsoInitialAction, takeFeedbackReturn, takeHubPassportHandoff,
  type DesktopSsoRequest,
} from './shell.js';

type FeedbackConfig = { enabled: true; entry_url: string; login_url: string; label: string; label_en?: string };
type PassportHubConfig = {
  enabled: boolean;
  issuer?: string | null;
  url?: string | null;
  ckey_policy?: 'namespace' | 'plain';
  ckey_suffix?: string | null;
};
type HubPassportClaims = {
  iss?: string;
  sub?: string;
  key?: string;
  ckey?: string;
  namespace?: string;
  email?: string | null;
  email_verified?: boolean;
  byond_ckey?: string | null;
  byond_display_key?: string | null;
  byond_verified?: boolean;
  has_dmrun_account?: boolean;
  has_password?: boolean;
  iat?: number;
  exp?: number;
};
type StoredHubPassport = {
  passport: string;
  hubOrigin: string;
  claims: HubPassportClaims;
};
type Config = {
  mode: 'legacy' | 'email' | 'email-verify' | 'pubkey'; byond_native_enabled: boolean; byond_port: number | null;
  mail_enabled: boolean; pubkey_auth?: boolean; sso?: FeedbackConfig | { enabled: false };
  passport_hub?: PassportHubConfig | null;
};
type Account = { email_verified: boolean; key: string; ckey: string; email: string | null; byond_ckey: string | null };
type Session = Account & { session_token: string };
type Tab = 'login' | 'register' | 'byond' | 'reset';
export type AuthNav = {
  assign?: (url: string) => void;
  replace?: (url: string) => void;
  pollIntervalMs?: number;
};

const AUTH_DICTS = {
  'zh-Hans': {
    login: '邮箱登录',
    register: '邮箱注册',
    byond: 'BYOND 登录',
    email: '邮箱',
    password: '密码',
    key: '游戏名 / ckey',
    keyHint: '最多 24 个字符，可用英文字母、数字、空格、短横线和下划线。',
    new_password: '新密码（至少 8 个字符）',
    code: '邮箱验证码',
    ticket: 'DreamSeeker 登录码',
    send: '发送验证码',
    sent: '如邮箱符合条件，验证码将在 15 分钟内有效。',
    forgot: '忘记密码？',
    reset: '重置密码',
    changed: '密码已重置，请重新登录。',
    byondSteps: '用原版 DreamSeeker 打开下方地址，在命令栏输入 .weblogin，然后在此兑换登录码。',
    redeem: '兑换并进入游戏',
    account: '账号',
    close: '关闭',
    link: '绑定原版 BYOND 账号 / 继承旧 ckey',
    linkSteps: '请用自己的 BYOND 账号连接，输入以下命令。绑定码 10 分钟内有效。',
    linkHint: '已用邮箱注册？先用邮箱登录，再到「账号」绑定原 ckey。',
    logout: '退出登录',
    change: '更改密码',
    attach: '绑定邮箱',
    verify: '验证找回密码的邮箱',
    linked: '已验证的 BYOND 账号',
    invalid_input: '请检查填写的信息。',
    invalid_key: '请输入有效的游戏名。',
    weak_password: '密码至少需要 8 个字符。',
    invalid_code: '验证码无效或已过期。',
    invalid_credentials: '凭据无效，请重新登录。',
    account_unavailable: '邮箱或游戏名已被使用或保留。',
    rate_limited: '请求过于频繁，请稍后再试。',
    mail_unavailable: '暂时无法发送邮件。',
    unavailable: '无法连接账号服务，请重试。',
    feedback_login: '使用{provider}账号一键登录',
    feedback_hint: '已验证的游戏 ckey 可直接登录，继续使用原有角色和游戏数据。',
    feedback_open: '打开{provider}',
    provider_fallback: '社区账号',
    not_logged_in: '请先登录{provider}，再回来一键登录。',
    ckey_unverified: '请先在{provider}绑定并验证游戏 ckey。',
    banned: '该{provider}账号已被封禁。',
    ckey_conflict: '此游戏 ckey 已绑定到其他账号。请使用原账号登录。',
    upstream_error: '暂时无法通过{provider}登录，请稍后再试。',
    sso_expired: '一键登录链接已失效，请重新点击{provider}登录。',
    desktop_sso_hint: '登录完成后将自动返回 DMRun 原生客户端（不会进入网页版游戏）',
    desktop_handoff_title: '已登录 DMRun 原生客户端',
    desktop_handoff_subtitle: '账号 {key} 认证成功，正在返回原生客户端… 完成后可安全关闭此标签页。',
    desktop_handoff_return: '立即返回原生客户端',
    desktop_handoff_copy: '复制登录凭证',
    desktop_handoff_copied: '已复制登录凭证',
    desktop_handoff_copy_failed: '无法访问剪贴板，请手动复制下方凭证。',
    desktop_handoff_web: '仍要在浏览器中游玩',
    desktop_handoff_switch: '退出此网页会话并切换账号',
    pubkey_notice: '此服务器使用密钥登录（支持 DMRun 原生客户端）；浏览器端可使用社区账号或 BYOND 登录。',
    pubkey_only_notice: '此服务器仅支持密钥登录，请使用 DMRun 原生客户端连接。',
    byond_oneclick: 'BYOND 一键登录',
    byond_oneclick_hint: '登录后即可直接游玩并继承原 BYOND ckey，支持随时绑定 DMRun 账号。',
    hub_login: '使用 DMRun Hub 账号同步登录',
    byond_oneclick_waiting: '正在等待 DreamSeeker 完成 BYOND 认证…',
    byond_oneclick_reopen: '重新打开 DreamSeeker',
    byond_oneclick_cancel: '取消',
    byond_oneclick_copy_addr: '复制地址',
    byond_oneclick_copied: '已复制',
    byond_oneclick_fallback_hint: '如果只弹出了空白的蓝色 BYOND 窗口（未弹出 DreamSeeker）：请打开 BYOND / DreamSeeker → 按 Ctrl+O（Open）→ 粘贴上方地址连接；连接后把聊天栏显示的 8 位验证码粘贴到下方即可完成登录。',
    byond_oneclick_fallback_ph: '8 位备用登录码',
    byond_oneclick_fallback_btn: '兑换并进入游戏',
    byond_oneclick_expired: 'BYOND 认证会话已过期，请重试。',
    bind_dmrun: '绑定 DMRun 账号',
    bind_dmrun_hint: '绑定邮箱和密码后，可在任意设备使用 DMRun 账号登录。',
    bind_dmrun_key: 'DMRun 用户名（可选）',
    bind_dmrun_done: '已绑定 DMRun 账号',
    bind_dmrun_submit: '确认绑定',
    email_taken: '该邮箱已被使用。',
    ckey_taken: '该游戏名已被使用。',
    byond_conflict: '此 BYOND 账号已绑定到其他账号。',
    otp_hint: 'DMRun 全局账号：输入邮箱获取 6 位验证码即可一键登录或自动注册，新账号进入后再填写游戏名。',
    otp_submit: '一键登录 / 注册',
    use_password: '已设置密码？使用密码登录',
    use_otp: '改用邮箱验证码登录',
    setup_title: '设置你的游戏名',
    setup_hint: '邮箱 {email} 已验证！填一个游戏名即可进入游戏，密码可留空以后再设。',
    setup_password: '设置密码（可选，至少 8 个字符，方便下次登录）',
    setup_submit: '完成并进入游戏',
    setup_cancel: '更换邮箱',
    set_password: '设置密码',
    set_password_done: '密码已保存，后续也可使用邮箱和密码登录。',
    invalid_setup_token: '验证已过期，请重新发送邮箱验证码。',
    profile_already_completed: '该账号已设置过游戏名，请直接登录。',
  },
  en: {
    login: 'Sign in',
    register: 'Register',
    byond: 'BYOND login',
    email: 'Email',
    password: 'Password',
    key: 'Game name / ckey',
    keyHint: 'Use up to 24 letters, digits, spaces, hyphens or underscores.',
    new_password: 'New password (8+ characters)',
    code: 'Email verification code',
    ticket: 'DreamSeeker login code',
    send: 'Send code',
    sent: 'If the address is eligible, the code is valid for 15 minutes.',
    forgot: 'Forgot password?',
    reset: 'Reset password',
    changed: 'Password reset. Sign in with your new password.',
    byondSteps: 'Open this address in DreamSeeker, enter .weblogin in the command bar, then redeem the code here.',
    redeem: 'Redeem and play',
    account: 'Account',
    close: 'Close',
    link: 'Link BYOND account / inherit old ckey',
    linkSteps: 'Connect with your own BYOND account and enter this command within 10 minutes.',
    linkHint: 'Already registered by email? Sign in by email and link your old ckey under Account.',
    logout: 'Sign out',
    change: 'Change password',
    attach: 'Add an email',
    verify: 'Verify recovery email',
    linked: 'Verified BYOND account',
    invalid_input: 'Check the information you entered.',
    invalid_key: 'Enter a valid game name.',
    weak_password: 'Use a password with at least 8 characters.',
    invalid_code: 'The code is invalid or expired.',
    invalid_credentials: 'Invalid credentials. Please sign in again.',
    account_unavailable: 'The email or game name is taken or reserved.',
    rate_limited: 'Too many attempts. Try again later.',
    mail_unavailable: 'Email delivery is unavailable.',
    unavailable: 'Account service unavailable. Please retry.',
    feedback_login: 'Sign in with {provider}',
    feedback_hint: 'Sign in with your verified ckey to keep your existing characters and game data.',
    feedback_open: 'Open {provider}',
    provider_fallback: 'SSO',
    not_logged_in: 'Sign in to {provider} first, then return here to try again.',
    ckey_unverified: 'Link and verify your game ckey in {provider} first.',
    banned: 'This {provider} account is banned.',
    ckey_conflict: 'This ckey belongs to another account. Sign in with the account that already owns it.',
    upstream_error: '{provider} sign-in is temporarily unavailable. Please try again later.',
    sso_expired: 'This sign-in link expired or was already used. Start {provider} sign-in again.',
    desktop_sso_hint: 'After signing in, you will return automatically to the DMRun native client.',
    desktop_handoff_title: 'Signed in to DMRun Native Client',
    desktop_handoff_subtitle: 'Account {key} verified. Returning to the native client… You can safely close this tab when done.',
    desktop_handoff_return: 'Return to Native Client',
    desktop_handoff_copy: 'Copy Session Token',
    desktop_handoff_copied: 'Session token copied',
    desktop_handoff_copy_failed: 'Clipboard unavailable. Copy the token below manually.',
    desktop_handoff_web: 'Continue in browser instead',
    desktop_handoff_switch: 'Sign out & switch account',
    pubkey_notice: 'This server uses keypair sign-in (DMRun native client). In the browser, use Community SSO or BYOND if available.',
    pubkey_only_notice: 'This server requires keypair sign-in. Please connect with the DMRun native client.',
    byond_oneclick: 'BYOND One-Click Sign In',
    byond_oneclick_hint: 'Play immediately with your original BYOND ckey, and optionally bind a DMRun account anytime.',
    hub_login: 'Sign in with DMRun Hub',
    byond_oneclick_waiting: 'Waiting for DreamSeeker to complete BYOND verification…',
    byond_oneclick_reopen: 'Reopen DreamSeeker',
    byond_oneclick_cancel: 'Cancel',
    byond_oneclick_copy_addr: 'Copy Address',
    byond_oneclick_copied: 'Copied',
    byond_oneclick_fallback_hint: 'If only a blank blue BYOND window appears instead of DreamSeeker: open BYOND / DreamSeeker → press Ctrl+O (Open) → paste the address above, then copy the 8-character code shown in chat into the box below.',
    byond_oneclick_fallback_ph: '8-char fallback code',
    byond_oneclick_fallback_btn: 'Redeem and play',
    byond_oneclick_expired: 'BYOND verification expired. Please try again.',
    bind_dmrun: 'Bind DMRun Account',
    bind_dmrun_hint: 'Bind an email and password to sign in with your DMRun account on any device.',
    bind_dmrun_key: 'DMRun username (optional)',
    bind_dmrun_done: 'Bound DMRun account',
    bind_dmrun_submit: 'Bind account',
    email_taken: 'That email address is already in use.',
    ckey_taken: 'That game name is already taken.',
    byond_conflict: 'This BYOND account is already linked to another account.',
    otp_hint: 'DMRun Global Account: enter your email for a 6-digit code to sign in or register automatically. New accounts pick a game name next.',
    otp_submit: 'Sign In / Register',
    use_password: 'Have a password? Sign in with password',
    use_otp: 'Sign in with email code instead',
    setup_title: 'Choose your game name',
    setup_hint: 'Verified {email}! Enter a game name to play — setting a password is optional.',
    setup_password: 'Password (optional, 8+ characters for password login later)',
    setup_submit: 'Finish and play',
    setup_cancel: 'Use another email',
    set_password: 'Set password',
    set_password_done: 'Password saved. You can also sign in with email and password.',
    invalid_setup_token: 'Verification expired. Please request a new code.',
    profile_already_completed: 'This account already has a game name. Please sign in again.',
  },
  'zh-Hant': {
    login: '電子郵件登入',
    register: '電子郵件註冊',
    byond: 'BYOND 登入',
    email: '電子郵件',
    password: '密碼',
    key: '遊戲名稱 / ckey',
    keyHint: '最多 24 個字元，可使用英文字母、數字、空格、連字號與底線。',
    new_password: '新密碼（至少 8 個字元）',
    code: '電子郵件驗證碼',
    ticket: 'DreamSeeker 登入碼',
    send: '傳送驗證碼',
    sent: '若信箱符合條件，驗證碼將於 15 分鐘內有效。',
    forgot: '忘記密碼？',
    reset: '重設密碼',
    changed: '密碼已重設，請重新登入。',
    byondSteps: '請用原版 DreamSeeker 開啟下方位址，於命令列輸入 .weblogin，再於此兌換登入碼。',
    redeem: '兌換並進入遊戲',
    account: '帳號',
    close: '關閉',
    link: '綁定原版 BYOND 帳號 / 繼承舊 ckey',
    linkSteps: '請以自己的 BYOND 帳號連線並輸入以下指令。綁定碼 10 分鐘內有效。',
    linkHint: '已以電子郵件註冊？請先登入，再至「帳號」綁定原 ckey。',
    logout: '登出',
    change: '變更密碼',
    attach: '綁定電子郵件',
    verify: '驗證復原用電子郵件',
    linked: '已驗證的 BYOND 帳號',
    invalid_input: '請檢查填寫的資訊。',
    invalid_key: '請輸入有效的遊戲名稱。',
    weak_password: '密碼至少需要 8 個字元。',
    invalid_code: '驗證碼無效或已過期。',
    invalid_credentials: '憑證無效，請重新登入。',
    account_unavailable: '電子郵件或遊戲名稱已被使用或保留。',
    rate_limited: '請求過於頻繁，請稍後再試。',
    mail_unavailable: '暫時無法寄送郵件。',
    unavailable: '無法連線帳號服務，請重試。',
    feedback_login: '使用 {provider} 帳號一鍵登入',
    feedback_hint: '已驗證的遊戲 ckey 可直接登入，延續原有角色與遊戲資料。',
    feedback_open: '開啟 {provider}',
    provider_fallback: '社群帳號',
    not_logged_in: '請先登入 {provider}，再返回一鍵登入。',
    ckey_unverified: '請先於 {provider} 綁定並驗證遊戲 ckey。',
    banned: '該 {provider} 帳號已被停權。',
    ckey_conflict: '此遊戲 ckey 已綁定至其他帳號，請使用原帳號登入。',
    upstream_error: '暫時無法透過 {provider} 登入，請稍後再試。',
    sso_expired: '一鍵登入連結已失效，請重新點擊 {provider} 登入。',
    desktop_sso_hint: '登入完成後將自動返回 DMRun 原生用戶端（不會進入網頁版遊戲）',
    desktop_handoff_title: '已登入 DMRun 原生用戶端',
    desktop_handoff_subtitle: '帳號 {key} 驗證成功，正在返回原生用戶端… 完成後可安全關閉此分頁。',
    desktop_handoff_return: '立即返回原生用戶端',
    desktop_handoff_copy: '複製登入憑證',
    desktop_handoff_copied: '已複製登入憑證',
    desktop_handoff_copy_failed: '無法存取剪貼簿，請手動複製下方憑證。',
    desktop_handoff_web: '改於瀏覽器中遊玩',
    desktop_handoff_switch: '登出此網頁工作階段並切換帳號',
    pubkey_notice: '此伺服器採用金鑰登入（支援 DMRun 原生用戶端）；瀏覽器端可使用社群帳號或 BYOND 登入。',
    pubkey_only_notice: '此伺服器僅支援金鑰登入，請使用 DMRun 原生用戶端連線。',
    byond_oneclick: 'BYOND 一鍵登入',
    byond_oneclick_hint: '登入後即可直接遊玩並繼承原 BYOND ckey，支援隨時綁定 DMRun 帳號。',
    hub_login: '使用 DMRun Hub 帳號同步登入',
    byond_oneclick_waiting: '正在等待 DreamSeeker 完成 BYOND 驗證…',
    byond_oneclick_reopen: '重新開啟 DreamSeeker',
    byond_oneclick_cancel: '取消',
    byond_oneclick_copy_addr: '複製地址',
    byond_oneclick_copied: '已複製',
    byond_oneclick_fallback_hint: '如果只彈出了空白的藍色 BYOND 視窗（未彈出 DreamSeeker）：請打開 BYOND / DreamSeeker → 按 Ctrl+O（Open）→ 貼上上方地址連線；連線後將聊天欄顯示的 8 位驗證碼貼到下方即可完成登入。',
    byond_oneclick_fallback_ph: '8 位數備用登入碼',
    byond_oneclick_fallback_btn: '兌換並進入遊戲',
    byond_oneclick_expired: 'BYOND 驗證工作階段已過期，請重試。',
    bind_dmrun: '綁定 DMRun 帳號',
    bind_dmrun_hint: '綁定電子郵件與密碼後，即可於任意裝置使用 DMRun 帳號登入。',
    bind_dmrun_key: 'DMRun 使用者名稱（選填）',
    bind_dmrun_done: '已綁定 DMRun 帳號',
    bind_dmrun_submit: '確認綁定',
    email_taken: '此電子郵件已被使用。',
    ckey_taken: '此遊戲名稱已被使用。',
    byond_conflict: '此 BYOND 帳號已綁定至其他帳號。',
    otp_hint: 'DMRun 全域帳號：輸入信箱取得 6 位驗證碼即可一鍵登入或自動註冊，新帳號進入後再填寫遊戲名。',
    otp_submit: '一鍵登入 / 註冊',
    use_password: '已設定密碼？使用密碼登入',
    use_otp: '改用信箱驗證碼登入',
    setup_title: '設定你的遊戲名',
    setup_hint: '信箱 {email} 已驗證！填一個遊戲名即可進入遊戲，密碼可留空之後再設。',
    setup_password: '設定密碼（選填，至少 8 個字元，方便下次登入）',
    setup_submit: '完成並進入遊戲',
    setup_cancel: '更換信箱',
    set_password: '設定密碼',
    set_password_done: '密碼已儲存，後續也可使用信箱與密碼登入。',
    invalid_setup_token: '驗證已過期，請重新傳送驗證碼。',
    profile_already_completed: '該帳號已設定遊戲名，請直接登入。',
  },
  ja: {
    login: 'メールでログイン',
    register: 'メール登録',
    byond: 'BYOND ログイン',
    email: 'メールアドレス',
    password: 'パスワード',
    key: 'ゲーム名 / ckey',
    keyHint: '24文字以内の英数字、スペース、ハイフン、アンダースコアを使用できます。',
    new_password: '新しいパスワード（8文字以上）',
    code: 'メール確認コード',
    ticket: 'DreamSeeker ログインコード',
    send: 'コードを送信',
    sent: '条件を満たす場合、確認コードは15分間有効です。',
    forgot: 'パスワードをお忘れですか？',
    reset: 'パスワードをリセット',
    changed: 'パスワードをリセットしました。新しいパスワードでログインしてください。',
    byondSteps: 'DreamSeeker で下のアドレスを開き、コマンド欄に .weblogin と入力してからここでコードを引き換えてください。',
    redeem: '引き換えてプレイ',
    account: 'アカウント',
    close: '閉じる',
    link: 'BYOND アカウント連携 / 旧 ckey 引継ぎ',
    linkSteps: 'ご自身の BYOND アカウントで接続し、10分以内に下のコマンドを入力してください。',
    linkHint: 'メール登録済みですか？メールでログイン後、「アカウント」から旧 ckey を連携できます。',
    logout: 'ログアウト',
    change: 'パスワードを変更',
    attach: 'メールアドレスを追加',
    verify: '復元用メールを確認',
    linked: '確認済み BYOND アカウント',
    invalid_input: '入力内容を確認してください。',
    invalid_key: '有効なゲーム名を入力してください。',
    weak_password: 'パスワードは8文字以上にしてください。',
    invalid_code: '確認コードが無効か期限切れです。',
    invalid_credentials: '認証情報が無効です。再度ログインしてください。',
    account_unavailable: 'メールアドレスまたはゲーム名は既に使用・予約されています。',
    rate_limited: '試行回数が多すぎます。しばらくしてから再試行してください。',
    mail_unavailable: 'メールを送信できません。',
    unavailable: 'アカウントサービスに接続できません。再試行してください。',
    feedback_login: '{provider} でログイン',
    feedback_hint: '確認済みの ckey でログインすると、既存のキャラクターやデータを引き継げます。',
    feedback_open: '{provider} を開く',
    provider_fallback: 'SSO',
    not_logged_in: '先に {provider} にログインしてから、ここへ戻って再試行してください。',
    ckey_unverified: '先に {provider} でゲーム ckey を連携・確認してください。',
    banned: 'この {provider} アカウントは BAN されています。',
    ckey_conflict: 'この ckey は別のアカウントに連携されています。元のアカウントでログインしてください。',
    upstream_error: '{provider} でのログインは一時的に利用できません。後ほど再試行してください。',
    sso_expired: 'ログインリンクの期限が切れたか使用済みです。もう一度 {provider} ログインを開始してください。',
    desktop_sso_hint: 'ログイン後、自動的に DMRun ネイティブクライアントへ戻ります。',
    desktop_handoff_title: 'DMRun ネイティブクライアントにログイン済み',
    desktop_handoff_subtitle: 'アカウント {key} を確認しました。ネイティブクライアントへ戻っています… 完了後はこのタブを閉じて構いません。',
    desktop_handoff_return: 'ネイティブクライアントへ戻る',
    desktop_handoff_copy: 'セッショントークンをコピー',
    desktop_handoff_copied: 'トークンをコピーしました',
    desktop_handoff_copy_failed: 'クリップボードを使用できません。下のトークンを手動でコピーしてください。',
    desktop_handoff_web: 'このままブラウザでプレイする',
    desktop_handoff_switch: 'ログアウトしてアカウントを切替',
    pubkey_notice: 'このサーバーは鍵ペア認証（DMRun ネイティブクライアント）を採用しています。ブラウザからはコミュニティ SSO または BYOND をご利用ください。',
    pubkey_only_notice: 'このサーバーは鍵ペア認証専用です。DMRun ネイティブクライアントから接続してください。',
    byond_oneclick: 'BYOND ワンクリックログイン',
    byond_oneclick_hint: '元の BYOND ckey のまますぐにプレイでき、いつでも DMRun アカウントを連携できます。',
    hub_login: 'DMRun Hub アカウントでログイン',
    byond_oneclick_waiting: 'DreamSeeker での BYOND 認証を待機しています…',
    byond_oneclick_reopen: 'DreamSeeker を再度開く',
    byond_oneclick_cancel: 'キャンセル',
    byond_oneclick_copy_addr: 'アドレスをコピー',
    byond_oneclick_copied: 'コピー済み',
    byond_oneclick_fallback_hint: 'DreamSeeker が開かず青い空白の BYOND ウィンドウだけが表示される場合：BYOND / DreamSeeker を開く → Ctrl+O（Open）を押す → 上のアドレスを貼り付けて接続し、チャット欄に表示される 8 文字のコードを下に貼り付けてログインを完了してください。',
    byond_oneclick_fallback_ph: '8 桁の予備ログインコード',
    byond_oneclick_fallback_btn: '引き換えてプレイ',
    byond_oneclick_expired: 'BYOND 認証の期限が切れました。再試行してください。',
    bind_dmrun: 'DMRun アカウントを連携',
    bind_dmrun_hint: 'メールとパスワードを連携すると、他の端末でも DMRun アカウントでログインできます。',
    bind_dmrun_key: 'DMRun ユーザー名（任意）',
    bind_dmrun_done: 'DMRun アカウント連携済み',
    bind_dmrun_submit: '連携を確定',
    email_taken: 'このメールアドレスは既に使用されています。',
    ckey_taken: 'このゲーム名は既に使用されています。',
    byond_conflict: 'この BYOND アカウントは別のアカウントに連携されています。',
    otp_hint: 'DMRun グローバルアカウント：メールアドレスに 6 桁コードを送るだけでログイン・自動登録できます。初回はログイン後にゲーム名を設定します。',
    otp_submit: 'ログイン / 自動登録',
    use_password: 'パスワードを設定済みですか？パスワードでログイン',
    use_otp: 'メール認証コードでログイン',
    setup_title: 'ゲーム名を設定',
    setup_hint: '{email} を認証しました。ゲーム名を入力してプレイできます（パスワードは任意）。',
    setup_password: 'パスワード（任意・8文字以上）',
    setup_submit: '完了してプレイ',
    setup_cancel: '別のメールを使う',
    set_password: 'パスワードを設定',
    set_password_done: 'パスワードを保存しました。次回からパスワードログインも利用できます。',
    invalid_setup_token: '認証の有効期限が切れました。もう一度コードを送信してください。',
    profile_already_completed: 'ゲーム名は既に設定されています。ログインし直してください。',
  },
  ko: {
    login: '이메일 로그인',
    register: '이메일 가입',
    byond: 'BYOND 로그인',
    email: '이메일',
    password: '비밀번호',
    key: '게임 이름 / ckey',
    keyHint: '영문자, 숫자, 공백, 하이픈, 밑줄을 사용하여 최대 24자까지 입력할 수 있습니다.',
    new_password: '새 비밀번호 (8자 이상)',
    code: '이메일 인증 코드',
    ticket: 'DreamSeeker 로그인 코드',
    send: '코드 전송',
    sent: '유효한 이메일인 경우 인증 코드는 15분간 유효합니다.',
    forgot: '비밀번호를 잊으셨나요?',
    reset: '비밀번호 재설정',
    changed: '비밀번호가 재설정되었습니다. 새 비밀번호로 로그인하세요.',
    byondSteps: 'DreamSeeker 에서 아래 주소로 접속한 뒤 명령줄에 .weblogin 을 입력하고 여기서 코드를 사용하세요.',
    redeem: '인증 후 플레이',
    account: '계정',
    close: '닫기',
    link: 'BYOND 계정 연동 / 기존 ckey 승계',
    linkSteps: '본인의 BYOND 계정으로 접속하여 10분 이내에 아래 명령을 입력하세요.',
    linkHint: '이미 이메일로 가입하셨나요? 이메일 로그인 후 「계정」에서 기존 ckey 를 연동할 수 있습니다.',
    logout: '로그아웃',
    change: '비밀번호 변경',
    attach: '이메일 연결',
    verify: '복구 이메일 인증',
    linked: '인증된 BYOND 계정',
    invalid_input: '입력한 정보를 확인하세요.',
    invalid_key: '유효한 게임 이름을 입력하세요.',
    weak_password: '비밀번호는 8자 이상이어야 합니다.',
    invalid_code: '인증 코드가 유효하지 않거나 만료되었습니다.',
    invalid_credentials: '인증 정보가 올바르지 않습니다. 다시 로그인하세요.',
    account_unavailable: '이미 사용 중이거나 예약된 이메일 또는 게임 이름입니다.',
    rate_limited: '요청이 너무 많습니다. 잠시 후 다시 시도하세요.',
    mail_unavailable: '이메일을 보낼 수 없습니다.',
    unavailable: '계정 서비스에 연결할 수 없습니다. 다시 시도하세요.',
    feedback_login: '{provider}(으)로 로그인',
    feedback_hint: '인증된 ckey 로 로그인하여 기존 캐릭터와 게임 데이터를 이어서 사용할 수 있습니다.',
    feedback_open: '{provider} 열기',
    provider_fallback: 'SSO',
    not_logged_in: '먼저 {provider}에 로그인한 뒤 여기로 돌아와 다시 시도하세요.',
    ckey_unverified: '먼저 {provider}에서 게임 ckey 를 연동하고 인증하세요.',
    banned: '이 {provider} 계정은 차단되었습니다.',
    ckey_conflict: '이 ckey 는 다른 계정에 연결되어 있습니다. 원래 계정으로 로그인하세요.',
    upstream_error: '{provider} 로그인을 일시적으로 사용할 수 없습니다. 나중에 다시 시도하세요.',
    sso_expired: '로그인 링크가 만료되었거나 이미 사용되었습니다. {provider} 로그인을 다시 시작하세요.',
    desktop_sso_hint: '로그인 후 DMRun 네이티브 클라이언트로 자동 복귀합니다.',
    desktop_handoff_title: 'DMRun 네이티브 클라이언트에 로그인됨',
    desktop_handoff_subtitle: '{key} 계정 인증 완료. 네이티브 클라이언트로 돌아가는 중… 완료되면 이 탭을 닫아도 됩니다.',
    desktop_handoff_return: '네이티브 클라이언트로 돌아가기',
    desktop_handoff_copy: '세션 토큰 복사',
    desktop_handoff_copied: '세션 토큰 복사됨',
    desktop_handoff_copy_failed: '클립보드를 사용할 수 없습니다. 아래 토큰을 직접 복사하세요.',
    desktop_handoff_web: '대신 브라우저에서 계속 플레이',
    desktop_handoff_switch: '로그아웃 및 계정 전환',
    pubkey_notice: '이 서버는 키페어 로그인(DMRun 네이티브 클라이언트)을 사용합니다. 브라우저에서는 커뮤니티 SSO 또는 BYOND 를 이용하세요.',
    pubkey_only_notice: '이 서버는 키페어 로그인만 지원합니다. DMRun 네이티브 클라이언트로 접속하세요.',
    byond_oneclick: 'BYOND 원클릭 로그인',
    byond_oneclick_hint: '기존 BYOND ckey 를 그대로 유지하며 바로 플레이하고, 언제든 DMRun 계정을 연결할 수 있습니다.',
    hub_login: 'DMRun Hub 계정으로 로그인',
    byond_oneclick_waiting: 'DreamSeeker 에서 BYOND 인증 완료를 기다리는 중…',
    byond_oneclick_reopen: 'DreamSeeker 다시 열기',
    byond_oneclick_cancel: '취소',
    byond_oneclick_copy_addr: '주소 복사',
    byond_oneclick_copied: '복사됨',
    byond_oneclick_fallback_hint: 'DreamSeeker 대신 빈 파란색 BYOND 창만 뜨는 경우: BYOND / DreamSeeker 열기 → Ctrl+O (Open) 누르기 → 위 주소를 붙여넣어 접속한 뒤, 채팅창에 표시된 8자리 코드를 아래에 붙여넣어 로그인을 완료하세요.',
    byond_oneclick_fallback_ph: '8자리 예비 로그인 코드',
    byond_oneclick_fallback_btn: '인증 후 플레이',
    byond_oneclick_expired: 'BYOND 인증 세션이 만료되었습니다. 다시 시도하세요.',
    bind_dmrun: 'DMRun 계정 연결',
    bind_dmrun_hint: '이메일과 비밀번호를 연결하면 다른 기기에서도 DMRun 계정으로 로그인할 수 있습니다.',
    bind_dmrun_key: 'DMRun 사용자 이름 (선택 사항)',
    bind_dmrun_done: 'DMRun 계정 연결됨',
    bind_dmrun_submit: '연결 확인',
    email_taken: '이미 사용 중인 이메일입니다.',
    ckey_taken: '이미 사용 중인 게임 이름입니다.',
    byond_conflict: '이 BYOND 계정은 이미 다른 계정에 연결되어 있습니다.',
    otp_hint: 'DMRun 글로벌 계정: 이메일로 6자리 코드를 받아 바로 로그인하거나 자동 가입할 수 있습니다. 신규 계정은 입장 후 게임 이름을 입력합니다.',
    otp_submit: '원클릭 로그인 / 가입',
    use_password: '비밀번호가 있나요? 비밀번호로 로그인',
    use_otp: '이메일 인증 코드로 로그인',
    setup_title: '게임 이름 설정',
    setup_hint: '{email} 인증 완료! 게임 이름을 입력하면 바로 플레이할 수 있으며 비밀번호는 선택 사항입니다.',
    setup_password: '비밀번호 설정 (선택 사항, 8자 이상)',
    setup_submit: '완료 후 입장',
    setup_cancel: '다른 이메일 사용',
    set_password: '비밀번호 설정',
    set_password_done: '비밀번호가 저장되었습니다. 앞으로 비밀번호로도 로그인할 수 있습니다.',
    invalid_setup_token: '인증이 만료되었습니다. 인증 코드를 다시 보내 주세요.',
    profile_already_completed: '이미 게임 이름이 설정된 계정입니다. 다시 로그인해 주세요.',
  },
  ru: {
    login: 'Вход',
    register: 'Регистрация',
    byond: 'Вход BYOND',
    email: 'Эл. почта',
    password: 'Пароль',
    key: 'Игровое имя / ckey',
    keyHint: 'До 24 символов: латинские буквы, цифры, пробелы, дефисы и подчёркивания.',
    new_password: 'Новый пароль (от 8 символов)',
    code: 'Код из письма',
    ticket: 'Код входа DreamSeeker',
    send: 'Отправить код',
    sent: 'Если адрес подходит, код будет действителен 15 минут.',
    forgot: 'Забыли пароль?',
    reset: 'Сбросить пароль',
    changed: 'Пароль сброшен. Войдите с новым паролем.',
    byondSteps: 'Откройте адрес ниже в DreamSeeker, введите .weblogin в командной строке и активируйте код здесь.',
    redeem: 'Активировать и играть',
    account: 'Аккаунт',
    close: 'Закрыть',
    link: 'Привязать BYOND / перенести старый ckey',
    linkSteps: 'Подключитесь своим аккаунтом BYOND и введите эту команду в течение 10 минут.',
    linkHint: 'Уже регистрировались по почте? Войдите по почте и привяжите ckey в разделе «Аккаунт».',
    logout: 'Выйти',
    change: 'Сменить пароль',
    attach: 'Привязать почту',
    verify: 'Подтвердить почту восстановления',
    linked: 'Подтверждённый аккаунт BYOND',
    invalid_input: 'Проверьте введённые данные.',
    invalid_key: 'Введите корректное игровое имя.',
    weak_password: 'Пароль должен содержать не менее 8 символов.',
    invalid_code: 'Код недействителен или просрочен.',
    invalid_credentials: 'Неверные учётные данные. Войдите снова.',
    account_unavailable: 'Почта или игровое имя уже заняты или зарезервированы.',
    rate_limited: 'Слишком много попыток. Повторите позже.',
    mail_unavailable: 'Отправка писем временно недоступна.',
    unavailable: 'Служба учётных записей недоступна. Повторите попытку.',
    feedback_login: 'Войти через {provider}',
    feedback_hint: 'Войдите с подтверждённым ckey, чтобы сохранить персонажей и игровые данные.',
    feedback_open: 'Открыть {provider}',
    provider_fallback: 'SSO',
    not_logged_in: 'Сначала войдите в {provider}, затем вернитесь сюда и повторите попытку.',
    ckey_unverified: 'Сначала привяжите и подтвердите игровой ckey в {provider}.',
    banned: 'Этот аккаунт {provider} заблокирован.',
    ckey_conflict: 'Этот ckey принадлежит другому аккаунту. Войдите в аккаунт владельца.',
    upstream_error: 'Вход через {provider} временно недоступен. Попробуйте позже.',
    sso_expired: 'Ссылка входа истекла или уже использована. Запустите вход через {provider} заново.',
    desktop_sso_hint: 'После входа вы автоматически вернётесь в нативный клиент DMRun.',
    desktop_handoff_title: 'Выполнен вход в нативный клиент DMRun',
    desktop_handoff_subtitle: 'Аккаунт {key} подтверждён. Возврат в нативный клиент… После этого вкладку можно закрыть.',
    desktop_handoff_return: 'Вернуться в нативный клиент',
    desktop_handoff_copy: 'Скопировать токен сессии',
    desktop_handoff_copied: 'Токен скопирован',
    desktop_handoff_copy_failed: 'Буфер обмена недоступен. Скопируйте токен ниже вручную.',
    desktop_handoff_web: 'Продолжить играть в браузере',
    desktop_handoff_switch: 'Выйти и сменить аккаунт',
    pubkey_notice: 'Этот сервер использует вход по ключу (нативный клиент DMRun). В браузере используйте SSO сообщества или BYOND.',
    pubkey_only_notice: 'Этот сервер требует вход по ключу. Подключитесь через нативный клиент DMRun.',
    byond_oneclick: 'Вход BYOND в один клик',
    byond_oneclick_hint: 'Играйте сразу с вашим оригинальным BYOND ckey и привяжите аккаунт DMRun в любой момент.',
    hub_login: 'Войти через DMRun Hub',
    byond_oneclick_waiting: 'Ожидание подтверждения BYOND в DreamSeeker…',
    byond_oneclick_reopen: 'Открыть DreamSeeker снова',
    byond_oneclick_cancel: 'Отмена',
    byond_oneclick_copy_addr: 'Копировать адрес',
    byond_oneclick_copied: 'Скопировано',
    byond_oneclick_fallback_hint: 'Если вместо DreamSeeker открылось только пустое синее окно BYOND: откройте BYOND / DreamSeeker → нажмите Ctrl+O (Open) → вставьте адрес выше и подключитесь, затем скопируйте 8-значный код из чата в поле ниже.',
    byond_oneclick_fallback_ph: '8-значный резервный код',
    byond_oneclick_fallback_btn: 'Активировать и играть',
    byond_oneclick_expired: 'Сессия BYOND истекла. Повторите попытку.',
    bind_dmrun: 'Привязать аккаунт DMRun',
    bind_dmrun_hint: 'Привяжите почту и пароль, чтобы входить в аккаунт DMRun с любого устройства.',
    bind_dmrun_key: 'Имя DMRun (необязательно)',
    bind_dmrun_done: 'Аккаунт DMRun привязан',
    bind_dmrun_submit: 'Привязать',
    email_taken: 'Этот адрес электронной почты уже используется.',
    ckey_taken: 'Это игровое имя уже занято.',
    byond_conflict: 'Этот аккаунт BYOND уже привязан к другому аккаунту.',
    otp_hint: 'Глобальный аккаунт DMRun: введите почту и 6-значный код для входа или автоматической регистрации. Новые игроки выбирают имя после входа.',
    otp_submit: 'Войти / Зарегистрироваться',
    use_password: 'Есть пароль? Войти по паролю',
    use_otp: 'Войти по коду из письма',
    setup_title: 'Выберите игровое имя',
    setup_hint: 'Почта {email} подтверждена! Укажите игровое имя; пароль можно задать по желанию.',
    setup_password: 'Пароль (необязательно, от 8 символов)',
    setup_submit: 'Завершить и играть',
    setup_cancel: 'Другая почта',
    set_password: 'Задать пароль',
    set_password_done: 'Пароль сохранён. Теперь можно входить и по паролю.',
    invalid_setup_token: 'Срок действия проверки истёк. Запросите новый код.',
    profile_already_completed: 'Игровое имя уже задано. Войдите снова.',
  },
  es: {
    login: 'Iniciar sesión',
    register: 'Registrarse',
    byond: 'Acceso BYOND',
    email: 'Correo electrónico',
    password: 'Contraseña',
    key: 'Nombre de juego / ckey',
    keyHint: 'Usa hasta 24 letras, dígitos, espacios, guiones o guiones bajos.',
    new_password: 'Nueva contraseña (8+ caracteres)',
    code: 'Código de verificación',
    ticket: 'Código de acceso DreamSeeker',
    send: 'Enviar código',
    sent: 'Si el correo es válido, el código funcionará durante 15 minutos.',
    forgot: '¿Olvidaste tu contraseña?',
    reset: 'Restablecer contraseña',
    changed: 'Contraseña restablecida. Inicia sesión con tu nueva contraseña.',
    byondSteps: 'Abre esta dirección en DreamSeeker, escribe .weblogin en la barra de comandos y canjea el código aquí.',
    redeem: 'Canjear y jugar',
    account: 'Cuenta',
    close: 'Cerrar',
    link: 'Vincular cuenta BYOND / heredar ckey antiguo',
    linkSteps: 'Conéctate con tu propia cuenta BYOND e introduce este comando en 10 minutos.',
    linkHint: '¿Ya te registraste por correo? Inicia sesión y vincula tu ckey en Cuenta.',
    logout: 'Cerrar sesión',
    change: 'Cambiar contraseña',
    attach: 'Añadir correo',
    verify: 'Verificar correo de recuperación',
    linked: 'Cuenta BYOND verificada',
    invalid_input: 'Revisa la información introducida.',
    invalid_key: 'Introduce un nombre de juego válido.',
    weak_password: 'Usa una contraseña de al menos 8 caracteres.',
    invalid_code: 'El código no es válido o ha caducado.',
    invalid_credentials: 'Credenciales no válidas. Inicia sesión de nuevo.',
    account_unavailable: 'El correo o nombre de juego ya está en uso o reservado.',
    rate_limited: 'Demasiados intentos. Inténtalo más tarde.',
    mail_unavailable: 'El envío de correos no está disponible.',
    unavailable: 'Servicio de cuentas no disponible. Inténtalo de nuevo.',
    feedback_login: 'Iniciar sesión con {provider}',
    feedback_hint: 'Inicia sesión con tu ckey verificado para conservar tus personajes y datos.',
    feedback_open: 'Abrir {provider}',
    provider_fallback: 'SSO',
    not_logged_in: 'Inicia sesión primero en {provider} y vuelve aquí para reintentar.',
    ckey_unverified: 'Vincula y verifica primero tu ckey de juego en {provider}.',
    banned: 'Esta cuenta de {provider} está suspendida.',
    ckey_conflict: 'Este ckey pertenece a otra cuenta. Inicia sesión con la cuenta propietaria.',
    upstream_error: 'El acceso con {provider} no está disponible temporalmente. Inténtalo más tarde.',
    sso_expired: 'Este enlace caducó o ya se usó. Vuelve a iniciar sesión con {provider}.',
    desktop_sso_hint: 'Tras iniciar sesión, volverás automáticamente al cliente nativo de DMRun.',
    desktop_handoff_title: 'Sesión iniciada en el cliente nativo DMRun',
    desktop_handoff_subtitle: 'Cuenta {key} verificada. Volviendo al cliente nativo… Puedes cerrar esta pestaña al terminar.',
    desktop_handoff_return: 'Volver al cliente nativo',
    desktop_handoff_copy: 'Copiar token de sesión',
    desktop_handoff_copied: 'Token de sesión copiado',
    desktop_handoff_copy_failed: 'Portapapeles no disponible. Copia el token manualmente abajo.',
    desktop_handoff_web: 'Continuar en el navegador',
    desktop_handoff_switch: 'Cerrar sesión y cambiar cuenta',
    pubkey_notice: 'Este servidor usa acceso por clave (cliente nativo DMRun). En el navegador usa SSO comunitario o BYOND si está disponible.',
    pubkey_only_notice: 'Este servidor requiere acceso por clave. Conéctate con el cliente nativo de DMRun.',
    byond_oneclick: 'Acceso BYOND en un clic',
    byond_oneclick_hint: 'Juega al instante con tu ckey original de BYOND y vincula una cuenta DMRun cuando quieras.',
    hub_login: 'Iniciar sesión con DMRun Hub',
    byond_oneclick_waiting: 'Esperando verificación BYOND en DreamSeeker…',
    byond_oneclick_reopen: 'Reabrir DreamSeeker',
    byond_oneclick_cancel: 'Cancelar',
    byond_oneclick_copy_addr: 'Copiar dirección',
    byond_oneclick_copied: 'Copiado',
    byond_oneclick_fallback_hint: 'Si solo aparece una ventana azul vacía de BYOND en lugar de DreamSeeker: abre BYOND / DreamSeeker → pulsa Ctrl+O (Open) → pega la dirección de arriba para conectar y luego copia el código de 8 caracteres del chat en el campo de abajo.',
    byond_oneclick_fallback_ph: 'Código de 8 caracteres',
    byond_oneclick_fallback_btn: 'Canjear y jugar',
    byond_oneclick_expired: 'La verificación BYOND caducó. Inténtalo de nuevo.',
    bind_dmrun: 'Vincular cuenta DMRun',
    bind_dmrun_hint: 'Vincula correo y contraseña para iniciar sesión con tu cuenta DMRun en cualquier dispositivo.',
    bind_dmrun_key: 'Usuario DMRun (opcional)',
    bind_dmrun_done: 'Cuenta DMRun vinculada',
    bind_dmrun_submit: 'Vincular cuenta',
    email_taken: 'Ese correo electrónico ya está en uso.',
    ckey_taken: 'Ese nombre de juego ya está ocupado.',
    byond_conflict: 'Esta cuenta BYOND ya está vinculada a otra cuenta.',
    otp_hint: 'Cuenta Global DMRun: ingresa tu correo y el código de 6 dígitos para entrar o registrarte automáticamente. Las cuentas nuevas eligen su nombre después.',
    otp_submit: 'Entrar / Registrarse',
    use_password: '¿Tienes contraseña? Entrar con contraseña',
    use_otp: 'Entrar con código por correo',
    setup_title: 'Elige tu nombre de jugador',
    setup_hint: '¡{email} verificado! Elige un nombre para jugar; la contraseña es opcional.',
    setup_password: 'Contraseña (opcional, 8+ caracteres)',
    setup_submit: 'Finalizar y jugar',
    setup_cancel: 'Usar otro correo',
    set_password: 'Definir contraseña',
    set_password_done: 'Contraseña guardada. También podrás entrar con correo y contraseña.',
    invalid_setup_token: 'La verificación caducó. Solicita un nuevo código.',
    profile_already_completed: 'Esta cuenta ya tiene un nombre de jugador. Inicia sesión de nuevo.',
  },
} as const;
type Label = keyof typeof AUTH_DICTS['zh-Hans'];
type SsoError = 'not_logged_in' | 'ckey_unverified' | 'banned' | 'ckey_conflict' | 'upstream_error' | 'sso_expired';
const ssoErrors: readonly string[] = ['not_logged_in', 'ckey_unverified', 'banned', 'ckey_conflict', 'upstream_error'];
const currentLocale = (): Locale => normalizeLocale(document.documentElement.lang, 'zh-Hans');
const tr = (key: Label) => resolveLocaleDict(AUTH_DICTS, currentLocale())[key];
const storageKey = () => 'session.' + serverPath('/');
const hubPassportStorageKey = () => 'dmrun.hub_passport.' + serverPath('/');
const HUB_MIRROR_ORIGIN_MAP: Record<string, string> = {
  'hub.dmrun.org': 'https://dmrun.org',
};
let token = '';
class ApiError extends Error {
  constructor(readonly status: number, readonly reason: Label) { super(reason); }
}
function mapErrorLabel(reason: unknown): Label {
  if (typeof reason === 'string' && Object.hasOwn(AUTH_DICTS['zh-Hans'], reason)) {
    return reason as Label;
  }
  if (reason === 'invalid_email' || reason === 'invalid_json') return 'invalid_input';
  if (reason === 'expired' || reason === 'session_expired') return 'byond_oneclick_expired';
  if (reason === 'byond_already_linked' || reason === 'byond_ckey_taken') return 'byond_conflict';
  return 'unavailable';
}
function normalizeHubOrigin(raw: string | null | undefined): string | null {
  const trimmed = raw?.trim() ?? '';
  if (!trimmed) return null;
  try {
    const u = new URL(trimmed);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
    const mapped = HUB_MIRROR_ORIGIN_MAP[u.hostname.toLowerCase()];
    return (mapped ?? u.origin).replace(/\/+$/, '');
  } catch {
    return null;
  }
}
function hubOriginsFor(hub?: PassportHubConfig | null): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const add = (raw: string | null | undefined) => {
    const origin = normalizeHubOrigin(raw);
    if (!origin || seen.has(origin)) return;
    seen.add(origin);
    out.push(origin);
  };
  add(hub?.url);
  add(hub?.issuer);
  add('https://dmrun.org');
  return out;
}
function decodeHubPassportClaims(passport: string, nowSec = Math.floor(Date.now() / 1000)): HubPassportClaims | null {
  const trimmed = passport.trim();
  const parts = trimmed.split('.');
  if (parts.length !== 3 || parts[0] !== 'dmrp1' || !parts[1]) return null;
  try {
    let b64 = parts[1].replace(/-/g, '+').replace(/_/g, '/');
    while (b64.length % 4 !== 0) b64 += '=';
    const bin = atob(b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    const parsed = JSON.parse(new TextDecoder('utf-8').decode(bytes)) as Record<string, unknown>;
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
    const exp = typeof parsed.exp === 'number' && Number.isFinite(parsed.exp) ? parsed.exp : undefined;
    if (exp !== undefined && exp <= nowSec) return null;
    const email = typeof parsed.email === 'string' && parsed.email.trim() ? parsed.email.trim() : null;
    const hasDmrunAccount = typeof parsed.has_dmrun_account === 'boolean'
      ? parsed.has_dmrun_account
      : Boolean(email);
    return {
      iss: typeof parsed.iss === 'string' ? parsed.iss : undefined,
      sub: typeof parsed.sub === 'string' ? parsed.sub : undefined,
      key: typeof parsed.key === 'string' ? parsed.key : undefined,
      ckey: typeof parsed.ckey === 'string' ? parsed.ckey : undefined,
      namespace: typeof parsed.namespace === 'string' ? parsed.namespace : undefined,
      email,
      email_verified: Boolean(parsed.email_verified),
      byond_ckey: typeof parsed.byond_ckey === 'string' ? parsed.byond_ckey : null,
      byond_display_key: typeof parsed.byond_display_key === 'string' ? parsed.byond_display_key : null,
      byond_verified: Boolean(parsed.byond_verified),
      has_dmrun_account: hasDmrunAccount,
      ...(typeof parsed.has_password === 'boolean' ? { has_password: parsed.has_password } : {}),
      iat: typeof parsed.iat === 'number' ? parsed.iat : undefined,
      exp,
    };
  } catch {
    return null;
  }
}
function saveStoredHubPassport(passport: string, hubOrigin: string): StoredHubPassport | null {
  const claims = decodeHubPassportClaims(passport);
  if (!claims) return null;
  const origin = normalizeHubOrigin(hubOrigin) ?? 'https://dmrun.org';
  try {
    sessionStorage.setItem(hubPassportStorageKey(), JSON.stringify({ passport: passport.trim(), hubOrigin: origin }));
  } catch {
    /* sessionStorage blocked */
  }
  return { passport: passport.trim(), hubOrigin: origin, claims };
}
function loadStoredHubPassport(hub?: PassportHubConfig | null): StoredHubPassport | null {
  try {
    const raw = sessionStorage.getItem(hubPassportStorageKey());
    if (!raw) return null;
    let passport = '';
    let hubOrigin = hubOriginsFor(hub)[0] ?? 'https://dmrun.org';
    if (raw.startsWith('dmrp1.')) {
      passport = raw.trim();
    } else {
      const parsed = JSON.parse(raw) as { passport?: unknown; hubOrigin?: unknown };
      if (typeof parsed?.passport === 'string') passport = parsed.passport.trim();
      if (typeof parsed?.hubOrigin === 'string') hubOrigin = normalizeHubOrigin(parsed.hubOrigin) ?? hubOrigin;
    }
    const claims = decodeHubPassportClaims(passport);
    if (!claims) {
      sessionStorage.removeItem(hubPassportStorageKey());
      return null;
    }
    return { passport, hubOrigin, claims };
  } catch {
    return null;
  }
}
function clearStoredHubPassport() {
  try {
    sessionStorage.removeItem(hubPassportStorageKey());
  } catch {
    /* sessionStorage blocked */
  }
}
async function hubApi<T>(
  origins: readonly string[],
  path: string,
  data?: Record<string, unknown>,
  bearer = '',
  signal?: AbortSignal,
): Promise<{ origin: string; data: T }> {
  let lastError: ApiError = new ApiError(0, 'unavailable');
  for (const origin of origins) {
    try {
      const headers = new Headers();
      if (data) headers.set('Content-Type', 'application/json');
      if (bearer) headers.set('Authorization', 'Bearer ' + bearer);
      const response = await fetch(`${origin}/api/v1/auth/${path}`, {
        method: data ? 'POST' : 'GET',
        headers,
        signal,
        body: data ? JSON.stringify(data) : undefined,
        cache: 'no-store',
        redirect: 'error',
        credentials: 'omit',
      });
      if (response.ok) {
        return { origin, data: (await response.json()) as T };
      }
      const errBody = await response.json().catch(() => ({})) as { error?: unknown };
      lastError = new ApiError(response.status, mapErrorLabel(errBody.error));
      if (response.status === 404 || response.status >= 500) {
        continue;
      }
      throw lastError;
    } catch (err) {
      if (err instanceof ApiError) {
        if (err.status !== 404 && err.status < 500) throw err;
        lastError = err;
      } else {
        lastError = new ApiError(0, 'unavailable');
      }
    }
  }
  throw lastError;
}
function openByondUrl(url: string, customAssign?: (url: string) => void) {
  if (!/^byond:\/\//i.test(url)) return;
  if (customAssign) {
    customAssign(url);
    return;
  }
  const a = el('a');
  a.href = url;
  a.style.display = 'none';
  document.body.append(a);
  a.click();
  a.remove();
}
function authCredentials(url: string): RequestCredentials {
  if (typeof location === 'undefined' || !location.origin || location.origin === 'null') {
    return 'omit';
  }
  try {
    return new URL(url, location.href).origin === location.origin ? 'same-origin' : 'omit';
  } catch {
    return 'omit';
  }
}
async function api<T>(path: string, data?: Record<string, string>, bearer = '', signal?: AbortSignal): Promise<T> {
  const headers = new Headers();
  if (data) headers.set('Content-Type', 'application/json');
  if (bearer) headers.set('Authorization', 'Bearer ' + bearer);
  const url = serverPath('/auth/' + path);
  const response = await fetch(url, {
    method: data ? 'POST' : 'GET', headers, signal,
    body: data ? JSON.stringify(data) : undefined, cache: 'no-store', redirect: 'error',
    credentials: authCredentials(url),
  });
  if (!response.ok) {
    const reason = (await response.json().catch(() => ({}))).error;
    throw new ApiError(response.status, Object.hasOwn(AUTH_DICTS['zh-Hans'], reason) ? reason : 'unavailable');
  }
  return response.json() as Promise<T>;
}
function save(session: Session) {
  token = session.session_token;
  store.set(storageKey(), token);
}
function signOut() {
  if (token === store.get(storageKey())) store.remove(storageKey());
  clearStoredHubPassport();
  token = '';
}
async function performLogout() {
  const current = token;
  signOut();
  clearDesktopSso();
  if (current) {
    try {
      await api('logout', {}, current, AbortSignal.timeout(3000));
    } catch {
      // Best-effort server-side session revocation: never leave the user stuck
      // signed in locally when the session expired or the server is unreachable.
    }
  }
  reloadGamePage();
}
function el<K extends keyof HTMLElementTagNameMap>(tag: K, css?: string) {
  const node = document.createElement(tag);
  if (css) node.className = css;
  return node;
}
function button(label: Label, action?: () => void) {
  const b = el('button', action ? 'shell-btn' : 'primary');
  b.type = action ? 'button' : 'submit';
  b.textContent = tr(label);
  if (action) b.onclick = action;
  return b;
}
function note(label: Label) {
  const p = el('p', 'auth-note');
  p.textContent = tr(label);
  return p;
}
function field(form: HTMLElement, key: string, label: Label, type: string, complete: string) {
  const wrap = el('label', 'field');
  const title = el('span');
  title.textContent = tr(label);
  const input = el('input');
  input.name = key; input.type = type; input.required = true;
  input.setAttribute('autocomplete', complete);
  if (complete === 'new-password') input.minLength = 8;
  if (key === 'key') input.maxLength = 24;
  if (label === 'code') { input.inputMode = 'numeric'; input.pattern = '[0-9]{6}'; input.maxLength = 6; }
  wrap.append(title, input);
  form.append(wrap);
  return input;
}
function feedback() {
  const msg = el('p', 'auth-feedback');
  msg.setAttribute('role', 'status');
  return msg;
}
function report(msg: HTMLElement, error: unknown) { msg.textContent = tr(error instanceof ApiError ? error.reason : 'unavailable'); }
function nativeLink(config: Config) {
  const a = el('a');
  a.href = `byond://${location.hostname}:${config.byond_port}`;
  a.textContent = a.href;
  return a;
}
function submit(form: HTMLFormElement, label: Label, msg: HTMLElement, run: (values: Record<string, string>) => Promise<void>) {
  const b = button(label);
  form.append(b, msg);
  form.onsubmit = async e => {
    e.preventDefault();
    if (b.disabled) return;
    b.disabled = true;
    msg.textContent = '';
    const values: Record<string, string> = {};
    for (const input of form.querySelectorAll('input')) values[input.name] = input.value;
    try { await run(values); } catch (err) { report(msg, err); }
    finally { b.disabled = false; }
  };
}
let cooldown = 0;
function codeField(form: HTMLElement, address: HTMLInputElement, purpose: string, msg: HTMLElement) {
  field(form, 'code', 'code', 'text', 'one-time-code');
  const b = button('send', async () => {
    if (!address.reportValidity()) return;
    b.disabled = true;
    try {
      await api('send-code', { email: address.value, purpose }, token);
      cooldown = Date.now() + 60_000;
      msg.textContent = tr('sent');
    } catch (err) { report(msg, err); }
    tick();
  });
  function tick() {
    const seconds = Math.ceil((cooldown - Date.now()) / 1000);
    b.disabled = seconds > 0;
    b.textContent = seconds > 0 ? tr('send') + ` (${seconds}s)` : tr('send');
    if (seconds > 0 && b.isConnected) b.ownerDocument.defaultView?.setTimeout(tick, 1000);
  }
  form.append(b);
  tick();
}

export function desktopSsoCallbackUrl(req: DesktopSsoRequest, session: Pick<Session, 'session_token' | 'key' | 'ckey'>): string {
  return `http://127.0.0.1:${req.port}/sso-callback`
    + `?state=${encodeURIComponent(req.state)}`
    + `&token=${encodeURIComponent(session.session_token)}`
    + `&key=${encodeURIComponent(session.key)}`
    + `&ckey=${encodeURIComponent(session.ckey)}`;
}

function handoffToDesktop(req: DesktopSsoRequest, session: Session, replaceNav: (url: string) => void) {
  clearDesktopSso();
  const callbackUrl = desktopSsoCallbackUrl(req, session);
  const progress = document.getElementById('auth-progress');
  if (progress) progress.hidden = true;
  const host = document.getElementById('login-form') ?? document.querySelector<HTMLElement>('.auth-card');
  if (host) {
    const card = el('section', 'card auth-card auth-desktop-handoff');
    const heading = host.querySelector('h1');
    const status = host.querySelector('#server-meta');
    const languages = host.querySelector('#locale-seg')?.parentElement;
    host.replaceWith(card);
    if (heading) card.append(heading);
    if (status) card.append(status);
    if (languages) card.append(languages);
    const body = el('div', 'auth-sso');
    card.append(body);
    let copied = false;
    let copyFailed = false;
    const displayKey = session.key || session.ckey;
    function render() {
      if (!card.isConnected) { off(); return; }
      body.replaceChildren();
      const title = el('h2');
      title.style.margin = '4px 0 0';
      title.style.fontSize = '18px';
      title.style.color = 'var(--ok)';
      title.textContent = tr('desktop_handoff_title');
      const subtitle = el('p', 'auth-note');
      subtitle.textContent = tr('desktop_handoff_subtitle').replace('{key}', displayKey);
      const identity = el('p', 'auth-note');
      identity.textContent = `ckey · ${session.ckey}`;
      const returnLink = el('a', 'primary auth-sso-link');
      returnLink.href = callbackUrl;
      returnLink.textContent = tr('desktop_handoff_return');
      const copyBtn = el('button', 'shell-btn');
      copyBtn.type = 'button';
      copyBtn.style.minHeight = '38px';
      copyBtn.style.width = '100%';
      copyBtn.textContent = copied ? tr('desktop_handoff_copied') : tr('desktop_handoff_copy');
      copyBtn.onclick = async () => {
        try {
          if (!navigator.clipboard?.writeText) throw new Error('Clipboard unavailable');
          await navigator.clipboard.writeText(session.session_token);
          copied = true;
          copyFailed = false;
        } catch {
          copyFailed = true;
        }
        render();
      };
      body.append(title, subtitle, identity, returnLink, copyBtn);
      if (copyFailed) {
        const failMsg = el('p', 'auth-feedback');
        failMsg.setAttribute('role', 'status');
        failMsg.textContent = tr('desktop_handoff_copy_failed');
        const raw = el('code');
        raw.style.userSelect = 'all';
        raw.style.wordBreak = 'break-all';
        raw.style.fontSize = '12px';
        raw.textContent = session.session_token;
        body.append(failMsg, raw);
      }
      const webLink = el('a', 'auth-note');
      webLink.href = serverPath('/');
      webLink.style.textAlign = 'center';
      webLink.style.marginTop = '4px';
      webLink.textContent = tr('desktop_handoff_web');
      const switchBtn = el('button', 'shell-btn');
      switchBtn.type = 'button';
      switchBtn.style.minHeight = '34px';
      switchBtn.style.width = '100%';
      switchBtn.textContent = tr('desktop_handoff_switch');
      switchBtn.onclick = () => { void performLogout(); };
      body.append(webLink, switchBtn);
    }
    const off = onLocaleChange(render);
    render();
  }
  replaceNav(callbackUrl);
}

function feedbackLogin(section: HTMLElement, sso: FeedbackConfig | undefined, error?: SsoError, desktopSso?: DesktopSsoRequest | null) {
  section.replaceChildren();
  if (desktopSso) {
    const hint = el('p', 'auth-desktop-hint');
    hint.style.margin = '0';
    hint.style.padding = '10px 12px';
    hint.style.border = '1px solid var(--accent)';
    hint.style.borderRadius = '8px';
    hint.style.background = 'var(--bg)';
    hint.style.color = 'var(--fg)';
    hint.style.fontSize = '13px';
    hint.textContent = tr('desktop_sso_hint');
    section.append(hint);
  }
  const loc = currentLocale();
  const isZh = loc === 'zh-Hans' || loc === 'zh-Hant';
  const provider = !isZh ? sso?.label_en ?? sso?.label : sso?.label;
  const providerFallback = provider || tr('provider_fallback');
  if (sso) {
    const link = el('a', 'primary auth-sso-link');
    link.href = sso.entry_url;
    link.textContent = tr('feedback_login').replace('{provider}', providerFallback);
    section.append(link, note('feedback_hint'));
  }
  if (!error) return;
  const banner = el('div', 'auth-sso-error');
  banner.setAttribute('role', 'alert');
  banner.append(tr(error).replace('{provider}', providerFallback));
  if (sso && (error === 'not_logged_in' || error === 'ckey_unverified')) {
    const help = el('a');
    help.href = sso.login_url;
    help.textContent = tr('feedback_open').replace('{provider}', providerFallback);
    banner.append(' ', help);
  }
  section.append(banner);
}

function loginCard(
  config: Config,
  onAuth: (session: Session) => void,
  ssoError?: SsoError,
  desktopSso?: DesktopSsoRequest | null,
  nav?: AuthNav,
  initialPassportError?: Label | null,
) {
  const old = document.getElementById('login-form')!;
  const card = el('section', 'card auth-card');
  const heading = old.querySelector('h1')!;
  const status = old.querySelector('#server-meta')!;
  const languages = old.querySelector('#locale-seg')!.parentElement!;
  old.replaceWith(card);
  const tabs = el('div', 'segmented auth-tabs');
  const form = el('form');
  const sso = config.sso?.enabled ? config.sso : undefined;
  const passportHub = config.passport_hub?.enabled ? config.passport_hub : undefined;
  const isPubkey = config.mode === 'pubkey';
  const feedbackSection = el('div', 'auth-sso');
  const passportSection = passportHub ? el('div', 'auth-sso auth-passport-byond') : null;
  const pubkeyNotice = isPubkey ? el('p', 'auth-note auth-pubkey-notice') : null;
  const nodes: Element[] = [heading, status, languages, feedbackSection];
  const banner = old.querySelector('#server-banner-wrap');
  if (banner) nodes.unshift(banner);
  if (pubkeyNotice) {
    pubkeyNotice.style.marginTop = '12px';
    nodes.push(pubkeyNotice);
  }
  if (passportHub && !isPubkey) {
    nodes.push(tabs, form);
    if (passportSection) nodes.push(passportSection);
  } else {
    if (passportSection) nodes.push(passportSection);
    nodes.push(tabs, form);
  }
  card.append(...nodes);
  if (!sso && !ssoError && !desktopSso) feedbackSection.hidden = true;
  const options: Tab[] = isPubkey ? [] : ['login', 'register'];
  if (config.byond_native_enabled) options.push('byond');
  let tab: Tab = options[0] ?? 'login';
  let hubMode: 'otp' | 'password' | 'reset' | 'byond' = 'otp';
  let hubSetup: { setupToken: string; email: string; hubOrigin: string } | null = null;
  let notice: Label | undefined;

  type ByondPending = {
    sessionId: string;
    byondUrl: string;
    hubOrigin: string;
    expiresAt: number;
  };
  let byondPending: ByondPending | null = null;
  let byondStarting = false;
  let byondExchanging = false;
  let byondError: Label | null = initialPassportError ?? null;
  let byondFallbackDraft = '';
  let byondPollTimer: ReturnType<typeof setInterval> | null = null;
  let byondPollInFlight = false;
  const pollIntervalMs = typeof nav?.pollIntervalMs === 'number' && nav.pollIntervalMs >= 5 ? nav.pollIntervalMs : 1500;

  function stopByondPoll() {
    if (byondPollTimer !== null) {
      clearInterval(byondPollTimer);
      byondPollTimer = null;
    }
    byondPollInFlight = false;
  }

  async function completePassportLogin(passport: string, hubOrigin: string) {
    if (byondExchanging) return;
    byondExchanging = true;
    stopByondPoll();
    try {
      saveStoredHubPassport(passport, hubOrigin);
      const session = await api<Session>('passport/exchange', { passport });
      save(session);
      byondPending = null;
      off();
      onAuth(session);
    } catch (err) {
      byondPending = null;
      byondError = err instanceof ApiError ? err.reason : 'unavailable';
      renderPassportSection();
    } finally {
      byondExchanging = false;
    }
  }

  function startByondPoll(pending: ByondPending) {
    stopByondPoll();
    const sid = pending.sessionId;
    const pollOnce = async () => {
      if (!card.isConnected) { stopByondPoll(); return; }
      if (!byondPending || byondPending.sessionId !== sid || byondPollInFlight || byondExchanging) return;
      if (Date.now() > pending.expiresAt) {
        stopByondPoll();
        byondPending = null;
        byondError = 'byond_oneclick_expired';
        renderPassportSection();
        return;
      }
      byondPollInFlight = true;
      try {
        const res = await fetch(
          `${pending.hubOrigin}/api/v1/auth/byond/poll?session_id=${encodeURIComponent(sid)}`,
          { method: 'GET', cache: 'no-store', credentials: 'omit' },
        );
        if (!byondPending || byondPending.sessionId !== sid || !card.isConnected) return;
        const data = (await res.json().catch(() => ({}))) as {
          status?: string;
          passport?: string;
          error?: string;
        };
        if (data.status === 'verified' && typeof data.passport === 'string' && data.passport.trim()) {
          await completePassportLogin(data.passport, pending.hubOrigin);
        } else if (data.status === 'expired') {
          stopByondPoll();
          byondPending = null;
          byondError = 'byond_oneclick_expired';
          renderPassportSection();
        } else if (data.status === 'error') {
          stopByondPoll();
          byondPending = null;
          byondError = mapErrorLabel(data.error);
          renderPassportSection();
        }
      } catch {
        /* ignore transient poll error */
      } finally {
        byondPollInFlight = false;
      }
    };
    byondPollTimer = setInterval(() => { void pollOnce(); }, pollIntervalMs);
  }

  function renderPassportSection() {
    if (!passportSection || !passportHub) return;
    passportSection.replaceChildren();
    const msg = feedback();
    if (byondError) msg.textContent = tr(byondError);
    if (!byondPending) {
      const startBtn = el('button', isPubkey ? 'primary' : 'shell-btn');
      startBtn.id = 'auth-byond-oneclick-btn';
      startBtn.type = 'button';
      if (!isPubkey) {
        startBtn.style.width = '100%';
        startBtn.style.minHeight = '36px';
      }
      startBtn.disabled = byondStarting || byondExchanging;
      startBtn.textContent = tr('byond_oneclick');
      startBtn.onclick = async () => {
        if (byondStarting || byondExchanging) return;
        byondStarting = true;
        byondError = null;
        renderPassportSection();
        try {
          const origins = hubOriginsFor(passportHub);
          const { origin, data } = await hubApi<{
            ok?: boolean;
            session_id?: string;
            byond_url?: string;
            expires_in?: number;
          }>(origins, 'byond/start', { mode: 'login' });
          const sessionId = String(data.session_id ?? '').trim();
          const byondUrl = String(data.byond_url ?? '').trim();
          const expiresIn = Math.max(30, Number(data.expires_in ?? 300) || 300);
          if (!sessionId || !/^byond:\/\//i.test(byondUrl)) {
            throw new ApiError(502, 'unavailable');
          }
          byondPending = {
            sessionId,
            byondUrl,
            hubOrigin: origin,
            expiresAt: Date.now() + expiresIn * 1000,
          };
          openByondUrl(byondUrl, nav?.assign);
          startByondPoll(byondPending);
        } catch (err) {
          byondError = err instanceof ApiError ? err.reason : 'unavailable';
        } finally {
          byondStarting = false;
          if (card.isConnected) renderPassportSection();
        }
      };
      const hubBtn = el('button', 'shell-btn');
      hubBtn.id = 'auth-hub-login-btn';
      hubBtn.type = 'button';
      hubBtn.style.width = '100%';
      hubBtn.style.minHeight = '36px';
      hubBtn.disabled = byondStarting || byondExchanging;
      hubBtn.textContent = tr('hub_login');
      hubBtn.onclick = () => {
        const preferredHub = hubOriginsFor(passportHub)[0] ?? 'https://dmrun.org';
        const returnUrl = `${location.origin}${location.pathname}`;
        const target = `${preferredHub}/?passport_return=${encodeURIComponent(returnUrl)}`;
        (nav?.assign ?? ((url: string) => location.assign(url)))(target);
      };
      passportSection.append(startBtn, hubBtn, note('byond_oneclick_hint'), msg);
      return;
    }

    const active = byondPending;
    const waitNote = note('byond_oneclick_waiting');
    waitNote.style.color = 'var(--fg)';
    waitNote.style.fontWeight = '600';
    const actionsRow = el('div');
    actionsRow.style.display = 'flex';
    actionsRow.style.gap = '8px';
    actionsRow.style.flexWrap = 'wrap';

    const reopen = el('a', 'shell-btn');
    reopen.id = 'auth-byond-reopen';
    reopen.href = active.byondUrl;
    reopen.style.textDecoration = 'none';
    reopen.textContent = tr('byond_oneclick_reopen');
    if (nav?.assign) {
      reopen.onclick = (e) => {
        e.preventDefault();
        openByondUrl(active.byondUrl, nav.assign);
      };
    }

    const cancelBtn = button('byond_oneclick_cancel', () => {
      stopByondPoll();
      byondPending = null;
      byondError = null;
      byondFallbackDraft = '';
      renderPassportSection();
    });
    cancelBtn.id = 'auth-byond-cancel';
    actionsRow.append(reopen, cancelBtn);

    const copyByondAddress = async (text: string): Promise<boolean> => {
      try {
        if (navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(text);
          return true;
        }
      } catch { /* fall through to textarea copy fallback */ }
      try {
        const ta = document.createElement('textarea');
        ta.value = text;
        ta.setAttribute('readonly', '');
        ta.style.position = 'fixed';
        ta.style.opacity = '0';
        ta.style.pointerEvents = 'none';
        document.body.append(ta);
        ta.focus();
        ta.select();
        const ok = typeof document.execCommand === 'function' ? document.execCommand('copy') : false;
        ta.remove();
        return ok;
      } catch {
        return false;
      }
    };

    const addrRow = el('div');
    addrRow.style.display = 'flex';
    addrRow.style.gap = '6px';
    addrRow.style.alignItems = 'center';
    const addrInput = el('input');
    addrInput.id = 'auth-byond-addr';
    addrInput.type = 'text';
    addrInput.readOnly = true;
    addrInput.value = active.byondUrl;
    addrInput.style.flex = '1';
    addrInput.style.minWidth = '0';
    addrInput.style.fontFamily = 'var(--mono)';
    addrInput.style.fontSize = '12px';
    addrInput.onfocus = () => addrInput.select();
    addrInput.onclick = () => addrInput.select();

    let copyResetTimer: ReturnType<typeof setTimeout> | undefined;
    const copyBtn = button('byond_oneclick_copy_addr', () => {
      void copyByondAddress(active.byondUrl).then((copied) => {
        if (!copied || !copyBtn.isConnected) return;
        copyBtn.textContent = tr('byond_oneclick_copied');
        if (copyResetTimer) clearTimeout(copyResetTimer);
        copyResetTimer = setTimeout(() => {
          if (copyBtn.isConnected) copyBtn.textContent = tr('byond_oneclick_copy_addr');
        }, 1800);
      });
    });
    copyBtn.id = 'auth-byond-copy';
    addrRow.append(addrInput, copyBtn);

    const fbForm = el('form');
    fbForm.id = 'auth-byond-fallback-form';
    fbForm.style.display = 'grid';
    fbForm.style.gap = '8px';
    const fbInput = el('input');
    fbInput.id = 'auth-byond-fallback-code';
    fbInput.name = 'code';
    fbInput.type = 'text';
    fbInput.maxLength = 16;
    fbInput.placeholder = tr('byond_oneclick_fallback_ph');
    fbInput.value = byondFallbackDraft;
    fbInput.oninput = () => { byondFallbackDraft = fbInput.value; };
    const fbBtn = button('byond_oneclick_fallback_btn');
    fbBtn.id = 'auth-byond-fallback-submit';
    fbForm.append(note('byond_oneclick_fallback_hint'), fbInput, fbBtn);
    fbForm.onsubmit = async (e) => {
      e.preventDefault();
      const code = fbInput.value.trim();
      if (!code || fbBtn.disabled || byondExchanging) return;
      fbBtn.disabled = true;
      byondError = null;
      msg.textContent = '';
      try {
        const origins = [active.hubOrigin, ...hubOriginsFor(passportHub).filter((o) => o !== active.hubOrigin)];
        const { origin, data } = await hubApi<{ ok?: boolean; passport?: string }>(
          origins,
          'byond/redeem',
          { code, mode: 'login' },
        );
        if (!data.passport?.trim()) throw new ApiError(502, 'unavailable');
        await completePassportLogin(data.passport, origin);
      } catch (err) {
        byondError = err instanceof ApiError ? err.reason : 'unavailable';
        msg.textContent = tr(byondError);
      } finally {
        fbBtn.disabled = false;
      }
    };

    passportSection.append(waitNote, actionsRow, addrRow, fbForm, msg);
  }

  const formHubCooldown = { until: 0 };

  function render() {
    if (pubkeyNotice) {
      pubkeyNotice.textContent = tr(
        sso || config.byond_native_enabled || passportHub ? 'pubkey_notice' : 'pubkey_only_notice',
      );
    }
    tabs.replaceChildren();
    form.replaceChildren();
    if (options.length === 0) {
      tabs.hidden = true;
      form.hidden = true;
      return;
    }

    // Unified DMRun Global Email OTP Login + Auto-Register flow when passport_hub is enabled
    if (passportHub) {
      tabs.hidden = true;
      form.hidden = false;
      const msg = feedback();
      if (notice) msg.textContent = tr(notice);

      if (hubSetup) {
        const activeSetup = hubSetup;
        const headingEl = el('h2');
        headingEl.style.margin = '0 0 6px';
        headingEl.style.fontSize = '16px';
        headingEl.textContent = tr('setup_title');
        const hintEl = el('p', 'auth-note');
        hintEl.textContent = tr('setup_hint').replace('{email}', activeSetup.email);
        form.append(headingEl, hintEl);
        field(form, 'key', 'key', 'text', 'nickname');
        form.append(note('keyHint'));
        const pwInput = field(form, 'password', 'setup_password', 'password', 'new-password');
        pwInput.required = false;
        submit(form, 'setup_submit', msg, async values => {
          const key = values.key.trim();
          const password = values.password ?? '';
          if (password && Array.from(password).length < 8) {
            throw new ApiError(400, 'weak_password');
          }
          const origins = [activeSetup.hubOrigin, ...hubOriginsFor(passportHub).filter(o => o !== activeSetup.hubOrigin)];
          const { origin, data } = await hubApi<{ ok?: boolean; passport?: string }>(
            origins,
            'complete-profile',
            { setup_token: activeSetup.setupToken, key, ...(password ? { password } : {}) },
          );
          if (!data.passport?.trim()) throw new ApiError(502, 'unavailable');
          saveStoredHubPassport(data.passport, origin);
          const session = await api<Session>('passport/exchange', { passport: data.passport });
          save(session);
          hubSetup = null;
          stopByondPoll();
          off();
          onAuth(session);
        });
        const cancelBtn = button('setup_cancel', () => { hubSetup = null; notice = undefined; render(); });
        cancelBtn.id = 'auth-hub-setup-cancel';
        form.append(cancelBtn);
        return;
      }

      if (hubMode === 'byond' && config.byond_native_enabled) {
        form.append(note('byondSteps'), nativeLink(config), note('linkHint'));
        field(form, 'code', 'ticket', 'text', 'one-time-code');
        submit(form, 'redeem', msg, async values => {
          const session = await api<Session>('byond/redeem', values);
          save(session);
          stopByondPoll();
          off();
          onAuth(session);
        });
        form.append(button('use_otp', () => { hubMode = 'otp'; notice = undefined; render(); }));
        return;
      }

      if (hubMode === 'otp') {
        form.append(note('otp_hint'));
        const email = field(form, 'email', 'email', 'email', 'email');
        hubCodeField(form, email, hubOriginsFor(passportHub), 'otp', msg, formHubCooldown, 'auth-hub-send-code');
        submit(form, 'otp_submit', msg, async values => {
          const { origin, data } = await hubApi<{
            ok?: boolean;
            needs_username?: boolean;
            setup_token?: string;
            email?: string;
            passport?: string;
          }>(
            hubOriginsFor(passportHub),
            'email-otp',
            { email: values.email.trim(), code: values.code.trim() },
          );
          if (data.needs_username && data.setup_token?.trim()) {
            hubSetup = {
              setupToken: data.setup_token.trim(),
              email: (data.email ?? values.email).trim(),
              hubOrigin: origin,
            };
            notice = undefined;
            render();
            form.querySelector('input')?.focus();
            return;
          }
          if (!data.passport?.trim()) throw new ApiError(502, 'unavailable');
          saveStoredHubPassport(data.passport, origin);
          const session = await api<Session>('passport/exchange', { passport: data.passport });
          save(session);
          stopByondPoll();
          off();
          onAuth(session);
        });
        const pwBtn = button('use_password', () => { hubMode = 'password'; notice = undefined; render(); });
        pwBtn.id = 'auth-toggle-password-login';
        form.append(pwBtn);
        if (config.byond_native_enabled) {
          form.append(button('byond', () => { hubMode = 'byond'; notice = undefined; render(); }));
        }
        return;
      }

      if (hubMode === 'reset') {
        const email = field(form, 'email', 'email', 'email', 'email');
        field(form, 'new_password', 'new_password', 'password', 'new-password');
        hubCodeField(form, email, hubOriginsFor(passportHub), 'reset', msg, formHubCooldown, 'auth-hub-send-code');
        submit(form, 'reset', msg, async values => {
          await hubApi(hubOriginsFor(passportHub), 'reset-password', {
            email: values.email.trim(),
            code: values.code.trim(),
            new_password: values.new_password,
          });
          hubMode = 'password';
          notice = 'changed';
          render();
        });
        form.append(button('use_otp', () => { hubMode = 'otp'; notice = undefined; render(); }));
        return;
      }

      // Optional password sign-in sub-mode (tries DMRun Hub first, with legacy local fallback)
      field(form, 'email', 'email', 'email', 'username');
      field(form, 'password', 'password', 'password', 'current-password');
      submit(form, 'login', msg, async values => {
        try {
          const { origin, data } = await hubApi<{
            ok?: boolean;
            needs_username?: boolean;
            setup_token?: string;
            email?: string;
            passport?: string;
          }>(
            hubOriginsFor(passportHub),
            'login',
            { email: values.email.trim(), password: values.password },
          );
          if (data.needs_username && data.setup_token?.trim()) {
            hubSetup = {
              setupToken: data.setup_token.trim(),
              email: (data.email ?? values.email).trim(),
              hubOrigin: origin,
            };
            notice = undefined;
            render();
            return;
          }
          if (data.passport?.trim()) {
            saveStoredHubPassport(data.passport, origin);
            const session = await api<Session>('passport/exchange', { passport: data.passport });
            save(session);
            stopByondPoll();
            off();
            onAuth(session);
            return;
          }
        } catch (hubErr) {
          if (!(hubErr instanceof ApiError && (hubErr.status === 401 || hubErr.reason === 'invalid_credentials'))) {
            throw hubErr;
          }
          const session = await api<Session>('login', values);
          save(session);
          stopByondPoll();
          off();
          onAuth(session);
          return;
        }
        throw new ApiError(502, 'unavailable');
      });
      const backOtpBtn = button('use_otp', () => { hubMode = 'otp'; notice = undefined; render(); });
      backOtpBtn.id = 'auth-toggle-otp-login';
      form.append(backOtpBtn, button('forgot', () => { hubMode = 'reset'; notice = undefined; render(); }));
      return;
    }

    tabs.hidden = false;
    form.hidden = false;
    for (const option of options) {
      const b = button(option, () => { tab = option; notice = undefined; render(); });
      b.setAttribute('aria-pressed', String(tab === option));
      tabs.append(b);
    }
    const msg = feedback();
    if (notice) msg.textContent = tr(notice);
    if (tab === 'byond') {
      form.append(note('byondSteps'), nativeLink(config), note('linkHint'));
      field(form, 'code', 'ticket', 'text', 'one-time-code');
    } else {
      const email = field(form, 'email', 'email', 'email', 'username');
      if (tab === 'register') { field(form, 'key', 'key', 'text', 'nickname'); form.append(note('keyHint')); }
      const reset = tab === 'reset';
      field(form, reset ? 'new_password' : 'password', tab === 'login' ? 'password' : 'new_password', 'password', tab === 'login' ? 'current-password' : 'new-password');
      if (reset || tab === 'register' && config.mode === 'email-verify') {
        codeField(form, email, reset ? 'reset' : 'register', msg);
      }
    }
    const active = tab;
    submit(form, tab === 'byond' ? 'redeem' : tab, msg, async values => {
      if (active === 'reset') {
        await api('reset-password', values);
        tab = 'login'; notice = 'changed'; render();
        return;
      }
      const session = await api<Session>(active === 'byond' ? 'byond/redeem' : active, values);
      save(session);
      stopByondPoll();
      off();
      onAuth(session);
    });
    if (tab === 'login' && config.mail_enabled) form.append(button('forgot', () => { tab = 'reset'; notice = undefined; render(); }));
  }
  const off = onLocaleChange(() => {
    if (!card.isConnected) { stopByondPoll(); off(); return; }
    feedbackLogin(feedbackSection, sso, ssoError, desktopSso);
    renderPassportSection();
    const inputs = Array.from(form.querySelectorAll('input'), i => i.value);
    render();
    form.querySelectorAll('input').forEach((i, n) => { i.value = inputs[n] ?? ''; });
  });
  feedbackLogin(feedbackSection, sso, ssoError, desktopSso);
  renderPassportSection();
  render();
  form.querySelector('input')?.focus();
}

function hubCodeField(
  form: HTMLElement,
  address: HTMLInputElement,
  origins: readonly string[],
  purpose: 'otp' | 'bind' | 'register' | 'reset',
  msg: HTMLElement,
  cooldownRef: { until: number },
  btnId = 'auth-bind-send-code',
) {
  field(form, 'code', 'code', 'text', 'one-time-code');
  const b = button('send', async () => {
    if (!address.reportValidity()) return;
    b.disabled = true;
    try {
      const { data } = await hubApi<{ ok?: boolean; cooldown?: number }>(origins, 'send-code', {
        email: address.value.trim(),
        purpose,
      });
      const cd = Number(data.cooldown ?? 60) || 60;
      cooldownRef.until = Date.now() + cd * 1000;
      msg.textContent = tr('sent');
    } catch (err) {
      report(msg, err);
    }
    tick();
  });
  b.id = btnId;
  function tick() {
    const seconds = Math.ceil((cooldownRef.until - Date.now()) / 1000);
    b.disabled = seconds > 0;
    b.textContent = seconds > 0 ? tr('send') + ` (${seconds}s)` : tr('send');
    if (seconds > 0 && b.isConnected) b.ownerDocument.defaultView?.setTimeout(tick, 1000);
  }
  form.append(b);
  tick();
}

function accountPanel(config: Config, initial: Account) {
  const trigger = document.getElementById('auth-account') as HTMLButtonElement;
  const dialog = document.getElementById('auth-dialog') as HTMLDialogElement;
  const settingsSession = document.getElementById('settings-session');
  if (settingsSession) settingsSession.hidden = true;
  document.getElementById('auth-logout')?.remove();
  document.getElementById('shell-logout')?.remove();
  let account = initial;
  type Action = 'change' | 'attach' | 'verify' | 'bind_dmrun' | 'hub_set_password';
  let editing: Action | undefined;
  let linkCode = '';
  let statusNotice: Label | undefined;
  const hubCooldown = { until: 0 };
  async function open() {
    editing = undefined;
    statusNotice = undefined;
    render();
    dialog.showModal();
    try {
      const current = await api<Account>('me', undefined, token);
      if (current.email !== account.email || current.ckey !== account.ckey || current.email_verified !== account.email_verified) {
        account = current;
        render();
      }
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) { signOut(); reloadGamePage(); }
      else report(dialog.querySelector('.auth-feedback')!, err);
    }
  }
  function render() {
    trigger.textContent = tr('account');
    trigger.title = [account.key || account.ckey, account.email].filter(Boolean).join(' · ');
    dialog.replaceChildren();
    const title = el('h2');
    title.id = 'auth-dialog-title';
    title.textContent = tr('account');
    const identity = el('p');
    identity.textContent = [account.email, 'ckey · ' + account.ckey, account.byond_ckey && tr('linked')].filter(Boolean).join(' · ');
    const msg = feedback();
    if (statusNotice) msg.textContent = tr(statusNotice);
    dialog.append(title, identity);

    const storedHub = config.passport_hub?.enabled ? loadStoredHubPassport(config.passport_hub) : null;
    if (storedHub?.claims.has_dmrun_account) {
      const boundNote = el('p', 'auth-note');
      boundNote.id = 'auth-dmrun-bound-note';
      boundNote.textContent = storedHub.claims.email
        ? `${tr('bind_dmrun_done')} (${storedHub.claims.email})`
        : tr('bind_dmrun_done');
      dialog.append(boundNote);
    }

    if (config.byond_native_enabled && !account.byond_ckey) {
      dialog.append(button('link', async () => {
        try { linkCode = (await api<{ code: string }>('byond/link-start', {}, token)).code; render(); }
        catch (err) { report(msg, err); }
      }));
      if (linkCode) {
        const code = el('code'); code.textContent = '.byondlink ' + linkCode;
        dialog.append(note('linkSteps'), nativeLink(config), code);
      }
    }
    if (!editing) {
      if (storedHub && !storedHub.claims.has_dmrun_account) {
        const bindBtn = button('bind_dmrun', () => {
          editing = 'bind_dmrun';
          statusNotice = undefined;
          render();
        });
        bindBtn.id = 'auth-bind-dmrun-btn';
        dialog.append(bindBtn);
      }
      if (storedHub && storedHub.claims.has_dmrun_account) {
        const setPwBtn = button(storedHub.claims.has_password ? 'change' : 'set_password', () => {
          editing = 'hub_set_password';
          statusNotice = undefined;
          render();
        });
        setPwBtn.id = 'auth-hub-set-password-btn';
        dialog.append(setPwBtn);
      }
      if (config.mode !== 'pubkey' && !storedHub) {
        const edit = (action: 'change' | 'attach' | 'verify') => dialog.append(button(action, () => { editing = action; statusNotice = undefined; render(); }));
        if (account.email) edit('change');
        if (config.mail_enabled && account.byond_ckey && !account.email_verified) edit(account.email ? 'verify' : 'attach');
      }
    } else if (editing === 'hub_set_password' && storedHub) {
      const form = el('form');
      form.id = 'auth-hub-set-password-form';
      dialog.append(form);
      const origins = [storedHub.hubOrigin, ...hubOriginsFor(config.passport_hub).filter((o) => o !== storedHub.hubOrigin)];
      field(form, 'password', 'new_password', 'password', 'new-password');
      submit(form, storedHub.claims.has_password ? 'change' : 'set_password', msg, async values => {
        if (Array.from(values.password).length < 8) throw new ApiError(400, 'weak_password');
        const { origin, data } = await hubApi<{ ok?: boolean; passport?: string }>(
          origins,
          'set-password',
          { password: values.password },
          storedHub.passport,
        );
        if (!data.passport?.trim()) throw new ApiError(502, 'unavailable');
        saveStoredHubPassport(data.passport, origin);
        editing = undefined;
        statusNotice = 'set_password_done';
        render();
      });
    } else if (editing === 'bind_dmrun' && storedHub) {
      const form = el('form');
      form.id = 'auth-bind-dmrun-form';
      dialog.append(note('bind_dmrun_hint'), form);
      const origins = [storedHub.hubOrigin, ...hubOriginsFor(config.passport_hub).filter((o) => o !== storedHub.hubOrigin)];
      const address = field(form, 'email', 'email', 'email', 'email');
      hubCodeField(form, address, origins, 'bind', msg, hubCooldown);
      const pwIn = field(form, 'password', 'setup_password', 'password', 'new-password');
      pwIn.required = false;
      const keyIn = field(form, 'key', 'bind_dmrun_key', 'text', 'nickname');
      keyIn.required = false;
      submit(form, 'bind_dmrun_submit', msg, async values => {
        const payload: Record<string, unknown> = {
          email: values.email.trim(),
          code: values.code.trim(),
        };
        if (values.password) {
          if (Array.from(values.password).length < 8) throw new ApiError(400, 'weak_password');
          payload.password = values.password;
        }
        if (values.key?.trim()) payload.key = values.key.trim();
        const { origin, data } = await hubApi<{ ok?: boolean; passport?: string }>(
          origins,
          'byond/bind-dmrun',
          payload,
          storedHub.passport,
        );
        if (!data.passport?.trim()) throw new ApiError(502, 'unavailable');
        saveStoredHubPassport(data.passport, origin);
        editing = undefined;
        statusNotice = 'bind_dmrun_done';
        render();
      });
    } else if ((editing === 'change' || editing === 'attach' || editing === 'verify') && config.mode !== 'pubkey') {
      const form = el('form');
      dialog.append(form);
      const action = editing;
      if (action === 'change') field(form, 'password', 'password', 'password', 'current-password');
      else {
        const address = field(form, 'email', 'email', 'email', 'email');
        address.value = account.email ?? '';
        codeField(form, address, 'register', msg);
      }
      field(form, 'new_password', 'new_password', 'password', 'new-password');
      submit(form, action, msg, async values => {
        save(await api<Session>(action === 'change' ? 'change-password' : 'attach-email', values, token));
        reloadGamePage();
      });
    }
    if (!msg.isConnected) dialog.append(msg);
    const logoutBtn = button('logout', () => { void performLogout(); });
    logoutBtn.id = 'auth-dialog-logout';
    dialog.append(logoutBtn, button('close', () => dialog.close()));
  }
  trigger.hidden = false;
  trigger.onclick = () => void open();
  onLocaleChange(render);
  render();
}

async function loadConfig(): Promise<Config | null> {
  for (let attempt = 0; ; attempt++) {
    try {
      const config = await api<Config>('config', undefined, '', AbortSignal.timeout(4000));
      if (!['legacy', 'email', 'email-verify', 'pubkey'].includes(config?.mode)) throw new Error('Invalid auth config');
      return config;
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) return null;
      if (attempt === 1) throw err;
    }
  }
}

export async function startAuth(
  legacy: () => void,
  play: (key: string, locale: Locale, token: string) => void,
  nav?: AuthNav,
) {
  const desktopInitialAction = takeDesktopSsoInitialAction();
  const feedbackReturn = takeFeedbackReturn();
  const passportHandoff = takeHubPassportHandoff();
  initLoginBackdrop();
  const progress = document.getElementById('auth-progress')!;
  const failure = document.getElementById('auth-config-error')!;
  const retry = document.getElementById('auth-retry')!;
  const assignNav = nav?.assign ?? ((url: string) => location.assign(url));
  const replaceNav = nav?.replace ?? ((url: string) => location.replace(url));

  async function connect() {
    progress.hidden = false;
    failure.hidden = true;
    try {
      const config = await loadConfig();
      if (!config || config.mode === 'legacy') {
        progress.hidden = true;
        legacy();
        return;
      }
      const desktopSso = getDesktopSso();
      const enter = (account: Account) => {
        accountPanel(config, account);
        play(account.key, currentLocale(), token);
      };
      const onAuthenticated = desktopSso
        ? (session: Session) => handoffToDesktop(desktopSso, session, replaceNav)
        : (session: Session) => enter(session);
      token = store.get(storageKey()) ?? '';
      if (feedbackReturn) {
        let error: SsoError = 'upstream_error';
        if (feedbackReturn.code !== null) {
          try {
            const session = await api<Session>('sso/exchange', { code: feedbackReturn.code }, '', AbortSignal.timeout(4000));
            save(session);
            try {
              const hist = document.defaultView?.history ?? globalThis.history;
              const params = new URLSearchParams(location.search);
              const hadSsoQuery = params.has('sso-code') || params.has('sso-error')
                || params.has('sso_code') || params.has('sso_error');
              if (hadSsoQuery) {
                params.delete('sso-code');
                params.delete('sso-error');
                params.delete('sso_code');
                params.delete('sso_error');
              }
              if ((hadSsoQuery || location.hash) && hist?.replaceState) {
                const nextSearch = params.toString();
                hist.replaceState(hist.state, '', location.pathname + (nextSearch ? `?${nextSearch}` : ''));
              }
            } catch { /* ignore history restrictions */ }
            onAuthenticated(session);
            return;
          } catch (err) {
            if (err instanceof ApiError && err.status === 401) error = 'sso_expired';
          }
        } else if (feedbackReturn.error && ssoErrors.includes(feedbackReturn.error)) {
          error = feedbackReturn.error as SsoError;
        }
        loginCard(config, onAuthenticated, error, desktopSso, nav);
        return;
      }
      if (passportHandoff && config.passport_hub?.enabled) {
        try {
          const hubOrigin = passportHandoff.hubOrigin ?? hubOriginsFor(config.passport_hub)[0] ?? 'https://dmrun.org';
          saveStoredHubPassport(passportHandoff.passport, hubOrigin);
          const session = await api<Session>(
            'passport/exchange',
            { passport: passportHandoff.passport },
            '',
            AbortSignal.timeout(6000),
          );
          save(session);
          onAuthenticated(session);
          return;
        } catch (err) {
          clearStoredHubPassport();
          const reason: Label = err instanceof ApiError ? err.reason : 'unavailable';
          loginCard(config, onAuthenticated, undefined, desktopSso, nav, reason);
          return;
        }
      }
      if (desktopSso) {
        if (desktopInitialAction === 'login') {
          if (config.sso?.enabled) {
            assignNav(config.sso.login_url);
            return;
          }
          loginCard(config, onAuthenticated, undefined, desktopSso, nav);
          return;
        }
        if (token) {
          try {
            const account = await api<Account>('me', undefined, token, AbortSignal.timeout(4000));
            handoffToDesktop(desktopSso, { ...account, session_token: token }, replaceNav);
            return;
          } catch (err) {
            if (!(err instanceof ApiError && err.status === 401)) throw err;
            signOut();
          }
        }
        if (desktopInitialAction === 'entry' && config.sso?.enabled) {
          assignNav(config.sso.entry_url);
          return;
        }
        loginCard(config, onAuthenticated, undefined, desktopSso, nav);
        return;
      }
      if (token) {
        try { enter(await api<Account>('me', undefined, token, AbortSignal.timeout(4000))); return; }
        catch (err) { if (!(err instanceof ApiError && err.status === 401)) throw err; signOut(); }
      }
      if (config.passport_hub?.enabled) {
        const storedHub = loadStoredHubPassport(config.passport_hub);
        if (storedHub) {
          try {
            const session = await api<Session>(
              'passport/exchange',
              { passport: storedHub.passport },
              '',
              AbortSignal.timeout(6000),
            );
            save(session);
            onAuthenticated(session);
            return;
          } catch {
            clearStoredHubPassport();
          }
        }
      }
      loginCard(config, onAuthenticated, undefined, undefined, nav);
    } catch {
      progress.hidden = true;
      failure.hidden = false;
    }
  }

  retry.onclick = () => { if (!failure.hidden) void connect(); };
  await connect();
}
