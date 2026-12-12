//! Watch the statement and lock limits in force whenever a chat row of a
//! watched group is written or deleted, for tests that a whole chat's work
//! runs under the bulk limit rather than the pool's 30 seconds.
use crate::history::HistoryStore;

/// Start recording the limits of every chat write and delete in `group`.
/// The trigger stays in the disposable database: dropping it, or replacing
/// it on every call, would lock the chats table under concurrent tests.
pub(in crate::history) async fn watch(store: &HistoryStore, group: &str) {
    sqlx::raw_sql(
        "SELECT pg_advisory_xact_lock(81903);
         CREATE TABLE IF NOT EXISTS public.mash_test_limit_groups(group_id text PRIMARY KEY);
         CREATE TABLE IF NOT EXISTS public.mash_test_limits(group_id text NOT NULL,
             node_id text NOT NULL, operation text NOT NULL,
             statement_timeout text NOT NULL, lock_timeout text NOT NULL);
         CREATE OR REPLACE FUNCTION public.mash_test_limit() RETURNS trigger
         LANGUAGE plpgsql AS $$
         DECLARE row_group text; row_node text;
         BEGIN
             IF TG_OP = 'DELETE' THEN
                 row_group := OLD.group_id; row_node := OLD.node_id;
             ELSE
                 row_group := NEW.group_id; row_node := NEW.node_id;
             END IF;
             IF EXISTS (SELECT 1 FROM public.mash_test_limit_groups WHERE group_id = row_group) THEN
                 INSERT INTO public.mash_test_limits VALUES (row_group, row_node, TG_OP,
                     current_setting('statement_timeout'), current_setting('lock_timeout'));
             END IF;
             IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
             RETURN NEW;
         END $$;
         DO $$ BEGIN
             IF NOT EXISTS (SELECT 1 FROM pg_trigger WHERE tgname = 'mash_test_limit') THEN
                 CREATE TRIGGER mash_test_limit BEFORE INSERT OR DELETE ON mash.chats
                     FOR EACH ROW EXECUTE FUNCTION public.mash_test_limit();
             END IF;
         END $$;",
    )
    .execute(&store.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO public.mash_test_limit_groups VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(group)
        .execute(&store.pool)
        .await
        .unwrap();
}

/// The distinct limits `watch` recorded for `node`'s chat `operation`s
/// (`INSERT` or `DELETE`) in `group`.
pub(in crate::history) async fn limits(
    store: &HistoryStore,
    group: &str,
    node: &str,
    operation: &str,
) -> Vec<(String, String)> {
    sqlx::query_as(
        "SELECT DISTINCT statement_timeout,lock_timeout FROM public.mash_test_limits
         WHERE group_id=$1 AND node_id=$2 AND operation=$3 ORDER BY 1,2",
    )
    .bind(group)
    .bind(node)
    .bind(operation)
    .fetch_all(&store.pool)
    .await
    .unwrap()
}

/// The bulk limits a whole chat's work runs under.
pub(in crate::history) fn bulk() -> Vec<(String, String)> {
    vec![("10min".to_owned(), "30s".to_owned())]
}
