//! Internal native-service process entries: the long-running owner and the
//! fleet's bounded candidate database preflight.
use super::layout::Layout;
use crate::AppError;
use crate::Host;
use std::path::Path;

/// Dispatch an internal native-service operation. `None` means the arguments
/// are an ordinary command line.
pub fn entry(args: impl IntoIterator<Item = std::ffi::OsString>) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    let command = args.next()?;
    if command == super::deployment::activation::READINESS {
        return Some(super::deployment::activation::readiness_entry(
            &args.collect::<Vec<_>>(),
        ));
    }
    if command == super::deployment::restore::RESTORE
        || command == super::deployment::restore::FINALIZE
    {
        let finalizing = command == super::deployment::restore::FINALIZE;
        return Some(super::deployment::restore::entry(
            &args.collect::<Vec<_>>(),
            finalizing,
        ));
    }
    if command == super::deployment::backup::BACKUP {
        return Some(super::deployment::backup::entry(&args.collect::<Vec<_>>()));
    }
    if let Some(action) = super::deployment::activation::Action::parse(&command) {
        return Some(super::deployment::activation::entry(
            action,
            &args.collect::<Vec<_>>(),
        ));
    }
    if command == super::deployment::admission::STAGE {
        return Some(super::deployment::admission::entry(
            &args.collect::<Vec<_>>(),
        ));
    }
    if command == super::deployment::REHEARSE {
        return Some(super::deployment::rehearsal_entry(
            &args.collect::<Vec<_>>(),
        ));
    }
    if command == super::deployment::CHECKPOINT {
        return Some(super::deployment::checkpoint_entry(
            &args.collect::<Vec<_>>(),
        ));
    }
    if command == super::deployment::ARGUMENT {
        return Some(super::deployment::entry(&args.collect::<Vec<_>>()));
    }
    if command != super::ARGUMENT {
        return None;
    }
    let directory = std::path::PathBuf::from(args.next()?);
    crate::platform::daemon::own_session();
    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        return Some(1);
    };
    Some(match runtime.block_on(own(&directory)) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("mash service: {}", error.error.message);
            1
        }
    })
}

/// The owner's whole life: read the settings, run the programs, and stop
/// them when this process is told to stop.
async fn own(directory: &Path) -> Result<(), AppError> {
    let layout = Layout::new(directory);
    crate::platform::durable::directory(&layout.root).map_err(AppError::io)?;
    let lock = super::owner::claim(&layout)?;
    let settings = std::fs::read_to_string(directory.join(crate::SETTINGS)).map_err(|error| {
        AppError::configuration(format!(
            "The service's settings in {} could not be read ({error}). Run `mash services start`.",
            directory.display()
        ))
    })?;
    let server = Host::server_program().ok_or_else(|| {
        AppError::configuration("cannot find the `mash-server` beside this `mash`")
    })?;
    if !server.is_file() {
        return Err(AppError::configuration(format!(
            "The Mash service runs `mash-server`, which belongs beside `mash`, and {} is not there.",
            server.display()
        )));
    }
    layout.create().map_err(AppError::io)?;
    // Refused here too: at login the owner starts without `services start`.
    super::database::existing(&layout)?;
    let insights = super::insights::installed(&layout);
    let program = insights
        .as_ref()
        .map(|installed| installed.program.as_path());
    let search = super::search::Search::from_settings(&settings)?;
    // The node's assistant, which this service sends model requests to.
    let annotation = super::super::annotation::NodeAssistant::configured();
    let configuration = super::children::server_config(
        &layout,
        &settings,
        insights.is_some(),
        &search,
        annotation.as_ref(),
    )?;
    let once = super::search::activation(&layout, &search).map_err(AppError::io)?;
    let plan = super::children::plan(
        &layout,
        &settings,
        &server,
        program,
        &search,
        &once,
        env!("CARGO_PKG_VERSION"),
    )?;
    crate::platform::write_private(&layout.server_config(), &configuration, 0o600)
        .map_err(AppError::io)?;
    let stopped = async {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut terminate), Ok(mut interrupt)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
        ) else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    };
    super::owner::run_claimed(plan, super::owner::Policy::default(), lock, stopped).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn owner_claim_precedes_configuration_reads_and_startup_writes() {
        let directory = tempfile::tempdir().unwrap();
        let layout = Layout::new(directory.path());
        crate::platform::durable::directory(&layout.root).unwrap();
        let held = super::super::owner::claim(&layout).unwrap();
        // There is deliberately no settings file. Lock refusal must win,
        // and no startup-created programs/data/configuration can appear.
        let error = own(directory.path()).await.unwrap_err();
        assert_eq!(error.error.kind, mash_model::ErrorKind::Conflict);
        assert!(!layout.data().exists());
        assert!(!layout.programs().exists());
        assert!(!layout.server_config().exists());
        drop(held);
    }
}
