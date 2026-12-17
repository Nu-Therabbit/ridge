//! Now Playing via GlobalSystemMediaTransportControls (GSMTC).
//!
//! Covers everything Windows shows in its volume flyout: Spotify, browsers
//! (YouTube, SoundCloud …), Apple Music, VLC and so on. A thread polls the sessions
//! and emits `media://update` when something changes.
//! Polling instead of WinRT events: more robust when sessions switch, negligible cost.
//!
//! - The manager is requested once and reused (a new one per poll is a cross-process round trip),
//!   and requested again when it stops answering (an Explorer restart).
//! - Which session is shown: see media_pick.rs (a pinned app, else a playing one,
//!   else the app shown before).
//! - Controls go to the shown app, not to whatever Windows considers current.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Media::MediaPlaybackAutoRepeatMode as RepeatMode;
use windows::Storage::Streams::{DataReader, InputStreamOptions};

use crate::media_pick::{choose, shown_session, Candidate};

/// One media session, for the choice of player.
#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    app_id: String,
    is_playing: bool,
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    title: String,
    artist: String,
    /// Cover as a data URL, `None` if the app provides none.
    artwork: Option<String>,
    is_playing: bool,
    /// Seconds, already extrapolated to the time of the query.
    position: f64,
    /// Seconds; 0 = unknown (e.g. live streams).
    duration: f64,
    /// Does the app allow seeking? (Spotify, YouTube: yes; some players: no)
    can_seek: bool,
    app_id: String,
    /// `None` = the app offers no shuffle (or repeat) control.
    shuffle: Option<bool>,
    /// "none", "track" or "list".
    repeat: Option<&'static str>,
    /// Every session, in Windows' order.
    sources: Vec<Source>,
    /// Only in the event: the cover is the one of the previous event, so it is left out (see `lean`).
    artwork_same: bool,
}

/// Last emitted state and when it was emitted; the pinned app ID; lyrics on screen (see `media_lyrics`).
#[derive(Default)]
pub struct MediaState(Mutex<Option<(NowPlaying, SystemTime)>>, Mutex<Option<String>>, AtomicBool);

impl MediaState {
    fn pinned(&self) -> Option<String> {
        self.1.lock().unwrap().clone()
    }

    /// App ID and title of the shown session (mixer, "open the app").
    pub fn shown(&self) -> Option<(String, String)> {
        self.0.lock().unwrap().as_ref().map(|(np, _)| (np.app_id.clone(), np.title.clone()))
    }
}

/// The current state, with the position extrapolated to now.
#[tauri::command]
pub fn media_get(state: State<'_, MediaState>) -> Option<NowPlaying> {
    let (mut np, at) = state.0.lock().unwrap().clone()?;
    if np.is_playing {
        np.position += at.elapsed().map(|d| d.as_secs_f64()).unwrap_or(0.0);
        if np.duration > 0.0 {
            np.position = np.position.min(np.duration);
        }
    }
    Some(np)
}

// Async so the blocking `join()` doesn't stall the main thread.
#[tauri::command]
pub async fn media_control(state: State<'_, MediaState>, action: String, position: Option<f64>, on: Option<bool>) -> Result<(), String> {
    let (shown_app, shown_title) = state.shown().unwrap_or_default();
    let run = || -> windows::core::Result<()> {
        let manager = SessionManager::RequestAsync()?.join()?;
        // The shown session, also when its app has several (two tabs): a lyric click seeks the tab on screen.
        let all = sessions(&manager);
        let info = describe(&all);
        let session = match shown_session(&candidates(&info, None), &shown_app, &shown_title) {
            Some(i) => all[i].clone(),
            None => manager.GetCurrentSession()?,
        };
        match action.as_str() {
            "toggle" => session.TryTogglePlayPauseAsync()?.join()?,
            "next" => session.TrySkipNextAsync()?.join()?,
            "previous" => session.TrySkipPreviousAsync()?.join()?,
            "seek" => {
                // Position relative to the timeline start, in 100 ns ticks.
                let start = session.GetTimelineProperties()?.StartTime()?.Duration;
                let ticks = start + (position.unwrap_or(0.0).max(0.0) * 10_000_000.0) as i64;
                session.TryChangePlaybackPositionAsync(ticks)?.join()?
            }
            // The target comes from the interface, so a click while the state is still on its way doesn't undo itself.
            "shuffle" => session.TryChangeShuffleActiveAsync(on.unwrap_or(false))?.join()?,
            "repeat" => {
                // Off, all, one, like Spotify and Apple Music.
                let mode = session.GetPlaybackInfo()?.AutoRepeatMode().and_then(|v| v.Value()).unwrap_or(RepeatMode::None);
                let next = match mode {
                    RepeatMode::None => RepeatMode::List,
                    RepeatMode::List => RepeatMode::Track,
                    _ => RepeatMode::None,
                };
                session.TryChangeAutoRepeatModeAsync(next)?.join()?
            }
            _ => false,
        };
        Ok(())
    };
    run().map_err(|e| e.message())
}

