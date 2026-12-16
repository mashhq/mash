//! A database of its own for one test, removed when the test ends either way.
use super::super::*;
use futures_util::FutureExt;
use sqlx::AssertSqlSafe;
use std::panic::AssertUnwindSafe;

pub(in crate::history) struct Scratch {
    pub(in crate::history) name: String,
    /// The owner's address of this database, as `HistoryStore::open` takes it.
    pub(in crate::history) url: String,
    /// The administrator's session in this database.
    pub(in crate::history) administrator: PgPool,
    owner: PgConnectOptions,
}

impl Scratch {
    /// Create an empty database owned by the login of `owner_url`, run `body`
    /// against it and drop it, also when `body` panics.
    pub(in crate::history) async fn run(
        prefix: &str,
        owner_url: &str,
        admin_url: &str,
        body: impl AsyncFnOnce(&Scratch),
    ) {
        let owner = connection_options(owner_url).unwrap();
        let admin = connection_options(admin_url).unwrap();
        let server = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(admin.clone())
            .await
            .unwrap();
        let name = format!("{prefix}_{}", &token().unwrap()[..24]);
        let role: String = sqlx::query_scalar("SELECT quote_ident($1)")
            .bind(owner.get_username())
            .fetch_one(&server)
            .await
            .unwrap();
        sqlx::query(AssertSqlSafe(format!(
            "CREATE DATABASE {name} OWNER {role} TEMPLATE template0"
        )))
        .execute(&server)
        .await
        .unwrap();
        let mut url = reqwest::Url::parse(owner_url).unwrap();
        url.set_path(&name);
        let scratch = Self {
            url: url.into(),
            administrator: PgPoolOptions::new()
                .max_connections(2)
                .connect_with(admin.database(&name))
                .await
                .unwrap(),
            owner: owner.database(&name),
            name,
        };
        let outcome = AssertUnwindSafe(body(&scratch)).catch_unwind().await;
        scratch.administrator.close().await;
        sqlx::query(AssertSqlSafe(format!(
            "DROP DATABASE {} WITH (FORCE)",
            scratch.name
        )))
        .execute(&server)
        .await
        .unwrap();
        server.close().await;
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    }

    /// A pool of the owner's whose connections advertise `schema` to the
    /// writer guard, as a build with that embedded schema does.
    pub(in crate::history) async fn writer(&self, schema: i64, connections: u32) -> PgPool {
        PgPoolOptions::new()
            .max_connections(connections)
            .after_connect(move |connection, _| {
                Box::pin(async move {
                    sqlx::query("SELECT set_config('mash.writer_schema',$1,false)")
                        .bind(schema.to_string())
                        .execute(connection)
                        .await?;
                    Ok(())
                })
            })
            .connect_with(self.owner.clone())
            .await
            .unwrap()
    }

    /// Everything in the database that a start could change: its schemas, each
    /// relation with the file that stores it, each routine's body, and the
    /// migration ledger's rows with the transactions that wrote them.
    pub(in crate::history) async fn snapshot(&self) -> serde_json::Value {
        let ledger: bool =
            sqlx::query_scalar("SELECT to_regclass('public._sqlx_migrations') IS NOT NULL")
                .fetch_one(&self.administrator)
                .await
                .unwrap();
        let rows: Option<serde_json::Value> = if ledger {
            sqlx::query_scalar(
                "SELECT jsonb_agg(to_jsonb(l)||jsonb_build_object('xmin',l.xmin::text,
                     'ctid',l.ctid::text) ORDER BY version) FROM public._sqlx_migrations l",
            )
            .fetch_one(&self.administrator)
            .await
            .unwrap()
        } else {
            None
        };
        let catalog: serde_json::Value = sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'schemas',(SELECT jsonb_agg(nspname ORDER BY nspname) FROM pg_namespace
                           WHERE nspname !~ '^pg_' AND nspname<>'information_schema'),
                'relations',(SELECT jsonb_agg(jsonb_build_array(n.nspname,c.relname,
                                 c.relkind::text,c.relfilenode::text)
                                 ORDER BY n.nspname,c.relname)
                             FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
                             WHERE n.nspname !~ '^pg_' AND n.nspname<>'information_schema'),
                'routines',(SELECT jsonb_agg(jsonb_build_array(p.oid::regprocedure::text,
                                md5(p.prosrc)) ORDER BY p.oid::regprocedure::text)
                            FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
                            WHERE n.nspname !~ '^pg_' AND n.nspname<>'information_schema'))",
        )
        .fetch_one(&self.administrator)
        .await
        .unwrap();
        serde_json::json!({"catalog": catalog, "ledger": rows})
    }

    /// The restricted reader's address of this database.
    pub(in crate::history) fn reader_url(&self) -> String {
        let mut url =
            reqwest::Url::parse(&std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap())
                .unwrap();
        url.set_path(&self.name);
        url.into()
    }
}
