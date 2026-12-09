//! Terminal-only setup presentation. All mutations remain in the typed core.
mod prompts;

use super::{AppError, Cli, Operation, Response, core};
use crate::config;
use crate::core::InitRequest;
use std::time::Duration;

pub(super) const fn interactive(yes: bool, input_terminal: bool, output_terminal: bool) -> bool {
    !yes && input_terminal && output_terminal
}

pub(super) async fn run(cli: Cli) -> Result<Response, AppError> {
    let request = cli.into_request()?;
    let Operation::Init(init) = request.operation else {
        return Err(AppError::internal("wizard requires init"));
    };
    eprintln!(
        "Mash setup\nConnect this computer to your self-hosted Mash service. Esc or Ctrl-C cancels before changes."
    );
    let mut customize = false;
    let mut service = None;
    loop {
        let paths = request.paths.clone();
        let init = init.clone();
        let draft = crate::blocking(move || prompts::collect(&paths, init, customize)).await?;
        let Some(mut draft) = draft else {
            return Ok(Response::InitCancelled { cancelled: true });
        };
        if draft.start_service {
            // Nothing is saved yet: a service that cannot start ends setup here.
            let started = core::ensure_local_service().await?;
            // The address it took, when the usual port was not free.
            let planned = draft.init.plan.as_mut();
            let planned = planned.and_then(|plan| plan.choices.shared.as_mut());
            for shared in [draft.shared.as_mut(), planned].into_iter().flatten() {
                draft.summary = draft.summary.replace(&shared.api_url, started.url());
                shared.api_url.clone_from(started.url());
            }
            service.get_or_insert(started);
            draft.start_service = false;
        }
        let ready = !draft.init.index || services_ready(&draft).await;
        let (decision, init) = crate::blocking(move || {
            let decision = prompts::confirm(&mut draft, ready)?;
            Ok((decision, draft.init))
        })
        .await?;
        match decision {
            None => return Ok(Response::InitCancelled { cancelled: true }),
            Some(Decision::Customize) => customize = true,
            Some(Decision::Apply) => {
                let mut response = core::execute(core::Request {
                    paths: request.paths,
                    operation: Operation::Init(init),
                })
                .await?;
                if let core::Response::Init(report) = &mut response {
                    report.with_service(service);
                }
                offer_insights().await;
                return Ok(Response::Setup(Box::new(response)));
            }
        }
    }
}

/// Once setup is done, ask whether to install the Mash Insights runtime
/// into a service without containers on this computer that has none. Asked
/// once: an answer of no is remembered, and `mash insights install` stays.
/// A failed install is said and does not undo the setup.
async fn offer_insights() {
    use core::stack::{Host, insights};
    let Ok(host) = Host::system() else {
        return;
    };
    if !insights::offered(&host) {
        return;
    }
    let wanted = crate::blocking(move || Ok(prompts::connection::insights())).await;
    match wanted {
        Ok(true) => {
            if let Err(error) = insights::install(&host).await {
                eprintln!("{}", error.error.message);
            }
        }
        // Cancelling the question is not an answer.
        Ok(false) => insights::decline(&host),
        Err(_) => {}
    }
}

async fn services_ready(draft: &Draft) -> bool {
    let Some(server) = &draft.shared else {
        eprintln!("Connect to a Mash service before indexing your chats.");
        return false;
    };
    eprintln!("Checking the Mash service connection...");
    let checked =
        tokio::time::timeout(Duration::from_secs(8), crate::shared::freshness(server)).await;
    let ready = matches!(checked, Ok(Ok(_)));
    if ready {
        eprintln!("Connected to Mash.");
    } else {
        eprintln!(
            "Could not connect. Check the service address, group, machine ID and token environment variable. You can save settings and connect later."
        );
    }
    ready
}

enum Decision {
    Apply,
    Customize,
}

struct Draft {
    init: InitRequest,
    shared: Option<config::SharedConfig>,
    /// The service is the one on this computer: make sure it is running.
    start_service: bool,
    summary: String,
    quick: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_wizard_only_prompts_with_input_and_stderr_terminals() {
        for yes in [true, false] {
            for input in [true, false] {
                for output in [true, false] {
                    assert_eq!(interactive(yes, input, output), !yes && input && output);
                }
            }
        }
    }
}
