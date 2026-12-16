//! Requests to the Mash service's model gateway: a model request from this
//! machine goes to `{service}/v1/assistant/{dialect}` with this machine's
//! credential, and the service sends it on with its own key. The gateway is
//! one of the service's routes, so a request to it names this build's
//! protocol and release as every request to the service does.
use crate::shared::protocol::assistant::Dialect;

/// Where the gateway's routes start, beneath the service's address.
const ROUTES: &str = "/v1/assistant/";

/// Whether `url` is one of the service's gateway routes.
pub fn is_gateway(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| url.path().starts_with(ROUTES))
}

/// The gateway's base for `dialect` at the service at `api_url`: requests go
/// to `chat/completions` and `models` beneath it.
pub fn base_url(api_url: &str, dialect: Dialect) -> String {
    format!(
        "{}{ROUTES}{}",
        api_url.trim_end_matches('/'),
        dialect.as_str()
    )
}

/// Whether `base_url` is the gateway's base for `OpenRouter`'s dialect.
pub(super) fn is_openrouter(base_url: &str) -> bool {
    reqwest::Url::parse(base_url).is_ok_and(|url| {
        url.path()
            .trim_end_matches('/')
            .ends_with("/v1/assistant/openrouter")
    })
}

/// `request` to `url`, naming this build's protocol and release when `url`
/// is a gateway route; unchanged otherwise.
pub fn stamp(request: reqwest::RequestBuilder, url: &str) -> reqwest::RequestBuilder {
    if is_gateway(url) {
        crate::shared::client::window::stamp(request)
    } else {
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gateway_routes_are_recognized_by_their_path_alone() {
        let base = base_url("http://127.0.0.1:8787/", Dialect::Openrouter);
        assert_eq!(base, "http://127.0.0.1:8787/v1/assistant/openrouter");
        assert!(is_gateway(&format!("{base}/chat/completions")));
        assert!(is_openrouter(&base) && is_openrouter(&format!("{base}/")));
        assert!(!is_openrouter(&base_url(
            "http://127.0.0.1:8787",
            Dialect::Openai
        )));
        assert!(!is_gateway("https://openrouter.ai/api/v1/chat/completions"));
        assert!(!is_gateway("https://example.com/v1/assistant"));
        assert!(!is_gateway("not a url"));
    }
}
