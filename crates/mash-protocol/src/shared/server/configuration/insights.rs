//! The settings that name this server's own Mash Insights runtime: where it
//! listens and, where other local programs can reach it too, the token it
//! asks of every request. Both are read from the environment.
use super::{Configuration, env_name};
use crate::AppError;

impl Configuration {
    /// An explicitly configured existing reports root; no filesystem changes.
    pub fn insights_reports_dir(&self) -> Result<Option<&std::path::Path>, AppError> {
        match self.insights_reports_dir.as_deref() {
            Some(path) if !path.is_absolute() => Err(AppError::configuration(
                "insights_reports_dir must be an absolute path",
            )),
            path => Ok(path),
        }
    }

    /// Where this server's Mash Insights runtime listens, when it has one.
    pub fn insights_url(&self) -> Result<Option<String>, AppError> {
        let Some(name) = &self.insights_url_env else {
            return Ok(None);
        };
        env_name(name)?;
        let url = std::env::var(name).map_err(|_| {
            AppError::configuration(format!("set {name} to the Mash Insights runtime's address"))
        })?;
        let url = url.trim_end_matches('/');
        if !(url.starts_with("http://") || url.starts_with("https://")) || url.contains('@') {
            return Err(AppError::configuration(format!(
                "{name} must be an http or https address without credentials"
            )));
        }
        Ok(Some(url.to_owned()))
    }

    /// The token this server's Mash Insights runtime asks for, when it asks.
    pub fn insights_token(&self) -> Result<Option<String>, AppError> {
        let Some(name) = &self.insights_token_env else {
            return Ok(None);
        };
        env_name(name)?;
        let token = std::env::var(name).map_err(|_| {
            AppError::configuration(format!("set {name} to the Mash Insights runtime's token"))
        })?;
        if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(AppError::configuration(format!(
                "{name} must be a token of visible ASCII characters"
            )));
        }
        Ok(Some(token))
    }
}

pub(super) fn validate(config: &Configuration) -> Result<(), AppError> {
    config.insights_reports_dir()?;
    for name in [&config.insights_url_env, &config.insights_token_env]
        .into_iter()
        .flatten()
    {
        env_name(name)?;
    }
    if config.insights_token_env.is_some() && config.insights_url_env.is_none() {
        return Err(AppError::configuration(
            "insights_token_env needs insights_url_env: a token is for a runtime",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(extra: &str) -> Configuration {
        toml::from_str(&format!(
            "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n{extra}"
        ))
        .unwrap()
    }

    #[test]
    fn reports_root_is_explicit_absolute_and_independent_of_python() {
        assert_eq!(parsed("").insights_reports_dir().unwrap(), None);
        let directory = std::env::temp_dir().join("mash-existing-reports");
        let encoded = toml::Value::String(directory.to_str().unwrap().to_owned());
        let config = parsed(&format!("insights_reports_dir={encoded}"));
        assert_eq!(
            config.insights_reports_dir().unwrap(),
            Some(directory.as_path())
        );
        assert!(validate(&config).is_ok());
        assert!(config.insights_url_env.is_none());
        for value in ["", "reports", "~/reports", "./reports"] {
            let config = parsed(&format!("insights_reports_dir='{value}'"));
            assert!(validate(&config).is_err(), "accepted {value:?}");
            assert!(config.insights_reports_dir().is_err());
        }
        assert!(toml::from_str::<Configuration>(
            "version=1\ndatabase_url_env='DB'\nanalytics_database_url_env='READ'\nnodes=[]\ninsights_reports_dir=12"
        ).is_err());
    }

    #[test]
    fn insights_token_is_optional_and_read_from_its_variable() {
        // The Compose stack: a runtime only the server reaches, and no token.
        let plain = parsed("insights_url_env='MASH_INSIGHTS_URL'");
        assert_eq!(plain.insights_token().unwrap(), None);
        assert!(validate(&plain).is_ok());
        assert_eq!(parsed("").insights_token().unwrap(), None);
        // `PATH` is set wherever tests run, and holds no spaces here or not:
        // either the token is its value or it is refused for its characters.
        let named = parsed("insights_url_env='MASH_INSIGHTS_URL'\ninsights_token_env='PATH'");
        assert!(validate(&named).is_ok());
        match named.insights_token() {
            Ok(token) => assert_eq!(token, std::env::var("PATH").ok()),
            Err(error) => assert!(error.error.message.contains("visible ASCII")),
        }
        let unset = parsed(
            "insights_url_env='MASH_INSIGHTS_URL'\ninsights_token_env='MASH_TEST_NOT_PRESENT'",
        );
        let error = unset.insights_token().unwrap_err();
        assert!(error.error.message.contains("set MASH_TEST_NOT_PRESENT"));
        let alone = parsed("insights_token_env='MASH_INSIGHTS_TOKEN'");
        assert!(
            validate(&alone)
                .unwrap_err()
                .error
                .message
                .contains("needs insights_url_env")
        );
        let odd = parsed("insights_url_env='MASH_INSIGHTS_URL'\ninsights_token_env='a b'");
        assert!(validate(&odd).is_err());
    }
}
