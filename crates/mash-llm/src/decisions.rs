//! Asking the configured decision service (`[decisions]`) whether a person
//! pushed back on the agent, one candidate prompt at a time.
//!
//! The key stays here. Requests are bounded: at most [`CONCURRENCY`] at
//! once, each within [`REQUEST_DEADLINE`], all within [`TOTAL_DEADLINE`].
//! Each candidate is sent once. On failure, return the scores already received
//! so the next explicit writing can send only the remaining candidates.
use futures_util::{StreamExt, stream};
use mash_model::AppError;
use mash_protocol::insights::reflection::{
    CandidatePrompt, Candidates, Context, FrictionUnmeasured, PromptScore, Pushback, Skipped,
};
use mash_search::config::Decisions;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[cfg(test)]
mod tests;

/// A prompt scored at least this pushes back (GitHub issue #256: F1 0.69).
pub const THRESHOLD: f64 = 0.5;
const CONCURRENCY: usize = 4;
const REQUEST_DEADLINE: Duration = Duration::from_secs(30);
const TOTAL_DEADLINE: Duration = Duration::from_mins(15);
const MAX_RESPONSE: usize = 64 * 1024;
const INSTRUCTIONS: &str = "A person is working with an AI coding agent. `agent_said` is the end of the agent's \
last message; `person_wrote` is the person's next message. Does the person push back \
on or correct the agent? Yes when the person rejects or disputes what the agent did, \
said or proposed; says the agent misunderstood (\"no, I meant...\"); points out that \
something the agent produced is wrong, broken, still failing, missing or not what was \
asked; repeats an instruction the agent ignored; or complains that the agent stopped, \
stalled or failed. No when the person makes a new request, continues or extends the \
work, approves or chooses an option, answers a question, supplies information, asks a \
neutral question, or changes their own plan without saying the agent got anything wrong.";
const YES: &str =
    "The person pushes back on, disputes or corrects the agent's work or understanding.";
const NO: &str = "A new request, continuation, approval, answer, information or neutral question.";

/// Why scoring stopped. The month is not written; the scores that arrived
/// first are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// 401 or 403: the key is wrong or revoked.
    Unauthorized,
    /// 402: the account needs credits.
    NoCredits,
    /// 429: too many requests.
    RateLimited,
    Status(u16),
    Timeout,
    Unreachable,
    Unreadable,
    TookTooLong,
}

impl From<Refusal> for AppError {
    fn from(refusal: Refusal) -> Self {
        let said = match refusal {
            Refusal::Unauthorized => {
                "The decision service refused its API key (401). Check [decisions] token_env and the key.".to_owned()
            }
            Refusal::NoCredits => {
                "The decision service needs more credits (402) before Mash can count friction.".to_owned()
            }
            Refusal::RateLimited => {
                "The decision service is limiting requests (429). Try again later.".to_owned()
            }
            Refusal::Status(code) => format!("The decision service answered {code}."),
            Refusal::Timeout => "The decision service did not answer in time.".to_owned(),
            Refusal::Unreachable => "Couldn’t reach the decision service.".to_owned(),
            Refusal::Unreadable => "The decision service sent an answer Mash could not read.".to_owned(),
            Refusal::TookTooLong => "Counting friction took longer than 15 minutes.".to_owned(),
        };
        AppError::model_unreachable(format!(
            "{said} Mashy did not write the month. The scores that arrived are kept, so trying again sends only the rest; remove [decisions] to write it without friction counts."
        ))
    }
}

/// Names the scorer: the service, model, question and threshold. A prompt's
/// kept score by this scorer is reused; prompts scored by another are scored
/// again.
pub fn scorer(decisions: &Decisions) -> String {
    let identity = serde_json::json!({
        "endpoint": decisions.endpoint(),
        "model": decisions.model,
        "question": Questions::new(),
        "threshold": THRESHOLD,
        "agent_said": "tail 300",
        "person_wrote": "opening 600",
    });
    let digest = blake3::hash(identity.to_string().as_bytes());
    format!("pushback-{}", &digest.to_hex()[..32])
}

#[derive(Serialize)]
struct Ask<'a> {
    model: &'a str,
    state: State<'a>,
    questions: Questions,
}

#[derive(Serialize)]
struct State<'a> {
    agent_said: &'a str,
    person_wrote: &'a str,
}

#[derive(Serialize)]
struct Questions {
    #[serde(rename = "person_pushes_back_on_agent")]
    pushes_back: Question,
}

#[derive(Serialize)]
struct Question {
    #[serde(rename = "type")]
    kind: &'static str,
    instructions: &'static str,
    criteria: Criteria,
}

#[derive(Serialize)]
struct Criteria {
    #[serde(rename = "true")]
    yes: &'static str,
    #[serde(rename = "false")]
    no: &'static str,
}

impl Questions {
    const fn new() -> Self {
        Self {
            pushes_back: Question {
                kind: "noul",
                instructions: INSTRUCTIONS,
                criteria: Criteria { yes: YES, no: NO },
            },
        }
    }
}

#[derive(Deserialize)]
struct Decided {
    answers: Answers,
    usage: Usage,
}

#[derive(Deserialize)]
struct Answers {
    #[serde(rename = "person_pushes_back_on_agent")]
    pushes_back: Answer,
}

