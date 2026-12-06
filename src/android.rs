//! Android: what the app needs from the system that winit doesn't pass on, through Java.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Context as _;
use jni::JNIEnv;
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};

/// The app's own Java (android/java), built by build.rs: a NativeActivity app has none.
static DEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/classes.dex"));

/// Runs `f` with Java and the activity, in a frame of its own: a thread that stays attached
/// to Java would otherwise never free what it made there.
fn with_java<R>(f: impl FnOnce(&mut JNIEnv, &JObject) -> anyhow::Result<R>) -> anyhow::Result<R> {
    let app = crate::ANDROID_APP.get().context("no activity")?;
    // SAFETY: the activity's own VM, valid for as long as the process runs.
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }?;
    let mut env = vm.attach_current_thread_permanently()?;
    let res = env.with_local_frame(16, |env| {
        // SAFETY: the running activity, which outlives this call.
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        f(env, &activity)
    });
    // A Java exception is in `res` already; clear it, or the next call into Java fails.
    if env.exception_check()? {
        env.exception_clear()?;
    }
    res
}

/// A class of the app's own Java, loaded from `DEX` the first time.
fn app_class(env: &mut JNIEnv, activity: &JObject, name: &str) -> anyhow::Result<GlobalRef> {
    static LOADER: OnceLock<GlobalRef> = OnceLock::new();
    let loader = match LOADER.get() {
        Some(l) => l,
        None => {
            // SAFETY: `DEX` is static, and the class loader only reads it.
            let buf = unsafe { env.new_direct_byte_buffer(DEX.as_ptr().cast_mut(), DEX.len()) }?;
            let parent = env.call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
            let l = env.new_object("dalvik/system/InMemoryDexClassLoader", "(Ljava/nio/ByteBuffer;Ljava/lang/ClassLoader;)V", &[JValue::Object(&buf), JValue::Object(&parent)])?;
            let l = env.new_global_ref(l)?;
            LOADER.get_or_init(|| l)
        }
    };
    let name = env.new_string(name)?;
    let class = env.call_method(loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;", &[JValue::Object(&name)])?.l()?;
    Ok(env.new_global_ref(class)?)
}

/// Opens `start` in a sign-in window over the app and waits until the flow lands on `home`
/// with the cookie `session` (see android/java/.../SignIn.java). Its answer: "cookie " and
/// the Cookie header for `home`, "cancelled", or "failed " and why.
pub fn sign_in(start: &str, home: &str, session: &str) -> anyhow::Result<String> {
    let class = with_java(|env, activity| {
        let class = app_class(env, activity, "io.github.grapedjuice.ytmrs.SignIn")?;
        let (start, home, session) = (env.new_string(start)?, env.new_string(home)?, env.new_string(session)?);
        env.call_static_method(
            <&JClass>::from(class.as_obj()),
            "start",
            "(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(activity), JValue::Object(&start), JValue::Object(&home), JValue::Object(&session)],
        )?;
        Ok(class)
    })?;
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let answer = with_java(|env, _| {
            let o = env.call_static_method(<&JClass>::from(class.as_obj()), "poll", "()Ljava/lang/String;", &[])?.l()?;
            if o.is_null() {
                return Ok(None);
            }
            Ok(Some(String::from(env.get_string(&JString::from(o))?)))
        })?;
        if let Some(a) = answer {
            return Ok(a);
        }
    }
}

