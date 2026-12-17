//! Starting and stopping the owner of a service without containers: as one
//! service of the user's own manager (a systemd user unit, a launchd agent)
//! where there is one, and as a process of its own session where there is
//! none, as in a container, or when `MASH_SERVICE_SUPERVISOR=none` says so.
use super::layout::Layout;
use super::state::State;
use crate::AppError;
use crate::Host;
use crate::platform::daemon::{self, Signal};
use crate::service::{self, Step, Supervisor, UserService};
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

/// The first process argument of the owner, followed by the service's
/// directory. Internal: not part of the command line.
pub const ARGUMENT: &str = "__service-owner";
/// The owner stops its programs one after another, each within its own
/// bound; this covers them all.
const STOP: Duration = super::shutdown::OWNER;
const ASK: Duration = Duration::from_secs(10);
/// The Mash app's bundle identifier (`identifier` in the desktop app's
/// `tauri.conf.json`).
const APP_IDENTIFIER: &str = "io.getmash.desktop";

const fn supervisor() -> Supervisor {
    if cfg!(target_os = "macos") {
        Supervisor::LaunchAgent
    } else {
        Supervisor::SystemdUser
    }
}

/// The name the manager knows the service by. It carries a short digest of
/// the service's directory, so a second service set up in another home
/// directory (a test's, another installation's) is never taken for this one.
pub(super) fn name(host: &Host, supervisor: Supervisor) -> String {
    let name = host.service_name.clone().unwrap_or_else(|| {
        let digest = blake3::hash(host.directory.as_os_str().as_encoded_bytes()).to_hex();
        format!("mash-service-{}", &digest[..8])
    });
    match supervisor {
        Supervisor::LaunchAgent => format!("dev.mash.{name}"),
        Supervisor::SystemdUser | Supervisor::ScheduledTask => format!("{name}.service"),
    }
}

/// The owner as the user's manager would run it; `None` where the manager's
/// own directory cannot be found.
pub(super) fn user_service(host: &Host) -> Option<UserService> {
    let supervisor = supervisor();
    let name = name(host, supervisor);
    let base = directories::BaseDirs::new()?;
    let definition = match supervisor {
        Supervisor::LaunchAgent => base
            .home_dir()
            .join("Library/LaunchAgents")
            .join(format!("{name}.plist")),
        Supervisor::SystemdUser | Supervisor::ScheduledTask => {
            base.config_dir().join("systemd/user").join(&name)
        }
    };
    Some(UserService {
        supervisor,
        name,
        definition,
        windows_cleanup: None,
    })
}

fn xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Whether `program` is the `mash` inside the Mash app, whose launch agents
/// macOS then lists under the app itself.
fn in_app(program: &Path) -> bool {
    let macos = program.parent().filter(|folder| folder.ends_with("MacOS"));
    let contents = macos
        .and_then(Path::parent)
        .filter(|folder| folder.ends_with("Contents"));
    contents.and_then(Path::parent).is_some_and(|bundle| {
        bundle
            .extension()
            .is_some_and(|extension| extension == "app")
    })
}

/// The manager's definition of the service: run the owner at login, start it
/// again if it fails, and on a stop signal only the owner, which stops its
/// programs in order.
pub(super) fn definition(
    supervisor: Supervisor,
    name: &str,
    program: &Path,
    directory: &Path,
    log: &Path,
) -> Result<String, AppError> {
    let text = |path: &Path| {
        path.to_str()
            .filter(|text| !text.chars().any(|c| c.is_control() || c == '"'))
            .map(str::to_owned)
            .ok_or_else(|| {
                AppError::configuration(format!(
                    "{} cannot be written into a service definition: it is not UTF-8, or has quotes or control characters. Set MASH_SERVICE_SUPERVISOR=none to run the service without one.",
                    path.display()
                ))
            })
    };
    let (program_text, directory, log) = (text(program)?, text(directory)?, text(log)?);
    let stop = STOP.as_secs();
    Ok(match supervisor {
        Supervisor::LaunchAgent => {
            let string = |value: &str| format!("<string>{}</string>", xml(value));
            let owner = if in_app(program) {
                format!(
                    "<key>AssociatedBundleIdentifiers</key><array>{}</array>\n",
                    string(APP_IDENTIFIER)
                )
            } else {
                String::new()
            };
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
                 <!-- Written by `mash services start`; `mash services stop` removes it. -->\n\
                 <plist version=\"1.0\"><dict>\n\
                 <key>Label</key>{}\n\
                 {owner}<key>ProgramArguments</key><array>{}{}{}</array>\n\
                 <key>RunAtLoad</key><true/>\n\
                 <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>\n\
                 <key>ThrottleInterval</key><integer>10</integer>\n\
                 <key>ExitTimeOut</key><integer>{stop}</integer>\n\
                 <key>SoftResourceLimits</key><dict><key>NumberOfFiles</key><integer>10240</integer></dict>\n\
                 <key>StandardOutPath</key>{}\n\
                 <key>StandardErrorPath</key>{}\n\
                 </dict></plist>\n",
                string(name),
                string(&program_text),
                string(ARGUMENT),
                string(&directory),
                string(&log),
                string(&log),
            )
        }
        Supervisor::SystemdUser | Supervisor::ScheduledTask => {
            // `%` starts a specifier and `\` an escape in systemd values.
            let escape = |text: &str| text.replace('\\', "\\\\").replace('%', "%%");
            format!(
                "# Written by `mash services start`; `mash services stop` removes it.\n\
                 [Unit]\nDescription=Mash service (PostgreSQL, Qdrant and the Mash server)\n\n\
                 [Service]\nType=simple\n\
                 ExecStart=\"{}\" {ARGUMENT} \"{}\"\n\
                 Restart=on-failure\nRestartSec=5\n\
                 KillMode=mixed\nSendSIGKILL=no\nTimeoutStopSec={stop}\n\n\
                 [Install]\nWantedBy=default.target\n",
                escape(&program_text),
                escape(&directory),
            )
        }
    })
}

