//! Clipboard history.
//!
//! A thread polls `GetClipboardSequenceNumber` (cheap, no window needed) and
//! reads the content on every change. Password manager content is skipped.
//! History lives in memory only and is empty after a restart (privacy).

use std::io::Cursor;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use arboard::{Clipboard, ImageData};
use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
#[cfg(windows)]
use windows::core::w;
#[cfg(windows)]
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
#[cfg(windows)]
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardFormatNameW, GetClipboardSequenceNumber,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
#[cfg(windows)]
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_CONTROL, VK_V};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};

use crate::clipboard_formats::{
    build_write_plan, dib_to_bmp, encode_dibv5_rgba, encode_dropfiles, is_document_rich_format, parse_dropfiles,
    parse_unicode_text, select_rich_formats, total_format_bytes, RichFormat, WriteItem, MAX_RICH_ENTRY_BYTES,
    MAX_RICH_TOTAL_BYTES,
};
#[cfg(windows)]
use crate::clipboard_formats::RegisteredRich;
use crate::now_ms;

const MAX_ITEMS: usize = 40;
/// Only the newest images are kept (stored as PNG, a screenshot is roughly 0.5–3 MB).
const MAX_IMAGES: usize = 8;
/// Texts above this (a whole log file) are not kept: 40 of them would sit in memory for days.
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const THUMB_SIZE: u32 = 240;
const PREVIEW_CHARS: usize = 400;
const POLL: Duration = Duration::from_millis(300);
/// Larger image files are not loaded for a preview.
const MAX_THUMB_FILE_BYTES: u64 = 40 * 1024 * 1024;
/// Larger images (in pixels) are not kept: their RGBA copy and PNG encoding would take hundreds of MB.
const MAX_IMAGE_PIXELS: usize = 64_000_000;

enum Content {
    Text { text: String, formats: Vec<RichFormat> },
    Image(StoredImage),
    Files(Vec<PathBuf>),
}

/// A copied image, kept as PNG: raw RGBA held a 4K screenshot at 33 MB, so a few
/// screenshots in the history took hundreds of MB.
struct StoredImage {
    width: u32,
    height: u32,
    png: Vec<u8>,
    thumbnail: String,
}

impl StoredImage {
    fn new(img: ImageData<'_>) -> Option<Self> {
        if img.width.saturating_mul(img.height) > MAX_IMAGE_PIXELS {
            return None;
        }
        let rgba = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())?;
        let thumbnail = thumbnail(&rgba)?;
        let mut png = Vec::new();
        // Fast compression: a 4K screenshot takes well under a second on the poll thread.
        let encoder = image::codecs::png::PngEncoder::new_with_quality(
            &mut png,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Adaptive,
        );
        rgba.write_with_encoder(encoder).ok()?;
        Some(Self { width: rgba.width(), height: rgba.height(), png, thumbnail })
    }

    fn rgba(&self) -> Option<image::RgbaImage> {
        Some(image::load_from_memory_with_format(&self.png, image::ImageFormat::Png).ok()?.to_rgba8())
    }
}

struct Entry {
    id: u64,
    seq: Option<u32>,
    content: Content,
    item: ClipItem,
}

/// What the frontend sees, without the full data.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipItem {
    id: u64,
    /// "text" | "link" | "image" | "files"
    kind: &'static str,
    text: String,
    /// PNG preview as a data URL (images and copied image files).
    thumbnail: Option<String>,
    /// Files: how many entries are folders (for the icon).
    folders: usize,
    /// Unix time in ms.
    copied_at: u64,
    /// Whether this text entry has saved rich formats.
    formatted: bool,
}

#[derive(Default)]
pub struct ClipboardState {
    entries: Mutex<Vec<Entry>>,
    /// Last seen sequence number. Updated inside `OpenClipboard` on our own copies so the watcher
    /// never races or creates a duplicate.
    last_seq: Mutex<u32>,
    /// Recent sequence numbers written by Ridge (bounded), so an out-of-order watcher poll
    /// cannot overwrite an entry's saved rich formats after a plain-text paste.
    own_seqs: Mutex<Vec<u32>>,
    next_id: Mutex<u64>,
    /// What gets recorded, see `Mode`. Set by the frontend from the enabled tools.
    mode: AtomicU8,
}

const MAX_OWN_SEQS: usize = 16;

fn record_own_seq(state: &ClipboardState, seq: u32) {
    let mut seqs = state.own_seqs.lock().unwrap();
    if !seqs.contains(&seq) {
        if seqs.len() >= MAX_OWN_SEQS {
            seqs.remove(0);
        }
        seqs.push(seq);
    }
}

fn is_own_seq(state: &ClipboardState, seq: u32) -> bool {
    state.own_seqs.lock().unwrap().contains(&seq)
}

/// Recording modes. `ALL` is the default, so nothing is missed before the frontend reports.
/// Clipboard tool on: everything. Off: nothing is read.
const MODE_ALL: u8 = 0;
const MODE_OFF: u8 = 2;

#[tauri::command]
pub fn clipboard_list(state: State<'_, ClipboardState>) -> Vec<ClipItem> {
    items(&state)
}

/// `mode`: "all" | "off". Drops entries the new mode doesn't keep (frees the images).
#[tauri::command]
pub fn clipboard_mode(mode: &str, app: AppHandle, state: State<'_, ClipboardState>) {
    let mode = match mode {
        "off" => MODE_OFF,
        _ => MODE_ALL,
    };
    if state.mode.swap(mode, Ordering::Relaxed) == mode {
        return;
    }
    if mode == MODE_OFF {
        let had = !std::mem::take(&mut *state.entries.lock().unwrap()).is_empty();
        if had {
            emit(&app, &state);
        }
    }
}

#[cfg(windows)]
struct ClipboardOwner(HWND);

#[cfg(windows)]
impl ClipboardOwner {
    fn new() -> Result<Self, String> {
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!(""),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map_err(|e| e.message())?;
        Ok(Self(hwnd))
    }

    fn hwnd(&self) -> HWND {
        self.0
    }
}

#[cfg(windows)]
impl Drop for ClipboardOwner {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

trait ClipboardOs {
    fn sequence_number(&self) -> u32;
    fn write_text_with_formats(&self, text: &str, formats: &[RichFormat], plain: bool, on_seq: &mut dyn FnMut(u32)) -> Result<u32, String>;
    fn write_image(&self, img: &StoredImage, on_seq: &mut dyn FnMut(u32)) -> Result<u32, String>;
    fn write_files(&self, files: &[PathBuf], on_seq: &mut dyn FnMut(u32)) -> Result<u32, String>;
}

#[cfg(windows)]
struct WinClipboardOs<'a>(&'a RegisteredRich);

#[cfg(windows)]
impl WinClipboardOs<'_> {
    fn write_owned(&self, write: impl FnOnce() -> Result<(), String>, on_seq: &mut dyn FnMut(u32)) -> Result<u32, String> {
        let owner = ClipboardOwner::new()?;
        open_clipboard_retry(Some(owner.hwnd()))?;
        let res = (|| -> Result<u32, String> {
            unsafe { EmptyClipboard().map_err(|e| e.message())? };
            if let Err(e) = write() {
                unsafe {
                    let _ = EmptyClipboard();
                }
                return Err(e);
            }
            let seq = unsafe { GetClipboardSequenceNumber() };
            // Record while clipboard is still exclusively open so the watcher cannot race ahead.
            on_seq(seq);
            Ok(seq)
        })();
        unsafe {
            let _ = CloseClipboard();
        }
        res
    }
}

