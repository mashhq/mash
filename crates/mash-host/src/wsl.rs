//! Windows dispatch for the native Linux service in an opt-in WSL 2 distribution.
use super::files::{self, SETTINGS, setting};
use super::{AppError, Host, Runtime, StartOutcome, TOKEN, saved_settings};
use crate::platform::{self, process};
use mash_protocol::shared::client;
use std::{ffi::OsString, path::PathBuf, time::Duration};

const DISTRO: &str = "MASH_WSL_DISTRO";
const USER: &str = "MASH_WSL_USER";
const SHORT: Duration = Duration::from_secs(30);
const START: Duration = Duration::from_mins(20);

// Keep the service in a dedicated Linux home so it does not start, upgrade,
// or stop a service that the user set up independently in the distro.
const GUEST: &str = include_str!("wsl/guest.sh");

struct Wsl {
    executable: PathBuf,
    distro: String,
}

impl Wsl {
    async fn detect(host: &Host, previous: &str) -> Result<Self, AppError> {
        let configured = setting(previous, DISTRO);
        let requested = std::env::var(DISTRO).ok().filter(|name| !name.is_empty());
        if configured
            .zip(requested.as_deref())
            .is_some_and(|(saved, asked)| saved != asked)
        {
            return Err(AppError::configuration(
                "The Mash service keeps its original WSL 2 distribution. Unset MASH_WSL_DISTRO to start the saved service.",
            ));
        }
        let distro = configured
            .map(str::to_owned)
            .or(requested)
            .filter(|name| valid_distro(name))
            .ok_or_else(|| AppError::configuration(
                "Set MASH_WSL_DISTRO to the name of a non-Docker WSL 2 Linux distribution listed by wsl.exe --list --verbose.",
            ))?;
        let root = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .ok_or_else(|| {
                AppError::configuration("Cannot locate the Windows system directory.")
            })?;
        let executable = root.join("System32").join(Runtime::Wsl.program());
        let completed = process::run(
            &executable,
            &["--list".into(), "--verbose".into()],
            &current_dir(host),
            false,
            SHORT,
        )
        .await
        .map_err(|_| {
            AppError::configuration(
                "Enable WSL 2 and install a Linux distribution before starting Mash with WSL 2.",
            )
        })?;
        if !completed.success || !has_wsl2(&completed.output, &distro) {
            return Err(AppError::configuration(format!(
                "The distribution {distro} was not listed as WSL 2. Check wsl.exe --list --verbose."
            )));
        }
        Ok(Self { executable, distro })
    }

    fn arguments(&self, user: Option<&str>, action: &str) -> Vec<OsString> {
        let mut args = vec!["--distribution".into(), self.distro.clone().into()];
        if let Some(user) = user {
            args.extend(["--user".into(), user.into()]);
        }
        args.extend(
            [
                "--cd",
                "~",
                "--exec",
                "/bin/sh",
                "-eu",
                "-c",
                GUEST,
                "mash-wsl",
                action,
                env!("CARGO_PKG_VERSION"),
            ]
            .map(OsString::from),
        );
        args
    }

    async fn run(
        &self,
        host: &Host,
        user: Option<&str>,
        action: &str,
        limit: Duration,
    ) -> Result<String, AppError> {
        let completed = process::run(
            &self.executable,
            &self.arguments(user, action),
            &current_dir(host),
            true,
            limit,
        )
        .await?;
        if !completed.success {
            return Err(AppError::shared(format!(
                "The WSL 2 service could not complete {action} in {}. See the Linux command's output above.",
                self.distro
            )));
        }
        String::from_utf8(completed.output)
            .map_err(|_| AppError::internal("The WSL 2 service reported invalid output"))
    }
}

fn current_dir(host: &Host) -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| host.directory.clone())
}

fn valid_distro(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && !name.starts_with('-')
        && !name.chars().any(char::is_control)
        && !name.eq_ignore_ascii_case("docker-desktop")
        && !name.eq_ignore_ascii_case("docker-desktop-data")
}

fn has_wsl2(output: &[u8], distro: &str) -> bool {
    let columns = if output.starts_with(&[0xff, 0xfe]) || output.get(1) == Some(&0) {
        let units: Vec<u16> = output
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(output).into_owned()
    };
    columns.lines().any(|line| {
        let row = line.trim_start_matches(['\u{feff}', '*', ' ', '\t']);
        row.strip_prefix(distro).is_some_and(|suffix| {
            suffix.starts_with("  ") && suffix.split_whitespace().next_back() == Some("2")
        })
    })
}