/// Lyrics are on screen: send the position every few seconds while playing (only then).
#[tauri::command]
pub fn media_lyrics(on: bool, state: State<'_, MediaState>) {
    state.2.store(on, Ordering::Relaxed);
}

/// Pins the app to show (`None` = automatic). The frontend sends it at start and on change.
#[tauri::command]
pub fn media_pin(app_id: Option<String>, state: State<'_, MediaState>) {
    *state.1.lock().unwrap() = app_id.filter(|id| !id.is_empty());
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    app_id: String,
    title: String,
    artist: String,
    is_playing: bool,
}

/// Every session with its track, for the player menu (only read while it is open).
#[tauri::command]
pub async fn media_sources() -> Result<Vec<SourceInfo>, String> {
    let run = || -> windows::core::Result<Vec<SourceInfo>> {
        let manager = SessionManager::RequestAsync()?.join()?;
        Ok(sessions(&manager)
            .iter()
            .map(|s| {
                let text = |h: windows::core::Result<windows::core::HSTRING>| h.map(|h| h.to_string()).unwrap_or_default();
                let (title, artist) = s
                    .TryGetMediaPropertiesAsync()
                    .and_then(|op| op.join())
                    .map(|p| (text(p.Title()), text(p.Artist())))
                    .unwrap_or_default();
                SourceInfo { app_id: app_id(s), title, artist, is_playing: is_playing(s) }
            })
            .collect())
    };
    tauri::async_runtime::spawn_blocking(move || run().map_err(|e| e.message())).await.map_err(|e| e.to_string())?
}

const POLL: Duration = Duration::from_millis(400);
/// When, after a track change, the cover is read again (once each), so a late one replaces whatever Windows showed first.
const ARTWORK_RETRY_AT: [Duration; 4] = [Duration::from_secs(1), Duration::from_secs(3), Duration::from_secs(6), Duration::from_secs(10)];
/// Drift beyond which a position counts as a seek and is sent again.
const SEEK_THRESHOLD: f64 = 1.5;
/// How often the position is sent anyway while lyrics are on screen.
const LYRICS_RESYNC: Duration = Duration::from_secs(5);

pub fn spawn(app: AppHandle) {
    thread::spawn(move || {
        let mut last: Option<NowPlaying> = None;
        let mut last_sent_at = SystemTime::now();
        let mut artwork = Artwork { key: String::new(), since: Instant::now(), data: None, tries: 0, changed_at: None };
        // Requested once and reused: a new manager per poll is a cross-process
        // round trip every 400 ms. Dropped (and requested again) on an error.
        let mut manager: Option<SessionManager> = None;

        loop {
            // Screen off or suspending (standby.rs): no calls into the media service until it is back.
            if crate::standby::asleep() {
                thread::sleep(POLL);
                continue;
            }
            if manager.is_none() {
                manager = SessionManager::RequestAsync().and_then(|op| op.join()).ok();
            }
            let Some(manager_ref) = manager.as_ref() else {
                thread::sleep(Duration::from_secs(2));
                continue;
            };
            let shown = last.as_ref().map(|np| (np.app_id.as_str(), np.title.as_str())).unwrap_or_default();
            let pinned = app.state::<MediaState>().pinned();
            let (session, sources) = pick(manager_ref, shown, pinned.as_deref());
            let current = session.and_then(|session| read(&session, &mut artwork).ok()).map(|np| NowPlaying { sources, ..np });
            // Nothing found: is the manager still alive (e.g. after an Explorer restart)?
            if current.is_none() && manager_ref.GetSessions().is_err() {
                manager = None;
            }

            // While lyrics show, the frontend's extrapolated position is refreshed now and then, so lines don't drift.
            let resync = app.state::<MediaState>().2.load(Ordering::Relaxed)
                && current.as_ref().is_some_and(|np| np.is_playing)
                && last_sent_at.elapsed().is_ok_and(|d| d > LYRICS_RESYNC);
            if resync || changed(&last, &current, last_sent_at) {
                last_sent_at = SystemTime::now();
                *app.state::<MediaState>().0.lock().unwrap() = current.clone().map(|np| (np, last_sent_at));
                let _ = app.emit("media://update", &lean(&last, &current));
                last = current;
            }
            thread::sleep(POLL);
        }
    });
}