#[cfg(windows)]
impl ClipboardOs for WinClipboardOs<'_> {
    fn sequence_number(&self) -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }

    fn write_text_with_formats(&self, text: &str, formats: &[RichFormat], plain: bool, on_seq: &mut dyn FnMut(u32)) -> Result<u32, String> {
        self.write_owned(
            || {
                for item in build_write_plan(formats, text, plain) {
                    match item {
                        WriteItem::Registered(name, data) => {
                            let fid = self.0.id_for(name).ok_or_else(|| format!("Clipboard format not registered: {name}"))?;
                            unsafe { set_data(fid, data) }.map_err(|e| e.message())?;
                        }
                        WriteItem::UnicodeText(t) => {
                            let wide: Vec<u16> = t.encode_utf16().chain(Some(0)).collect();
                            unsafe { set_data(13 /* CF_UNICODETEXT */, bytes_of(&wide)) }.map_err(|e| e.message())?;
                        }
                    }
                }
                Ok(())
            },
            on_seq,
        )
    }

    fn write_image(&self, img: &StoredImage, on_seq: &mut dyn FnMut(u32)) -> Result<u32, String> {
        let rgba = img.rgba().ok_or("Cannot read image")?;
        let dibv5 = encode_dibv5_rgba(img.width, img.height, rgba.as_raw()).ok_or("Cannot encode image")?;
        self.write_owned(
            || {
                if self.0.png_id() != 0 {
                    unsafe { set_data(self.0.png_id(), &img.png) }.map_err(|e| e.message())?;
                }
                unsafe { set_data(17 /* CF_DIBV5 */, &dibv5) }.map_err(|e| e.message())
            },
            on_seq,
        )
    }

    fn write_files(&self, files: &[PathBuf], on_seq: &mut dyn FnMut(u32)) -> Result<u32, String> {
        let drop = encode_dropfiles(files);
        self.write_owned(|| unsafe { set_data(15 /* CF_HDROP */, &drop) }.map_err(|e| e.message()), on_seq)
    }
}

fn prepare_copy(state: &ClipboardState, id: u64, plain: bool, os: &dyn ClipboardOs) -> Result<u32, String> {
    let mut entries = state.entries.lock().unwrap();
    let index = entries.iter().position(|e| e.id == id).ok_or("Entry not found")?;
    let current_seq = os.sequence_number();

    // Only skip writing when the clipboard still holds this exact entry (sequence unchanged) and plain text wasn't requested.
    let seq_after = if !plain && entries[index].seq == Some(current_seq) {
        current_seq
    } else {
        let mut record_seq = |seq: u32| {
            *state.last_seq.lock().unwrap() = seq;
            record_own_seq(state, seq);
        };
        let new_seq = match &entries[index].content {
            Content::Text { text, formats } => os.write_text_with_formats(text, formats, plain, &mut record_seq)?,
            Content::Image(img) => os.write_image(img, &mut record_seq)?,
            Content::Files(files) => os.write_files(files, &mut record_seq)?,
        };
        *state.last_seq.lock().unwrap() = new_seq;
        record_own_seq(state, new_seq);
        // Plain-text write clears `seq` on the entry so a later non-plain paste restores its rich formats.
        entries[index].seq = if plain { None } else { Some(new_seq) };
        new_seq
    };

    let mut entry = entries.remove(index);
    entry.item.copied_at = now_ms();
    entries.insert(0, entry);
    Ok(seq_after)
}

#[tauri::command]
pub fn clipboard_copy(id: u64, plain: Option<bool>, app: AppHandle, state: State<'_, ClipboardState>) -> Result<(), String> {
    let plain = plain.unwrap_or(false);
    #[cfg(windows)]
    {
        let reg = RegisteredRich::register();
        let os = WinClipboardOs(&reg);
        prepare_copy(&state, id, plain, &os)?;
    }
    #[cfg(not(windows))]
    {
        let _ = (id, plain);
        return Err("unsupported".into());
    }
    emit(&app, &state);
    Ok(())
}

/// Like `clipboard_copy`, then pastes the entry into the app that had the keyboard before the notch opened, as Win+V does; from a
/// bar's panel, into the app its Esc gives the keyboard back to (taskbar/tasks.rs `release`), as the notch notes only its own.
/// False when there is no such app: the entry is then only copied.
#[tauri::command]
pub fn clipboard_paste(id: u64, plain: Option<bool>, app: AppHandle, window: WebviewWindow, state: State<'_, ClipboardState>) -> Result<bool, String> {
    let plain = plain.unwrap_or(false);
    let expected_seq = {
        #[cfg(windows)]
        {
            let reg = RegisteredRich::register();
            let os = WinClipboardOs(&reg);
            prepare_copy(&state, id, plain, &os)?
        }
        #[cfg(not(windows))]
        {
            let _ = (id, plain);
            return Err("unsupported".into());
        }
    };
    emit(&app, &state);
    #[cfg(windows)]
    let back = if crate::taskbar::bar::is_bar_label(window.label()) { crate::taskbar::tasks::release() } else { crate::return_keyboard(&app) };
    let Some(target) = back else { return Ok(false) };
    // Off the main thread, as it waits for the app to come forward.
    thread::spawn(move || {
        #[cfg(windows)]
        let front = || unsafe { GetForegroundWindow() }.0 as isize;
        // Pressed only once the app is in front AND the clipboard hasn't changed meanwhile.
        paste_when_ready(
            expected_seq,
            Duration::from_millis(500),
            || front() == target,
            || unsafe { GetClipboardSequenceNumber() },
            press_paste,
        );
    });
    Ok(true)
}

fn paste_when_ready(
    expected_seq: u32,
    limit: Duration,
    ready: impl FnMut() -> bool,
    current_seq: impl Fn() -> u32,
    send_paste: impl FnOnce(),
) -> bool {
    if !wait_for(limit, ready) {
        return false;
    }
    if current_seq() != expected_seq {
        return false;
    }
    send_paste();
    true
}

/// Polls `ready` every 10 ms for up to `limit`: whether it held in time.
fn wait_for(limit: Duration, mut ready: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        if ready() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(windows)]
fn press_paste() {
    unsafe { SendInput(&ctrl_v(), std::mem::size_of::<INPUT>() as i32) };
}

/// Ctrl+V as four key events. Virtual keys, so the keyboard layout doesn't matter.
#[cfg(windows)]
fn ctrl_v() -> [INPUT; 4] {
    let key = |vk, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } },
    };
    [key(VK_CONTROL, Default::default()), key(VK_V, Default::default()), key(VK_V, KEYEVENTF_KEYUP), key(VK_CONTROL, KEYEVENTF_KEYUP)]
}

#[tauri::command]
pub fn clipboard_delete(id: u64, app: AppHandle, state: State<'_, ClipboardState>) {
    state.entries.lock().unwrap().retain(|e| e.id != id);
    emit(&app, &state);
}

#[tauri::command]
pub fn clipboard_clear(app: AppHandle, state: State<'_, ClipboardState>) {
    state.entries.lock().unwrap().clear();
    emit(&app, &state);
}