#[derive(Deserialize)]
struct Answer {
    noul: f64,
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: u64,
}

/// The scores that came back, and why scoring stopped early if it did.
pub struct Scoring {
    pub pushback: Pushback,
    pub stopped: Option<Refusal>,
}

/// Score every candidate, or stop at the first refusal with the scores that
/// arrived before it. Nothing refused is asked again.
async fn score(
    endpoint: &str,
    token: &str,
    decisions: &Decisions,
    candidates: Vec<CandidatePrompt>,
    deadline: Duration,
) -> Scoring {
    let mut scored = Vec::new();
    let stopped = match crate::CLIENT.as_ref() {
        Ok(client) => {
            let asking = ask_all(
                client,
                (endpoint, token, &decisions.model),
                candidates,
                deadline,
                &mut scored,
            );
            tokio::time::timeout(TOTAL_DEADLINE, asking)
                .await
                .unwrap_or(Some(Refusal::TookTooLong))
        }
        Err(_) => Some(Refusal::Unreachable),
    };
    Scoring {
        pushback: Pushback {
            service: decisions.service,
            model: decisions.model.clone(),
            scorer: scorer(decisions),
            threshold: THRESHOLD,
            input_tokens: scored.iter().map(|(_, tokens)| tokens).sum(),
            scores: scored.into_iter().map(|(score, _)| score).collect(),
            skipped: None,
        },
        stopped,
    }
}

/// Ask for each candidate, a few at once, adding each answer to `scored`
/// as it arrives; the first refusal ends the asking and is returned.
async fn ask_all(
    client: &reqwest::Client,
    (endpoint, token, model): (&str, &str, &str),
    candidates: Vec<CandidatePrompt>,
    deadline: Duration,
    scored: &mut Vec<(PromptScore, u64)>,
) -> Option<Refusal> {
    let mut asked = stream::iter(candidates)
        .map(|candidate| ask(client, endpoint, token, model, candidate, deadline))
        .buffer_unordered(CONCURRENCY);
    while let Some(answer) = asked.next().await {
        match answer {
            Ok(score) => scored.push(score),
            Err(refusal) => return Some(refusal),
        }
    }
    None
}

/// One decision, with the input tokens it was billed for.
async fn ask(
    client: &reqwest::Client,
    endpoint: &str,
    token: &str,
    model: &str,
    candidate: CandidatePrompt,
    deadline: Duration,
) -> Result<(PromptScore, u64), Refusal> {
    let body = Ask {
        model,
        state: State {
            agent_said: &candidate.agent_said,
            person_wrote: &candidate.person_wrote,
        },
        questions: Questions::new(),
    };
    let response = client
        .post(endpoint)
        .bearer_auth(token)
        .timeout(deadline)
        .json(&body)
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                Refusal::Timeout
            } else {
                Refusal::Unreachable
            }
        })?;
    match response.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err(Refusal::Unauthorized),
        402 => return Err(Refusal::NoCredits),
        429 => return Err(Refusal::RateLimited),
        code => return Err(Refusal::Status(code)),
    }
    let bytes = read(response).await?;
    let decided: Decided = serde_json::from_slice(&bytes).map_err(|_| Refusal::Unreadable)?;
    let score = decided.answers.pushes_back.noul;
    if !(0.0..=1.0).contains(&score) {
        return Err(Refusal::Unreadable);
    }
    Ok((
        PromptScore {
            reference: candidate.reference,
            score,
            input: candidate.input,
        },
        decided.usage.input_tokens,
    ))
}

async fn read(mut response: reqwest::Response) -> Result<Vec<u8>, Refusal> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| {
        if error.is_timeout() {
            Refusal::Timeout
        } else {
            Refusal::Unreachable
        }
    })? {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err(Refusal::Unreadable);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub async fn score_missing(
    decisions: &Decisions,
    found: Candidates,
    scorer: String,
    endpoint: &str,
) -> Result<Scoring, AppError> {
    let over = found.prompts > u64::from(decisions.max_prompts_per_month);
    if over || found.candidates.is_empty() {
        return Ok(Scoring {
            pushback: Pushback {
                service: decisions.service,
                model: decisions.model.clone(),
                scorer,
                threshold: THRESHOLD,
                input_tokens: 0,
                scores: Vec::new(),
                skipped: over.then_some(Skipped::TooManyPrompts),
            },
            stopped: None,
        });
    }
    let token = decisions.token().ok_or_else(|| {
        AppError::configuration(format!(
            "Set the decision service's key in {} or remove [decisions] to write without friction counts.",
            decisions.token_env
        ))
    })?;
    Ok(score(
        endpoint,
        &token,
        decisions,
        found.candidates,
        REQUEST_DEADLINE,
    )
    .await)
}

/// Whether the facts count friction by `scorer`, or say the month had too
/// many prompts when it was skipped.
pub fn carries(context: &Context, scorer: &str, skipped: bool) -> bool {
    if skipped {
        return context.friction_unmeasured == Some(FrictionUnmeasured::TooManyPrompts);
    }
    context
        .friction
        .as_ref()
        .is_some_and(|friction| friction.scorer == scorer)
}