fn sessions(manager: &SessionManager) -> Vec<Session> {
    manager.GetSessions().map(|list| list.into_iter().collect()).unwrap_or_default()
}

fn app_id(session: &Session) -> String {
    session.SourceAppUserModelId().map(|id| id.to_string()).unwrap_or_default()
}

fn is_playing(session: &Session) -> bool {
    session.GetPlaybackInfo().and_then(|p| p.PlaybackStatus()).is_ok_and(|s| s == PlaybackStatus::Playing)
}

/// App ID, title and play state of each session. The title is only read for an app with several sessions (two
/// browser tabs), where the app alone can't tell them apart; reading it is a round trip per session.
fn describe(all: &[Session]) -> Vec<(String, String, bool)> {
    let ids: Vec<String> = all.iter().map(app_id).collect();
    all.iter()
        .zip(&ids)
        .map(|(s, id)| {
            let shared = ids.iter().filter(|other| *other == id).count() > 1;
            let title = if shared {
                s.TryGetMediaPropertiesAsync().and_then(|op| op.join()).and_then(|p| p.Title()).map(|h| h.to_string()).unwrap_or_default()
            } else {
                String::new()
            };
            (id.clone(), title, is_playing(s))
        })
        .collect()
}

fn candidates<'a>(info: &'a [(String, String, bool)], current: Option<&str>) -> Vec<Candidate<'a>> {
    info.iter().map(|(id, title, playing)| Candidate { app_id: id, title, playing: *playing, current: current == Some(id.as_str()) }).collect()
}

/// The session to show (`shown` = app and title shown so far, see media_pick.rs) and every app's state.
fn pick(manager: &SessionManager, shown: (&str, &str), pinned: Option<&str>) -> (Option<Session>, Vec<Source>) {
    let current = manager.GetCurrentSession().ok().map(|s| app_id(&s));
    let all = sessions(manager);
    let info = describe(&all);
    let chosen = choose(&candidates(&info, current.as_deref()), shown, pinned).map(|i| all[i].clone());
    // One row per app in the menu; two sessions of one browser are one choice.
    let mut unique: Vec<Source> = Vec::new();
    for s in info.into_iter().map(|(app_id, _, is_playing)| Source { app_id, is_playing }) {
        match unique.iter_mut().find(|u| u.app_id == s.app_id) {
            Some(u) => u.is_playing |= s.is_playing,
            None => unique.push(s),
        }
    }
    (chosen, unique)
}

/// Cover of the shown track: reloaded on a track change and at the ARTWORK_RETRY_AT times after it.
struct Artwork {
    key: String,
    since: Instant,
    data: Option<String>,
    tries: usize,
    /// When the app moved on to this track (FILETIME), while the timeline Windows holds may still be the last one's.
    changed_at: Option<i64>,
}

/// The state as the page gets it: a cover equal to the last sent one stays out of the event, it can be megabytes.
fn lean(last: &Option<NowPlaying>, current: &Option<NowPlaying>) -> Option<NowPlaying> {
    current.clone().map(|np| match last {
        Some(l) if l.artwork == np.artwork => NowPlaying { artwork: None, artwork_same: true, ..np },
        _ => np,
    })
}