/// Large preview of an image entry (copied image or first image file).
#[derive(Serialize)]
pub struct Preview {
    src: String,
    width: u32,
    height: u32,
}

const PREVIEW_SIZE: u32 = 1400;

/// An entry's picture: a copied image's PNG, or the first image among copied files.
enum Picture {
    Png(Vec<u8>),
    File(PathBuf),
}

impl Picture {
    /// Copied out of the history, so the lock goes before the slow decode. None for text, an entry that is gone, files without an image.
    fn of(state: &ClipboardState, id: u64) -> Option<Self> {
        let entries = state.entries.lock().unwrap();
        match &entries.iter().find(|e| e.id == id)?.content {
            Content::Image(img) => Some(Self::Png(img.png.clone())),
            Content::Files(files) => files.iter().find(|p| is_image_file(p)).cloned().map(Self::File),
            Content::Text { .. } => None,
        }
    }

    fn rgba(self) -> Option<image::RgbaImage> {
        Some(match self {
            Self::Png(png) => image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok()?.to_rgba8(),
            Self::File(path) => image::open(path).ok()?.to_rgba8(),
        })
    }
}

#[tauri::command]
pub async fn clipboard_preview(id: u64, state: State<'_, ClipboardState>) -> Result<Option<Preview>, String> {
    let Some(source) = Picture::of(&state, id) else { return Ok(None) };
    tauri::async_runtime::spawn_blocking(move || {
        let rgba = source.rgba()?;
        let (width, height) = rgba.dimensions();
        let scale = (PREVIEW_SIZE as f32 / width.max(height) as f32).min(1.0);
        let (w, h) = (((width as f32 * scale) as u32).max(1), ((height as f32 * scale) as u32).max(1));
        let small = image::imageops::resize(&rgba, w, h, image::imageops::FilterType::Triangle);
        let mut png = Vec::new();
        small.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
        Some(Preview { src: format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)), width, height })
    })
    .await
    .map_err(|e| e.to_string())
}

/// What an image entry says in words: `what` "text" reads it with Windows' OCR, a line to a line; "qr" is the first QR code in it.
/// None for an entry without a picture, or nothing of that kind in it. Errors: "unsupported" (OCR off Windows), "no-ocr",
/// "failed", "unknown".
#[tauri::command]
pub async fn clipboard_read(id: u64, what: String, state: State<'_, ClipboardState>) -> Result<Option<String>, String> {
    let Some(picture) = Picture::of(&state, id) else { return Ok(None) };
    match what.as_str() {
        "qr" => tauri::async_runtime::spawn_blocking(move || picture.rgba().and_then(|img| qr_in(&img))).await.map_err(|e| e.to_string()),
        "text" => ocr_text(picture).await,
        _ => Err("unknown".into()),
    }
}

fn qr_in(img: &image::RgbaImage) -> Option<String> {
    crate::qr::decode(img.width() as usize, img.height() as usize, &crate::qr::luma_over_white(img.as_raw()))
}

#[cfg(windows)]
async fn ocr_text(picture: Picture) -> Result<Option<String>, String> {
    let read = move || picture.rgba().ok_or_else(|| "failed".to_string()).and_then(|img| crate::capture::find::read_picture(&img));
    let text = tauri::async_runtime::spawn_blocking(read).await.map_err(|e| e.to_string())??;
    Ok((!text.trim().is_empty()).then_some(text))
}

/// Opens an image entry's QR code in the browser when it is a web link (`web_link`), read again here: the page never names the
/// address that opens. Errors: "no-qr", "not-a-link".
#[tauri::command]
pub async fn clipboard_open_qr(id: u64, state: State<'_, ClipboardState>) -> Result<(), String> {
    let picture = Picture::of(&state, id).ok_or("no-qr")?;
    let text = tauri::async_runtime::spawn_blocking(move || picture.rgba().and_then(|img| qr_in(&img))).await.map_err(|e| e.to_string())?.ok_or("no-qr")?;
    let url = web_link(&text).ok_or("not-a-link")?;
    crate::open_url(url.as_str())
}

/// A QR code's text that opens: an http or https address with a host and no name or password before it (`user@` can pass
/// one site off as another). Anything else (a Wi-Fi network, a sign-in secret, another scheme) never opens.
fn web_link(text: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(text.trim()).ok()?;
    let fine = matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|h| !h.is_empty()) && url.username().is_empty() && url.password().is_none();
    fine.then_some(url)
}

/// Texts above this are not handed out for decoding (src/features/clipboard/decode.ts looks at 100 KB at most).
const MAX_DECODE_BYTES: usize = 100_000;

/// The whole text of a text or link entry, for the decode chips: the list only carries the first `PREVIEW_CHARS`
/// characters. None for other entries, entries that are gone and texts over `MAX_DECODE_BYTES`.
#[tauri::command]
pub fn clipboard_text(id: u64, state: State<'_, ClipboardState>) -> Option<String> {
    let entries = state.entries.lock().unwrap();
    match &entries.iter().find(|e| e.id == id)?.content {
        Content::Text { text: t, .. } if t.len() <= MAX_DECODE_BYTES => Some(t.trim().to_string()),
        _ => None,
    }
}

/// Ctrl+V in Shelf/Converter: files from the clipboard as paths. A copied image
/// (screenshot) is saved as PNG under Pictures/Ridge and that path is returned.
#[tauri::command]
pub async fn clipboard_paste_files(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    // The Pictures known folder: moved by the user or by OneDrive backup, it is not always ~/Pictures.
    let pictures = tauri::Manager::path(&app).picture_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut clipboard = Clipboard::new().map_err(|e| e.to_string())?;
        if let Ok(files) = clipboard.get().file_list() {
            // The Shelf takes files only, so a copied folder counts as nothing to paste (and not as a silent success).
            let files: Vec<_> = files.iter().filter(|p| p.is_file()).collect();
            if !files.is_empty() {
                return Ok(files.iter().map(|p| p.display().to_string()).collect());
            }
        }
        // Like the history: Office adds an image of the cells to text, so copied text wins and becomes a text card.
        if clipboard.get_text().is_ok_and(|t| !t.trim().is_empty() && !is_url(t.trim())) {
            return Ok(vec![]);
        }
        let Ok(img) = clipboard.get_image() else { return Ok(vec![]) };
        let rgba = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned()).ok_or("Cannot read image")?;
        let dir = pictures.join("Ridge");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stamp = local_stamp();
        let mut path = dir.join(format!("Pasted {stamp}.png"));
        for n in 2.. {
            if !path.exists() {
                break;
            }
            path = dir.join(format!("Pasted {stamp} ({n}).png"));
        }
        rgba.save(&path).map_err(|e| e.to_string())?;
        Ok(vec![path.display().to_string()])
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "2026-10-04 22-41-03" in local time (for file names).
#[cfg(windows)]
fn local_stamp() -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

pub fn spawn(app: AppHandle) {
    thread::spawn(move || {
        let formats = PrivateFormats::register();
        let rich = RegisteredRich::register();
        let state = app.state::<ClipboardState>();
        // Ignore whatever is already in the clipboard at startup.
        *state.last_seq.lock().unwrap() = unsafe { GetClipboardSequenceNumber() };

        loop {
            thread::sleep(POLL);
            let seq = unsafe { GetClipboardSequenceNumber() };
            if seq == *state.last_seq.lock().unwrap() {
                continue;
            }

            if state.mode.load(Ordering::Relaxed) == MODE_OFF {
                *state.last_seq.lock().unwrap() = seq;
                continue;
            }

            if apply_snapshot(&state, read_clipboard_snapshot(&formats, &rich)) {
                emit(&app, &state);
            }
        }
    });
}

