//! Which runtime runs the Mash service on this computer. A service keeps the
//! one it was set up with, saved in its settings: its history lives in that
//! runtime's storage, and nothing moves it to another by itself.
use super::runtime::{Choice, Runtime};
use super::{TOKEN, files::setting};
use crate::AppError;

/// The settings line that names the runtime.
pub(super) const RUNTIME: &str = "MASH_RUNTIME";

/// What starting the service or installing the Insights runtime says on an
/// Intel Mac, whatever runtime is asked for.
pub(super) const APPLE_SILICON_ONLY: &str = "Mash supports macOS on Apple silicon only, and this is an Intel Mac, so the Mash service does not run here. Nothing was changed.";

/// The systems a native service has pinned programs for, and the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    LinuxX86_64,
    LinuxAarch64,
    MacosAarch64,
    MacosX86_64,
    Windows,
    Other,
}

impl Platform {
    pub fn host() -> Self {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Self::LinuxX86_64,
            ("linux", "aarch64") => Self::LinuxAarch64,
            ("macos", "aarch64") => Self::MacosAarch64,
            // Not supported: no release is built for Intel Macs.
            ("macos", _) => Self::MacosX86_64,
            ("windows", _) => Self::Windows,
            _ => Self::Other,
        }
    }

    /// Why the service cannot run here with any runtime, where it cannot.
    pub(super) const fn unsupported(self) -> Option<&'static str> {
        match self {
            Self::MacosX86_64 => Some(APPLE_SILICON_ONLY),
            _ => None,
        }
    }

    /// Whether a new service here runs without containers unless told
    /// otherwise.
    pub const fn runs_without_containers(self) -> bool {
        self.native_refusal().is_none()
    }

    /// Why the service cannot run without containers here, where it cannot.
    pub(super) const fn native_refusal(self) -> Option<&'static str> {
        match self {
            Self::LinuxX86_64 | Self::LinuxAarch64 | Self::MacosAarch64 => None,
            Self::Windows => Some(
                "Run `mash services start --runtime wsl` to use WSL 2 without containers on Windows, or `mash services start` to use Docker or Podman.",
            ),
            Self::MacosX86_64 => Some(APPLE_SILICON_ONLY),
            Self::Other => Some(
                "The Mash service cannot run without containers on this system: Mash pins no PostgreSQL and Qdrant builds for it. Run `mash services start` without --runtime native; it uses Docker or Podman.",
            ),
        }
    }
}

/// What a start runs the service with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Selected {
    Native,
    Wsl,
    Containers {
        /// The one runtime to use, when the settings or the command name it.
        only: Option<Runtime>,
        /// Whether to save the runtime that answers. A service set up before
        /// runtimes were saved, started without naming one, stays as it is.
        save: bool,
    },
}

fn named(value: &str, origin: &str) -> Result<Runtime, AppError> {
    Runtime::from_setting(value).ok_or_else(|| {
        AppError::configuration(format!(
            "{origin} names the runtime `{value}`, which is not one Mash knows. Use native, docker, podman or wsl."
        ))
    })
}

fn refusal(existing: &str, asked: Runtime) -> AppError {
    AppError::configuration(format!(
        "The Mash service on this computer was set up with {existing}, so it was not started with {}. A service keeps the runtime it was set up with, and its history does not move between runtimes except by `mash export` and `mash import`. Run `mash services start` without --runtime to start it as it is.",
        asked.name(),
    ))
}

/// Choose the runtime for this start. `previous` is the settings file as it
/// is (empty for a new service) and `environment` the value of `MASH_RUNTIME`
/// in the environment, which decides only for a service not yet set up.
pub(super) fn select(
    platform: Platform,
    choice: Choice,
    environment: Option<&str>,
    previous: &str,
) -> Result<Selected, AppError> {
    if let Some(reason) = platform.unsupported() {
        return Err(AppError::configuration(reason));
    }
    let asked = choice.runtime();
    let saved = setting(previous, RUNTIME)
        .map(|value| named(value, "The service's settings file"))
        .transpose()?;
    // Settings with a machine token and no runtime are from a release that
    // ran the service only in containers.
    let earlier = saved.is_none() && setting(previous, TOKEN).is_some();
    let runtime = match (saved, asked) {
        (Some(saved), Some(asked)) if saved != asked => {
            return Err(refusal(saved.name(), asked));
        }
        (Some(saved), _) => Some(saved),
        (None, Some(asked @ (Runtime::Native | Runtime::Wsl))) if earlier => {
            return Err(refusal("a container runtime", asked));
        }
        (None, Some(asked)) => Some(asked),
        (None, None) if earlier => None,
        (None, None) => match environment {
            Some(value) => Some(named(value, "MASH_RUNTIME")?),
            None => platform
                .runs_without_containers()
                .then_some(Runtime::Native),
        },
    };
    if runtime == Some(Runtime::Native) {
        return match platform.native_refusal() {
            None => Ok(Selected::Native),
            Some(reason) => Err(AppError::configuration(reason)),
        };
    }
    if runtime == Some(Runtime::Wsl) {
        return match platform {
            Platform::Windows => Ok(Selected::Wsl),
            _ => Err(AppError::configuration(
                "The WSL 2 runtime requires Windows.",
            )),
        };
    }
    Ok(Selected::Containers {
        only: runtime,
        save: !earlier || asked.is_some(),
    })
}

/// The runtime a service that is set up here runs with: `None` for one in
/// containers from before runtimes were saved.
pub(super) fn saved(settings: &str) -> Option<Runtime> {
    setting(settings, RUNTIME).and_then(Runtime::from_setting)
}

#[cfg(test)]
mod tests;