/// The app's context, for Java's calls that wake it.
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Called by Keyboard.java when the keyboard has typed: the app may be idle, with no frame
/// coming that would take it.
extern "system" fn keyboard_wake(_env: JNIEnv, _class: JClass) {
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// The on-screen keyboard, through Keyboard.java: up while a text field has the focus, and
/// what's typed on it handed to egui. The keyboard's own way into NativeActivity takes only
/// finished words, so with one that keeps a word in progress (Vietnamese Telex, or
/// predictions) nothing it typed reached the app.
pub fn keyboard(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    static CLASS: OnceLock<GlobalRef> = OnceLock::new();
    static SHOWN: Mutex<bool> = Mutex::new(false);
    let _ = CTX.set(ctx.clone());
    let want = ctx.text_edit_focused();
    let mut shown = SHOWN.lock().unwrap();
    if CLASS.get().is_none() && !want {
        return;
    }
    let res = with_java(|env, activity| {
        let class = match CLASS.get() {
            Some(c) => c,
            None => {
                let class = app_class(env, activity, "io.github.grapedjuice.ytmrs.Keyboard")?;
                let wake = jni::NativeMethod { name: "wake".into(), sig: "()V".into(), fn_ptr: keyboard_wake as *mut std::ffi::c_void };
                env.register_native_methods(<&JClass>::from(class.as_obj()), &[wake])?;
                CLASS.get_or_init(|| class)
            }
        };
        let class = <&JClass>::from(class.as_obj());
        if want != *shown {
            env.call_static_method(class, if want { "show" } else { "hide" }, "(Landroid/app/Activity;)V", &[JValue::Object(activity)])?;
            *shown = want;
        }
        loop {
            let change = env.call_static_method(class, "poll", "()Ljava/lang/String;", &[])?.l()?;
            if change.is_null() {
                return Ok(());
            }
            let change = String::from(env.get_string(&JString::from(change))?);
            let key = |key| {
                [true, false].map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() })
            };
            match change.split_at(1) {
                ("p", text) => raw_input.events.push(egui::Event::Ime(egui::ImeEvent::Preedit { text: text.to_owned(), active_range_chars: None })),
                ("c", text) => raw_input.events.push(egui::Event::Ime(egui::ImeEvent::Commit(text.to_owned()))),
                ("b", _) => raw_input.events.extend(key(egui::Key::Backspace)),
                ("e", _) => raw_input.events.extend(key(egui::Key::Enter)),
                _ => log::warn!("keyboard: {change:?}?"),
            }
        }
    });
    if let Err(e) = res {
        // Once: it's asked each frame, and fails the same way each time.
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| log::warn!("keyboard: {e:#}"));
    }
}

/// How long the system bars' and the keyboard's room is kept before it's asked again: it
/// changes on a rotation or as the keyboard slides, and asking is a few calls into Java.
const FRESH: Duration = Duration::from_millis(250);

/// The room at the left, top, right and bottom, in pixels, and whether the keyboard is up.
type Insets = ([i32; 4], bool);

static LAST: Mutex<Option<(Instant, Insets)>> = Mutex::new(None);

/// Hands egui the room the status bar, the navigation bar, a notch and the keyboard take
/// at each edge, so `content_rect` is the part of the window in view.
pub fn safe_area(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    let mut last = LAST.lock().unwrap();
    let (px, keyboard) = match *last {
        Some((at, insets)) if at.elapsed() < FRESH => insets,
        before => {
            let insets = insets().unwrap_or_else(|e| {
                // Once: it's asked a few times a second, and fails the same way each time.
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| log::warn!("window insets: {e:#}"));
                ([0; 4], false)
            });
            *last = Some((Instant::now(), insets));
            if before.is_none_or(|(_, was)| was != insets) {
                log::debug!("window insets: {insets:?}");
                // The keyboard slides in over a few frames: keep drawing until it's settled.
                ctx.request_repaint_after(FRESH);
            }
            insets
        }
    };
    if keyboard {
        // Android tells the app nothing when the keyboard goes (Enter, Back, its own hide
        // key): looked for while it's up, or an idle app stays laid out around it.
        ctx.request_repaint_after(FRESH);
    }
    let ppp = ctx.pixels_per_point();
    let [left, top, right, bottom] = px.map(|v| v as f32 / ppp);
    raw_input.safe_area_insets = Some(egui::SafeAreaInsets(egui::epaint::MarginF32 { left, right, top, bottom }));
}

/// How far the layout moves from its place, at most, in points.
pub const SHIFT: f32 = 2.0;

