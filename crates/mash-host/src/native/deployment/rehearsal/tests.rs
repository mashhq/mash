use super::*;
use crate::native::{database, layout::Layout, tests::script};
use std::path::PathBuf;

struct Fixture {
    root: tempfile::TempDir,
    candidate: PathBuf,
    tools: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let layout = Layout::new(root.path());
        layout.create().unwrap();
        std::fs::create_dir_all(layout.postgres()).unwrap();
        std::fs::write(layout.postgres().join("PG_VERSION"), "19").unwrap();
        std::fs::write(layout.postgres().join(database::BUILD_FILE), "19.0.0").unwrap();
        std::fs::write(layout.server_config(), "version = 1\n").unwrap();
        std::fs::write(root.path().join(crate::SETTINGS),
            "MASH_RUNTIME=native\nMASH_BIND_ADDRESS=127.0.0.1\nMASH_PORT=8787\nMASH_POSTGRES_PORT=15432\nMASH_QDRANT_PORT=16333\nMASH_QDRANT_GRPC_PORT=16334\nMASH_POSTGRES_PASSWORD=synthetic-password\nMASH_ANALYTICS_POSTGRES_PASSWORD=synthetic-reader\nMASH_QDRANT_KEY=synthetic-search\nMASH_NODE_TOKEN=synthetic-node\n").unwrap();
        let tools = layout.programs().join("postgresql-19.0.0/bin");
        script(
            &tools.join("psql"),
            "printf '%s\\n' \"$*\" >> \"$0.calls\"\n[ ! -e \"$0.fail\" ]",
        );
        script(
            &tools.join("pg_dump"),
            "[ \"$7\" = --file ] || exit 1\nprintf synthetic-dump > \"$8\"",
        );
        script(&tools.join("pg_restore"), "[ ! -e \"$0.fail\" ]");
        let candidate = root.path().join("candidate");
        script(
            &candidate,
            "if [ \"$3\" = --rehearse-database ]; then\ncase \"$MASH_DATABASE_URL\" in *mash_deploy_rehearsal_*) ;; *) exit 1;; esac\nprintf '{\"installed_schema\":57,\"candidate_schema\":57,\"pending_migrations\":[]}'\nelse\nprintf '{\"installed_schema\":56,\"candidate_schema\":57,\"pending_migrations\":[57]}'\nfi",
        );
        Self {
            root,
            candidate,
            tools,
        }
    }

    fn job(&self) -> PathBuf {
        self.root.path().join("rehearsal")
    }
    fn calls(&self) -> String {
        std::fs::read_to_string(self.tools.join("psql.calls")).unwrap()
    }
    fn phase(&self) -> String {
        let receipt: serde_json::Value =
            serde_json::from_slice(&std::fs::read(self.job().join("receipt.json")).unwrap())
                .unwrap();
        receipt["phase"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn native_deployment_rehearsal_captures_applies_and_removes_only_its_clone() {
    let fixture = Fixture::new();
    let report = run(fixture.root.path(), &fixture.candidate, &fixture.job())
        .await
        .unwrap();
    assert!(report.clone_removed);
    assert_eq!(report.after.installed_schema, Some(57));
    assert_eq!(
        report.snapshot_sha256,
        "3ec1f780e7d8fde0512773e47f7d722df39b83de96637db6c6b38452a7139a96"
    );
    let calls = fixture.calls();
    assert_eq!(calls.lines().count(), 2);
    assert!(
        calls
            .lines()
            .next()
            .unwrap()
            .contains("CREATE DATABASE mash_deploy_rehearsal_")
    );
    assert!(
        calls
            .lines()
            .last()
            .unwrap()
            .contains("DROP DATABASE mash_deploy_rehearsal_")
    );
    assert_eq!(fixture.phase(), "cleaned");
    assert!(!fixture.job().join("history.dump").exists());
    // A resumed command must not overwrite the receipt or make another clone.
    assert!(
        run(fixture.root.path(), &fixture.candidate, &fixture.job())
            .await
            .is_err()
    );
    assert_eq!(fixture.calls(), calls);
}

#[tokio::test]
async fn native_deployment_rehearsal_cleans_an_acknowledged_clone_after_restore_failure() {
    let fixture = Fixture::new();
    std::fs::write(fixture.tools.join("pg_restore.fail"), "").unwrap();
    assert!(
        run(fixture.root.path(), &fixture.candidate, &fixture.job())
            .await
            .is_err()
    );
    assert!(
        fixture
            .calls()
            .contains("DROP DATABASE mash_deploy_rehearsal_")
    );
    assert_eq!(fixture.phase(), "cleaned");
    assert!(!fixture.job().join("history.dump").exists());
}

#[tokio::test]
async fn native_deployment_rehearsal_does_not_retry_or_drop_an_uncertain_create() {
    let fixture = Fixture::new();
    std::fs::write(fixture.tools.join("psql.fail"), "").unwrap();
    let error = run(fixture.root.path(), &fixture.candidate, &fixture.job())
        .await
        .unwrap_err();
    assert!(!error.error.retryable);
    assert_eq!(fixture.calls().lines().count(), 1);
    assert!(!fixture.calls().contains("DROP DATABASE"));
    assert_eq!(fixture.phase(), "creating");
    assert!(!fixture.job().join("history.dump").exists());
}