struct RawClipboardRead {
    private: bool,
    text_too_large: bool,
    has_document_rich: bool,
    files_bytes: Option<Vec<u8>>,
    text_bytes: Option<Vec<u8>>,
    raw_rich: Vec<(String, Vec<u8>)>,
    png_bytes: Option<Vec<u8>>,
    dib_bytes: Option<Vec<u8>>,
}

enum ReadSnapshot {
    Busy,
    Changed,
    Private(u32),
    Empty(u32),
    Item(u32, Content),
}

fn apply_snapshot(state: &ClipboardState, snapshot: ReadSnapshot) -> bool {
    match snapshot {
        ReadSnapshot::Busy | ReadSnapshot::Changed => false,
        ReadSnapshot::Private(read_seq) | ReadSnapshot::Empty(read_seq) => {
            *state.last_seq.lock().unwrap() = read_seq;
            false
        }
        ReadSnapshot::Item(read_seq, content) => {
            *state.last_seq.lock().unwrap() = read_seq;
            if is_own_seq(state, read_seq) {
                return false;
            }
            add(state, content, read_seq);
            true
        }
    }
}

fn evaluate_read(seq_before: u32, seq_after: u32, raw: RawClipboardRead) -> ReadSnapshot {
    if seq_after != seq_before {
        return ReadSnapshot::Changed;
    }
    if raw.private {
        return ReadSnapshot::Private(seq_before);
    }

    if let Some(bytes) = raw.files_bytes {
        let files = parse_dropfiles(&bytes);
        if !files.is_empty() {
            return ReadSnapshot::Item(seq_before, Content::Files(files));
        }
    }

    if raw.text_too_large {
        return ReadSnapshot::Empty(seq_before);
    }

    let text = raw
        .text_bytes
        .as_deref()
        .map(parse_unicode_text)
        .filter(|t| !t.trim().is_empty() && t.len() <= MAX_TEXT_BYTES);

    let image = raw
        .png_bytes
        .as_deref()
        .and_then(|png| image::load_from_memory_with_format(png, image::ImageFormat::Png).ok())
        .or_else(|| {
            raw.dib_bytes
                .as_deref()
                .and_then(dib_to_bmp)
                .and_then(|bmp| image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp).ok())
        })
        .and_then(|dyn_img| {
            let rgba = dyn_img.to_rgba8();
            let (w, h) = rgba.dimensions();
            StoredImage::new(ImageData {
                width: w as usize,
                height: h as usize,
                bytes: rgba.into_raw().into(),
            })
        });

    let has_doc = raw.has_document_rich || raw.raw_rich.iter().any(|(n, _)| is_document_rich_format(n));
    let prefer_image = match &text {
        None => true,
        Some(t) => is_url(t.trim()) && !has_doc,
    };

    let content = match (text, image) {
        (Some(_), Some(img)) if prefer_image => Some(Content::Image(img)),
        (Some(t), _) => Some(Content::Text {
            text: t,
            formats: select_rich_formats(raw.raw_rich, MAX_RICH_ENTRY_BYTES),
        }),
        (None, Some(img)) => Some(Content::Image(img)),
        (None, None) => None,
    };

    match content {
        Some(c) => ReadSnapshot::Item(seq_before, c),
        None => ReadSnapshot::Empty(seq_before),
    }
}

