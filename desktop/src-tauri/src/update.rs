//! The app updates itself: it reads its channel's `latest.json`, downloads a
//! newer version in the background, checks it against the public key built
//! into the app, and installs it when the person chooses Update and Restart.
//! Nothing is ever installed without that choice.
//!
//! Nothing interrupts: a newer version is a banner in the main window and
//! one line in the menus, and the banner's button and the menu line are one
//! action (`install::request`). Updates are
//! off, and Check for Updates… opens the downloads page instead, when the
//! build has no public key or is not a kind the updater can replace (a
//! development build, a .deb). Such a build still reads which release is the
//! latest (release.rs), so the banner can point at the download. The
//! download is verified when it arrives and
//! again from disk just before it is installed, so a file changed in between
//! is refused. The app that was replaced is kept until the new version's
//! engine has started (previous.rs); what the new version then needs is in
//! after.rs.

pub mod after;
pub mod banner;
mod channel;
mod check;
mod install;
mod menu;
mod previous;
mod release;
mod settings;

use crate::runtime::AppHandle;
use channel::Channel;
pub use install::{engine_failed, engine_started};
pub use menu::Holder;
use settings::{Pending, Settings};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_updater::Update;

/// How often the channel is read, after the check at launch.
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// Where an update stands.
enum Phase {
    /// This build does not update itself.
    Off,
    Idle,
    Checking,
    Downloading(String),
    /// Downloaded, verified and waiting in `file`.
    Ready {
        update: Box<Update>,
        file: PathBuf,
    },
    Installing(String),
}

struct Inner {
    settings: Settings,
    phase: Phase,
    /// The update this run arrived by, until its engine has started.
    arrived: Option<Pending>,
    /// What the main window's banner has been told and asked.
    offer: banner::Offer,
}

/// The update state and, apart from it, the menu items. Changing a menu item
/// waits for the main thread, and the main thread takes the state's lock to
/// act on a menu choice, so the items have a lock of their own that only the
/// main thread takes: nothing ever waits for the main thread while holding
/// the state.
pub struct Updates(Mutex<Inner>, Mutex<menu::Items>);

fn lock(app: &AppHandle) -> MutexGuard<'_, Inner> {
    app.state::<Updates>()
        .inner()
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn settings_file(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_config_dir().ok()?.join("updates.json"))
}

fn kept_folder(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_data_dir().ok()?.join("previous"))
}

fn save(app: &AppHandle, settings: &Settings) {
    if let Some(file) = settings_file(app)
        && let Err(error) = settings.save(&file)
    {
        eprintln!("Mash couldn’t save its update settings: {error}");
    }
}

/// The app this run would replace, if it is one the updater can.
fn installed() -> Option<PathBuf> {
    previous::installed(
        &std::env::current_exe().ok()?,
        std::env::var_os("APPIMAGE").map(PathBuf::from),
    )
}

fn updater_config(app: &AppHandle, key: &str) -> Option<serde_json::Value> {
    app.config().plugins.0.get("updater")?.get(key).cloned()
}

/// Whether this build updates itself: it carries a public key and is
/// installed as something the updater replaces, which is the app bundle on
/// macOS and an AppImage on Linux. A .deb is updated by apt. Windows is off
/// until the installer's handover (stop everything that runs mash.exe, swap,
/// start) has been verified on a real machine.
fn enabled(app: &AppHandle) -> bool {
    let keyed = updater_config(app, "pubkey")
        .is_some_and(|key| key.as_str().is_some_and(|key| !key.trim().is_empty()));
    keyed && installed().is_some() && !cfg!(debug_assertions)
}

/// Whether apt installed this copy: the .deb puts the app in /usr/bin.
fn from_apt() -> bool {
    cfg!(target_os = "linux")
        && std::env::current_exe().is_ok_and(|program| program.starts_with("/usr/bin"))
}

/// Load the settings and settle what the last run left: called before the
/// window opens.
pub fn prepare(app: &AppHandle) {
    let mut settings = settings_file(app)
        .map(|file| Settings::load(&file))
        .unwrap_or_default();
    let current = app.package_info().version.to_string();
    let arrived = settings
        .pending
        .take()
        .filter(|pending| pending.to == current);
    if arrived.is_none() {
        // No update, or one that did not take, or one gone back from: the
        // kept copy has no further use.
        if let Some(folder) = kept_folder(app) {
            previous::discard(&folder);
        }
        save(app, &settings);
    }
    let phase = if enabled(app) {
        Phase::Idle
    } else {
        Phase::Off
    };
    app.manage(Updates(
        Mutex::new(Inner {
            settings,
            phase,
            arrived,
            offer: banner::Offer::default(),
        }),
        Mutex::default(),
    ));
}

