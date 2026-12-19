use super::*;
use std::time::Duration;

const SHELL: &str = "/bin/sh";
const SHOW_LIMITS: &str = r#"
if [ "$2" = linux ]; then
    ulimit -S -v
    ulimit -H -v
fi
ulimit -S -t
ulimit -H -t
ulimit -H -c
printf '%s\n' "$1"
"#;

#[tokio::test]
async fn the_connector_inherits_limits_before_its_first_command() {
    let output = command(Path::new(SHELL))
        .args([
            "-c",
            SHOW_LIMITS,
            "connector-fixture",
            "an argument; $(kept literally)",
            std::env::consts::OS,
        ])
        .output()
        .await
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        if cfg!(target_os = "linux") {
            "4194304\n4194304\n1800\n1805\n0\nan argument; $(kept literally)\n"
        } else {
            "1800\n1805\n0\nan argument; $(kept literally)\n"
        }
    );
}

#[tokio::test]
async fn a_connector_keeps_stricter_parent_limits() {
    let mut launch = command(Path::new(SHELL));
    launch.args([
        "-c",
        SHOW_LIMITS,
        "connector-fixture",
        "",
        std::env::consts::OS,
    ]);
    let launch = launch.as_std();
    let output = Command::new(SHELL)
        .args([
            "-c",
            r#"
set -e
if [ "$1" = linux ]; then
    ulimit -S -v 131072
    ulimit -H -v 131072
fi
shift
ulimit -S -t 10
ulimit -H -t 12
exec "$@"
"#,
            "inherited-fixture",
            std::env::consts::OS,
        ])
        .arg(launch.get_program())
        .args(launch.get_args())
        .output()
        .await
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        if cfg!(target_os = "linux") {
            "131072\n131072\n10\n12\n0\n\n"
        } else {
            "10\n12\n0\n\n"
        }
    );
}

#[tokio::test]
async fn the_os_terminates_a_connector_that_exhausts_its_cpu_limit() {
    let mut child = limited_command(
        Path::new(SHELL),
        Limits {
            #[cfg(target_os = "linux")]
            address_kib: Limits::DEFAULT.address_kib,
            cpu_soft_seconds: 1,
            cpu_hard_seconds: 2,
        },
    )
    .args(["-c", "while :; do :; done"])
    .kill_on_drop(true)
    .spawn()
    .unwrap();
    let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(!status.success());
    assert_eq!(exit_reason(status), "connector exceeded its CPU time limit");
}