/// Whether the user's manager answers here.
async fn answers(supervisor: Supervisor) -> bool {
    let succeeded = |ran: Result<std::process::Output, service::Failure>| {
        ran.ok().filter(|output| output.status.success())
    };
    match supervisor {
        Supervisor::LaunchAgent => {
            // launchd has a domain for this user only while they are signed
            // in at the screen; a remote shell alone has none.
            let Some(user) = succeeded(service::output("id", &["-u"], ASK).await) else {
                return false;
            };
            let domain = format!("gui/{}", String::from_utf8_lossy(&user.stdout).trim());
            succeeded(service::output("launchctl", &["print", &domain], ASK).await).is_some()
        }
        Supervisor::SystemdUser | Supervisor::ScheduledTask => {
            succeeded(service::output("systemctl", &["--user", "show-environment"], ASK).await)
                .is_some()
        }
    }
}

/// What to tell a person whose service is a systemd user unit while
/// lingering is off for them: systemd then stops the user's services at
/// logout and starts them only at the next login. `None` where that does
/// not apply or could not be asked. Mash never changes the setting.
pub(crate) async fn lingering_note(host: &Host) -> Option<String> {
    let service = user_service(host)?;
    if service.supervisor != Supervisor::SystemdUser || !service.definition.exists() {
        return None;
    }
    let user = service::output("id", &["-un"], ASK).await.ok()?;
    let user = String::from_utf8_lossy(&user.stdout).trim().to_owned();
    let asked = service::output("loginctl", &["show-user", &user, "--property=Linger"], ASK)
        .await
        .ok()?;
    lingering_off(&String::from_utf8_lossy(&asked.stdout)).then(|| LINGERING.to_owned())
}

/// The note [`lingering_note`] gives, and the command that changes it.
pub(crate) const LINGERING: &str = "The Mash service runs while you are signed in to this computer: it stops when your last session ends and starts at your next login, not when the computer starts. To keep it running, turn on lingering for your user.";
pub(crate) const ENABLE_LINGERING: &str = "loginctl enable-linger";

/// Whether `loginctl show-user --property=Linger` said lingering is off.
pub(super) fn lingering_off(answer: &str) -> bool {
    answer.lines().any(|line| line.trim() == "Linger=no")
}

/// Whether an owner runs the service now: it holds the lock for as long as
/// it lives.
pub(crate) fn running(layout: &Layout) -> bool {
    std::fs::File::open(layout.lock())
        .is_ok_and(|file| matches!(mash_model::file_lock::held(&file), Ok(true)))
}

/// Start the owner. Returns the manager's name for the service when it was
/// registered with one, and `None` when it runs by itself.
pub(super) async fn start(host: &Host, layout: &Layout) -> Result<Option<String>, AppError> {
    let log = layout.log("owner");
    let registered = match user_service(host) {
        Some(service) if host.supervisor && answers(service.supervisor).await => Some(service),
        _ => None,
    };
    let Some(service) = registered else {
        let arguments: [OsString; 2] = [ARGUMENT.into(), host.directory.clone().into()];
        daemon::spawn_detached(&host.owner_program, &arguments, &log).map_err(|error| {
            AppError::shared(format!(
                "The Mash service could not be started: {} could not be run ({error}).",
                host.owner_program.display()
            ))
        })?;
        return Ok(None);
    };
    let text = definition(
        service.supervisor,
        &service.name,
        &host.owner_program,
        &host.directory,
        &log,
    )?;
    crate::platform::write_private(&service.definition, &text, 0o644).map_err(AppError::io)?;
    service::perform(&service, Step::Start)
        .await
        .map_err(|failure| {
            AppError::shared(format!(
                "The Mash service could not be started as the user service {}: {}. To run it without a service manager, set MASH_SERVICE_SUPERVISOR=none and run the command again.",
                service.name,
                failure.describe()
            ))
        })?;
    Ok(Some(service.name))
}

/// Stop the owner and wait until it has exited: remove its registration
/// with the user's manager where it has one, then tell an owner that still
/// runs to stop. Its programs stop with it; no data is touched. Returns
/// the manager's name for the service when one was registered.
pub(super) async fn stop(host: &Host, layout: &Layout) -> Result<Option<String>, AppError> {
    super::shutdown::waiting(stop_owner(host, layout), "the Mash service").await
}

async fn stop_owner(host: &Host, layout: &Layout) -> Result<Option<String>, AppError> {
    let mut registered = None;
    if let Some(service) = user_service(host).filter(|service| service.definition.exists()) {
        service::remove(&service, super::shutdown::COMMAND)
            .await
            .map_err(|failure| {
                AppError::shared(format!(
                    "The Mash service was not stopped: {}.",
                    failure.describe()
                ))
            })?;
        registered = Some(service.name);
    }
    if running(layout)
        && let Some(state) = State::read(layout)
    {
        let _ = daemon::signal(state.pid, Signal::Terminate);
    }
    let asked = std::time::Instant::now();
    while running(layout) {
        if asked.elapsed() > STOP {
            return Err(AppError::shared(format!(
                "The Mash service did not stop within {} s. What it said is in {}.",
                STOP.as_secs(),
                layout.log("owner").display()
            )));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(registered)
}
