pub mod chat_html;
pub mod i18n;
pub mod icons;
pub mod launcher;
pub mod motion;
pub mod settings;
pub mod skin_controls;
pub mod theme;
pub mod workspace;

pub use chat_html::{ChatEntry, ChatRun, parse_chat_html};
pub use i18n::{UiLocale, localize_auth_error};
pub use icons::{VectorIcon, draw_icon, paint_icon};
pub use launcher::{LauncherAction, LauncherState, cover_uv_rect};
pub use motion::{
    AnimatedTabPill, CardHoverLift, PulseGlow, SmoothCollapse, SpringConfig, SpringF32, Toast,
    ToastSeverity, ToastStack,
};
pub use settings::SettingsDrawerState;
pub use skin_controls::{ClientSkinControl, ClientSkinTree, SkinControlAction, parse_winset_params};
pub use theme::{Palette, apply_obsidian_violet_theme};
pub use workspace::{WorkspaceAction, WorkspaceState};
