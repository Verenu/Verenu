use super::{MediaPlaybackState, PausedMedia};
use futures_util::StreamExt;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use zbus::{names::OwnedUniqueName, proxy::CacheProperties, Connection, Proxy};

const CALL_TIMEOUT: Duration = Duration::from_millis(500);
const PLAYER_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Default)]
struct DesiredState {
    generation: u64,
    active: bool,
    /// Another device asked this one to be quiet.
    others: bool,
}

impl DesiredState {
    fn wants_silence(&self) -> bool {
        self.active || self.others
    }
}

/// A player that was playing when Verenu paused it.
struct Held {
    owner: OwnedUniqueName,
    seen: Arc<Mutex<PausedMedia>>,
    watch: tokio::task::JoinHandle<()>,
}

impl Held {
    fn may_resume(&self) -> bool {
        self.seen.lock().unwrap_or_else(|err| err.into_inner()).may_resume()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.watch.abort();
    }
}

struct Controller {
    desired: Mutex<DesiredState>,
    // Serialize D-Bus work so cancellation cannot lose an in-flight pause.
    paused: tokio::sync::Mutex<Vec<Held>>,
}

impl Controller {
    const fn new() -> Self {
        Self {
            desired: Mutex::new(DesiredState {
                generation: 0,
                active: false,
                others: false,
            }),
            paused: tokio::sync::Mutex::const_new(Vec::new()),
        }
    }

    fn desired(&self) -> std::sync::MutexGuard<'_, DesiredState> {
        self.desired.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn set_active(&self, active: bool, generation: Option<u64>) -> bool {
        let mut state = self.desired();
        if generation.is_some_and(|generation| !state.active || state.generation != generation) {
            return false;
        }
        state.generation = state.generation.wrapping_add(1);
        state.active = active;
        true
    }

    async fn reconcile(&self) -> zbus::Result<()> {
        let mut paused = self.paused.lock().await;
        let connection = tokio::time::timeout(
            CALL_TIMEOUT,
            zbus::connection::Builder::session()
                .method_timeout(CALL_TIMEOUT)
                .build(),
        )
        .await
        .map_err(|_| zbus::Error::Failure("Media bus connection timed out".into()))??;

        if self.desired().wants_silence() {
            // Only what another device asked for looks for calls. A dictation here keeps its own rules.
            let mut recorders = None;
            let bus = zbus::fdo::DBusProxy::new(&connection).await?;
            for name in bus.list_names().await? {
                if !self.desired().wants_silence() {
                    break;
                }
                if !name.as_str().starts_with("org.mpris.MediaPlayer2.") {
                    continue;
                }
                // Bind to this process, never a replacement that acquires its name.
                let Ok(owner) = bus.get_name_owner(name.as_ref()).await else {
                    continue;
                };
                if !is_playing(&connection, &owner).await.unwrap_or(false) {
                    continue;
                }
                if !self.desired().active {
                    if recorders.is_none() {
                        recorders = Some(recorders::find().await);
                    }
                    let pid = bus.get_connection_unix_process_id(owner.as_ref().into()).await.ok();
                    if recorders.as_ref().is_none_or(|found| recorders::may_be_a_call(found.as_deref(), pid)) {
                        log::debug!("media pause: a player may be in a call and is only muted");
                        continue;
                    }
                }
                match pause_player(&connection, &owner).await {
                    Ok(Some(held)) => {
                        paused.retain(|earlier| earlier.owner != held.owner);
                        paused.push(held);
                    }
                    Ok(None) => {}
                    Err(err) => log::debug!("media pause: could not pause Linux player: {err}"),
                }
            }
        }

        if !self.desired().wants_silence() {
            let mut retry = Vec::new();
            for held in paused.drain(..) {
                if self.desired().wants_silence() {
                    retry.push(held);
                    continue;
                }
                if !held.may_resume() {
                    continue;
                }
                if let Err(err) = resume_player(&connection, &held.owner).await {
                    log::debug!("media pause: could not resume Linux player: {err}");
                    // Retain ownership for a later restoration attempt.
                    retry.push(held);
                }
            }
            *paused = retry;
        }
        Ok(())
    }
}

