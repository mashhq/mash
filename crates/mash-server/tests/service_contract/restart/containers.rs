//! These containers own disk-backed volumes and never restart shared test services.
mod backup;
use super::super::fixture::Endpoints;
use std::{
    process::Output,
    time::{Duration, Instant},
};

fn docker(arguments: &[&str]) -> Output {
    let mut command = if std::env::var("MASH_TEST_DOCKER_SG").as_deref() == Ok("1") {
        let quoted = arguments
            .iter()
            .map(|arg| format!("'{}'", arg.replace('\'', "'\\''")))
            .collect::<Vec<_>>()
            .join(" ");
        let mut command = assert_cmd::Command::new("sg");
        command.args(["docker", "-c", &format!("docker {quoted}")]);
        command
    } else {
        let mut command = assert_cmd::Command::new("docker");
        command.args(arguments);
        command
    };
    command.timeout(Duration::from_secs(60));
    command.output().unwrap()
}

struct Container {
    name: String,
}

impl Container {
    fn start(
        name: String,
        image: &str,
        volume: &str,
        ports: &[&str],
        environment: &[&str],
        command: &[&str],
    ) -> Self {
        let owner = format!(
            "mash.test.owner={}",
            std::env::var("MASH_TEST_RESTART_OWNER").unwrap_or_else(|_| name.clone())
        );
        let mut arguments = vec![
            "run",
            "-d",
            "--pull=never",
            "--name",
            &name,
            "--label",
            "mash.test=backend-restart",
            "--label",
            &owner,
            "--cpus",
            "2",
            "--memory",
            "512m",
            "--mount",
            volume,
        ];
        for port in ports {
            arguments.extend(["-p", port]);
        }
        for variable in environment {
            arguments.extend(["-e", variable]);
        }
        arguments.push(image);
        arguments.extend(command);
        let result = docker(&arguments);
        assert!(
            result.status.success(),
            "container start: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        Self { name }
    }

    fn port(&self, port: &str) -> String {
        let result = docker(&["port", &self.name, port]);
        assert!(result.status.success());
        String::from_utf8(result.stdout)
            .unwrap()
            .trim()
            .rsplit(':')
            .next()
            .unwrap()
            .into()
    }

    fn restart(&self, crash: bool) {
        if crash {
            assert!(
                docker(&["kill", "--signal", "KILL", &self.name])
                    .status
                    .success()
            );
            let stopped = docker(&["inspect", "--format", "{{.State.Running}}", &self.name]);
            assert_eq!(stopped.stdout, b"false\n");
            assert!(docker(&["start", &self.name]).status.success());
        } else {
            assert!(
                docker(&["restart", "--time", "10", &self.name])
                    .status
                    .success()
            );
        }
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        let removed = docker(&["rm", "-f", "-v", &self.name]);
        if !removed.status.success() {
            eprintln!("owned container cleanup failed: {}", self.name);
        }
    }
}

pub(super) struct Databases {
    postgres: Container,
    qdrant: Container,
}

impl Databases {
    pub(super) async fn start() -> Self {
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce).unwrap();
        let nonce = hex::encode(nonce);
        let postgres = Container::start(
            format!("mash-restart-pg-{nonce}"),
            "timescale/timescaledb:2.32.2-pg17@sha256:844aeb5302947ea03687b2d36e385632095b1aaf5c13ecea5380b25856ea33bc",
            "type=volume,dst=/var/lib/postgresql/data",
            &["127.0.0.1::5432"],
            &[
                "POSTGRES_PASSWORD=mash-restart-only",
                "POSTGRES_DB=mash",
                "TIMESCALEDB_TELEMETRY=off",
                "NO_TS_TUNE=true",
            ],
            &[
                "postgres",
                "-c",
                "shared_buffers=64MB",
                "-c",
                "max_worker_processes=16",
                "-c",
                "timescaledb.max_background_workers=4",
            ],
        );
        let qdrant = Container::start(
            format!("mash-restart-qdrant-{nonce}"),
            "qdrant/qdrant:v1.20.0",
            "type=volume,dst=/qdrant/storage",
            &["127.0.0.1::6333", "127.0.0.1::6334"],
            &[],
            &[],
        );
        let databases = Self { postgres, qdrant };
        databases.ready().await;
        databases.sql("CREATE ROLE mash_analytics_reader LOGIN PASSWORD 'mash-reader-only' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS; GRANT mash_analytics_reader TO postgres WITH INHERIT TRUE, SET FALSE;");
        databases.sql(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../deployment/compose/timescaledb-init.sql"
        )));
        databases
    }

    pub(super) fn endpoints(&self) -> Endpoints {
        let postgres = self.postgres.port("5432");
        Endpoints {
            postgres: format!(
                "postgresql://postgres:mash-restart-only@127.0.0.1:{postgres}/mash?sslmode=disable"
            ),
            reader: format!(
                "postgresql://mash_analytics_reader:mash-reader-only@127.0.0.1:{postgres}/mash?sslmode=disable"
            ),
            qdrant: format!("http://127.0.0.1:{}", self.qdrant.port("6333")),
            grpc: format!("http://127.0.0.1:{}", self.qdrant.port("6334")),
        }
    }

    fn sql(&self, sql: &str) -> Output {
        let result = docker(&[
            "exec",
            &self.postgres.name,
            "psql",
            "-U",
            "postgres",
            "-d",
            "mash",
            "-v",
            "ON_ERROR_STOP=1",
            "-c",
            sql,
        ]);
        assert!(
            result.status.success(),
            "fixture SQL: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        result
    }

    fn compress_history(&self, allow_empty: bool) {
        let statement = format!(
            "DO $fixture$
             DECLARE expected bigint; actual bigint; converted integer := 0; chunk regclass;
             BEGIN
                 SELECT count(*) INTO expected FROM mash.messages;
                 SELECT count(*) INTO actual FROM mash.message_analytics;
                 IF actual<>expected OR (expected=0 AND NOT {allow_empty}) THEN
                     RAISE EXCEPTION 'columnstore fixture rows differ: canonical %, analytical %', expected, actual;
                 END IF;
                 FOR chunk IN SELECT DISTINCT tableoid::regclass FROM mash.message_analytics LOOP
                     CALL public.convert_to_columnstore(chunk,if_not_columnstore=>true);
                     converted := converted+1;
                 END LOOP;
                 IF expected>0 AND (converted=0 OR converted>(
                     SELECT count(*) FROM timescaledb_information.chunks
                     WHERE hypertable_schema='mash' AND hypertable_name='message_analytics'
                       AND is_compressed)) THEN
                     RAISE EXCEPTION 'populated analytical chunks were not compressed';
                 END IF;
                 RAISE NOTICE 'columnstore fixture has % rows across % populated chunks', actual, converted;
             END $fixture$;"
        );
        let result = self.sql(&statement);
        eprintln!("{}", String::from_utf8_lossy(&result.stderr).trim());
    }

    fn assert_compressed_history(&self, allow_empty: bool) {
        self.sql(&format!(
            "DO $fixture$
             DECLARE expected bigint; actual bigint; compressed bigint;
             BEGIN
                 SELECT count(*) INTO expected FROM mash.messages;
                 SELECT count(*) INTO actual FROM mash.message_analytics;
                 SELECT count(*) INTO compressed FROM timescaledb_information.chunks
                 WHERE hypertable_schema='mash' AND hypertable_name='message_analytics'
                   AND is_compressed;
                 IF actual<>expected OR (expected=0 AND NOT {allow_empty})
                    OR (actual>0 AND compressed=0) THEN
                     RAISE EXCEPTION 'columnstore recovery differs: canonical %, analytical %, compressed chunks %', expected, actual, compressed;
                 END IF;
             END $fixture$;"
        ));
    }

    async fn ready(&self) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        loop {
            let postgres = docker(&[
                "exec",
                &self.postgres.name,
                "pg_isready",
                "-h",
                "127.0.0.1",
                "-U",
                "postgres",
                "-d",
                "mash",
            ]);
            let qdrant = client
                .get(format!("{}/readyz", self.endpoints().qdrant))
                .send()
                .await;
            if postgres.status.success()
                && qdrant.is_ok_and(|response| response.status().is_success())
            {
                return;
            }
            assert!(Instant::now() < deadline, "owned database readiness");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub(super) async fn restart(&self, crash: bool) {
        // The last crash follows forgetting all history. Earlier restarts
        // exercise compressed rows that the API verified before stopping.
        self.compress_history(crash);
        self.postgres.restart(crash);
        self.qdrant.restart(crash);
        self.ready().await;
        self.assert_compressed_history(crash);
    }

    pub(super) async fn lose_views(&self, group: &str) {
        let client = reqwest::Client::new();
        for suffix in ["state", "messages"] {
            let url = format!(
                "{}/collections/mash_views_{}_{suffix}",
                self.endpoints().qdrant,
                blake3::hash(group.as_bytes()).to_hex()
            );
            client
                .delete(url)
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
        }
    }
}
