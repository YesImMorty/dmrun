//! Compile-time stub implementation of the native WebView host for headless / CI /
//! `--no-default-features` builds.

use super::{
    NativeWebViewConfig, NativeWebViewEvent, WebViewModifierKeys, WebViewMouseEventKind,
};

#[derive(Debug, Default)]
pub struct StubWebViewHost {
    visible: bool,
    width: u32,
    height: u32,
    scale_factor: f64,
    current_url: Option<String>,
    last_eval: Option<String>,
}

impl StubWebViewHost {
    pub fn new(config: NativeWebViewConfig) -> Self {
        Self {
            visible: config.initial_visible,
            width: config.width,
            height: config.height,
            scale_factor: config.scale_factor,
            current_url: config.initial_url,
            last_eval: None,
        }
    }

    pub fn navigate(&mut self, url: &str) -> Result<(), String> {
        self.current_url = Some(url.to_string());
        Ok(())
    }

    pub fn navigate_html(&mut self, _html: &str) -> Result<(), String> {
        Ok(())
    }

    pub fn eval_js(&mut self, script: &str) -> Result<(), String> {
        self.last_eval = Some(script.to_string());
        Ok(())
    }

    pub fn set_visible(&mut self, visible: bool) -> Result<(), String> {
        self.visible = visible;
        Ok(())
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn is_ready(&self) -> bool {
        false
    }

    pub fn resize(&mut self, phys_w: u32, phys_h: u32, scale_factor: f64) -> Result<(), String> {
        self.width = phys_w.max(1);
        self.height = phys_h.max(1);
        self.scale_factor = scale_factor.max(0.5);
        Ok(())
    }

    pub fn forward_mouse_input(
        &mut self,
        _kind: WebViewMouseEventKind,
        _phys_x: f32,
        _phys_y: f32,
        _mods: WebViewModifierKeys,
    ) -> Result<(), String> {
        Ok(())
    }

    pub fn forward_focus(&mut self, _focused: bool) -> Result<(), String> {
        Ok(())
    }

    pub fn poll_events(&mut self) -> Vec<NativeWebViewEvent> {
        Vec::new()
    }

    pub fn current_url(&self) -> Option<&str> {
        self.current_url.as_deref()
    }

    pub fn dimensions(&self) -> (u32, u32, f64) {
        (self.width, self.height, self.scale_factor)
    }
}