async fn player<'a>(
    connection: &'a Connection,
    owner: &'a OwnedUniqueName,
) -> zbus::Result<Proxy<'a>> {
    zbus::proxy::Builder::new(connection)
        .destination(owner.as_str())
        .path(PLAYER_PATH)
        .interface(PLAYER_INTERFACE)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn is_playing(connection: &Connection, owner: &OwnedUniqueName) -> zbus::Result<bool> {
    Ok(player(connection, owner).await?.get_property::<String>("PlaybackStatus").await? == "Playing")
}

async fn pause_player(connection: &Connection, owner: &OwnedUniqueName) -> zbus::Result<Option<Held>> {
    let player = player(connection, owner).await?;
    if player.get_property::<String>("PlaybackStatus").await? != "Playing"
        || !player.get_property::<bool>("CanControl").await?
        || !player.get_property::<bool>("CanPause").await?
    {
        return Ok(None);
    }
    // Watched from before the pause, so nothing the person does after it is missed.
    let seen = Arc::new(Mutex::new(PausedMedia::default()));
    let held = Held { owner: owner.clone(), watch: watch(connection, owner, seen.clone()).await?, seen };
    player.call::<_, _, ()>("Pause", &()).await?;
    Ok(Some(held))
}

async fn watch(
    connection: &Connection,
    owner: &OwnedUniqueName,
    seen: Arc<Mutex<PausedMedia>>,
) -> zbus::Result<tokio::task::JoinHandle<()>> {
    let properties = zbus::fdo::PropertiesProxy::builder(connection)
        .destination(owner.clone())
        .path(PLAYER_PATH)
        .build()
        .await?;
    let mut changes = properties.receive_properties_changed_with_args(&[(0, PLAYER_INTERFACE)]).await?;
    Ok(tokio::spawn(async move {
        while let Some(change) = changes.next().await {
            let Ok(change) = change.args() else { continue };
            let Some(status) = change.changed_properties().get("PlaybackStatus") else { continue };
            let state = match status.downcast_ref::<&str>() {
                Ok("Playing") => MediaPlaybackState::Playing,
                Ok("Paused") => MediaPlaybackState::Paused,
                Ok("Stopped") => MediaPlaybackState::Stopped,
                _ => continue,
            };
            seen.lock().unwrap_or_else(|err| err.into_inner()).now(state);
        }
    }))
}

/// Which programs listen to a microphone. A browser playing a video while it does is probably in a call.
mod recorders {
    use std::{path::Path, time::Duration};

    /// `None` when a recorder cannot be told apart, such as one in a sandbox.
    pub(super) type Recorder = Option<u32>;

    /// `None` when nothing could say.
    pub(super) async fn find() -> Option<Vec<Recorder>> {
        let dump = tokio::process::Command::new("pw-dump").kill_on_drop(true).output();
        let output = tokio::time::timeout(Duration::from_secs(1), dump).await.ok()?.ok()?;
        if !output.status.success() {
            return None;
        }
        Some(parse(&serde_json::from_slice(&output.stdout).ok()?, runs))
    }

