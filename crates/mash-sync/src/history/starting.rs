//! Waiting for a PostgreSQL that is still starting. The service's containers
//! start together, so the server can be up before its database accepts
//! connections; a server that exited then would be reported as failed.
use super::{AppError, PgConnectOptions, database};
use sqlx::{ConnectOptions, Connection};
use std::time::Duration;

/// How long a starting server waits for its database to accept connections.
pub(super) const LIMIT: Duration = Duration::from_secs(60);
const PAUSE: Duration = Duration::from_millis(500);

/// Whether a connection failed because PostgreSQL is not accepting
/// connections yet: unreachable, or answering that it is starting up or
/// shutting down. Refused credentials and TLS failures are not waited on.
fn still_starting(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Io(_))
        || error
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code)
            .is_some_and(|code| matches!(&*code, "57P01" | "57P02" | "57P03"))
}

/// Return once PostgreSQL accepts a connection, or with the last failure
/// when it has not within `limit`.
pub(super) async fn accepting(options: &PgConnectOptions, limit: Duration) -> Result<(), AppError> {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        match options.connect().await {
            Ok(connection) => {
                // Closing is a courtesy; the pool opens its own connections.
                let _ = connection.close().await;
                return Ok(());
            }
            Err(error) if still_starting(&error) && tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(PAUSE).await;
            }
            Err(error) => return Err(database(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr as _;

    #[test]
    fn only_an_unreachable_or_starting_database_is_waited_for() {
        assert!(still_starting(&sqlx::Error::Io(std::io::Error::from(
            std::io::ErrorKind::ConnectionRefused
        ))));
        assert!(!still_starting(&sqlx::Error::Protocol("made up".into())));
        assert!(!still_starting(&sqlx::Error::PoolTimedOut));
    }

    #[tokio::test]
    async fn a_database_that_never_answers_fails_after_the_limit() {
        // A port that was free a moment ago refuses connections.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let options =
            PgConnectOptions::from_str(&format!("postgresql://you@127.0.0.1:{port}/mash")).unwrap();
        let began = std::time::Instant::now();
        let error = accepting(&options, Duration::from_millis(700))
            .await
            .unwrap_err();
        assert!(began.elapsed() >= Duration::from_millis(700));
        assert!(error.error.retryable);
    }
}
