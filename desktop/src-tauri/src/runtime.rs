//! The browser runtime and the origin of the bundled loading page.

use tauri::Url;
use tauri_runtime_cef::{Cef, SandboxPolicy};

pub(crate) type Shell = tauri_runtime_cef::CefRuntime;
pub(crate) type AppHandle = tauri::AppHandle<Shell>;
pub(crate) type WebviewWindow = tauri::WebviewWindow<Shell>;

pub(crate) fn builder() -> tauri::Builder<Shell> {
    #[cfg(all(windows, debug_assertions, feature = "cef-windows-preview"))]
    let sandbox = SandboxPolicy::Auto;
    #[cfg(not(all(windows, debug_assertions, feature = "cef-windows-preview")))]
    let sandbox = SandboxPolicy::Required;
    tauri::Builder::<Shell>::new().runtime(Cef::default().sandbox(sandbox))
}

pub(crate) fn loading_page() -> Url {
    Url::parse("http://tauri.localhost/index.html").expect("a fixed, valid address")
}