fn read(session: &Session, artwork: &mut Artwork) -> windows::core::Result<NowPlaying> {
    let props = session.TryGetMediaPropertiesAsync()?.join()?;
    let title = props.Title()?.to_string();
    let artist = props.Artist()?.to_string();
    let app_id = session.SourceAppUserModelId()?.to_string();

    let key = format!("{app_id}\u{1}{title}\u{1}{artist}");
    if artwork.key != key {
        // Only a new track in the same player: on Ridge's first look or a switch of player the timeline is that track's.
        artwork.changed_at = artwork.key.starts_with(&format!("{app_id}\u{1}")).then(now_filetime);
        artwork.key = key;
        artwork.since = Instant::now();
        artwork.tries = 0;
        artwork.data = props.Thumbnail().ok().and_then(|t| load_thumbnail(&t).ok());
    } else if ARTWORK_RETRY_AT.get(artwork.tries).is_some_and(|at| artwork.since.elapsed() >= *at) {
        // Some apps deliver the cover shortly after the title, and until then
        // Windows may still hand out the previous track's cover (Spotifast).
        artwork.tries += 1;
        artwork.data = props.Thumbnail().ok().and_then(|t| load_thumbnail(&t).ok());
    }

    let playback = session.GetPlaybackInfo()?;
    let is_playing = playback.PlaybackStatus()? == PlaybackStatus::Playing;
    let controls = playback.Controls().ok();
    let can_seek = controls.as_ref().and_then(|c| c.IsPlaybackPositionEnabled().ok()).unwrap_or(false);
    let offers = |f: fn(&windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackControls) -> windows::core::Result<bool>| {
        controls.as_ref().and_then(|c| f(c).ok()).unwrap_or(false)
    };
    // Apps that offer the control but report no state count as off.
    let shuffle = offers(|c| c.IsShuffleEnabled()).then(|| playback.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false));
    let repeat = offers(|c| c.IsRepeatEnabled()).then(|| match playback.AutoRepeatMode().and_then(|v| v.Value()) {
        Ok(RepeatMode::Track) => "track",
        Ok(RepeatMode::List) => "list",
        _ => "none",
    });
    let timeline = session.GetTimelineProperties()?;
    let mut duration = ticks_to_secs(timeline.EndTime()?.Duration - timeline.StartTime()?.Duration);
    let mut position = ticks_to_secs(timeline.Position()?.Duration);
    let updated = timeline.LastUpdatedTime()?.UniversalTime;

    // GSMTC reports the position only sporadically, so extrapolate to now.
    if is_playing {
        let elapsed = ticks_to_secs(now_filetime() - updated);
        if updated > 0 && (0.0..86_400.0).contains(&elapsed) {
            position += elapsed;
        }
    }
    if let Some(at) = artwork.changed_at {
        if updated >= at {
            artwork.changed_at = None;
        } else if past_end(position, duration) {
            // Some players move on without a new timeline: the last track's ran out, so the new one showed at its
            // end, lyrics too (issue #26). Counted from the change instead, length unknown until the app reports.
            // shortcut: keeps counting through a pause in that gap, fine while the app reports again within seconds.
            (position, duration) = (ticks_to_secs(now_filetime() - at), 0.0);
        }
    }
    if duration > 0.0 {
        position = position.clamp(0.0, duration);
    }

    Ok(NowPlaying { title, artist, artwork: artwork.data.clone(), is_playing, position, duration, can_seek, app_id, shuffle, repeat, sources: Vec::new(), artwork_same: false })
}

/// The largest cover read: a stream that goes on past it gives none.
const ARTWORK_MAX: usize = 10 * 1024 * 1024;
/// What each read asks for when the stream has no size.
const ARTWORK_CHUNK: u32 = 64 * 1024;
/// How far into a payload an image's signature is looked for, past a header of the app's own.
const HEADER_MAX: usize = 4096;

fn load_thumbnail(reference: &windows::Storage::Streams::IRandomAccessStreamReference) -> windows::core::Result<String> {
    let stream = reference.OpenReadAsync()?.join()?;
    // Size 0 is a stream still arriving (Amazon Music's, #121): it is read until it ends.
    let size = usize::try_from(stream.Size()?).unwrap_or(usize::MAX);
    if size > ARTWORK_MAX {
        return Err(windows::core::Error::empty());
    }
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.SetInputStreamOptions(InputStreamOptions::Partial)?;
    let bytes = read_all((size > 0).then_some(size), ARTWORK_MAX, |want| {
        let got = reader.LoadAsync(want)?.join()?;
        let mut chunk = vec![0u8; got as usize];
        reader.ReadBytes(&mut chunk)?;
        Ok(chunk)
    })?;
    Ok(cover_url(bytes))
}

