//! What PipeWire is doing, kept up to date from one long-running `pw-dump --monitor` instead of asking again every second.
//!
//! `pw-dump --monitor` prints the whole graph once and then, each time an object changes, that object again (a removed one with a null
//! `info`). The nodes are kept in a small model, so the privacy dots and the mixer read it without starting a program, and a change to a
//! sink or the default-sink setting wakes the status thread to read the volume once. The monitor runs only while something wants it: the
//! page polling the privacy dots, the mixer, or the volume alerts, and is ended a while after the last want.

use std::collections::HashMap;
use std::io::BufReader;
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex, Once};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use super::events::{self, Event};

/// The monitor is ended this long after it was last wanted.
const LINGER: Duration = Duration::from_secs(20);
/// A monitor that cannot start or keeps ending is tried again after this long, and then later.
const RETRY: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(120);
/// The longest the first answer waits for the first dump.
const FIRST_DUMP: Duration = Duration::from_secs(2);

#[derive(Serialize, Debug, PartialEq, Default, Clone, Copy)]
pub struct Privacy {
    pub mic: bool,
    pub camera: bool,
    pub screen: bool,
}

/// One playback stream for the mixer. A program may have several (a browser with a few tabs).
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub node: u64,
    pub id: String,
    pub name: String,
    pub level: f32,
    pub muted: bool,
}

/// The parts of a node that decide what it is and whether it is in use.
#[derive(Debug, Default, Clone)]
struct Node {
    class: String,
    state: String,
    pid: Option<u64>,
    capture_sink: bool,
    monitor: bool,
    role: String,
    /// A playback stream's name, program and level (the mixer's), as far as the updates have said.
    name: Option<String>,
    binary: Option<String>,
    level: Option<f32>,
    muted: bool,
}

