//! Explicit owner-only statistics diagnostic for disposable capacity fixtures.
use super::{AppError, HistoryStore, Json, database};
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub(super) enum Stage {
    AdmissionWait,
    SessionSetup,
    Provenance,
    MembersVectorsTimestamps,
    MetadataLabels,
    Generation,
    SelectedCount,
    SessionClose,
    AssemblyInclusive,
    CanonicalCertificate,
    StoredCertificate,
    JsonBound,
    FinalRevision,
    ParentMap,
    CentroidAccumulation,
    CentroidNormalization,
    MemberMapping,
}

pub(super) struct Timer {
    started: Instant,
    lap: Instant,
    enabled: bool,
    assembly: bool,
}

impl Timer {
    pub(super) fn new(assembly: bool) -> Self {
        let now = Instant::now();
        Self {
            started: now,
            lap: now,
            enabled: std::env::var("MASH_TOPIC_CAPACITY").as_deref() == Ok("bounded")
                && std::env::var_os("MASH_TOPIC_SQL_ARTIFACT").is_some(),
            assembly,
        }
    }

    pub(super) fn mark(&mut self, stage: Stage) {
        if self.enabled {
            eprintln!(
                "topic_read_timing scope=history assembly={} stage={stage:?} elapsed_us={} inclusive={}",
                self.assembly,
                self.lap.elapsed().as_micros(),
                matches!(stage, Stage::AssemblyInclusive)
            );
        }
        self.lap = Instant::now();
    }

    pub(super) fn finish(&self) {
        if self.enabled {
            eprintln!(
                "topic_read_timing scope=history assembly={} stage=Total elapsed_us={} inclusive=true",
                self.assembly,
                self.started.elapsed().as_micros()
            );
        }
    }
}

const STATS: &str = "SELECT jsonb_build_object(
    'relations',(SELECT jsonb_agg(jsonb_build_object('table',relname,'rows',reltuples,'pages',relpages))
        FROM pg_class WHERE relnamespace='mash'::regnamespace
        AND relname IN('message_analytics','chats','topic_dialogue','turns')),
    'columns',(SELECT jsonb_agg(jsonb_build_object('table',tablename,'column',attname,
        'distinct',n_distinct,'null_fraction',null_frac,'average_width',avg_width))
        FROM pg_stats WHERE schemaname='mash'
        AND tablename IN('message_analytics','chats','topic_dialogue','turns')))
";

impl HistoryStore {
    /// Refresh statistics only in an explicitly admitted disposable fixture.
    pub async fn analyze_dialogue_selection_fixture(&self) -> Result<serde_json::Value, AppError> {
        assert_eq!(std::env::var("MASH_TOPIC_CAPACITY").unwrap(), "bounded");
        let mut connection = self.pool.acquire().await.map_err(database)?;
        let name: String = sqlx::query_scalar("SELECT current_database()")
            .fetch_one(&mut *connection)
            .await
            .map_err(database)?;
        assert!(name.starts_with("mash_test_"));
        let mut transaction = sqlx::Connection::begin(&mut *connection)
            .await
            .map_err(database)?;
        sqlx::query("SET LOCAL statement_timeout='10s'")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let before: Json<serde_json::Value> = sqlx::query_scalar(STATS)
            .fetch_one(&mut *transaction)
            .await
            .map_err(database)?;
        for statement in [
            "ANALYZE mash.message_analytics",
            "ANALYZE mash.chats",
            "ANALYZE mash.topic_dialogue",
            "ANALYZE mash.turns",
        ] {
            sqlx::query(statement)
                .execute(&mut *transaction)
                .await
                .map_err(database)?;
        }
        let after: Json<serde_json::Value> = sqlx::query_scalar(STATS)
            .fetch_one(&mut *transaction)
            .await
            .map_err(database)?;
        transaction.commit().await.map_err(database)?;
        Ok(serde_json::json!({"before": before.0, "after": after.0}))
    }
}