/// A stream's bytes from `next`, asked for what `expected` still lacks or `ARTWORK_CHUNK` without a size, until a read brings
/// nothing or `expected` is there. More than `max`, or nothing at all, is an error.
fn read_all(expected: Option<usize>, max: usize, mut next: impl FnMut(u32) -> windows::core::Result<Vec<u8>>) -> windows::core::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while expected.is_none_or(|n| bytes.len() < n) {
        let want = expected.map_or(ARTWORK_CHUNK, |n| u32::try_from(n - bytes.len()).unwrap_or(u32::MAX));
        let chunk = next(want)?;
        if chunk.is_empty() {
            break;
        }
        if bytes.len() + chunk.len() > max {
            return Err(windows::core::Error::empty());
        }
        bytes.extend(chunk);
    }
    if bytes.is_empty() {
        return Err(windows::core::Error::empty());
    }
    Ok(bytes)
}

/// The cover as a data URL. Bytes no format knows are a bitmap without its file header, which gets one, or an image after a
/// header of the app's own, which starts at its signature; else they go as they are.
fn cover_url(mut bytes: Vec<u8>) -> String {
    if image::guess_format(&bytes).is_err() {
        if let Some(bmp) = dib_to_bmp(&bytes) {
            bytes = bmp;
        } else if let Some(at) = embedded_image(&bytes) {
            bytes.drain(..at);
        }
    }
    format!("data:{};base64,{}", image_mime(&bytes), base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Where a PNG, JPEG, GIF or WebP starts within the first `HEADER_MAX` bytes, the earliest of them.
fn embedded_image(bytes: &[u8]) -> Option<usize> {
    let head = &bytes[..bytes.len().min(HEADER_MAX)];
    let at = |sig: &[u8]| head.windows(sig.len()).position(|w| w == sig);
    let webp = head.windows(12).position(|w| w.starts_with(b"RIFF") && &w[8..] == b"WEBP");
    [at(b"\x89PNG\r\n\x1a\n"), at(b"\xff\xd8\xff"), at(b"GIF87a"), at(b"GIF89a"), webp].into_iter().flatten().min()
}

/// A device-independent bitmap (a `BITMAPINFOHEADER` or later, then the masks, the palette and the pixels) as a BMP file: the
/// 14-byte file header, which says where the pixels start, before it. None for anything else.
fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let u16_at = |at: usize| Some(u16::from_le_bytes(dib.get(at..at + 2)?.try_into().ok()?));
    let header = u32_at(0)?;
    let (width, height) = (u32_at(4)? as i32, u32_at(8)? as i32);
    let (planes, bpp, compression) = (u16_at(12)?, u16_at(14)?, u32_at(16)?);
    if ![40, 52, 56, 108, 124].contains(&header) || planes != 1 || ![1, 4, 8, 16, 24, 32].contains(&bpp) || width <= 0 || height == 0 {
        return None;
    }
    // Only the 40-byte header has its colour masks after it (BI_BITFIELDS, BI_ALPHABITFIELDS); the later ones hold them.
    let masks = match (header, compression) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let colors = match u32_at(32)? {
        0 if bpp <= 8 => 1u64 << bpp,
        n => u64::from(n),
    };
    let pixels = 14 + u64::from(header) + masks + colors * 4;
    let size = 14 + dib.len() as u64;
    if pixels >= size {
        return None;
    }
    let mut bmp = Vec::with_capacity(size as usize);
    bmp.extend(b"BM");
    bmp.extend(u32::try_from(size).ok()?.to_le_bytes());
    bmp.extend([0u8; 4]);
    bmp.extend((pixels as u32).to_le_bytes());
    bmp.extend(dib);
    Some(bmp)
}

/// MIME type from the image bytes. The stream's ContentType can't be trusted: for a file
/// without an extension (Spotifast's cover cache) Windows reports "image/jpeg,image/jpe,image/jpg",
/// and the commas break the data URL (issue #1).
fn image_mime(bytes: &[u8]) -> &'static str {
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Jpeg) => "image/jpeg",
        Ok(image::ImageFormat::WebP) => "image/webp",
        Ok(image::ImageFormat::Gif) => "image/gif",
        Ok(image::ImageFormat::Bmp) => "image/bmp",
        _ => "image/png",
    }
}

