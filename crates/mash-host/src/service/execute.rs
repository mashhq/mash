//! Bounded execution of user-service manager commands.
use super::{COMMAND_TIMEOUT, Failure, Invocation, ServiceState, Step, Supervisor, UserService};
use super::{commands, invocation, parse_state};

/// Ask the manager for the service's state; `Unknown` when it cannot answer.
pub async fn state(service: &UserService) -> Result<ServiceState, Failure> {
    let domain = launchd_domain(service.supervisor).await?;
    let [query] = <[Invocation; 1]>::try_from(commands(service, Step::Query, &domain))
        .unwrap_or_else(|_| unreachable!("every manager has one query command"));
    Ok(match run(&query).await {
        Ok((succeeded, output)) => parse_state(service.supervisor, succeeded, &output),
        Err(_) => ServiceState::Unknown,
    })
}

/// Take `step`, stopping at the first command whose failure matters.
pub async fn perform(service: &UserService, step: Step) -> Result<(), Failure> {
    perform_with_limit(service, step, COMMAND_TIMEOUT).await
}

async fn perform_with_limit(
    service: &UserService,
    step: Step,
    limit: std::time::Duration,
) -> Result<(), Failure> {
    let domain = launchd_domain(service.supervisor).await?;
    for command in commands(service, step, &domain) {
        let (succeeded, output) = run_with_limit(&command, limit).await?;
        if !succeeded && !command.tolerate_failure {
            return Err(Failure::Failed { command, output });
        }
        if step == Step::Stop || command.args.first().is_some_and(|a| a == "bootout") {
            wait_unloaded(service, &domain).await;
        }
    }
    Ok(())
}

/// Stop the service, unregister it and delete its definition file. A
/// service that is already gone is the wanted outcome. Each manager
/// command gets `limit`, which must cover the service's own shutdown bound.
pub async fn remove(service: &UserService, limit: std::time::Duration) -> Result<(), Failure> {
    perform_with_limit(service, Step::Remove, limit).await?;
    match std::fs::remove_file(&service.definition) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        // A task registered without a definition file has a directory here.
        Err(_) if service.definition.as_os_str().is_empty() => {}
        Err(error) => {
            return Err(Failure::Failed {
                command: invocation("rm", &[&service.definition.display().to_string()]),
                output: error.to_string(),
            });
        }
    }
    if service.supervisor == Supervisor::SystemdUser {
        // systemd forgets a deleted unit only when it reloads.
        let _ = run(&invocation("systemctl", &["--user", "daemon-reload"])).await;
    }
    Ok(())
}

/// launchd finishes a `bootout` after the command returns; bootstrapping
/// before then fails, so wait (bounded) until the label is gone.
async fn wait_unloaded(service: &UserService, domain: &str) {
    if service.supervisor != Supervisor::LaunchAgent {
        return;
    }
    let Ok([query]) = <[Invocation; 1]>::try_from(commands(service, Step::Query, domain)) else {
        return;
    };
    for _ in 0..40 {
        if matches!(run(&query).await, Ok((false, _))) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// launchd's `gui/UID` domain for this user; empty for other managers.
async fn launchd_domain(supervisor: Supervisor) -> Result<String, Failure> {
    if supervisor != Supervisor::LaunchAgent {
        return Ok(String::new());
    }
    let (succeeded, output) = run(&invocation("id", &["-u"])).await?;
    let uid = output.trim();
    if !succeeded || uid.is_empty() || !uid.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Failure::NoUser);
    }
    Ok(format!("gui/{uid}"))
}

/// Run a helper to completion with no input, killed if it outlives
/// `limit`: one that stops to ask something would otherwise hang Mash.
/// `Err` only when it could not be started or timed out.
pub async fn output(
    program: impl AsRef<std::ffi::OsStr>,
    args: &[impl AsRef<std::ffi::OsStr>],
    limit: std::time::Duration,
) -> Result<std::process::Output, Failure> {
    finish(
        tokio::process::Command::new(program.as_ref()),
        program.as_ref(),
        args,
        limit,
    )
    .await
}

/// [`output`], with `path` as the helper's PATH, started in `directory`
/// when one is given.
pub async fn output_with_path(
    program: impl AsRef<std::ffi::OsStr>,
    args: &[impl AsRef<std::ffi::OsStr>],
    limit: std::time::Duration,
    path: &std::ffi::OsStr,
    directory: Option<&std::path::Path>,
) -> Result<std::process::Output, Failure> {
    let mut command = tokio::process::Command::new(program.as_ref());
    command.env("PATH", path);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    finish(command, program.as_ref(), args, limit).await
}

async fn finish(
    mut command: tokio::process::Command,
    program: &std::ffi::OsStr,
    args: &[impl AsRef<std::ffi::OsStr>],
    limit: std::time::Duration,
) -> Result<std::process::Output, Failure> {
    let running = command
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    tokio::time::timeout(limit, running)
        .await
        .map_err(|_| Failure::TimedOut {
            program: program.to_string_lossy().into_owned(),
            after: limit,
        })?
        .map_err(|error| Failure::Unavailable {
            program: program.to_string_lossy().into_owned(),
            reason: error.to_string(),
        })
}

/// Run one manager command and return whether it succeeded, with its
/// combined output.
pub async fn run(command: &Invocation) -> Result<(bool, String), Failure> {
    run_with_limit(command, COMMAND_TIMEOUT).await
}

async fn run_with_limit(
    command: &Invocation,
    limit: std::time::Duration,
) -> Result<(bool, String), Failure> {
    let output = output(&command.program, &command.args, limit).await?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok((output.status.success(), text))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn manager_commands_obey_the_callers_shutdown_bound() {
        let command = invocation("sh", &["-c", "exec sleep 0.1"]);
        let failure = run_with_limit(&command, Duration::from_millis(10))
            .await
            .unwrap_err();
        assert!(
            matches!(failure, Failure::TimedOut { after, .. } if after == Duration::from_millis(10))
        );
        assert!(
            run_with_limit(&command, Duration::from_secs(5))
                .await
                .unwrap()
                .0
        );
    }
}