/// Where the layout sits this minute, against an OLED screen's burn-in: its top bar,
/// player bar and icons would otherwise light the same pixels for hours. It steps around
/// a 3×3 grid of `SHIFT` points, once a minute, too little and too seldom to notice.
pub fn pixel_shift(ctx: &egui::Context) -> egui::Vec2 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let minute = now.as_secs() / 60;
    // Even an idle app draws once, to step on.
    ctx.request_repaint_after(Duration::from_secs(60 - now.as_secs() % 60));
    let step = (minute % 9) as i32;
    egui::vec2((step % 3 - 1) as f32, (step / 3 - 1) as f32) * SHIFT
}

/// Whether the network in use charges by use, as Android says: mobile data, or Wi-Fi the
/// user marked metered. Asked at most every few seconds; false when it can't tell.
pub fn metered() -> bool {
    static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if let Some((at, m)) = *last
        && at.elapsed() < Duration::from_secs(3)
    {
        return m;
    }
    let m = active_network_metered().unwrap_or_else(|e| {
        log::warn!("network cost: {e:#}");
        false
    });
    *last = Some((Instant::now(), m));
    m
}

/// How long the playback service stays after the music stops: past the moment between
/// two songs, which would otherwise stop it with the next one to come in the background,
/// where Android doesn't let it start again.
const LINGER: Duration = Duration::from_secs(30);

/// The playback service (android/java/.../PlaybackService.java), which holds the media
/// notification while `song` plays (its title and artist; `None` once nothing does). What
/// the notification shows comes from `MediaControls`. Asked each tick; calls into Java only
/// when that changes.
pub fn playing(ctx: &egui::Context, song: Option<(&str, &str)>) {
    struct Service {
        running: bool,
        /// The song last handed to it, whether Android took it or not: tried once each.
        sent: Option<(String, String)>,
        /// Since when nothing has played, while it still runs.
        idle: Option<Instant>,
    }
    static SERVICE: Mutex<Service> = Mutex::new(Service { running: false, sent: None, idle: None });
    keep_awake(song.is_some());
    let mut service = SERVICE.lock().unwrap();
    match song {
        Some((title, artist)) => {
            service.idle = None;
            if service.sent.as_ref().is_some_and(|(t, a)| t == title && a == artist) {
                return;
            }
            service.sent = Some((title.to_owned(), artist.to_owned()));
            let start = !service.running;
            let res = with_java(|env, activity| {
                let class = app_class(env, activity, "io.github.grapedjuice.ytmrs.Playback")?;
                let why = env
                    .call_static_method(
                        <&JClass>::from(class.as_obj()),
                        "show",
                        "(Landroid/app/Activity;Z)Ljava/lang/String;",
                        &[JValue::Object(activity), JValue::Bool(start.into())],
                    )?
                    .l()?;
                anyhow::ensure!(why.is_null(), "{}", String::from(env.get_string(&JString::from(why))?));
                Ok(())
            });
            match res {
                Ok(()) => service.running = true,
                // Tried again with the next song; meanwhile it plays as long as Android lets it.
                Err(e) => log::warn!("playback service: {e:#}"),
            }
        }
        None if service.running => {
            let idle = *service.idle.get_or_insert_with(Instant::now);
            if idle.elapsed() < LINGER {
                ctx.request_repaint_after(LINGER - idle.elapsed());
                return;
            }
            let res = with_java(|env, activity| {
                let class = app_class(env, activity, "io.github.grapedjuice.ytmrs.Playback")?;
                env.call_static_method(<&JClass>::from(class.as_obj()), "stop", "(Landroid/app/Activity;)V", &[JValue::Object(activity)])?;
                Ok(())
            });
            if let Err(e) = res {
                log::warn!("playback service: {e:#}");
            }
            *service = Service { running: false, sent: None, idle: None };
        }
        None => service.sent = None,
    }
}

