//! A complete dump/restore/rehearsal against an isolated native PostgreSQL.
//! Requires already installed pinned tools and a built candidate server; never
//! downloads programs or connects to the developer's history database.
use super::*;
use crate::native::{
    children,
    cluster::{Purpose, Tools, psql_arguments},
    database,
    layout::Layout,
    release::Program,
    search::Search,
};

fn legacy_config(layout: &Layout, settings: &str) -> String {
    let current = children::server_config(layout, settings, &Search::Words, None).unwrap();
    let installed = current
        .lines()
        .filter(|line| !line.starts_with("insights_reports_dir = "))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "insights_url_env = 'MASH_INSIGHTS_URL'\ninsights_token_env = 'MASH_INSIGHTS_TOKEN'\n{installed}"
    )
}

#[tokio::test]
#[ignore = "requires MASH_TEST_POSTGRES_PROGRAMS and MASH_TEST_SERVER_BINARY"]
async fn native_deployment_rehearsal_real_dump_preserves_source_and_removes_clone() {
    let cache = std::path::PathBuf::from(std::env::var_os("MASH_TEST_POSTGRES_PROGRAMS").unwrap());
    let candidate = std::path::PathBuf::from(std::env::var_os("MASH_TEST_SERVER_BINARY").unwrap());
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path());
    layout.create().unwrap();
    let program = layout.programs().join(Program::Postgres.directory());
    std::os::unix::fs::symlink(cache.join(Program::Postgres.directory()), &program).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let password = "synthetic-password";
    database::Database {
        layout: &layout,
        program: program.clone(),
        port,
        password,
        reader_password: "synthetic-reader",
    }
    .prepare()
    .await
    .unwrap();
    let log = layout.log("rehearsal-fixture");
    let tools = Tools {
        program: &program,
        log: &log,
        purpose: Purpose::Prepare,
    };
    let postgres = tools.serve(&layout.postgres(), port).await.unwrap();
    let url = format!("postgresql://mash:{password}@127.0.0.1:{port}/mash");
    let source = mash_history::history::HistoryStore::open(&url)
        .await
        .unwrap();
    let environment = [("PGPASSWORD", password)];
    tools.run("psql", &psql_arguments(port, "mash", &["--command",
        "CREATE TABLE public.rehearsal_kept(id integer PRIMARY KEY, note text); INSERT INTO public.rehearsal_kept VALUES(1,'made-up fixture')"]),
        &environment, LONG).await.unwrap();
    let settings = format!(
        "MASH_RUNTIME=native\nMASH_BIND_ADDRESS=127.0.0.1\nMASH_PORT=8787\nMASH_POSTGRES_PORT={port}\nMASH_QDRANT_PORT=16333\nMASH_QDRANT_GRPC_PORT=16334\nMASH_POSTGRES_PASSWORD={password}\nMASH_ANALYTICS_POSTGRES_PASSWORD=synthetic-reader\nMASH_QDRANT_KEY=synthetic-search\nMASH_NODE_TOKEN=synthetic-node\n"
    );
    std::fs::write(root.path().join(crate::SETTINGS), &settings).unwrap();
    let installed_config = legacy_config(&layout, &settings);
    std::fs::write(layout.server_config(), &installed_config).unwrap();
    let query = psql_arguments(
        port,
        "mash",
        &[
            "--tuples-only",
            "--no-align",
            "--command",
            "SELECT id,note,xmin::text,ctid::text FROM public.rehearsal_kept ORDER BY id",
        ],
    );
    let before = tools
        .output("psql", &query, &environment, LONG)
        .await
        .unwrap();
    super::super::maintenance::checkpoint(root.path())
        .await
        .unwrap();
    let job = root.path().join("rehearsal");
    let report = run(root.path(), &candidate, &job).await.unwrap();
    assert!(report.clone_removed);
    assert_eq!(
        std::fs::read_to_string(layout.server_config()).unwrap(),
        installed_config
    );
    assert_eq!(report.after.pending_migrations, [] as [i64; 0]);
    assert!(!job.join("history.dump").exists());
    source.ping().await.unwrap();
    assert_eq!(
        tools
            .output("psql", &query, &environment, LONG)
            .await
            .unwrap(),
        before
    );
    let count = tools
        .output(
            "psql",
            &psql_arguments(
                port,
                "postgres",
                &[
                    "--tuples-only",
                    "--no-align",
                    "--command",
                    "SELECT count(*) FROM pg_database WHERE datname LIKE 'mash_deploy_rehearsal_%'",
                ],
            ),
            &environment,
            LONG,
        )
        .await
        .unwrap();
    assert_eq!(count.trim(), "0");
    drop(source);
    postgres.stop().await.unwrap();
}