    pub(super) fn parse(dump: &serde_json::Value, runs: impl Fn(u32, &str) -> bool) -> Vec<Recorder> {
        let objects = dump.as_array().map(Vec::as_slice).unwrap_or_default();
        let props = |object: &serde_json::Value| object["info"]["props"].clone();
        let number = |value: &serde_json::Value| value.as_u64().or_else(|| value.as_str()?.parse().ok());
        objects
            .iter()
            .map(props)
            // A level meter or visualizer listens to the output, not to a person.
            .filter(|node| node["media.class"] == "Stream/Input/Audio" && node["stream.capture.sink"].as_str() != Some("true") && node["stream.capture.sink"] != true)
            .map(|node| {
                let client = objects.iter().find(|object| object["id"].is_u64() && object["id"].as_u64() == number(&node["client.id"])).map(props).unwrap_or_default();
                let of = |key: &str| if node[key].is_null() { client[key].clone() } else { node[key].clone() };
                let pid = u32::try_from(number(&of("application.process.id"))?).ok()?;
                // A sandboxed program reports a number that means another program out here.
                runs(pid, of("application.process.binary").as_str()?).then_some(pid)
            })
            .collect()
    }

    fn runs(pid: u32, binary: &str) -> bool {
        std::fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| {
            Path::new(&exe).file_name().is_some_and(|name| name.to_string_lossy().trim_end_matches(" (deleted)") == binary)
        })
    }

    fn parent(pid: u32) -> Option<u32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The name in brackets may hold spaces and brackets itself.
        stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok().filter(|pid| *pid > 1)
    }

    fn started(ancestor: u32, pid: u32) -> bool {
        std::iter::successors(Some(pid), |pid| parent(*pid)).take(64).any(|pid| pid == ancestor)
    }

    /// Says yes whenever it is not sure, because a call must never be paused.
    pub(super) fn may_be_a_call(found: Option<&[Recorder]>, player: Option<u32>) -> bool {
        let (Some(found), Some(player)) = (found, player) else { return true };
        found.iter().any(|recorder| match recorder {
            Some(pid) if started(std::process::id(), *pid) => false,
            // A browser records in one of its helper processes.
            Some(pid) => started(player, *pid) || started(*pid, player),
            None => true,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        #[test]
        fn a_player_is_in_a_call_when_its_program_or_an_unknown_one_records() {
            let node = |props| json!({ "id": 9, "type": "PipeWire:Interface:Node", "info": { "props": props } });
            let dump = json!([
                node(json!({ "media.class": "Stream/Input/Audio", "application.process.id": 41, "application.process.binary": "app" })),
                node(json!({ "media.class": "Stream/Input/Audio", "client.id": 7 })),
                node(json!({ "media.class": "Stream/Input/Audio", "application.process.id": "43", "application.process.binary": "sandboxed" })),
                node(json!({ "media.class": "Stream/Input/Audio", "stream.capture.sink": "true", "application.process.id": 44, "application.process.binary": "app" })),
                node(json!({ "media.class": "Stream/Output/Audio", "application.process.id": 45, "application.process.binary": "app" })),
                { "id": 7, "type": "PipeWire:Interface:Client", "info": { "props": { "application.process.id": "42", "application.process.binary": "app" } } },
            ]);
            assert_eq!(parse(&dump, |_, binary| binary == "app"), [Some(41), Some(42), None]);

            let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
            // Process 1 started everything, and nothing else here is related to it by `parent`.
            assert!(may_be_a_call(Some(&[Some(1)]), Some(1)));
            assert!(!may_be_a_call(Some(&[Some(1)]), Some(other.id())), "another program records");
            assert!(!may_be_a_call(Some(&[Some(other.id())]), Some(other.id())), "Verenu itself records");
            assert!(!may_be_a_call(Some(&[]), Some(1)));
            assert!(may_be_a_call(Some(&[None]), Some(1)), "nobody knows who records");
            assert!(may_be_a_call(None, Some(1)) && may_be_a_call(Some(&[]), None));
            other.kill().unwrap();
            other.wait().unwrap();
        }
    }
}

async fn resume_player(connection: &Connection, owner: &OwnedUniqueName) -> zbus::Result<()> {
    let bus = zbus::fdo::DBusProxy::new(connection).await?;
    if !bus.name_has_owner(owner.as_ref().into()).await? {
        return Ok(());
    }
    let player = player(connection, owner).await?;
    if player.get_property::<String>("PlaybackStatus").await? == "Paused"
        && player.get_property::<bool>("CanControl").await?
        && player.get_property::<bool>("CanPlay").await?
    {
        player.call::<_, _, ()>("Play", &()).await?;
    }
    Ok(())
}

static CONTROLLER: Controller = Controller::new();

fn reconcile() {
    tauri::async_runtime::spawn(async {
        if let Err(err) = CONTROLLER.reconcile().await {
            log::warn!("media pause: Linux media controls unavailable: {err}");
        }
    });
}

pub fn begin() {
    CONTROLLER.set_active(true, None);
    reconcile();
}

pub fn end() {
    CONTROLLER.set_active(false, None);
    reconcile();
}

pub fn active_generation() -> Option<u64> {
    let state = CONTROLLER.desired();
    state.active.then_some(state.generation)
}

pub fn hold_for_others(quiet: bool) {
    CONTROLLER.desired().others = quiet;
    reconcile();
}

pub fn release_on_exit() {
    {
        let mut state = CONTROLLER.desired();
        (state.active, state.others) = (false, false);
    }
    let (done, finished) = std::sync::mpsc::channel();
    tauri::async_runtime::spawn(async move {
        if !CONTROLLER.paused.lock().await.is_empty() {
            let _ = CONTROLLER.reconcile().await;
        }
        let _ = done.send(());
    });
    let _ = finished.recv_timeout(Duration::from_secs(1));
}

pub fn end_if_current(generation: u64) {
    if CONTROLLER.set_active(false, Some(generation)) {
        reconcile();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    struct TestPlayer {
        status: Mutex<String>,
        can_pause: bool,
        reject_pause: bool,
        pauses: AtomicUsize,
        plays: AtomicUsize,
        pause_started: tokio::sync::Notify,
        release_pause: Option<Arc<tokio::sync::Notify>>,
    }

    struct Service(Arc<TestPlayer>);

    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Service {
        async fn pause(&self) -> zbus::fdo::Result<()> {
            self.0.pauses.fetch_add(1, Ordering::SeqCst);
            self.0.pause_started.notify_one();
            if let Some(release) = &self.0.release_pause {
                release.notified().await;
            }
            if self.0.reject_pause {
                return Err(zbus::fdo::Error::Failed("Synthetic rejection".into()));
            }
            *self.0.status.lock().unwrap() = "Paused".into();
            Ok(())
        }

        fn play(&self) {
            self.0.plays.fetch_add(1, Ordering::SeqCst);
            *self.0.status.lock().unwrap() = "Playing".into();
        }

        #[zbus(property)]
        fn playback_status(&self) -> String {
            self.0.status.lock().unwrap().clone()
        }

        #[zbus(property)]
        fn can_pause(&self) -> bool {
            self.0.can_pause
        }

        #[zbus(property)]
        fn can_play(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn can_control(&self) -> bool {
            true
        }
    }

    async fn serve(
        name: &str,
        status: &str,
        can_pause: bool,
        reject_pause: bool,
        release_pause: Option<Arc<tokio::sync::Notify>>,
    ) -> (Connection, Arc<TestPlayer>) {
        let state = Arc::new(TestPlayer {
            status: Mutex::new(status.into()),
            can_pause,
            reject_pause,
            pauses: AtomicUsize::new(0),
            plays: AtomicUsize::new(0),
            pause_started: tokio::sync::Notify::new(),
            release_pause,
        });
        let connection = zbus::connection::Builder::session()
            .name(name)
            .serve_at(PLAYER_PATH, Service(state.clone()))
            .build()
            .await
            .unwrap();
        (connection, state)
    }

    #[test]
    fn stale_guard_cannot_release_linux_pause() {
        let controller = Controller::new();
        controller.set_active(true, None);
        let old = controller.desired().generation;
        controller.set_active(true, None);
        assert!(!controller.set_active(false, Some(old)));
        assert!(controller.desired().active);
        let current = controller.desired().generation;
        assert!(controller.set_active(false, Some(current)));
        assert!(!controller.desired().active);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires an isolated D-Bus session via dbus-run-session"]
    async fn linux_media_pause_dbus_lifecycle() {
        let controller = Arc::new(Controller::new());
        let (playing_bus, playing) = serve(
            "org.mpris.MediaPlayer2.verenu_playing",
            "Playing",
            true,
            false,
            None,
        )
        .await;
        let (_idle_bus, idle) = serve(
            "org.mpris.MediaPlayer2.verenu_idle",
            "Paused",
            true,
            false,
            None,
        )
        .await;
        let (_unsupported_bus, unsupported) = serve(
            "org.mpris.MediaPlayer2.verenu_unsupported",
            "Playing",
            false,
            false,
            None,
        )
        .await;
        let (_rejected_bus, rejected) = serve(
            "org.mpris.MediaPlayer2.verenu_rejected",
            "Playing",
            true,
            true,
            None,
        )
        .await;
        controller.set_active(true, None);
        controller.reconcile().await.unwrap();
        assert_eq!(*playing.status.lock().unwrap(), "Paused");
        assert_eq!(idle.pauses.load(Ordering::SeqCst), 0);
        assert_eq!(unsupported.pauses.load(Ordering::SeqCst), 0);
        assert_eq!(rejected.pauses.load(Ordering::SeqCst), 1);
        controller.set_active(false, None);
        controller.reconcile().await.unwrap();
        assert_eq!(*playing.status.lock().unwrap(), "Playing");
        assert_eq!(playing.plays.load(Ordering::SeqCst), 1);
        assert_eq!(idle.plays.load(Ordering::SeqCst), 0);
        assert_eq!(rejected.plays.load(Ordering::SeqCst), 0);

        // A new recording inherits the paused players without briefly resuming.
        controller.set_active(true, None);
        controller.reconcile().await.unwrap();
        controller.set_active(true, None);
        controller.reconcile().await.unwrap();
        assert_eq!(playing.plays.load(Ordering::SeqCst), 1);
        *playing.status.lock().unwrap() = "Stopped".into();
        controller.set_active(false, None);
        controller.reconcile().await.unwrap();
        assert_eq!(playing.plays.load(Ordering::SeqCst), 1);

        // A replacement process with the same MPRIS name is not ours to resume.
        *playing.status.lock().unwrap() = "Playing".into();
        controller.set_active(true, None);
        controller.reconcile().await.unwrap();
        playing_bus.close().await.unwrap();
        let (_replacement_bus, replacement) = serve(
            "org.mpris.MediaPlayer2.verenu_playing",
            "Paused",
            true,
            false,
            None,
        )
        .await;
        controller.set_active(false, None);
        controller.reconcile().await.unwrap();
        assert_eq!(replacement.plays.load(Ordering::SeqCst), 0);
        assert!(controller.paused.lock().await.is_empty());

        // Someone plays it and pauses it again. The player says so, and stays paused.
        let by_hand = async |bus: &Connection, player: &TestPlayer, status: &str| {
            *player.status.lock().unwrap() = status.into();
            let service = bus.object_server().interface::<_, Service>(PLAYER_PATH).await.unwrap();
            service.get().await.playback_status_changed(service.signal_emitter()).await.unwrap();
        };
        let (touched_bus, touched) =
            serve("org.mpris.MediaPlayer2.verenu_touched", "Playing", true, false, None).await;
        controller.set_active(true, None);
        controller.reconcile().await.unwrap();
        for status in ["Paused", "Playing", "Paused"] {
            by_hand(&touched_bus, &touched, status).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        controller.set_active(false, None);
        controller.reconcile().await.unwrap();
        assert_eq!((touched.pauses.load(Ordering::SeqCst), touched.plays.load(Ordering::SeqCst)), (1, 0));

        // The end of a dictation here does not resume what another device still wants quiet.
        *touched.status.lock().unwrap() = "Playing".into();
        controller.set_active(true, None);
        controller.reconcile().await.unwrap();
        controller.desired().others = true;
        controller.set_active(false, None);
        controller.reconcile().await.unwrap();
        assert_eq!(touched.plays.load(Ordering::SeqCst), 0);
        controller.desired().others = false;
        controller.reconcile().await.unwrap();
        assert_eq!(touched.plays.load(Ordering::SeqCst), 1);

        // Cancellation while Pause is in flight must still restore that player.
        let release = Arc::new(tokio::sync::Notify::new());
        let (_slow_bus, slow) = serve(
            "org.mpris.MediaPlayer2.verenu_slow",
            "Playing",
            true,
            false,
            Some(release.clone()),
        )
        .await;
        controller.set_active(true, None);
        let worker = {
            let controller = controller.clone();
            tokio::spawn(async move { controller.reconcile().await })
        };
        tokio::time::timeout(Duration::from_secs(2), slow.pause_started.notified())
            .await
            .unwrap();
        controller.set_active(false, None);
        release.notify_one();
        worker.await.unwrap().unwrap();
        assert_eq!(*slow.status.lock().unwrap(), "Playing");
        assert_eq!(slow.plays.load(Ordering::SeqCst), 1);
        assert!(controller.paused.lock().await.is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires dbus-run-session, mpv, ffmpeg, and /usr/lib/mpv-mpris/mpris.so"]
    async fn linux_media_pause_real_mpv() {
        use std::process::{Child, Command, Stdio};
        struct Playback {
            child: Child,
            audio: std::path::PathBuf,
        }
        impl Drop for Playback {
            fn drop(&mut self) {
                let _ = self.child.kill();
                let _ = self.child.wait();
                let _ = std::fs::remove_file(&self.audio);
            }
        }
        let audio = std::env::temp_dir().join(format!("verenu-media-{}.wav", uuid::Uuid::new_v4()));
        assert!(Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=16000:cl=mono",
                "-t",
                "30"
            ])
            .arg(&audio)
            .status()
            .unwrap()
            .success());
        let _playback = Playback {
            child: Command::new("mpv")
                .args([
                    "--no-config",
                    "--no-terminal",
                    "--no-video",
                    "--ao=null",
                    "--loop-file=inf",
                    "--script=/usr/lib/mpv-mpris/mpris.so",
                ])
                .arg(&audio)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
            audio,
        };
        let connection = Connection::session().await.unwrap();
        let bus = zbus::fdo::DBusProxy::new(&connection).await.unwrap();
        let owner = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                for name in bus.list_names().await.unwrap() {
                    if name.as_str().starts_with("org.mpris.MediaPlayer2.mpv") {
                        let owner = bus.get_name_owner(name.as_ref()).await.unwrap();
                        if player(&connection, &owner)
                            .await
                            .unwrap()
                            .get_property::<String>("PlaybackStatus")
                            .await
                            .unwrap()
                            == "Playing"
                        {
                            return owner;
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        let player = player(&connection, &owner).await.unwrap();
        let controller = Controller::new();
        controller.set_active(true, None);
        controller.reconcile().await.unwrap();
        assert_eq!(
            player
                .get_property::<String>("PlaybackStatus")
                .await
                .unwrap(),
            "Paused"
        );
        let paused_position = player.get_property::<i64>("Position").await.unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(
            player.get_property::<i64>("Position").await.unwrap(),
            paused_position
        );
        controller.set_active(false, None);
        controller.reconcile().await.unwrap();
        assert_eq!(
            player
                .get_property::<String>("PlaybackStatus")
                .await
                .unwrap(),
            "Playing"
        );
        tokio::time::timeout(Duration::from_secs(2), async {
            while player.get_property::<i64>("Position").await.unwrap() <= paused_position {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
    }
}