/// The level as `wpctl` shows and sets it, which is not `Props.volume` (a multiplier of its own, 1.0 until some program sets it):
/// `wpctl set-volume` writes the channel volumes, on a cubic scale, so 50 % is stored as 0.125.
fn level_of(props: &Value) -> f32 {
    let channels: Vec<f64> = props["channelVolumes"].as_array().map(|c| c.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
    let linear = if channels.is_empty() { props["volume"].as_f64().unwrap_or(1.0) } else { channels.iter().sum::<f64>() / channels.len() as f64 };
    linear.max(0.0).cbrt() as f32
}

fn truthy(v: &Value) -> bool {
    v.as_bool().unwrap_or(false) || v.as_str() == Some("true")
}

#[derive(Default)]
pub struct Model {
    nodes: HashMap<u64, Node>,
}

impl Model {
    /// Applies the objects of one array: the first holds everything, later ones the objects that changed. True when a sink or the
    /// default-sink setting changed: the volume may have.
    pub fn apply(&mut self, objects: &[Value]) -> bool {
        let mut sink = false;
        for o in objects {
            let Some(id) = o["id"].as_u64() else { continue };
            // A removed object has a null info and no type.
            if o["info"].is_null() {
                if let Some(gone) = self.nodes.remove(&id) {
                    sink |= gone.class == "Audio/Sink";
                }
                continue;
            }
            let kind = o["type"].as_str().unwrap_or("");
            if kind == "PipeWire:Interface:Metadata" {
                sink = true;
                continue;
            }
            if kind != "PipeWire:Interface:Node" {
                continue;
            }
            let info = &o["info"];
            let node = self.nodes.entry(id).or_default();
            if let Some(state) = info["state"].as_str() {
                node.state = state.to_string();
            }
            let props = &info["props"];
            if let Some(class) = props["media.class"].as_str() {
                node.class = class.to_string();
            }
            if let Some(pid) = props["application.process.id"].as_u64() {
                node.pid = Some(pid);
            }
            if !props["stream.capture.sink"].is_null() {
                node.capture_sink = truthy(&props["stream.capture.sink"]);
            }
            if !props["stream.monitor"].is_null() {
                node.monitor = truthy(&props["stream.monitor"]);
            }
            if let Some(role) = props["media.role"].as_str() {
                node.role = role.to_string();
            }
            if let Some(name) = props["application.name"].as_str().or_else(|| props["node.name"].as_str()) {
                node.name = Some(name.to_string());
            }
            if let Some(binary) = props["application.process.binary"].as_str() {
                node.binary = Some(binary.to_string());
            }
            // The level and mute are in the stream's Props parameter.
            if let Some(p) = info["params"]["Props"].as_array().and_then(|a| a.iter().find(|p| p.get("volume").is_some())) {
                node.level = Some(level_of(p));
                node.muted = p["mute"].as_bool().unwrap_or(false);
            }
            sink |= node.class == "Audio/Sink";
        }
        sink
    }

    /// The playback streams, by node.
    fn streams(&self) -> Vec<Stream> {
        let mut streams: Vec<Stream> = self
            .nodes
            .iter()
            .filter(|(_, n)| n.class == "Stream/Output/Audio")
            .filter_map(|(id, n)| {
                let name = n.name.clone()?;
                let binary = n.binary.clone().unwrap_or_else(|| name.clone());
                Some(Stream { node: *id, id: binary.rsplit('/').next().unwrap_or(&binary).to_lowercase(), name, level: n.level?, muted: n.muted })
            })
            .collect();
        streams.sort_by_key(|s| s.node);
        streams
    }

    /// What is capturing: a running capture stream or source is a microphone; a running video source, or a video stream with the
    /// camera role, is the camera; any other running video stream is a screen share. Ridge's own capture is skipped by process id
    /// and by its `stream.capture.sink` property (the equalizer reads the output's monitor), as are monitor streams.
    pub fn privacy(&self, own_pid: u64) -> Privacy {
        let mut p = Privacy::default();
        for n in self.nodes.values().filter(|n| n.state == "running" && n.pid != Some(own_pid)) {
            match n.class.as_str() {
                "Stream/Input/Audio" if !n.capture_sink && !n.monitor => p.mic = true,
                "Audio/Source" => p.mic = true,
                "Video/Source" => p.camera = true,
                "Stream/Input/Video" if n.role == "Camera" => p.camera = true,
                "Stream/Input/Video" => p.screen = true,
                _ => {}
            }
        }
        p
    }
}

/// The privacy of one whole `pw-dump` array, as a one-off reading.
#[cfg(test)]
fn parse_privacy(json: &[u8], own_pid: u64) -> Privacy {
    let Ok(Value::Array(objects)) = serde_json::from_slice::<Value>(json) else { return Privacy::default() };
    let mut model = Model::default();
    model.apply(&objects);
    model.privacy(own_pid)
}

// ---- the monitor ----------------------------------------------------------------------------------------------------

struct Shared {
    privacy: Privacy,
    streams: Vec<Stream>,
    /// The first dump has arrived: `privacy` and `streams` are the real ones.
    ready: bool,
    /// The monitor could not be started: PipeWire's tools are not installed.
    missing: bool,
    /// The last time something asked for the monitor.
    wanted: Option<Instant>,
    running: bool,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { privacy: Privacy { mic: false, camera: false, screen: false }, streams: Vec::new(), ready: false, missing: false, wanted: None, running: false });
static WAKE: Condvar = Condvar::new();
static STARTED: Once = Once::new();

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Says the monitor is needed (again), and starts it if it is not running.
pub fn want() {
    shared().wanted = Some(Instant::now());
    STARTED.call_once(|| {
        thread::spawn(run);
    });
    WAKE.notify_all();
}

/// What the monitor knows now. It is read from memory: nothing is started for it.
pub fn privacy() -> Privacy {
    want();
    shared().privacy
}

/// The playback streams now, for the mixer. They are read from memory: the monitor is started if it is not running, and the first call
/// waits for its first dump. Err when PipeWire's `pw-dump` is not installed.
pub fn streams() -> Result<Vec<Stream>, String> {
    want();
    let mut guard = shared();
    let deadline = Instant::now() + FIRST_DUMP;
    while !guard.ready && !guard.missing {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else { break };
        guard = WAKE.wait_timeout(guard, left).unwrap_or_else(|e| e.into_inner()).0;
    }
    if guard.missing {
        return Err("pw-dump (PipeWire) is not installed".into());
    }
    Ok(guard.streams.clone())
}

/// Whether the monitor process is running now.
#[cfg(test)]
fn running() -> bool {
    shared().running
}

fn still_wanted() -> bool {
    shared().wanted.is_some_and(|at| at.elapsed() < LINGER)
}

/// The thread of the monitor: waits to be wanted, runs `pw-dump --monitor` while it is, ends it when it is not.
fn run() {
    let mut retry = RETRY;
    loop {
        // Wait until wanted.
        let mut guard = shared();
        while !guard.wanted.is_some_and(|at| at.elapsed() < LINGER) {
            guard = WAKE.wait_timeout(guard, LINGER).unwrap_or_else(|e| e.into_inner()).0;
        }
        drop(guard);
        let started = Instant::now();
        let ok = follow();
        shared().running = false;
        // One that ran for a while was fine; one that fails at once is tried again later and later.
        if ok && started.elapsed() > RETRY {
            retry = RETRY;
        } else {
            thread::sleep(retry);
            retry = (retry * 2).min(RETRY_MAX);
        }
    }
}

/// Runs one `pw-dump --monitor` until it ends or is no longer wanted. False if it could not be started.
fn follow() -> bool {
    let Ok(mut child) = Command::new("pw-dump").arg("--monitor").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        shared().missing = true;
        WAKE.notify_all();
        return false;
    };
    let Some(stdout) = child.stdout.take() else { return false };
    {
        let mut guard = shared();
        guard.running = true;
        guard.missing = false;
    }
    let pid = child.id();
    // A watchdog ends the process when nothing wants it any more: the reader below only wakes when the graph changes.
    let watchdog = thread::spawn(move || {
        while still_wanted() {
            thread::sleep(Duration::from_secs(5));
            if !shared().running {
                return;
            }
        }
        // Only while the process is still the one followed (`running` is cleared once it has been waited for), so a pid that was
        // reused is never signalled.
        if shared().running {
            // SAFETY: kill(2) with a pid and a signal number touches no memory.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        }
    });
    let own = u64::from(std::process::id());
    let mut model = Model::default();
    for array in serde_json::Deserializer::from_reader(BufReader::new(stdout)).into_iter::<Value>().flatten() {
        let Some(objects) = array.as_array() else { continue };
        let sink = model.apply(objects);
        {
            let mut guard = shared();
            guard.privacy = model.privacy(own);
            guard.streams = model.streams();
            guard.ready = true;
        }
        WAKE.notify_all();
        if sink {
            events::send(Event::Sink);
        }
    }
    let _ = child.wait();
    {
        let mut guard = shared();
        guard.running = false;
        guard.privacy = Privacy::default();
        // Not known any more: the next ask waits for a new first dump.
        guard.ready = false;
        guard.streams.clear();
    }
    let _ = watchdog.join();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u64, class: &str, state: &str, extra: Value) -> Value {
        let mut props = serde_json::json!({ "media.class": class });
        for (k, v) in extra.as_object().unwrap() {
            props[k] = v.clone();
        }
        serde_json::json!({ "id": id, "type": "PipeWire:Interface:Node", "info": { "state": state, "props": props } })
    }

    fn dump(nodes: Vec<Value>) -> Vec<u8> {
        serde_json::to_vec(&nodes).unwrap()
    }

    #[test]
    fn nothing_running_shows_no_dots() {
        let d = dump(vec![node(1, "Video/Source", "suspended", serde_json::json!({})), node(2, "Audio/Source", "idle", serde_json::json!({}))]);
        assert_eq!(parse_privacy(&d, 1), Privacy::default());
        assert_eq!(parse_privacy(b"not json", 1), Privacy::default());
    }

    #[test]
    fn a_running_microphone_or_camera_lights_its_dot() {
        let d = dump(vec![node(1, "Stream/Input/Audio", "running", serde_json::json!({ "application.process.id": 77 })), node(2, "Video/Source", "running", serde_json::json!({}))]);
        assert_eq!(parse_privacy(&d, 1), Privacy { mic: true, camera: true, screen: false });
    }

    #[test]
    fn crests_own_capture_and_monitors_are_not_a_microphone() {
        let own = dump(vec![node(1, "Stream/Input/Audio", "running", serde_json::json!({ "application.process.id": 5 }))]);
        assert!(!parse_privacy(&own, 5).mic);
        let eq = dump(vec![node(1, "Stream/Input/Audio", "running", serde_json::json!({ "stream.capture.sink": "true" }))]);
        assert!(!parse_privacy(&eq, 1).mic);
        let monitor = dump(vec![node(1, "Stream/Input/Audio", "running", serde_json::json!({ "stream.monitor": true }))]);
        assert!(!parse_privacy(&monitor, 1).mic);
    }

    #[test]
    fn a_video_stream_is_a_camera_or_a_screen_share_by_its_role() {
        let cam = dump(vec![node(1, "Stream/Input/Video", "running", serde_json::json!({ "media.role": "Camera" }))]);
        assert_eq!(parse_privacy(&cam, 1), Privacy { mic: false, camera: true, screen: false });
        let share = dump(vec![node(1, "Stream/Input/Video", "running", serde_json::json!({ "media.role": "Screen" }))]);
        assert_eq!(parse_privacy(&share, 1), Privacy { mic: false, camera: false, screen: true });
    }

    /// A playback stream as `pw-dump` shows it. `volume` and `channels` differ on purpose: they are different things.
    fn playback(id: u64, name: &str, volume: f64, channels: [f64; 2], mute: bool) -> Value {
        serde_json::json!({
            "id": id, "type": "PipeWire:Interface:Node",
            "info": { "state": "running", "props": { "media.class": "Stream/Output/Audio", "application.name": name, "application.process.binary": name.to_lowercase() },
                "params": { "Props": [{ "mute": false }, { "volume": volume, "mute": mute, "channelVolumes": channels }] } }
        })
    }

    #[test]
    fn the_level_is_what_wpctl_shows_not_the_streams_own_volume() {
        // `wpctl set-volume 109 0.5` stores 0.125 in the channel volumes and leaves Props.volume (here 0.05) alone.
        let mut model = Model::default();
        model.apply(&[playback(109, "Player", 0.05, [0.125, 0.125], false)]);
        let level = model.streams()[0].level;
        assert!((level - 0.5).abs() < 1e-6, "{level}");
        // A fresh stream: channels at 1.0 is 100 %, whatever Props.volume says.
        model.apply(&[playback(109, "Player", 0.05, [1.0, 1.0], false)]);
        assert!((model.streams()[0].level - 1.0).abs() < 1e-6);
        // Muted and silent are different: the level stays, the mute is its own.
        model.apply(&[playback(109, "Player", 1.0, [0.125, 0.125], true)]);
        assert_eq!((model.streams()[0].muted, (model.streams()[0].level * 100.0).round()), (true, 50.0));
    }

    #[test]
    fn a_stream_without_channel_volumes_falls_back_to_its_volume() {
        let mut o = playback(1, "Player", 0.125, [0.0, 0.0], false);
        o["info"]["params"]["Props"][1].as_object_mut().unwrap().remove("channelVolumes");
        let mut model = Model::default();
        model.apply(&[o]);
        assert!((model.streams()[0].level - 0.5).abs() < 1e-6);
    }

    #[test]
    fn playback_streams_are_kept_and_dropped_as_the_graph_changes() {
        let mut model = Model::default();
        let sink = serde_json::json!({ "id": 63, "type": "PipeWire:Interface:Node", "info": { "props": { "media.class": "Audio/Sink", "node.name": "alsa_output" } } });
        model.apply(&[playback(142, "Chrome", 1.0, [1.0, 1.0], false), playback(150, "Firefox", 1.0, [0.125, 0.125], false), sink]);
        assert_eq!(model.streams().iter().map(|s| s.node).collect::<Vec<_>>(), [142, 150], "only playback streams are kept");
        // One object again, with its new state: the whole thing replaces the old.
        model.apply(&[playback(142, "Chrome", 1.0, [0.027, 0.027], true)]);
        assert_eq!((model.streams()[0].level * 10.0).round(), 3.0);
        assert!(model.streams()[0].muted);
        // A state-only update leaves the level as it was.
        model.apply(&[serde_json::json!({ "id": 142, "type": "PipeWire:Interface:Node", "info": { "state": "idle" } })]);
        assert!(model.streams()[0].muted);
        // It is removed: a null info and nothing else.
        model.apply(&[serde_json::json!({ "id": 142, "info": null })]);
        assert_eq!(model.streams().iter().map(|s| s.node).collect::<Vec<_>>(), [150]);
        // A full path is cut to the program name.
        let mut o = playback(151, "Opera", 1.0, [1.0, 1.0], false);
        o["info"]["props"]["application.process.binary"] = "/opt/google/chrome/chrome".into();
        model.apply(&[o]);
        assert_eq!(model.streams()[1].id, "chrome");
    }

    #[test]
    fn later_arrays_update_and_remove_what_the_first_one_held() {
        let mut model = Model::default();
        // The first array holds everything: an idle microphone stream, a sink.
        let first = [node(10, "Stream/Input/Audio", "idle", serde_json::json!({ "application.process.id": 77 })), node(20, "Audio/Sink", "suspended", serde_json::json!({}))];
        assert!(model.apply(&first), "a sink is there: the volume may be read");
        assert!(!model.privacy(1).mic);
        // The stream starts: an update that carries only its new state, with no props at all.
        let sink = model.apply(&[serde_json::json!({ "id": 10, "type": "PipeWire:Interface:Node", "info": { "state": "running" } })]);
        assert!(!sink, "a stream is not a sink");
        assert!(model.privacy(1).mic, "the class and the process were remembered from the first array");
        // It is removed.
        assert!(!model.apply(&[serde_json::json!({ "id": 10, "info": null })]));
        assert!(!model.privacy(1).mic);
        // The default sink changes: a metadata object.
        assert!(model.apply(&[serde_json::json!({ "id": 3, "type": "PipeWire:Interface:Metadata", "info": { "props": {} } })]));
        // A client or a device is not a node and changes nothing.
        assert!(!model.apply(&[serde_json::json!({ "id": 88, "type": "PipeWire:Interface:Client", "info": { "props": {} } })]));
        // A sink going away may have changed the volume too.
        model.apply(&[node(30, "Audio/Sink", "running", serde_json::json!({}))]);
        assert!(model.apply(&[serde_json::json!({ "id": 30, "info": null })]));
    }

    /// Starts the real monitor, waits for the first array, and checks it loaded the graph and that nothing is capturing now. The
    /// process is ended when the test ends. `cargo test -- --ignored --nocapture linux::pipewire`
    #[test]
    #[ignore = "runs pw-dump --monitor on the live desktop"]
    fn the_live_monitor_loads_the_graph_and_shows_nothing_capturing() {
        assert_eq!(privacy(), Privacy::default(), "before the first array there is nothing to report");
        thread::sleep(Duration::from_millis(2500));
        assert!(running(), "pw-dump --monitor is not running");
        let p = privacy();
        println!("privacy after the graph loaded: {p:?}");
        assert_eq!(p, Privacy::default(), "something is really capturing, or a false positive");
    }

    /// Records from the microphone for a moment and checks that the dot lights through the monitor's updates and goes off again when the
    /// recording ends. GNOME shows its own microphone indicator meanwhile. `cargo test -- --ignored --nocapture linux::pipewire`
    #[test]
    #[ignore = "records from the microphone for a few seconds"]
    fn a_real_recording_lights_the_microphone_dot_and_ending_it_puts_it_out() {
        let wait_for = |mic: bool| (0..60).any(|_| {
            thread::sleep(Duration::from_millis(100));
            privacy().mic == mic
        });
        privacy();
        thread::sleep(Duration::from_millis(2500));
        assert!(!privacy().mic, "a microphone is already in use");
        let file = std::env::temp_dir().join(format!("crest-mic-{}.wav", std::process::id()));
        let mut recorder = Command::new("pw-record").arg("--rate").arg("8000").arg(&file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("pw-record");
        let lit = wait_for(true);
        let _ = Command::new("kill").arg("-INT").arg(recorder.id().to_string()).status();
        let _ = recorder.wait();
        let out = wait_for(false);
        let _ = std::fs::remove_file(&file);
        println!("lit while recording: {lit}; out after it ended: {out}");
        assert!(lit, "the dot did not light while a recording ran");
        assert!(out, "the dot did not go out when the recording ended");
    }

}
