//! What a model service charges, when it lists its prices with its models
//! as `OpenRouter` does: dollars per prompt and per completion token, and
//! per prompt token read from its cache where it lists that; and whether
//! the model takes a `reasoning` parameter, where the listing says which
//! parameters it takes. Read once an hour at most, bounded; a service that
//! lists none gives an estimate in tokens alone.
use serde::Deserialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Bytes of a model listing that are read.
const MAX_LISTING: usize = 8 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(10);

/// US dollars per token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pricing {
    pub prompt: f64,
    pub completion: f64,
    /// A prompt token the service read from its prompt cache, where the
    /// listing gives that price (`input_cache_read`); else such a token is
    /// counted at the prompt price.
    pub cached_read: Option<f64>,
}

impl Pricing {
    pub fn cost(self, input: u64, output: u64) -> f64 {
        self.cost_cached(input, 0, output)
    }

    /// The cost of `input` prompt tokens, `cached` of which were read from
    /// the service's prompt cache, and `output` completion tokens.
    pub fn cost_cached(self, input: u64, cached: u64, output: u64) -> f64 {
        let cached = cached.min(input);
        #[expect(clippy::cast_precision_loss, reason = "an approximate cost")]
        let cost = (input - cached) as f64 * self.prompt
            + cached as f64 * self.cached_read.unwrap_or(self.prompt)
            + output as f64 * self.completion;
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
    #[serde(default)]
    supported_parameters: Option<Vec<String>>,
}

/// What a listing says of one model: its prices, and whether it takes a
/// `reasoning` parameter (`None` where the listing does not say).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Model {
    pub pricing: Option<Pricing>,
    pub reasoning: Option<bool>,
}

#[derive(Deserialize)]
struct Prices {
    prompt: String,
    completion: String,
    #[serde(default)]
    input_cache_read: Option<ListedPrice>,
}

/// A price the listing may give in another form than text, which is then
/// taken as not given rather than spoiling the listing.
#[derive(Deserialize)]
#[serde(untagged)]
enum ListedPrice {
    Text(String),
    Other(serde::de::IgnoredAny),
}

/// The configured model's prices in a listing's body.
pub fn listed(body: &[u8], model: &str) -> Option<Pricing> {
    described(body, model).pricing
}

/// What a listing's body says of the configured model.
pub fn described(body: &[u8], model: &str) -> Model {
    let Some(found) = serde_json::from_slice::<Listing>(body)
        .ok()
        .and_then(|listing| listing.data.into_iter().find(|listed| listed.id == model))
    else {
        return Model::default();
    };
    Model {
        reasoning: found
            .supported_parameters
            .map(|taken| taken.iter().any(|name| name == "reasoning")),
        pricing: found.pricing.and_then(prices),
    }
}

fn prices(prices: Prices) -> Option<Pricing> {
    let price = |text: &str| {
        text.parse::<f64>()
            .ok()
            .filter(|value| value.is_finite() && *value >= 0.0 && *value < 1.0)
    };
    Some(Pricing {
        prompt: price(&prices.prompt)?,
        completion: price(&prices.completion)?,
        cached_read: prices.input_cache_read.and_then(|listed| match listed {
            ListedPrice::Text(text) => price(&text),
            ListedPrice::Other(_) => None,
        }),
    })
}

/// How long a listing read is used.
const KEPT: Duration = Duration::from_secs(3600);

type Cached = (String, String, Instant, Model);
static PRICES: Mutex<Vec<Cached>> = Mutex::new(Vec::new());

/// The model's prices, from a listing read within the hour when there is
/// one; nothing when the service lists none.
pub async fn cached(base_url: &str, token: &str, model: &str) -> Option<Pricing> {
    model_listed(base_url, token, model).await.pricing
}

/// What the service's listing says of the model, read within the hour.
pub async fn model_listed(base_url: &str, token: &str, model: &str) -> Model {
    let found = PRICES.lock().ok().and_then(|prices| {
        prices
            .iter()
            .find(|(url, name, at, _)| url == base_url && name == model && at.elapsed() < KEPT)
            .map(|(_, _, _, price)| *price)
    });
    if let Some(price) = found {
        return price;
    }
    let price = fetch(base_url, token, model).await;
    if let Ok(mut prices) = PRICES.lock() {
        prices
            .retain(|(url, name, at, _)| (url != base_url || name != model) && at.elapsed() < KEPT);
        prices.push((base_url.to_owned(), model.to_owned(), Instant::now(), price));
    }
    price
}

/// Ask the service for its listing, once; nothing when it has none.
pub async fn fetch(base_url: &str, token: &str, model: &str) -> Model {
    fetched(base_url, token, model).await.unwrap_or_default()
}

async fn fetched(base_url: &str, token: &str, model: &str) -> Option<Model> {
    let client = super::CLIENT.as_ref().ok()?;
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let request = client.get(&url).bearer_auth(token);
    let mut response = super::gateway::stamp(request, &url)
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
    Some(described(&body, model))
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

    #[test]
    fn a_listing_says_whether_the_model_takes_reasoning_where_it_lists_parameters() {
        let body = br#"{"data":[
            {"id":"a/thinks","supported_parameters":["max_tokens","reasoning","response_format"]},
            {"id":"a/plain","supported_parameters":["max_tokens","response_format"]},
            {"id":"a/unsaid"}]}"#;
        assert_eq!(described(body, "a/thinks").reasoning, Some(true));
        assert_eq!(described(body, "a/plain").reasoning, Some(false));
        assert_eq!(described(body, "a/unsaid").reasoning, None);
        assert_eq!(described(body, "missing"), Model::default());
    }

    #[test]
    fn a_listed_cached_read_price_prices_cached_prompt_tokens() {
        let body = br#"{"data":[
            {"id":"a/b","pricing":{"prompt":"0.000001","completion":"0.000004","input_cache_read":"0.0000001"}},
            {"id":"c/d","pricing":{"prompt":"0.000001","completion":"0.000004","input_cache_read":"free"}},
            {"id":"e/f","pricing":{"prompt":"0.000001","completion":"0.000004","input_cache_read":7}}]}"#;
        let price = listed(body, "a/b").unwrap();
        assert_eq!(price.cached_read, Some(0.000_000_1));
        // 200,000 uncached at $1/M, 800,000 cached at $0.10/M, 100,000 out at $4/M.
        assert!((price.cost_cached(1_000_000, 800_000, 100_000) - 0.68).abs() < 1e-9);
        assert!((price.cost(1_000_000, 100_000) - 1.4).abs() < 1e-9);
        // More cached tokens than prompt tokens count as all of them cached.
        assert!((price.cost_cached(1_000, 5_000, 0) - 0.0001).abs() < 1e-9);
        for unpriced in ["c/d", "e/f"] {
            let price = listed(body, unpriced).unwrap();
            assert_eq!(price.cached_read, None);
            assert!((price.cost_cached(1_000_000, 800_000, 0) - 1.0).abs() < 1e-9);
        }
    }
}
