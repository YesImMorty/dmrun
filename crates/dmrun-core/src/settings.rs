pub use std::env::{var as env_var, var_os as env_var_os};

pub fn early_observer_views_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_var("DMRUN_OBSERVER_EARLY_VIEW").as_deref() == Ok("1"))
}

pub fn input_observer_views_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_var("DMRUN_INPUT_OBSERVER_VIEW").as_deref() == Ok("1"))
}

pub fn parse_early_input_views_enabled(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0"))
}

pub fn early_input_views_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        parse_early_input_views_enabled(env_var("DMRUN_EARLY_INPUT_VIEW").ok().as_deref())
    })
}

pub fn trace_input_observer_views() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| env_var_os("DMRUN_TRACE_PHASES").is_some())
}

#[cfg(test)]
mod tests {
    use super::parse_early_input_views_enabled;

    #[test]
    fn early_input_views_defaults_enabled_and_opts_out_on_zero() {
        assert!(parse_early_input_views_enabled(None));
        assert!(parse_early_input_views_enabled(Some("")));
        assert!(parse_early_input_views_enabled(Some("1")));
        assert!(!parse_early_input_views_enabled(Some("0")));
        assert!(!parse_early_input_views_enabled(Some(" 0 ")));
    }
}