/// What media.rs gave `MediaControls::attach`, for Media.java's presses.
type Handler = Box<dyn Fn(souvlaki::MediaControlEvent) + Send>;
static MEDIA_HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// Called by Media.java when something is pressed in the media notification, on the lock
/// screen or on a headset.
extern "system" fn media_event(mut env: JNIEnv, _class: JClass, what: JString) {
    use souvlaki::{MediaControlEvent as Ev, MediaPosition};
    let Ok(what) = env.get_string(&what).map(String::from) else { return };
    let ev = match what.split_once(' ') {
        Some(("seek", ms)) => ms.parse().ok().map(|ms| Ev::SetPosition(MediaPosition(Duration::from_millis(ms)))),
        _ => match what.as_str() {
            "play" => Some(Ev::Play),
            "pause" => Some(Ev::Pause),
            "next" => Some(Ev::Next),
            "previous" => Some(Ev::Previous),
            "stop" => Some(Ev::Stop),
            _ => None,
        },
    };
    log::debug!("media controls: {what}");
    match (ev, MEDIA_HANDLER.lock().unwrap().as_ref()) {
        (Some(ev), Some(handler)) => handler(ev),
        (None, _) => log::warn!("media controls: {what:?}?"),
        _ => {}
    }
}

/// Android's media controls (Media.java's media session and notification), in souvlaki's
/// shape so media.rs drives them as it does the desktop's.
pub struct MediaControls {
    class: GlobalRef,
}

impl MediaControls {
    pub fn new(_config: souvlaki::PlatformConfig) -> anyhow::Result<Self> {
        let class = with_java(|env, activity| {
            let class = app_class(env, activity, "io.github.grapedjuice.ytmrs.Media")?;
            let event = jni::NativeMethod { name: "event".into(), sig: "(Ljava/lang/String;)V".into(), fn_ptr: media_event as *mut std::ffi::c_void };
            env.register_native_methods(<&JClass>::from(class.as_obj()), &[event])?;
            let labels = [crate::tr!("player-notification-channel"), crate::tr!("ui-previous"), crate::tr!("ui-play"), crate::tr!("ui-pause"), crate::tr!("ui-next")];
            let labels = labels.map(|l| env.new_string(l).map(JObject::from));
            let [a, b, c, d, e] = labels;
            let (a, b, c, d, e) = (a?, b?, c?, d?, e?);
            env.call_static_method(
                <&JClass>::from(class.as_obj()),
                "setLabels",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&a), JValue::Object(&b), JValue::Object(&c), JValue::Object(&d), JValue::Object(&e)],
            )?;
            Ok(class)
        })?;
        Ok(Self { class })
    }

    pub fn attach<F>(&mut self, handler: F) -> anyhow::Result<()>
    where
        F: Fn(souvlaki::MediaControlEvent) + Send + 'static,
    {
        *MEDIA_HANDLER.lock().unwrap() = Some(Box::new(handler));
        Ok(())
    }

    /// The song, with its cover once media.rs has it as a file (Android takes a picture,
    /// not an address to fetch one from).
    pub fn set_metadata(&mut self, m: souvlaki::MediaMetadata) -> anyhow::Result<()> {
        let class = &self.class;
        with_java(|env, activity| {
            fn s<'a>(env: &mut JNIEnv<'a>, v: Option<&str>) -> jni::errors::Result<JObject<'a>> {
                v.map_or(Ok(JObject::null()), |v| env.new_string(v).map(JObject::from))
            }
            let cover = m.cover_url.filter(|c| c.starts_with("file://") || c.starts_with('/'));
            let (title, artist, album, cover) = (s(env, m.title)?, s(env, m.artist)?, s(env, m.album)?, s(env, cover)?);
            let ms = m.duration.map_or(0, |d| d.as_millis() as i64);
            env.call_static_method(
                <&JClass>::from(class.as_obj()),
                "setMetadata",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V",
                &[JValue::Object(activity), JValue::Object(&title), JValue::Object(&artist), JValue::Object(&album), JValue::Object(&cover), JValue::Long(ms)],
            )?;
            Ok(())
        })
    }

    pub fn set_playback(&mut self, p: souvlaki::MediaPlayback) -> anyhow::Result<()> {
        use souvlaki::MediaPlayback as P;
        let (playing, pos) = match p {
            P::Playing { progress } => (true, progress),
            P::Paused { progress } => (false, progress),
            P::Stopped => (false, None),
        };
        let ms = pos.map_or(0, |p| p.0.as_millis() as i64);
        let class = &self.class;
        with_java(|env, activity| {
            env.call_static_method(
                <&JClass>::from(class.as_obj()),
                "setPlayback",
                "(Landroid/content/Context;ZJ)V",
                &[JValue::Object(activity), JValue::Bool(playing.into()), JValue::Long(ms)],
            )?;
            Ok(())
        })
    }
}

