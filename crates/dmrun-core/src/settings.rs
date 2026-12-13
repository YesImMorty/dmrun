pub use std::env::{var as env_var, var_os as env_var_os};

pub fn early_observer_views_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_var("DMRUN_OBSERVER_EARLY_VIEW").as_deref() == Ok("1"))
}

pub fn input_observer_views_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_var("DMRUN_INPUT_OBSERVER_VIEW").as_deref() == Ok("1"))
}

pub fn trace_input_observer_views() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_var_os("DMRUN_TRACE_PHASES").is_some())
}