pub fn keeps_separate(app: &AppHandle) -> bool {
    lock(app).settings.keep_separate
}

pub fn keep_separate(app: &AppHandle) {
    let mut inner = lock(app);
    inner.settings.keep_separate = true;
    save(app, &inner.settings);
}

/// Change the menu items, on the main thread.
fn with_items(app: &AppHandle, change: impl FnOnce(&AppHandle, &mut menu::Items) + Send + 'static) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let updates = handle.state::<Updates>();
        let mut items = updates.1.lock().unwrap_or_else(PoisonError::into_inner);
        change(&handle, &mut items);
    });
}

/// Add the update items to one of the app's menus. Called while the menus
/// are built, on the main thread.
pub fn add_menu(app: &AppHandle, holder: Holder, position: Option<usize>) -> tauri::Result<()> {
    let inner = lock(app);
    let channels = !matches!(inner.phase, Phase::Off);
    app.state::<Updates>()
        .1
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .add_to(app, holder, position, channels)?;
    refresh(app, &inner);
    Ok(())
}

/// Bring the menus up to date with the state.
fn refresh(app: &AppHandle, inner: &Inner) {
    let current = app.package_info().version.to_string();
    let (status, actionable) = if matches!(inner.phase, Phase::Checking) {
        ("Checking for Updates…".to_owned(), false)
    } else {
        menu::line(
            banner::Standing::of(&inner.phase),
            inner.offer.wanted,
            &current,
        )
    };
    let view = menu::View {
        status,
        actionable,
        channel: inner.settings.channel,
    };
    with_items(app, move |_, items| items.show(&view));
}

/// Start checking: now, then every six hours. A check downloads and
/// verifies a newer version so that installing it is quick, and installs
/// nothing. A build that does not update itself reads, as often, which
/// release is the latest.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    if matches!(lock(&app).phase, Phase::Off) {
        std::thread::spawn(move || {
            loop {
                let newer = release::newer(&app.package_info().version);
                lock(&app).offer.newer = newer.map(|version| version.to_string());
                std::thread::sleep(EVERY);
            }
        });
        return;
    }
    std::thread::spawn(move || {
        loop {
            check::check(&app, false);
            std::thread::sleep(EVERY);
        }
    });
}

/// Act on a menu choice; false when the choice is not about updates.
pub fn choose(app: &AppHandle, id: &str) -> bool {
    match id {
        menu::CHECK => {
            let off = matches!(lock(app).phase, Phase::Off);
            let app = app.clone();
            std::thread::spawn(move || {
                if off {
                    check::check_by_hand(&app)
                } else {
                    check::check(&app, true)
                }
            });
        }
        menu::STATUS => {
            // The banner says how the install goes, and why if it fails.
            crate::show(app);
            install::request(app);
        }
        menu::STABLE => switch(app, Channel::Stable),
        menu::MAIN => switch(app, Channel::Main),
        menu::BACK => install::go_back(app),
        _ => return false,
    }
    true
}

fn switch(app: &AppHandle, channel: Channel) {
    let mut inner = lock(app);
    if inner.settings.channel != channel {
        inner.settings.channel = channel;
        save(app, &inner.settings);
        // What was downloaded belongs to the other channel.
        if let Phase::Ready { file, .. } = std::mem::replace(&mut inner.phase, Phase::Idle) {
            let _ = std::fs::remove_file(file);
        }
        let app = app.clone();
        std::thread::spawn(move || check::check(&app, false));
    }
    refresh(app, &inner);
}

fn tell(app: &AppHandle, message: &str) {
    app.dialog().message(message).title("Mash").show(|_| {});
}

/// Bring the main window forward with the banner in it, for a check that
/// was asked for: Later no longer hides the version, and the dashboard is
/// told to ask now what there is to offer. False when the window could not
/// be shown. Never called from the main thread, nor with the state locked.
fn surface(app: &AppHandle) -> bool {
    lock(app).offer.later = None;
    let (said, shown) = std::sync::mpsc::channel();
    let handle = app.clone();
    let asked = app.run_on_main_thread(move || {
        let window = crate::show(&handle);
        if let Some(window) = &window {
            let _ = window.eval("window.dispatchEvent(new Event('mash-update'))");
        }
        let _ = said.send(window.is_some());
    });
    asked.is_ok() && shown.recv().unwrap_or(false)
}
