//! The caller stops every writer before taking these independent database backups.
use super::{Databases, docker};
use serde::Deserialize;
use std::time::Duration;

pub(in super::super) struct Backup {
    collections: Vec<(String, Vec<u8>)>,
}

#[derive(Deserialize)]
struct SnapshotReply {
    result: Snapshot,
}

#[derive(Deserialize)]
struct Snapshot {
    name: String,
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap()
}

impl Databases {
    pub(in super::super) async fn backup(&self, group: &str) -> Backup {
        self.compress_history(false);
        let dump = docker(&[
            "exec",
            &self.postgres.name,
            "pg_dump",
            "-U",
            "postgres",
            "-d",
            "mash",
            "--format=custom",
            "--file=/var/lib/postgresql/data/fixture.dump",
        ]);
        assert!(
            dump.status.success(),
            "{}",
            String::from_utf8_lossy(&dump.stderr)
        );
        let client = client();
        let mut collections = Vec::new();
        for suffix in ["state", "messages"] {
            let collection = format!(
                "mash_views_{}_{suffix}",
                blake3::hash(group.as_bytes()).to_hex()
            );
            let url = format!(
                "{}/collections/{collection}/snapshots",
                self.endpoints().qdrant
            );
            let snapshot: SnapshotReply = client
                .post(format!("{url}?wait=true"))
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json()
                .await
                .unwrap();
            let mut response = client
                .get(format!("{url}/{}", snapshot.result.name))
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.unwrap() {
                assert!(
                    bytes.len() + chunk.len() <= 8 * 1024 * 1024,
                    "bounded synthetic snapshot"
                );
                bytes.extend(chunk);
            }
            collections.push((collection, bytes));
        }
        Backup { collections }
    }

    pub(in super::super) async fn restore(&self, backup: Backup) {
        for command in ["DROP DATABASE mash", "CREATE DATABASE mash"] {
            let result = docker(&[
                "exec",
                &self.postgres.name,
                "psql",
                "-U",
                "postgres",
                "-d",
                "postgres",
                "-v",
                "ON_ERROR_STOP=1",
                "-c",
                command,
            ]);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        self.sql("CREATE EXTENSION IF NOT EXISTS timescaledb VERSION '2.32.2'; SELECT timescaledb_pre_restore();");
        let restored = docker(&[
            "exec",
            &self.postgres.name,
            "pg_restore",
            "-U",
            "postgres",
            "-d",
            "mash",
            "--exit-on-error",
            "/var/lib/postgresql/data/fixture.dump",
        ]);
        assert!(
            restored.status.success(),
            "{}",
            String::from_utf8_lossy(&restored.stderr)
        );
        self.sql("SELECT timescaledb_post_restore();");
        self.assert_compressed_history(false);
        let client = client();
        for (collection, bytes) in backup.collections {
            let url = format!("{}/collections/{collection}", self.endpoints().qdrant);
            client
                .delete(&url)
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
            // These bounded synthetic fixtures avoid a production multipart dependency.
            let boundary = "mash-snapshot-fixture";
            let mut body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"snapshot\"; filename=\"backup.snapshot\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
            body.extend(bytes);
            body.extend(format!("\r\n--{boundary}--\r\n").bytes());
            client
                .post(format!(
                    "{url}/snapshots/upload?priority=snapshot&wait=true"
                ))
                .header(
                    "content-type",
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(body)
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
        }
    }
}
