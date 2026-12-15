//! Search by meaning for a service without containers. It is off unless the
//! service's settings file asks for it: `MASH_EMBEDDINGS=local` embeds on this
//! computer's processor, and `MASH_EMBEDDINGS=remote` sends batches to the
//! worker at `MASH_EMBEDDINGS_URL`, with its token in `MASH_EMBEDDING_TOKEN`.
//! Both need the models `mash models install` put in Mash's models directory.
//!
//! Changing it rebuilds the search documents from history once. The owner
//! asks the server for that rebuild on the server's first start after the
//! change only: a restart after a crash does not repeat it, because a rebuild
//! through a remote worker is paid for.
use super::super::files::setting;
use super::layout::Layout;
use crate::AppError;
use std::ffi::OsString;
use std::path::PathBuf;

pub(super) const EMBEDDING_TOKEN: &str = "MASH_EMBEDDING_TOKEN";

/// How the service builds its search documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Search {
    Words,
    Local {
        models: PathBuf,
    },
    Remote {
        models: PathBuf,
        url: String,
        token: String,
    },
}

impl Search {
    pub(super) fn from_settings(settings: &str) -> Result<Self, AppError> {
        let models = || {
            match setting(settings, "MASH_MODELS_DIR") {
            Some(path) => Ok(PathBuf::from(path)),
            None => crate::platform::mash_home()
                .map(|home| home.join("models"))
                .ok_or_else(|| {
                    AppError::configuration(
                        "Mash's home directory, which holds the search models, cannot be found. Set MASH_MODELS_DIR in the service's settings file.",
                    )
                }),
        }
        };
        match setting(settings, "MASH_EMBEDDINGS") {
            None | Some("off") => Ok(Self::Words),
            Some("local") => Ok(Self::Local { models: models()? }),
            Some("remote") => {
                let url = setting(settings, "MASH_EMBEDDINGS_URL")
                    .filter(|url| url.starts_with("https://"))
                    .ok_or_else(|| {
                        AppError::configuration(
                            "MASH_EMBEDDINGS=remote needs MASH_EMBEDDINGS_URL, the worker's https:// address, in the service's settings file.",
                        )
                    })?;
                let token = setting(settings, EMBEDDING_TOKEN).ok_or_else(|| {
                    AppError::configuration(format!(
                        "MASH_EMBEDDINGS=remote needs the worker's token as {EMBEDDING_TOKEN} in the service's settings file."
                    ))
                })?;
                Ok(Self::Remote {
                    models: models()?,
                    url: url.to_owned(),
                    token: token.to_owned(),
                })
            }
            Some(other) => Err(AppError::configuration(format!(
                "MASH_EMBEDDINGS in the service's settings file is `{other}`; use off, local or remote."
            ))),
        }
    }

    /// The server configuration's sections for this choice. The worker's
    /// token is named, never written.
    pub(super) fn toml(&self) -> String {
        const WORDS: &str = "[views.build]\nrepresentations = \"lexical-only\"\n";
        const MEANING: &str = "[views.build]\nrepresentations = \"lexical-and-dense\"\n";
        match self {
            Self::Words => WORDS.to_owned(),
            Self::Local { .. } => format!("{MEANING}\n[embeddings]\nbackend = \"local\"\n"),
            Self::Remote { url, .. } => format!(
                "{MEANING}\n[embeddings]\nbackend = \"remote\"\nurl = {}\ntoken_env = \"{EMBEDDING_TOKEN}\"\ntimeout_seconds = 120\n",
                toml::Value::String(url.clone())
            ),
        }
    }

    /// The server's arguments for this choice: where the models are. A
    /// service that searches by words is still given the models directory
    /// when it exists, since topics embed their phrases with the search
    /// model; it builds no search vectors with it.
    pub(super) fn arguments(&self, settings: &str, layout: &Layout) -> Vec<OsString> {
        let models = match self {
            Self::Words => Some(
                setting(settings, "MASH_MODELS_DIR").map_or_else(|| layout.models(), PathBuf::from),
            )
            .filter(|models| models.is_dir()),
            Self::Local { models } | Self::Remote { models, .. } => Some(models.clone()),
        };
        models.map_or_else(Vec::new, |models| {
            vec!["--models-dir".into(), models.into_os_string()]
        })
    }

    /// The worker's token, given to the server through its environment.
    pub(super) fn environment(&self) -> Option<(String, String)> {
        match self {
            Self::Remote { token, .. } => Some((EMBEDDING_TOKEN.to_owned(), token.clone())),
            Self::Words | Self::Local { .. } => None,
        }
    }
}

/// The arguments that make the server switch to `search` and rebuild its
/// search documents, when `search` differs from what the server was last
/// started with. The new choice is recorded before the server starts, so a
/// rebuild that stops is not started again by itself: remove the record and
/// start the service to ask for it again.
pub(super) fn activation(layout: &Layout, search: &Search) -> std::io::Result<Vec<OsString>> {
    let record = layout.search_applied();
    let wanted = search.toml();
    let applied = std::fs::read_to_string(&record).ok();
    if applied.as_deref() == Some(wanted.as_str()) {
        return Ok(Vec::new());
    }
    crate::platform::write_private(&record, &wanted, 0o600)?;
    // A service that has only ever searched words has nothing to switch.
    if applied.is_none() && *search == Search::Words {
        return Ok(Vec::new());
    }
    Ok(vec!["--activate-views".into(), "--replay-views".into()])
}

#[cfg(test)]
mod tests;