async fn credential(wsl: &Wsl, host: &Host, user: &str) -> Result<String, AppError> {
    let output = wsl.run(host, Some(user), "credential", SHORT).await?;
    let token = output.trim();
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(AppError::configuration(
            "The WSL 2 service has no valid machine credential. Check the original distribution and Linux account.",
        ));
    }
    Ok(token.to_owned())
}

pub(super) async fn start(host: &Host) -> Result<(StartOutcome, String), AppError> {
    let wsl = Wsl::detect(host, &saved_settings(host)).await?;
    let _lock = files::lock_settings(&host.directory)?;
    let previous = saved_settings(host);
    super::selection::select(host.platform, super::Choice::Wsl, None, &previous)?;
    if setting(&previous, DISTRO).is_some_and(|name| name != wsl.distro) {
        return Err(AppError::conflict(
            "The WSL 2 distribution changed during setup. Run mash services start again.",
        ));
    }
    let account = wsl
        .run(host, setting(&previous, USER), "check", SHORT)
        .await?;
    let user = account.trim();
    if user.is_empty()
        || user.starts_with('-')
        || user.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(AppError::configuration(
            "The WSL 2 distribution did not report a valid Linux account.",
        ));
    }
    if let Some(existing) = setting(&previous, TOKEN) {
        check_identity(&wsl, host, user, existing).await?;
    }
    let output = wsl.run(host, Some(user), "start", START).await?;
    process::start_background(
        &wsl.executable,
        &wsl.arguments(Some(user), "hold"),
        &host.directory.join("wsl.log"),
    )?;
    let result: GuestStart = serde_json::from_str(&output)
        .map_err(|_| AppError::internal("WSL 2 did not report the native Mash service address"))?;
    let port = result
        .url
        .strip_prefix("http://127.0.0.1:")
        .and_then(|port| port.parse::<u16>().ok())
        .filter(|port| *port != 0)
        .ok_or_else(|| {
            AppError::configuration("The WSL 2 Mash service must bind to Linux loopback.")
        })?;
    let token = credential(&wsl, host, user).await?;
    let settings = format!(
        "MASH_RUNTIME=wsl\n{DISTRO}={}\n{USER}={user}\nMASH_BIND_ADDRESS=127.0.0.1\nMASH_PORT={port}\n{TOKEN}={token}\n",
        wsl.distro
    );
    platform::durable::replace(&host.directory.join(SETTINGS), settings.as_bytes())
        .map_err(AppError::io)?;
    confirm_windows_loopback(host, &token).await?;
    Ok((result.outcome, settings))
}

#[derive(serde::Deserialize)]
struct GuestStart {
    outcome: StartOutcome,
    url: String,
}

async fn confirm_windows_loopback(host: &Host, token: &str) -> Result<(), AppError> {
    let server = super::local_connection(host)
        .ok_or_else(|| AppError::internal("The WSL 2 service settings were not written"))?;
    let confirmed = tokio::time::timeout(SHORT, async {
        loop {
            if client::freshness_with_token(&server, token).await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    })
    .await;
    confirmed.map_err(|_| AppError::shared(format!(
        "Mash started inside WSL 2, but the authenticated service did not answer on Windows at {}. Check WSL localhost forwarding and whether the port is occupied.",
        server.api_url,
    )))
}

async fn check_identity(
    wsl: &Wsl,
    host: &Host,
    user: &str,
    previous: &str,
) -> Result<(), AppError> {
    if credential(wsl, host, user).await? != previous {
        return Err(AppError::configuration(
            "The saved WSL 2 Mash service is missing or belongs to a different history database. Check the original distribution and Linux account.",
        ));
    }
    Ok(())
}

pub(super) async fn stop(host: &Host) -> Result<(), AppError> {
    let _lock = files::lock_settings(&host.directory)?;
    let previous = saved_settings(host);
    let wsl = Wsl::detect(host, &previous).await?;
    let user = setting(&previous, USER)
        .ok_or_else(|| AppError::configuration("The saved WSL 2 Linux account is missing."))?;
    let token = setting(&previous, TOKEN)
        .ok_or_else(|| AppError::configuration("The saved WSL 2 service identity is missing."))?;
    check_identity(&wsl, host, user, token).await?;
    wsl.run(host, Some(user), "stop", SHORT).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_only_the_named_wsl2_distribution_in_windows_output() {
        let list = "\u{feff}  NAME       STATE      VERSION\r\n* docker-desktop  Running  2\r\n  Mash Test  Stopped    2\r\n  Mash Old   Stopped    1\r\n";
        let utf16: Vec<u8> = list.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(has_wsl2(&utf16, "Mash Test"));
        assert!(!has_wsl2(&utf16, "Mash Old"));
        assert!(!has_wsl2(&utf16, "Mash"));
        assert!(!valid_distro("Docker-Desktop"));
        assert!(!valid_distro("Mash\nTest"));
    }
}
