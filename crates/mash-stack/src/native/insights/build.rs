//! Building the runtime for this release: the parts `mash insights install`
//! shows as steps, and the whole of it for a `mash services start` that
//! finds the runtime of an earlier release.
use super::super::install::{PYTHON, Source};
use super::super::layout::Layout;
use super::super::release::{Program, UV_VERSION};
use super::{LOG, MANIFEST, Manifest, environment, others, readiness, source};
use crate::AppError;
use crate::{Host, InsightsAnswers};
use std::path::PathBuf;

/// Why the last rebuild at a start failed; there only after one did.
pub(super) const FAILED: &str = "rebuild-failed";

/// The runtime of this release, where it goes and how it is recorded.
pub(super) struct Target {
    pub(super) manifest: Manifest,
    pub(super) environment: PathBuf,
    pub(super) source: PathBuf,
}

impl Target {
    pub(super) fn new(layout: &Layout) -> Self {
        let version = env!("CARGO_PKG_VERSION");
        let manifest = Manifest {
            version: version.to_owned(),
            package: super::source::digest(),
            uv: UV_VERSION.to_owned(),
            python: environment::PYTHON.to_owned(),
            environment: format!("env-{version}"),
        };
        Self {
            environment: layout.insights().join(&manifest.environment),
            source: layout.insights().join(format!("source-{version}")),
            manifest,
        }
    }
}

/// The pinned `uv` for this system.
pub(super) fn uv(host: &Host) -> Result<Source, AppError> {
    Source::of(Program::Uv, host.platform)
        .ok_or_else(|| AppError::internal("no pinned uv for this platform"))
}

/// Write the package out and have `uv` build the environment. Nothing is
/// recorded as installed from here until [`record`].
pub(super) async fn environment(
    layout: &Layout,
    uv: &Source,
    target: &Target,
) -> Result<(), AppError> {
    let programs = layout.programs();
    let _ = std::fs::remove_file(layout.insights().join(MANIFEST));
    let (written, emptied) = (target.source.clone(), target.environment.clone());
    crate::blocking(move || {
        for directory in [&written, &emptied] {
            if directory.exists() {
                std::fs::remove_dir_all(directory).map_err(AppError::io)?;
            }
        }
        source::write(&written)
    })
    .await?;
    let log = layout.log(LOG);
    let _ = std::fs::remove_file(&log);
    let build = environment::Build {
        uv: &uv.directory(&programs).join("uv"),
        source: &target.source,
        environment: &target.environment,
        python: &programs.join(PYTHON),
        log: &log,
    };
    if let Err(error) = build.run().await {
        let _ = std::fs::remove_dir_all(&target.source);
        return Err(error);
    }
    let packages = target.environment.join("lib");
    crate::blocking(move || {
        environment::remove_package_tests(&packages);
        Ok(())
    })
    .await
}

/// Check that what was built answers a small analysis, and record it as
/// installed. One that does not is removed.
pub(super) async fn record(
    layout: &Layout,
    target: &Target,
    insights: InsightsAnswers,
) -> Result<(), AppError> {
    if let Err(failed) = readiness::check(&target.environment, insights).await {
        let _ = std::fs::remove_dir_all(&target.environment);
        let _ = std::fs::remove_dir_all(&target.source);
        return Err(AppError::shared(format!(
            "The Mash Insights runtime was built and does not work, so it was removed: checked on made-up history, {failed}. What `uv` said while building it is in {}. Run `mash insights install` again, and report it if this persists.",
            layout.log(LOG).display()
        )));
    }
    let text = serde_json::to_string_pretty(&target.manifest)
        .map_err(|error| AppError::internal(error.to_string()))?;
    let home = layout.insights();
    crate::platform::write_private(&home.join(MANIFEST), &text, 0o600).map_err(AppError::io)?;
    let _ = std::fs::remove_file(home.join(FAILED));
    Ok(())
}

/// What an earlier release installed is not needed once this one's works.
pub(super) fn remove_earlier(layout: &Layout, target: &Target) {
    let source = target
        .source
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    for other in others(layout, &[&target.manifest.environment, &source]) {
        let _ = std::fs::remove_dir_all(other);
    }
    let programs = layout.programs();
    for entry in std::fs::read_dir(&programs).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("uv-") && name != Program::Uv.directory() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether a runtime is installed that an earlier Mash release, or another
/// build of this one with a different package, built.
pub(in crate::native) fn outdated(layout: &Layout) -> bool {
    super::installed(layout).is_some_and(|installed| {
        installed.version != env!("CARGO_PKG_VERSION")
            || installed.package != super::source::digest()
    })
}

/// Build the runtime again for this release, for a start that found an
/// earlier release's: `mash services start` is the upgrade of the whole
/// service. `progress` is told what is being downloaded. When it fails the
/// earlier runtime is no longer recorded, so the service starts without
/// one, and why is kept for `mash doctor`.
pub(in crate::native) async fn rebuild(
    host: &Host,
    layout: &Layout,
    progress: &mut (dyn FnMut(String) + Send),
) -> Result<(), AppError> {
    let built: Result<(), AppError> = async {
        let uv = uv(host)?;
        let programs = layout.programs();
        if !uv.installed(&programs) {
            let mut received = |bytes: u64| {
                progress(format!(
                    "downloading {}, {} of {} MB",
                    Program::Uv.title(),
                    bytes.div_ceil(1_000_000),
                    uv.asset.size.div_ceil(1_000_000)
                ));
            };
            uv.install(&programs, &mut received).await?;
        }
        let target = Target::new(layout);
        environment(layout, &uv, &target).await?;
        record(layout, &target, host.insights).await?;
        remove_earlier(layout, &target);
        Ok(())
    }
    .await;
    if let Err(error) = &built {
        let home = layout.insights();
        let _ = std::fs::remove_file(home.join(MANIFEST));
        let _ = crate::platform::write_private(&home.join(FAILED), &error.error.message, 0o600);
    }
    built
}
