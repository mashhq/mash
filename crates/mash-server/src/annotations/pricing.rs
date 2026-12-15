//! What the annotation service charges, when it lists its prices with its
//! models as `OpenRouter` does: dollars per prompt and per completion token.
//! Read once an hour at most, bounded; a service that lists none gives an
//! estimate in tokens alone.
use mash_app::shared::server::configuration::Annotation;
use serde::Deserialize;
use std::time::Duration;

/// Bytes of a model listing that are read.
const MAX_LISTING: usize = 8 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(10);

/// US dollars per token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pricing {
    pub(crate) prompt: f64,
    pub(crate) completion: f64,
}

impl Pricing {
    pub(crate) fn cost(self, input: u64, output: u64) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "an approximate cost")]
        let cost = input as f64 * self.prompt + output as f64 * self.completion;
        (cost * 10_000.0).round() / 10_000.0
    }
}

#[derive(Deserialize)]
struct Listing {
    data: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    #[serde(default)]
    pricing: Option<Prices>,
}

#[derive(Deserialize)]
struct Prices {
    prompt: String,
    completion: String,
}

/// The configured model's prices in a listing's body.
pub(crate) fn listed(body: &[u8], model: &str) -> Option<Pricing> {
    let listing: Listing = serde_json::from_slice(body).ok()?;
    let prices = listing
        .data
        .into_iter()
        .find(|listed| listed.id == model)?
        .pricing?;
    let price = |text: &str| {
        text.parse::<f64>()
            .ok()
            .filter(|value| value.is_finite() && *value >= 0.0 && *value < 1.0)
    };
    Some(Pricing {
        prompt: price(&prices.prompt)?,
        completion: price(&prices.completion)?,
    })
}

/// Ask the service for its listing, once; nothing when it has none.
pub(crate) async fn fetch(config: &Annotation, token: &str) -> Option<Pricing> {
    let client = mash_app::model::CLIENT.as_ref().ok()?;
    let url = format!("{}/models", config.base_url.trim_end_matches('/'));
    let mut response = client
        .get(url)
        .bearer_auth(token)
        .timeout(DEADLINE)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        if body.len() + chunk.len() > MAX_LISTING {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    listed(&body, &config.model)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listed_price_is_read_and_anything_else_is_not() {
        let body = br#"{"data":[{"id":"a/b","pricing":{"prompt":"0.0000003","completion":"0.0000025"}},{"id":"c/d"}]}"#;
        let price = listed(body, "a/b").unwrap();
        assert!((price.cost(1_000_000, 100_000) - 0.55).abs() < 1e-9);
        assert_eq!(listed(body, "c/d"), None);
        assert_eq!(listed(body, "missing"), None);
        assert_eq!(
            listed(
                br#"{"data":[{"id":"a/b","pricing":{"prompt":"-1","completion":"0"}}]}"#,
                "a/b"
            ),
            None
        );
        assert_eq!(listed(b"not json", "a/b"), None);
    }
}
