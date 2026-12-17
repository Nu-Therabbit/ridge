//! The Camera tool on Linux. The page shows the camera with the browser's own `getUserMedia` (the same on every platform), so all
//! the backend does is let the webview do it: WebKitGTK ships with media capture off and asks a permission handler for everything
//! else, so it is switched on and the handler answers for Ridge's own page and for the camera only.

use tauri::WebviewWindow;
use webkit2gtk::glib::prelude::Cast;
use webkit2gtk::{PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, UserMediaPermissionRequestExt, WebViewExt};

/// The origin of `uri`, "scheme://host[:port]": up to the first `/`, `?` or `#` after the scheme. A user part (`user@host`) stays in
/// it, so it never equals an origin of Ridge's.
fn origin(uri: &str) -> Option<&str> {
    let after = uri.find("://")? + 3;
    let end = uri[after..].find(['/', '?', '#']).map_or(uri.len(), |i| after + i);
    Some(&uri[..end])
}

/// Whether `uri` is a page of Ridge itself, by its exact origin: the app's own, or the dev server in a debug build only. A prefix
/// would let `http://tauri.localhost.example.com` or `http://localhost:1420@example.com` through.
fn own_page(uri: &str) -> bool {
    matches!(origin(uri), Some("tauri://localhost" | "http://tauri.localhost")) || (cfg!(debug_assertions) && origin(uri) == Some("http://localhost:1420"))
}

/// Allows a video-only media request from Ridge's own page; the microphone and anything from another page is refused.
fn allowed(uri: &str, video: bool, audio: bool) -> bool {
    own_page(uri) && video && !audio
}

/// Called once, after the window exists.
pub fn install(window: &WebviewWindow) {
    let _ = window.with_webview(|webview| {
        let view = webview.inner();
        if let Some(settings) = WebViewExt::settings(&view) {
            settings.set_enable_media_stream(true);
        }
        view.connect_permission_request(|view, request| {
            let Some(media) = request.downcast_ref::<UserMediaPermissionRequest>() else { return false };
            let uri = view.uri().map(|u| u.to_string()).unwrap_or_default();
            if allowed(&uri, media.is_for_video_device(), media.is_for_audio_device()) {
                request.allow();
            } else {
                request.deny();
            }
            true
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_camera_for_crests_own_page_is_allowed() {
        assert!(allowed("tauri://localhost/index.html", true, false));
        assert_eq!(allowed("http://localhost:1420/", true, false), cfg!(debug_assertions), "the dev server, in a debug build only");
        assert!(!allowed("tauri://localhost/", true, true), "a microphone too");
        assert!(!allowed("tauri://localhost/", false, true), "the microphone alone");
        assert!(!allowed("https://example.com/", true, false), "another page");
        assert!(!allowed("http://localhost:8080/", true, false), "another local server");
        assert!(!allowed("", true, false));
    }

    #[test]
    fn a_page_is_crests_by_its_exact_origin_only() {
        assert!(own_page("tauri://localhost") && own_page("http://tauri.localhost/settings.html?x#y"));
        assert!(!own_page("http://tauri.localhost.example.com/"), "a longer host");
        assert!(!own_page("tauri://localhost.example.com/"));
        assert!(!own_page("http://localhost:1420@example.com/"), "a user part before another host");
        assert!(!own_page("http://localhost:14200/"), "another port");
        assert!(!own_page("https://tauri.localhost/"), "another scheme");
        // The dev server is Ridge's only in a debug build.
        assert_eq!(own_page("http://localhost:1420/"), cfg!(debug_assertions));
    }
}
