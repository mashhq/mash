//! One attempt per model request, including failures at the HTTP protocol level.
use std::{sync::LazyLock, time::Duration};

pub(crate) static CLIENT: LazyLock<Result<reqwest::Client, reqwest::Error>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(10))
        .build()
});
