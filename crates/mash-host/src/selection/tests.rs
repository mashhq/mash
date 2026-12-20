use super::*;

const SET_UP: &str = "MASH_NODE_TOKEN=abc\n";

fn chosen(
    platform: Platform,
    choice: Choice,
    environment: Option<&str>,
    previous: &str,
) -> Selected {
    select(platform, choice, environment, previous).unwrap()
}

fn refused(
    platform: Platform,
    choice: Choice,
    environment: Option<&str>,
    previous: &str,
) -> String {
    let error = select(platform, choice, environment, previous).unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Configuration);
    error.error.message
}

const ANY: Selected = Selected::Containers {
    only: None,
    save: true,
};

#[test]
fn a_new_service_runs_without_containers_where_programs_are_pinned() {
    for platform in [
        Platform::LinuxX86_64,
        Platform::LinuxAarch64,
        Platform::MacosAarch64,
    ] {
        assert_eq!(chosen(platform, Choice::Auto, None, ""), Selected::Native);
        // Settings prepared by hand before a first start, to choose a port.
        assert_eq!(
            chosen(platform, Choice::Auto, None, "MASH_PORT=9000\n"),
            Selected::Native
        );
    }
    for platform in [Platform::Windows, Platform::Other] {
        assert_eq!(chosen(platform, Choice::Auto, None, ""), ANY);
    }
}

#[test]
fn the_environment_decides_only_for_a_service_not_set_up_and_no_named_runtime() {
    let linux = Platform::LinuxX86_64;
    assert_eq!(
        chosen(linux, Choice::Auto, Some("docker"), ""),
        Selected::Containers {
            only: Some(Runtime::Docker),
            save: true
        }
    );
    assert_eq!(
        chosen(linux, Choice::Podman, Some("docker"), ""),
        Selected::Containers {
            only: Some(Runtime::Podman),
            save: true
        }
    );
    // A service that is set up keeps its runtime whatever the environment says.
    let native = format!("{SET_UP}MASH_RUNTIME=native\n");
    assert_eq!(
        chosen(linux, Choice::Auto, Some("docker"), &native),
        Selected::Native
    );
    assert!(refused(linux, Choice::Auto, Some("containerd"), "").contains("`containerd`"));
    assert!(refused(Platform::Windows, Choice::Auto, Some("native"), "").contains("WSL 2"));
}

#[test]
fn native_is_refused_where_no_programs_are_pinned() {
    let windows = refused(Platform::Windows, Choice::Native, None, "");
    assert!(windows.contains("--runtime wsl"), "{windows}");
    // Asking for containers there is what `auto` does anyway.
    assert_eq!(
        chosen(Platform::Windows, Choice::Docker, None, ""),
        Selected::Containers {
            only: Some(Runtime::Docker),
            save: true
        }
    );
}

#[test]
fn wsl_is_explicit_and_saved_on_windows() {
    let windows = Platform::Windows;
    let wsl = format!("{SET_UP}MASH_RUNTIME=wsl\n");
    assert_eq!(chosen(windows, Choice::Wsl, None, ""), Selected::Wsl);
    assert_eq!(
        chosen(windows, Choice::Auto, Some("docker"), &wsl),
        Selected::Wsl
    );
    assert!(refused(windows, Choice::Docker, None, &wsl).contains("was set up with WSL 2"));
    assert!(
        refused(windows, Choice::Wsl, None, SET_UP).contains("was set up with a container runtime")
    );
    assert!(refused(Platform::LinuxX86_64, Choice::Wsl, None, "").contains("requires Windows"));
}

#[test]
fn an_intel_mac_is_refused_whatever_runtime_is_asked_for_or_saved() {
    let intel = Platform::MacosX86_64;
    assert!(!intel.runs_without_containers());
    let docker = format!("{SET_UP}MASH_RUNTIME=docker\n");
    for choice in [Choice::Auto, Choice::Native, Choice::Docker, Choice::Podman] {
        for (environment, previous) in [
            (None, ""),
            (Some("docker"), ""),
            (None, SET_UP),
            (None, docker.as_str()),
        ] {
            assert_eq!(
                refused(intel, choice, environment, previous),
                APPLE_SILICON_ONLY
            );
        }
    }
    assert!(APPLE_SILICON_ONLY.contains("macOS on Apple silicon only"));
    for platform in [
        Platform::LinuxX86_64,
        Platform::LinuxAarch64,
        Platform::MacosAarch64,
        Platform::Windows,
        Platform::Other,
    ] {
        assert_eq!(platform.unsupported(), None);
    }
}

#[test]
fn a_service_keeps_the_runtime_it_was_set_up_with() {
    let linux = Platform::LinuxX86_64;
    let native = format!("{SET_UP}MASH_RUNTIME=native\n");
    assert_eq!(
        chosen(linux, Choice::Native, None, &native),
        Selected::Native
    );
    for choice in [Choice::Docker, Choice::Podman] {
        let message = refused(linux, choice, None, &native);
        assert!(message.contains("was set up with native"), "{message}");
        assert!(
            message.contains("`mash export` and `mash import`"),
            "{message}"
        );
    }
    let docker = format!("{SET_UP}MASH_RUNTIME=docker\n");
    assert_eq!(
        chosen(linux, Choice::Auto, None, &docker),
        Selected::Containers {
            only: Some(Runtime::Docker),
            save: true
        }
    );
    assert!(refused(linux, Choice::Native, None, &docker).contains("was set up with Docker"));
    assert!(refused(linux, Choice::Podman, None, &docker).contains("was set up with Docker"));
    assert_eq!(saved(&docker), Some(Runtime::Docker));
    let unknown = format!("{SET_UP}MASH_RUNTIME=lxc\n");
    assert!(refused(linux, Choice::Auto, None, &unknown).contains("settings file"));
}

/// Releases before runtimes were saved ran the service only in containers.
#[test]
fn a_service_from_before_runtimes_were_saved_stays_in_containers() {
    let linux = Platform::LinuxX86_64;
    assert_eq!(
        chosen(linux, Choice::Auto, Some("native"), SET_UP),
        Selected::Containers {
            only: None,
            save: false
        }
    );
    let message = refused(linux, Choice::Native, None, SET_UP);
    assert!(
        message.contains("was set up with a container runtime"),
        "{message}"
    );
    assert_eq!(
        chosen(linux, Choice::Podman, None, SET_UP),
        Selected::Containers {
            only: Some(Runtime::Podman),
            save: true
        }
    );
    assert_eq!(saved(SET_UP), None);
}
