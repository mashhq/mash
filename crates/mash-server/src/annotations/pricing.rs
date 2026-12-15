//! What the annotation service charges: the shared model client's reading
//! of the service's model listing.
use mash_app::shared::server::configuration::Annotation;

pub(crate) use mash_app::model::pricing::Pricing;

/// Ask the service for its listing, once; nothing when it has none.
pub(crate) async fn fetch(config: &Annotation, token: &str) -> Option<Pricing> {
    mash_app::model::pricing::fetch(&config.base_url, token, &config.model).await
}