#[cfg(windows)]
fn open_clipboard_retry(owner: Option<HWND>) -> Result<(), String> {
    for _ in 0..10 {
        if unsafe { OpenClipboard(owner) }.is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Err("clipboard".into())
}

#[cfg(windows)]
unsafe fn copy_hglobal_bytes(handle: HANDLE, max_bytes: Option<usize>) -> Option<Vec<u8>> {
    let global = HGLOBAL(handle.0);
    let size = GlobalSize(global);
    if size == 0 || max_bytes.is_some_and(|cap| size > cap) {
        return None;
    }
    let ptr = GlobalLock(global) as *const u8;
    if ptr.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
    let _ = GlobalUnlock(global);
    Some(bytes)
}

#[cfg(windows)]
fn read_clipboard_snapshot(formats: &PrivateFormats, rich: &RegisteredRich) -> ReadSnapshot {
    let seq_before = unsafe { GetClipboardSequenceNumber() };
    if unsafe { OpenClipboard(None) }.is_err() {
        return ReadSnapshot::Busy;
    }

    let mut private = false;
    let mut text_too_large = false;
    let mut has_document_rich = false;
    let mut files_bytes: Option<Vec<u8>> = None;
    let mut text_bytes: Option<Vec<u8>> = None;
    let mut raw_rich: Vec<(String, Vec<u8>)> = Vec::new();
    let mut png_bytes: Option<Vec<u8>> = None;
    let mut dib_bytes: Option<Vec<u8>> = None;

    unsafe {
        if GetClipboardSequenceNumber() != seq_before {
            let _ = CloseClipboard();
            return ReadSnapshot::Changed;
        }

        // 1. Privacy check inside the same open.
        if formats.exclude.iter().any(|&f| f != 0 && IsClipboardFormatAvailable(f).is_ok()) {
            private = true;
        } else if formats.can_include != 0 && IsClipboardFormatAvailable(formats.can_include).is_ok() {
            if let Ok(handle) = GetClipboardData(formats.can_include) {
                let global = HGLOBAL(handle.0);
                let ptr = GlobalLock(global) as *const u32;
                let dword = (!ptr.is_null() && GlobalSize(global) >= 4).then(|| *ptr);
                let _ = GlobalUnlock(global);
                if dword == Some(0) {
                    private = true;
                }
            }
        }

        // 2. Read files, text, rich formats, or image (PNG / DIB) inside the same open.
        if !private {
            if IsClipboardFormatAvailable(15 /* CF_HDROP */).is_ok() {
                if let Ok(h) = GetClipboardData(15) {
                    files_bytes = copy_hglobal_bytes(h, None);
                }
            }
            if files_bytes.is_none() && IsClipboardFormatAvailable(13 /* CF_UNICODETEXT */).is_ok() {
                if let Ok(h) = GetClipboardData(13) {
                    text_bytes = copy_hglobal_bytes(h, Some(MAX_TEXT_BYTES * 2 + 2));
                    if text_bytes.is_none() {
                        text_too_large = true;
                    }
                }
            }
            let decoded_text = text_bytes.as_deref().map(parse_unicode_text);
            if let Some(ref t) = decoded_text {
                if t.len() > MAX_TEXT_BYTES {
                    text_too_large = true;
                }
            }
            let valid_text = decoded_text.filter(|t| !t.trim().is_empty() && t.len() <= MAX_TEXT_BYTES);
            if !text_too_large && valid_text.is_some() {
                let mut fmt = EnumClipboardFormats(0);
                let mut rich_sum = 0usize;
                let mut over_cap = false;
                while fmt != 0 {
                    if let Some(name) = rich.name_for(fmt) {
                        if is_document_rich_format(name) {
                            has_document_rich = true;
                        }
                        if let Ok(h) = GetClipboardData(fmt) {
                            let remaining = MAX_RICH_ENTRY_BYTES.saturating_sub(rich_sum);
                            if let Some(bytes) = copy_hglobal_bytes(h, Some(remaining)) {
                                rich_sum = rich_sum.saturating_add(bytes.len());
                                raw_rich.push((name.to_string(), bytes));
                            } else {
                                over_cap = true;
                                break;
                            }
                        }
                    } else if fmt >= 0xC000 {
                        let mut buf = [0u16; 128];
                        let n = GetClipboardFormatNameW(fmt, &mut buf);
                        if n > 0 {
                            let name = String::from_utf16_lossy(&buf[..n as usize]);
                            if let Some(canonical) = crate::clipboard_formats::allowed_format_name(&name) {
                                if is_document_rich_format(canonical) {
                                    has_document_rich = true;
                                }
                                if let Ok(h) = GetClipboardData(fmt) {
                                    let remaining = MAX_RICH_ENTRY_BYTES.saturating_sub(rich_sum);
                                    if let Some(bytes) = copy_hglobal_bytes(h, Some(remaining)) {
                                        rich_sum = rich_sum.saturating_add(bytes.len());
                                        raw_rich.push((canonical.to_string(), bytes));
                                    } else {
                                        over_cap = true;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    fmt = EnumClipboardFormats(fmt);
                }
                if over_cap {
                    raw_rich.clear();
                }
            }
            if files_bytes.is_none()
                && !text_too_large
                && !has_document_rich
                && valid_text.as_ref().is_none_or(|t| is_url(t.trim()))
            {
                if formats.png != 0 && IsClipboardFormatAvailable(formats.png).is_ok() {
                    if let Ok(h) = GetClipboardData(formats.png) {
                        png_bytes = copy_hglobal_bytes(h, Some(MAX_IMAGE_PIXELS * 4));
                    }
                }
                if png_bytes.is_none() {
                    for fmt in [17u32 /* CF_DIBV5 */, 8u32 /* CF_DIB */] {
                        if IsClipboardFormatAvailable(fmt).is_ok() {
                            if let Ok(h) = GetClipboardData(fmt) {
                                dib_bytes = copy_hglobal_bytes(h, Some(MAX_IMAGE_PIXELS * 4 + 1024));
                                if dib_bytes.is_some() {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        let _ = CloseClipboard();
    }

    let seq_after = unsafe { GetClipboardSequenceNumber() };
    evaluate_read(
        seq_before,
        seq_after,
        RawClipboardRead {
            private,
            text_too_large,
            has_document_rich,
            files_bytes,
            text_bytes,
            raw_rich,
            png_bytes,
            dib_bytes,
        },
    )
}

/// Formats password managers (KeePass, 1Password, Bitwarden …) use to mark content
/// as "don't record", plus `"PNG"` for PNG-only image copies.
#[cfg(windows)]
struct PrivateFormats {
    /// Presence alone means: don't record.
    exclude: [u32; 2],
    /// Only a DWORD value of 0 means: keep out of history.
    can_include: u32,
    /// Registered `"PNG"` format for PNG-only image copies.
    png: u32,
}

#[cfg(windows)]
impl PrivateFormats {
    fn register() -> Self {
        unsafe {
            Self {
                exclude: [
                    RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
                    RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
                ],
                can_include: RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
                png: RegisterClipboardFormatW(w!("PNG")),
            }
        }
    }
}

fn is_url(text: &str) -> bool {
    !text.contains(char::is_whitespace)
        && (text.starts_with("http://") || text.starts_with("https://") || text.starts_with("www."))
}

/// The same text, or the same picture: copying an entry back from the history must not add it a second time. Pictures are
/// compared by size and PNG bytes, which is exact because the encoder gives the same bytes for the same pixels.
fn same(a: &Content, b: &Content) -> bool {
    match (a, b) {
        (Content::Text { text: a, .. }, Content::Text { text: b, .. }) => a == b,
        (Content::Image(a), Content::Image(b)) => a.width == b.width && a.height == b.height && a.png == b.png,
        _ => false,
    }
}

fn enforce_rich_budget(entries: &mut [Entry], max_total: usize) {
    let mut total: usize = entries
        .iter()
        .map(|e| match &e.content {
            Content::Text { formats, .. } => total_format_bytes(formats),
            _ => 0,
        })
        .sum();
    if total <= max_total {
        return;
    }
    for e in entries.iter_mut().rev() {
        if total <= max_total {
            break;
        }
        if let Content::Text { formats, .. } = &mut e.content {
            if !formats.is_empty() {
                total = total.saturating_sub(total_format_bytes(formats));
                formats.clear();
                e.item.formatted = false;
            }
        }
    }
}

fn add(state: &ClipboardState, content: Content, seq: u32) {
    add_with_budget(state, content, seq, MAX_RICH_TOTAL_BYTES);
}

fn add_with_budget(state: &ClipboardState, content: Content, seq: u32, max_rich_total: usize) {
    // Same text or picture copied again: move the existing entry to the top and refresh text formats + seq.
    if matches!(content, Content::Text { .. } | Content::Image(_)) {
        let mut entries = state.entries.lock().unwrap();
        if let Some(i) = entries.iter().position(|e| same(&e.content, &content)) {
            let mut entry = entries.remove(i);
            if let (Content::Text { formats: old, .. }, Content::Text { formats: fresh, .. }) = (&mut entry.content, content) {
                *old = fresh;
                entry.item.formatted = !old.is_empty();
            }
            entry.seq = Some(seq);
            entry.item.copied_at = now_ms();
            entries.insert(0, entry);
            enforce_rich_budget(&mut entries, max_rich_total);
            return;
        }
    }

    let id = {
        let mut next = state.next_id.lock().unwrap();
        *next += 1;
        *next
    };
    // Outside the lock: a file thumbnail decodes an image and would block the history commands.
    let Some(item) = describe(id, &content) else { return };
    let mut entries = state.entries.lock().unwrap();
    entries.insert(0, Entry { id, seq: Some(seq), content, item });

    let mut images = 0;
    entries.retain(|e| {
        if matches!(e.content, Content::Image(_)) {
            images += 1;
            images <= MAX_IMAGES
        } else {
            true
        }
    });
    entries.truncate(MAX_ITEMS);
    enforce_rich_budget(&mut entries, max_rich_total);
}

fn describe(id: u64, content: &Content) -> Option<ClipItem> {
    let copied_at = now_ms();
    Some(match content {
        Content::Text { text: t, formats } => {
            let trimmed = t.trim();
            ClipItem {
                id,
                kind: if is_url(trimmed) { "link" } else { "text" },
                text: trimmed.chars().take(PREVIEW_CHARS).collect(),
                thumbnail: None,
                folders: 0,
                copied_at,
                formatted: !formats.is_empty(),
            }
        }
        Content::Image(img) => {
            ClipItem {
                id,
                kind: "image",
                text: format!("{} × {}", img.width, img.height),
                thumbnail: Some(img.thumbnail.clone()),
                folders: 0,
                copied_at,
                formatted: false,
            }
        }
        Content::Files(files) => {
            let names: Vec<String> = files
                .iter()
                .map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string()))
                .collect();
            // First image file as preview, so copied photos look like photos.
            let thumbnail = files.iter().find(|p| is_image_file(p)).and_then(|p| file_thumbnail(p));
            let folders = files.iter().filter(|p| p.is_dir()).count();
            ClipItem { id, kind: "files", text: names.join("\n"), thumbnail, folders, copied_at, formatted: false }
        }
    })
}

pub fn is_image_file(path: &Path) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .is_some_and(|e| crate::convert::IMAGE_IN.contains(&e.as_str()))
}

pub fn file_thumbnail(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_THUMB_FILE_BYTES {
        return None;
    }
    // Decoding a cloud-only file would download it.
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        if meta.file_attributes() & (OFFLINE | RECALL_ON_DATA_ACCESS) != 0 {
            return None;
        }
    }
    thumbnail(&image::open(path).ok()?.to_rgba8())
}

pub(crate) fn thumbnail(rgba: &image::RgbaImage) -> Option<String> {
    let scale = (THUMB_SIZE as f32 / rgba.width().max(rgba.height()) as f32).min(1.0);
    let (w, h) = (((rgba.width() as f32 * scale) as u32).max(1), ((rgba.height() as f32 * scale) as u32).max(1));
    let small = image::imageops::thumbnail(rgba, w, h);
    let mut png = Vec::new();
    small.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
}

fn items(state: &ClipboardState) -> Vec<ClipItem> {
    state.entries.lock().unwrap().iter().map(|e| e.item.clone()).collect()
}

/// Passwords and one-time codes leave the clipboard after this.
#[cfg(windows)]
const CLEAR_AFTER: Duration = Duration::from_secs(30);
/// Sequence number of the last secret or OTP code copied, for the clear when Ridge quits (0: none).
#[cfg(windows)]
static SECRET_SEQ: AtomicU32 = AtomicU32::new(0);

/// Writes text and marks it so clipboard histories skip it (KeePass/1Password convention).
#[cfg(windows)]
pub(crate) fn copy_private(text: &str, clear: bool) -> Result<(), String> {
    let owner = ClipboardOwner::new()?;
    open_clipboard_retry(Some(owner.hwnd()))?;
    let seq = unsafe {
        let result = (|| -> windows::core::Result<()> {
            EmptyClipboard()?;
            let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            set_data(13 /* CF_UNICODETEXT */, bytes_of(&wide))?;
            let zero = 0u32.to_ne_bytes();
            set_data(RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")), &zero)?;
            set_data(RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")), &zero)?;
            set_data(RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")), &zero)?;
            Ok(())
        })();
        let seq = GetClipboardSequenceNumber();
        let _ = CloseClipboard();
        result.map_err(|e| e.message())?;
        seq
    };
    if clear {
        SECRET_SEQ.store(seq, Ordering::Relaxed);
        thread::spawn(move || {
            thread::sleep(CLEAR_AFTER);
            clear_if_unchanged(seq);
        });
    }
    Ok(())
}

/// Empties the clipboard if nothing new was copied since `seq`. A clipboard manager can hold it open for a moment: retries.
#[cfg(windows)]
pub(crate) fn clear_if_unchanged(seq: u32) {
    for _ in 0..10 {
        if unsafe { GetClipboardSequenceNumber() } != seq {
            return;
        }
        if unsafe { OpenClipboard(None) }.is_ok() {
            unsafe {
                let _ = EmptyClipboard();
                let _ = CloseClipboard();
            }
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// On quit the 30 s timer dies with the process: clear a copied secret or OTP code now.
#[cfg(windows)]
pub fn clear_on_exit() {
    let seq = SECRET_SEQ.swap(0, Ordering::Relaxed);
    if seq != 0 {
        clear_if_unchanged(seq);
    }
}

#[cfg(windows)]
fn bytes_of(wide: &[u16]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) }
}

#[cfg(windows)]
unsafe fn set_data(format: u32, data: &[u8]) -> windows::core::Result<()> {
    let global = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1))?;
    let ptr = GlobalLock(global) as *mut u8;
    if !ptr.is_null() {
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
        let _ = GlobalUnlock(global);
    }
    // On success the clipboard owns the memory; on failure we must free it.
    if let Err(e) = SetClipboardData(format, Some(HANDLE(global.0))) {
        let _ = GlobalFree(Some(global));
        return Err(e);
    }
    Ok(())
}

fn emit(app: &AppHandle, state: &ClipboardState) {
    let _ = app.emit("clipboard://update", items(state));
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_web_link_in_a_qr_code_opens() {
        let opens = |t: &str| super::web_link(t).map(|u| u.to_string());
        assert_eq!(opens(" https://example.com/menu?table=12 ").as_deref(), Some("https://example.com/menu?table=12"));
        assert_eq!(opens("http://192.168.1.20:8080/").as_deref(), Some("http://192.168.1.20:8080/"));
        for no in [
            "javascript:alert(1)",
            "file:///C:/Windows/System32/cmd.exe",
            "ms-settings:privacy",
            "otpauth://totp/Ridge:me?secret=JBSWY3DPEHPK3PXP",
            "WIFI:S:Home;T:WPA;P:secret;;",
            "https://google.com@evil.example/",
            "https://user:pass@example.com/",
            "example.com",
            "",
        ] {
            assert!(opens(no).is_none(), "{no}");
        }
    }

    /// Windows' OCR on a real screenshot from the docs, light text on dark. Ignored by default: it needs an OCR language on the PC
    /// (`cargo test --lib ocr_reads -- --ignored`).
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn ocr_reads_a_screenshot_line_by_line() {
        let img = image::open(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/media/features/clipboard.png")).unwrap().to_rgba8();
        let text = crate::capture::find::read_picture(&img).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.contains(&"Clipboard") && lines.contains(&"Nothing copied yet"), "{text}");
    }

    #[test]
    fn the_same_text_or_picture_is_one_entry() {
        let image = |png: &[u8]| Content::Image(StoredImage { width: 2, height: 1, png: png.to_vec(), thumbnail: String::new() });
        assert!(same(&image(b"a"), &image(b"a")));
        assert!(!same(&image(b"a"), &image(b"b")), "other pixels");
        assert!(!same(&image(b"a"), &Content::Text { text: "a".into(), formats: vec![] }));
        assert!(same(
            &Content::Text { text: "x".into(), formats: vec![] },
            &Content::Text { text: "x".into(), formats: vec![] }
        ));
        let other_size = Content::Image(StoredImage { width: 1, height: 2, png: b"a".to_vec(), thumbnail: String::new() });
        assert!(!same(&image(b"a"), &other_size));
    }

    use super::*;

    /// A UI-like tile: flat panels with rows of pseudo-random "glyphs" (fixed seed), like a window of text.
    fn ui_tile() -> image::RgbaImage {
        let mut seed = 0x2545_f491u32;
        let mut next = move || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; seed };
        let glyphs: Vec<u32> = (0..64 * 40).map(|_| next()).collect();
        image::RgbaImage::from_fn(512, 320, |x, y| {
            let panel = if x < 140 { [32, 33, 38, 255] } else { [24, 24, 28, 255] };
            let (col, row) = (x / 8, y / 8);
            let ink = y % 8 < 6 && x % 8 < 6 && glyphs[(row * 64 + col) as usize % glyphs.len()] % 3 != 0;
            image::Rgba(if ink && y > 24 { [220, 222, 228, 255] } else { panel })
        })
    }

    /// A 4K "screenshot" tiled from a UI-like tile: round trip is lossless and far smaller than RGBA.
    #[test]
    fn stored_image_is_lossless_and_compact() {
        let tile = ui_tile();
        let (w, h) = (3840, 2160);
        let shot = image::RgbaImage::from_fn(w, h, |x, y| *tile.get_pixel(x % tile.width(), y % tile.height()));
        let raw = shot.as_raw().len();

        let started = std::time::Instant::now();
        let stored = StoredImage::new(ImageData { width: w as usize, height: h as usize, bytes: shot.as_raw().clone().into() }).unwrap();
        let encode = started.elapsed();
        let started = std::time::Instant::now();
        let back = stored.rgba().unwrap();
        let decode = started.elapsed();

        println!("raw {} MB → png {:.2} MB, encode {encode:?}, decode {decode:?}", raw / 1_048_576, stored.png.len() as f64 / 1_048_576.0);
        assert_eq!((stored.width, stored.height), (w, h));
        assert!(back == shot, "pixels changed");
        assert!(stored.png.len() * 5 < raw, "not compressed enough");
        assert!(stored.thumbnail.starts_with("data:image/png;base64,"));
    }

    #[test]
    fn wait_for_stops_once_ready() {
        let mut polls = 0;
        assert!(wait_for(Duration::from_secs(5), || {
            polls += 1;
            polls == 3
        }));
        assert_eq!(polls, 3);
    }

    #[test]
    fn wait_for_gives_up_after_the_limit() {
        let started = std::time::Instant::now();
        assert!(!wait_for(Duration::from_millis(60), || false));
        assert!(started.elapsed() >= Duration::from_millis(60));
    }

    /// V let go before Ctrl: the other way round the app sees a plain "v" typed.
    #[cfg(windows)]
    #[test]
    fn ctrl_v_lets_go_of_v_before_ctrl() {
        let keys: Vec<_> = ctrl_v().iter().map(|i| unsafe { (i.Anonymous.ki.wVk, i.Anonymous.ki.dwFlags.contains(KEYEVENTF_KEYUP)) }).collect();
        assert_eq!(keys, [(VK_CONTROL, false), (VK_V, false), (VK_V, true), (VK_CONTROL, true)]);
    }

    struct FakeClipboardOs {
        seq: Mutex<u32>,
        writes: Mutex<Vec<(String, Vec<&'static str>, bool)>>,
        fail_rich: Mutex<bool>,
    }

    impl FakeClipboardOs {
        fn new(seq: u32) -> Self {
            Self { seq: Mutex::new(seq), writes: Mutex::new(Vec::new()), fail_rich: Mutex::new(false) }
        }
    }

    impl ClipboardOs for FakeClipboardOs {
        fn sequence_number(&self) -> u32 {
            *self.seq.lock().unwrap()
        }

        fn write_text_with_formats(&self, text: &str, formats: &[RichFormat], plain: bool, on_seq: &mut dyn FnMut(u32)) -> Result<u32, String> {
            if !plain && !formats.is_empty() && *self.fail_rich.lock().unwrap() {
                return Err("SetClipboardData failed".into());
            }
            let mut seq = self.seq.lock().unwrap();
            *seq += 1;
            let names = if plain { Vec::new() } else { formats.iter().map(|f| f.name).collect() };
            self.writes.lock().unwrap().push((text.to_string(), names, plain));
            on_seq(*seq);
            Ok(*seq)
        }

        fn write_image(&self, _img: &StoredImage, on_seq: &mut dyn FnMut(u32)) -> Result<u32, String> {
            let mut seq = self.seq.lock().unwrap();
            *seq += 1;
            on_seq(*seq);
            Ok(*seq)
        }

        fn write_files(&self, _files: &[PathBuf], on_seq: &mut dyn FnMut(u32)) -> Result<u32, String> {
            let mut seq = self.seq.lock().unwrap();
            *seq += 1;
            on_seq(*seq);
            Ok(*seq)
        }
    }

    #[test]
    fn total_cap_drops_oldest_formats_first_while_keeping_text() {
        let state = ClipboardState::default();
        add_with_budget(
            &state,
            Content::Text {
                text: "oldest".into(),
                formats: vec![RichFormat { name: "HTML Format", data: vec![1; 60] }],
            },
            1,
            100,
        );
        add_with_budget(
            &state,
            Content::Text {
                text: "newest".into(),
                formats: vec![RichFormat { name: "Rich Text Format", data: vec![2; 60] }],
            },
            2,
            100,
        );

        let entries = state.entries.lock().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries[0].item.formatted, "newest keeps its rich formats");
        assert!(!entries[1].item.formatted, "oldest formats dropped under total cap");
        match &entries[1].content {
            Content::Text { text, formats } => {
                assert_eq!(text, "oldest");
                assert!(formats.is_empty());
            }
            _ => panic!("expected text entry"),
        }
    }

    #[test]
    fn copy_skips_only_when_seq_matches_and_rewrites_after_private_copy_or_plain_paste() {
        let state = ClipboardState::default();
        let os = FakeClipboardOs::new(10);
        add(
            &state,
            Content::Text {
                text: "A".into(),
                formats: vec![RichFormat { name: "HTML Format", data: b"<b>A</b>".to_vec() }],
            },
            10,
        );
        let id = state.entries.lock().unwrap()[0].id;

        // 1. Clipboard still at seq 10 -> skips writing!
        assert_eq!(prepare_copy(&state, id, false, &os).unwrap(), 10);
        assert!(os.writes.lock().unwrap().is_empty());

        // 2. Password manager copies B (skipped by history, but advances OS seq to 11).
        *os.seq.lock().unwrap() = 11;
        assert_eq!(prepare_copy(&state, id, false, &os).unwrap(), 12);
        assert_eq!(os.writes.lock().unwrap().len(), 1);
        assert_eq!(os.writes.lock().unwrap()[0], ("A".into(), vec!["HTML Format"], false));

        // 3. Plain-text paste writes plain only, and clears entry seq so next rich paste writes formats back.
        assert_eq!(prepare_copy(&state, id, true, &os).unwrap(), 13);
        assert_eq!(os.writes.lock().unwrap()[1], ("A".into(), vec![], true));
        assert_eq!(prepare_copy(&state, id, false, &os).unwrap(), 14);
        assert_eq!(os.writes.lock().unwrap()[2], ("A".into(), vec!["HTML Format"], false));
    }

    #[test]
    fn recopying_same_text_refreshes_formats_and_sequence() {
        let state = ClipboardState::default();
        add(
            &state,
            Content::Text {
                text: "cell".into(),
                formats: vec![RichFormat { name: "Csv", data: b"old".to_vec() }],
            },
            20,
        );
        add(
            &state,
            Content::Text {
                text: "cell".into(),
                formats: vec![
                    RichFormat { name: "HTML Format", data: b"<td>cell</td>".to_vec() },
                    RichFormat { name: "Csv", data: b"new".to_vec() },
                ],
            },
            25,
        );
        let entries = state.entries.lock().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].seq, Some(25));
        match &entries[0].content {
            Content::Text { formats, .. } => {
                assert_eq!(formats.iter().map(|f| f.name).collect::<Vec<_>>(), vec!["HTML Format", "Csv"]);
            }
            _ => panic!("expected text"),
        }
    }

    #[test]
    fn paste_cancels_if_clipboard_changed_while_waiting_for_window() {
        let mut sent = false;
        let ok = paste_when_ready(50, Duration::from_millis(50), || true, || 51, || sent = true);
        assert!(!ok);
        assert!(!sent, "must not send Ctrl+V when clipboard sequence changed");

        let mut sent_ok = false;
        let ok2 = paste_when_ready(50, Duration::from_millis(50), || true, || 50, || sent_ok = true);
        assert!(ok2);
        assert!(sent_ok);
    }

    #[test]
    fn private_content_skips_both_text_and_rich_formats_and_advances_seq() {
        let state = ClipboardState::default();
        *state.last_seq.lock().unwrap() = 5;
        let text_bytes: Vec<u8> = "hunter2\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let snap = evaluate_read(
            6,
            6,
            RawClipboardRead {
                private: true,
                text_too_large: false,
                has_document_rich: false,
                files_bytes: None,
                text_bytes: Some(text_bytes),
                raw_rich: vec![("HTML Format".into(), b"<b>hunter2</b>".to_vec())],
                png_bytes: None,
                dib_bytes: None,
            },
        );
        assert!(matches!(snap, ReadSnapshot::Private(6)));
        assert!(!apply_snapshot(&state, snap));
        assert_eq!(*state.last_seq.lock().unwrap(), 6);
        assert!(state.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn sequence_change_during_read_throws_read_away() {
        let state = ClipboardState::default();
        *state.last_seq.lock().unwrap() = 9;
        let text_bytes: Vec<u8> = "racing\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let snap = evaluate_read(
            10,
            11,
            RawClipboardRead {
                private: false,
                text_too_large: false,
                has_document_rich: false,
                files_bytes: None,
                text_bytes: Some(text_bytes),
                raw_rich: vec![("Rich Text Format".into(), b"{\\rtf1 racing}".to_vec())],
                png_bytes: None,
                dib_bytes: None,
            },
        );
        assert!(matches!(snap, ReadSnapshot::Changed));
        assert!(!apply_snapshot(&state, snap));
        assert_eq!(*state.last_seq.lock().unwrap(), 9, "last_seq must stay at 9 so next poll retries");
        assert!(state.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn formatted_url_keeps_rich_formats_and_png_only_decodes_as_image() {
        let url_bytes: Vec<u8> = "https://example.com\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let snap = evaluate_read(
            1,
            1,
            RawClipboardRead {
                private: false,
                text_too_large: false,
                has_document_rich: false,
                files_bytes: None,
                text_bytes: Some(url_bytes),
                raw_rich: vec![("HTML Format".into(), b"<a href=\"https://example.com\">link</a>".to_vec())],
                png_bytes: None,
                dib_bytes: None,
            },
        );
        match snap {
            ReadSnapshot::Item(1, Content::Text { text, formats }) => {
                assert_eq!(text, "https://example.com");
                assert_eq!(formats.len(), 1);
                assert_eq!(formats[0].name, "HTML Format");
            }
            _ => panic!("expected formatted URL text"),
        }

        // PNG-only clipboard (no text, no DIB) decodes via `png_bytes`.
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let snap_png = evaluate_read(
            2,
            2,
            RawClipboardRead {
                private: false,
                text_too_large: false,
                has_document_rich: false,
                files_bytes: None,
                text_bytes: None,
                raw_rich: vec![],
                png_bytes: Some(png),
                dib_bytes: None,
            },
        );
        assert!(matches!(snap_png, ReadSnapshot::Item(2, Content::Image(_))));
    }

    #[test]
    fn oversized_text_with_image_is_skipped_and_plain_paste_seq_does_not_wipe_formats() {
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 255, 0, 255]));
        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let oversized = evaluate_read(
            3,
            3,
            RawClipboardRead {
                private: false,
                text_too_large: true,
                has_document_rich: false,
                files_bytes: None,
                text_bytes: None,
                raw_rich: vec![],
                png_bytes: Some(png),
                dib_bytes: None,
            },
        );
        assert!(matches!(oversized, ReadSnapshot::Empty(3)));

        // Plain-text paste records its seq in `own_seqs` so watcher cannot wipe rich formats.
        let state = ClipboardState::default();
        let os = FakeClipboardOs::new(10);
        add(
            &state,
            Content::Text {
                text: "cell".into(),
                formats: vec![RichFormat { name: "HTML Format", data: b"<td>cell</td>".to_vec() }],
            },
            10,
        );
        let id = state.entries.lock().unwrap()[0].id;
        let plain_seq = prepare_copy(&state, id, true, &os).unwrap();
        assert_eq!(plain_seq, 11);

        let text_bytes: Vec<u8> = "cell\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let watcher_saw_plain = evaluate_read(
            plain_seq,
            plain_seq,
            RawClipboardRead {
                private: false,
                text_too_large: false,
                has_document_rich: false,
                files_bytes: None,
                text_bytes: Some(text_bytes),
                raw_rich: vec![],
                png_bytes: None,
                dib_bytes: None,
            },
        );
        assert!(!apply_snapshot(&state, watcher_saw_plain));
        assert!(state.entries.lock().unwrap()[0].item.formatted, "saved rich formats must remain intact");
    }

    #[test]
    fn rich_format_write_error_propagates_instead_of_being_swallowed() {
        let state = ClipboardState::default();
        let os = FakeClipboardOs::new(10);
        *os.fail_rich.lock().unwrap() = true;
        add(
            &state,
            Content::Text {
                text: "styled".into(),
                formats: vec![RichFormat { name: "HTML Format", data: b"<b>styled</b>".to_vec() }],
            },
            1,
        );
        let id = state.entries.lock().unwrap()[0].id;
        assert!(prepare_copy(&state, id, false, &os).is_err());
    }

    #[test]
    fn excel_url_cell_with_image_keeps_text_and_spreadsheet_formats() {
        let url_bytes: Vec<u8> = "https://example.com\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 255, 255]));
        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();

        let snap = evaluate_read(
            10,
            10,
            RawClipboardRead {
                private: false,
                text_too_large: false,
                has_document_rich: true,
                files_bytes: None,
                text_bytes: Some(url_bytes.clone()),
                raw_rich: vec![
                    ("Biff12".into(), vec![1, 2, 3]),
                    ("XML Spreadsheet".into(), b"<ss:Workbook/>".to_vec()),
                    ("HTML Format".into(), b"<table><td>https://example.com</td></table>".to_vec()),
                ],
                png_bytes: Some(png.clone()),
                dib_bytes: None,
            },
        );
        match snap {
            ReadSnapshot::Item(10, Content::Text { text, formats }) => {
                assert_eq!(text, "https://example.com");
                assert_eq!(formats.len(), 3);
                assert_eq!(formats[0].name, "Biff12");
            }
            _ => panic!("expected Excel URL cell to stay Content::Text"),
        }

        // Browser "Copy image" has URL text + HTML Format only + PNG -> keeps Content::Image.
        let browser_snap = evaluate_read(
            11,
            11,
            RawClipboardRead {
                private: false,
                text_too_large: false,
                has_document_rich: false,
                files_bytes: None,
                text_bytes: Some(url_bytes),
                raw_rich: vec![("HTML Format".into(), b"<img src='https://example.com/pic.png'/>".to_vec())],
                png_bytes: Some(png),
                dib_bytes: None,
            },
        );
        assert!(matches!(browser_snap, ReadSnapshot::Item(11, Content::Image(_))));
    }
}