/// Keeps the phone's processor awake while `on`: with the screen off it would otherwise
/// sleep between songs, before the next one starts (playing audio holds it only while a
/// song plays). Asks Java only when `on` changes.
fn keep_awake(on: bool) {
    static LOCK: Mutex<Option<GlobalRef>> = Mutex::new(None);
    let mut lock = LOCK.lock().unwrap();
    if on == lock.is_some() {
        return;
    }
    let res = with_java(|env, activity| {
        match lock.take() {
            Some(held) => {
                env.call_method(&held, "release", "()V", &[])?;
            }
            None => {
                let name = env.new_string("power")?;
                let pm = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)])?.l()?;
                anyhow::ensure!(!pm.is_null(), "no power service");
                const PARTIAL_WAKE_LOCK: i32 = 1;
                let tag = env.new_string("ytm-rs:playback")?;
                let wl = env.call_method(&pm, "newWakeLock", "(ILjava/lang/String;)Landroid/os/PowerManager$WakeLock;", &[JValue::Int(PARTIAL_WAKE_LOCK), JValue::Object(&tag)])?.l()?;
                env.call_method(&wl, "setReferenceCounted", "(Z)V", &[JValue::Bool(0)])?;
                env.call_method(&wl, "acquire", "()V", &[])?;
                *lock = Some(env.new_global_ref(wl)?);
            }
        }
        Ok(())
    });
    if let Err(e) = res {
        // Once: it's asked again each tick, and fails the same way each time.
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| log::warn!("wake lock: {e:#}"));
    }
}

fn active_network_metered() -> anyhow::Result<bool> {
    with_java(|env, activity| {
        let name = env.new_string("connectivity")?;
        let cm = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)])?.l()?;
        anyhow::ensure!(!cm.is_null(), "no connectivity service");
        Ok(env.call_method(&cm, "isActiveNetworkMetered", "()Z", &[])?.z()?)
    })
}

fn insets() -> anyhow::Result<Insets> {
    with_java(|env, activity| {
        let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
        let decor = env.call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?.l()?;
        let insets = env.call_method(&decor, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?.l()?;
        anyhow::ensure!(!insets.is_null(), "the window isn't laid out yet");
        let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
        if sdk >= 30 {
            const TYPE: &str = "android/view/WindowInsets$Type";
            let ime = env.call_static_method(TYPE, "ime", "()I", &[])?.i()?;
            let mut mask = ime;
            for kind in ["systemBars", "displayCutout"] {
                mask |= env.call_static_method(TYPE, kind, "()I", &[])?.i()?;
            }
            let room = env.call_method(&insets, "getInsets", "(I)Landroid/graphics/Insets;", &[JValue::Int(mask)])?.l()?;
            let keyboard = env.call_method(&insets, "isVisible", "(I)Z", &[JValue::Int(ime)])?.z()?;
            let mut side = |name| env.get_field(&room, name, "I").and_then(|v| v.i());
            Ok(([side("left")?, side("top")?, side("right")?, side("bottom")?], keyboard))
        } else {
            // Before Android 11: the system bars', the keyboard's included; the stable
            // ones leave the keyboard out.
            let mut side = |name| env.call_method(&insets, name, "()I", &[]).and_then(|v| v.i());
            let bottom = side("getSystemWindowInsetBottom")?;
            let keyboard = bottom > side("getStableInsetBottom")?;
            Ok(([side("getSystemWindowInsetLeft")?, side("getSystemWindowInsetTop")?, side("getSystemWindowInsetRight")?, bottom], keyboard))
        }
    })
}