/// Only emit when something visible changed or the user seeked.
fn changed(last: &Option<NowPlaying>, current: &Option<NowPlaying>, last_sent_at: SystemTime) -> bool {
    match (last, current) {
        (None, None) => false,
        (Some(a), Some(b)) => {
            if a.title != b.title || a.artist != b.artist || a.is_playing != b.is_playing
                || a.artwork != b.artwork || a.duration != b.duration || a.app_id != b.app_id
                || a.can_seek != b.can_seek || a.shuffle != b.shuffle || a.repeat != b.repeat || a.sources != b.sources
            {
                return true;
            }
            let elapsed = last_sent_at.elapsed().map(|d| d.as_secs_f64()).unwrap_or(0.0);
            let expected = if a.is_playing { a.position + elapsed } else { a.position };
            (expected - b.position).abs() > SEEK_THRESHOLD
        }
        _ => true,
    }
}

/// A timeline that ran out: after a track change in the same player, it is the previous track's.
fn past_end(position: f64, duration: f64) -> bool {
    duration > 0.0 && position >= duration - 1.0
}

/// WinRT times are 100 ns ticks.
fn ticks_to_secs(ticks: i64) -> f64 {
    ticks as f64 / 10_000_000.0
}

/// Now as FILETIME (100 ns ticks since 1601), matching `DateTime::UniversalTime`.
fn now_filetime() -> i64 {
    const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    let since_unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (since_unix.as_secs() as i64 + EPOCH_DIFF_SECS) * 10_000_000 + since_unix.subsec_nanos() as i64 / 100
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(cover: Option<&str>) -> Option<NowPlaying> {
        Some(NowPlaying {
            title: "Song".into(),
            artist: "Artist".into(),
            artwork: cover.map(String::from),
            is_playing: true,
            position: 1.0,
            duration: 100.0,
            can_seek: true,
            app_id: "Spotify.exe".into(),
            shuffle: None,
            repeat: None,
            sources: Vec::new(),
            artwork_same: false,
        })
    }

    #[test]
    fn a_cover_is_sent_once() {
        let (a, b) = (playing(Some("cover-a")), playing(Some("cover-b")));
        assert_eq!(lean(&None, &a).unwrap().artwork.as_deref(), Some("cover-a"));
        let same = lean(&a, &a).unwrap();
        assert!(same.artwork.is_none() && same.artwork_same);
        assert_eq!(lean(&a, &b).unwrap().artwork.as_deref(), Some("cover-b"));
        assert!(lean(&a, &None).is_none());
    }

    #[test]
    fn only_a_timeline_that_ran_out_counts_as_the_last_tracks() {
        assert!(past_end(212.0, 147.0) && past_end(146.5, 147.0));
        assert!(!past_end(0.3, 147.0), "a fresh timeline posted just before the title");
        assert!(!past_end(30.0, 0.0), "a stream has no end");
    }

    /// A stream handing out `chunks` in turn, then nothing; records how much each read asked for.
    fn source(chunks: &[&[u8]]) -> (Vec<Vec<u8>>, Vec<u32>) {
        (chunks.iter().rev().map(|c| c.to_vec()).collect(), Vec::new())
    }

    #[test]
    fn a_stream_of_known_size_is_read_in_one_go() {
        let (mut left, mut asked) = source(&[b"abcdef", b"never read"]);
        let got = read_all(Some(6), 100, |want| {
            asked.push(want);
            Ok(left.pop().unwrap_or_default())
        });
        assert_eq!(got.unwrap(), b"abcdef");
        assert_eq!(asked, vec![6]);
    }

    #[test]
    fn a_stream_without_a_size_is_read_until_it_ends() {
        // Size 0, as Amazon Music's (#121): chunks as they arrive, until a read brings nothing.
        let (mut left, mut asked) = source(&[b"ab", b"cde", b"f"]);
        let got = read_all(None, 100, |want| {
            asked.push(want);
            Ok(left.pop().unwrap_or_default())
        });
        assert_eq!(got.unwrap(), b"abcdef");
        assert_eq!(asked, vec![ARTWORK_CHUNK; 4]);
        // A known size whose stream ends early keeps what came.
        let (mut left, _) = source(&[b"abc"]);
        assert_eq!(read_all(Some(6), 100, |_| Ok(left.pop().unwrap_or_default())).unwrap(), b"abc");
    }

    #[test]
    fn an_empty_endless_or_failing_stream_gives_no_cover() {
        assert!(read_all(None, 100, |_| Ok(Vec::new())).is_err());
        assert!(read_all(None, 10, |_| Ok(vec![1; 4])).is_err(), "past the cap");
        assert!(read_all(None, 10, |_| Err(windows::core::Error::empty())).is_err());
    }

    fn decoded(url: &str) -> (&str, Vec<u8>) {
        let (head, data) = url.strip_prefix("data:").unwrap().split_once(";base64,").unwrap();
        (head, base64::engine::general_purpose::STANDARD.decode(data).unwrap())
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    const JPEG: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF\0";

    #[test]
    fn a_cover_keeps_its_bytes_and_type() {
        assert_eq!(decoded(&cover_url(JPEG.to_vec())), ("image/jpeg", JPEG.to_vec()));
        assert_eq!(decoded(&cover_url(PNG.to_vec())), ("image/png", PNG.to_vec()));
        let bmp = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
        assert_eq!(decoded(&cover_url(bmp.clone())), ("image/bmp", bmp));
        // Bytes no signature names go as before.
        assert_eq!(decoded(&cover_url(b"???".to_vec())), ("image/png", b"???".to_vec()));
    }

    #[test]
    fn an_image_after_a_header_starts_at_its_signature() {
        let mut payload = b"\x10\0\0\0header of the app".to_vec();
        payload.extend_from_slice(PNG);
        assert_eq!(decoded(&cover_url(payload)), ("image/png", PNG.to_vec()));
        let mut payload = vec![0u8; 24];
        payload.extend_from_slice(JPEG);
        assert_eq!(decoded(&cover_url(payload)), ("image/jpeg", JPEG.to_vec()));
    }

    /// A 2x2 bitmap without its file header (a DIB), bottom-up: `bpp` 24, or 32 with BI_BITFIELDS masks after the header.
    fn dib(bpp: u16) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend(40u32.to_le_bytes());
        d.extend(2i32.to_le_bytes());
        d.extend(2i32.to_le_bytes());
        d.extend(1u16.to_le_bytes());
        d.extend(bpp.to_le_bytes());
        d.extend((if bpp == 32 { 3u32 } else { 0 }).to_le_bytes());
        d.extend([0u8; 20]);
        if bpp == 32 {
            for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF] {
                d.extend(mask.to_le_bytes());
            }
        }
        // Rows bottom to top, blue green red: the bottom row red then green, the top blue then white.
        let px: [[u8; 3]; 4] = [[0, 0, 255], [0, 255, 0], [255, 0, 0], [255, 255, 255]];
        for row in px.chunks(2) {
            for p in row {
                d.extend(p);
                if bpp == 32 {
                    d.push(255);
                }
            }
            if bpp == 24 {
                d.extend([0, 0]); // rows pad to 4 bytes
            }
        }
        d
    }

    #[test]
    fn a_bare_bitmap_gets_its_file_header() {
        for bpp in [24, 32] {
            let url = cover_url(dib(bpp));
            let (mime, bytes) = decoded(&url);
            assert_eq!(mime, "image/bmp");
            let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Bmp).unwrap().to_rgb8();
            assert_eq!(img.dimensions(), (2, 2));
            assert_eq!(img.get_pixel(0, 0).0, [0, 0, 255], "{bpp} bpp: top left blue");
            assert_eq!(img.get_pixel(1, 1).0, [0, 255, 0], "{bpp} bpp: bottom right green");
        }
        assert!(dib_to_bmp(&dib(24)[..20]).is_none(), "cut short");
        assert!(dib_to_bmp(b"not a bitmap header at all, no").is_none());
    }
}
