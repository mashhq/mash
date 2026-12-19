use super::super::Sandbox;
use std::{
    env, fs,
    net::{SocketAddr, TcpListener, TcpStream},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

const FIXTURE: &str = "platform::connector::sandbox::macos::tests::sandboxed_probe";
const ROOT: &str = "MASH_CONNECTOR_SANDBOX_TEST_ROOT";
const ENDPOINT: &str = "MASH_CONNECTOR_SANDBOX_TEST_ENDPOINT";

#[test]
fn sandboxed_probe() {
    let Some(root) = env::var_os(ROOT).map(PathBuf::from) else {
        return;
    };
    for path in [
        root.join("package/visible"),
        root.join("history\" dir/visible"),
        root.join("runtime"),
    ] {
        assert_eq!(fs::read_to_string(&path).unwrap(), "visible");
        assert_eq!(
            fs::write(&path, "modified").unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }
    for path in [
        root.join("private"),
        root.join("history\" dir/alias"),
        root.join("runtime-sibling"),
    ] {
        assert_eq!(
            fs::read_to_string(path).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }
    let scratch = env::temp_dir();
    assert_eq!(env::current_dir().unwrap(), scratch);
    fs::create_dir(scratch.join("parse-cache")).unwrap();
    fs::write(
        scratch.join("parse-cache/fixture"),
        "private temporary state",
    )
    .unwrap();

    let endpoint: SocketAddr = env::var(ENDPOINT).unwrap().parse().unwrap();
    let error = TcpStream::connect_timeout(&endpoint, Duration::from_secs(2)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
}

#[tokio::test]
async fn configured_reader_gets_only_approved_files_and_private_scratch() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let package = root.join("package");
    let history = root.join("history\" dir");
    let runtime = root.join("runtime");
    for directory in [&package, &history] {
        fs::create_dir(directory).unwrap();
        fs::write(directory.join("visible"), "visible").unwrap();
    }
    fs::write(&runtime, "visible").unwrap();
    fs::write(root.join("runtime-sibling"), "private").unwrap();
    fs::write(root.join("private"), "private").unwrap();
    symlink(root.join("private"), history.join("alias")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    drop(TcpStream::connect(endpoint).unwrap());

    let executable = env::current_exe().unwrap();
    let sandbox = Sandbox::new("fixture", package, vec![executable.clone(), runtime]);
    let mounts = sandbox.mounts(&[history]).unwrap();
    assert_eq!(
        sandbox.mounts(&[root.join("history\" dir")]).unwrap(),
        mounts
    );
    let arguments = ["--exact", FIXTURE, "--nocapture"].map(Into::into);
    let (mut command, scratch) = mounts.command(&executable, &arguments).unwrap();
    let cache = scratch.parse_cache_directory(Path::new("unused").to_owned());
    let output = tokio::time::timeout(
        Duration::from_secs(15),
        command
            .env(ROOT, &root)
            .env(ENDPOINT, endpoint.to_string())
            .stderr(Stdio::piped())
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    assert!(cache.join("fixture").is_file());
    drop(scratch);
    assert!(!cache.exists());
}
