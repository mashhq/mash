//! Background annotation in `status` and `doctor`: one line of where it
//! stands, its queue and its spend, read from the service when the group's
//! configuration opted in. A service that does not offer it, or does not
//! answer, adds nothing.
use crate::config::SharedConfig;
use crate::shared::protocol::annotations::background::{PausedBy, State, Status};
use serde::Serialize;

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct BackgroundAnnotation {
    pub(in crate::core) state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) paused_by: Option<PausedBy>,
    /// Why the service paused it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) reason: Option<String>,
    /// When a reached limit lets it go on (milliseconds since the epoch).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) resumes_at: Option<i64>,
    /// Chats being sent now, quiet chats left, and chats waiting to go quiet.
    pub(in crate::core) sending: usize,
    pub(in crate::core) ready: u64,
    pub(in crate::core) active: u64,
    /// Tokens spent today and this month (UTC), and their limits.
    pub(in crate::core) today_tokens: u64,
    pub(in crate::core) daily_token_limit: u64,
    pub(in crate::core) month_tokens: u64,
    pub(in crate::core) monthly_token_limit: u64,
    /// Approximate dollars this month, where the service lists its prices.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::core) month_cost_usd: Option<f64>,
    /// Whether any of it is estimated from listed prices rather than what
    /// the service said it charged.
    pub(in crate::core) month_cost_estimated: bool,
}

impl BackgroundAnnotation {
    fn of(status: Status) -> Option<Self> {
        if status.state == State::Off {
            return None;
        }
        let (today, month) = (status.today?, status.month?);
        Some(Self {
            state: status.state,
            paused_by: status.paused.as_ref().map(|pause| pause.by),
            reason: status.paused.and_then(|pause| pause.reason),
            resumes_at: status.resumes_at,
            sending: status.sending.len(),
            ready: status.ready,
            active: status.active,
            today_tokens: today.used(),
            daily_token_limit: today.limit,
            month_tokens: month.used(),
            monthly_token_limit: month.limit,
            month_cost_usd: month.cost_usd,
            month_cost_estimated: month.cost_estimated,
        })
    }

    /// The line `status` prints.
    pub(in crate::core) fn line(&self) -> String {
        let state = match (self.state, self.paused_by) {
            (State::Paused, Some(PausedBy::Service)) => format!(
                "paused by the service ({})",
                self.reason
                    .as_deref()
                    .unwrap_or("a failure every request would meet")
            ),
            (State::Paused, _) => "paused".to_owned(),
            (State::Unapproved, _) => "waiting for your approval of its estimate".to_owned(),
            (State::Limited, _) => "at its spend limit until it resets".to_owned(),
            (State::Working, _) => "working".to_owned(),
            (State::Waiting | State::Off, _) => "up to date".to_owned(),
        };
        let cost = self.month_cost_usd.map_or_else(String::new, |cost| {
            if self.month_cost_estimated {
                format!(" (about ${cost:.2}, estimated from listed prices)")
            } else {
                format!(" (${cost:.2} charged)")
            }
        });
        format!(
            "Background annotation: {state} · {} sending, {} quiet chats left, {} waiting to go quiet · today {} of {} tokens · this month {} of {}{cost}",
            self.sending,
            self.ready,
            self.active,
            self.today_tokens,
            self.daily_token_limit,
            self.month_tokens,
            self.monthly_token_limit
        )
    }
}

/// The group's background annotation, when the service offers it and it is on.
pub(super) async fn background(server: &SharedConfig) -> Option<BackgroundAnnotation> {
    let status = crate::shared::client::annotations::background(server)
        .await
        .ok()?;
    BackgroundAnnotation::of(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::protocol::annotations::background::{Pause, Spend};

    fn status(state: State) -> Status {
        let spend = |used, limit| Spend {
            input_tokens: used,
            output_tokens: 0,
            cost_usd: Some(0.5),
            cost_estimated: false,
            limit,
            cost_limit_usd: None,
        };
        Status {
            state,
            service: Some("models.example.com".into()),
            model: Some("example/model".into()),
            annotator_version: 2,
            idle_minutes: 60,
            approved: None,
            paused: None,
            resumes_at: None,
            sending: Vec::new(),
            ready: 4,
            active: 2,
            today: Some(spend(100, 1000)),
            month: Some(spend(900, 9000)),
            run: None,
            exclusions: Vec::new(),
        }
    }

    #[test]
    fn status_says_where_background_annotation_stands_and_nothing_when_off() {
        assert!(BackgroundAnnotation::of(status(State::Off)).is_none());
        let working = BackgroundAnnotation::of(status(State::Working)).unwrap();
        assert_eq!(
            working.line(),
            "Background annotation: working · 0 sending, 4 quiet chats left, 2 waiting to go quiet · today 100 of 1000 tokens · this month 900 of 9000 ($0.50 charged)"
        );
        let mut paused = status(State::Paused);
        paused.paused = Some(Pause {
            by: PausedBy::Service,
            reason: Some("The service refused the key.".into()),
            at: 1,
        });
        let paused = BackgroundAnnotation::of(paused).unwrap();
        assert!(
            paused
                .line()
                .contains("paused by the service (The service refused the key.)")
        );
    }
}
