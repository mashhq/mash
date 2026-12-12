//! The person's decisions as changes to a [`Registry`]. Each returns what it
//! moved, which the service keeps so the inverse is exact.
use super::super::changes::{Change, Moved};
use super::super::{Identifier, Key, Reason, Source, valid_icon, valid_name};
use super::{Meta, Registry};
use crate::AppError;

/// What a decision did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The project it left: created, kept or restored.
    pub project: Option<String>,
    pub moved: Vec<Moved>,
}

impl Registry {
    /// Apply one decision. `merged` answers what the merge of a project
    /// moved, from the decisions the service kept.
    pub fn decide(
        &mut self,
        change: &Change,
        id: &mut dyn FnMut() -> String,
        merged: &dyn Fn(&str) -> Vec<Moved>,
    ) -> Result<Outcome, AppError> {
        match change {
            Change::Create { name, colour, icon } => {
                if let Some(icon) = icon {
                    valid_icon(icon)?;
                }
                let project = self.create(&valid_name(name)?, id);
                if let Some(meta) = self.projects.get_mut(&project) {
                    meta.named = true;
                    meta.colour = *colour;
                    meta.icon.clone_from(icon);
                    meta.styled = colour.is_some() || icon.is_some();
                }
                Ok(Outcome {
                    project: Some(project),
                    moved: Vec::new(),
                })
            }
            Change::Rename { project, name } => {
                let name = valid_name(name)?;
                let project = self.resolve(project)?;
                let meta = self.meta(&project)?;
                meta.name = name;
                meta.named = true;
                Ok(Outcome::of(project))
            }
            Change::Restyle {
                project,
                colour,
                icon,
            } => {
                if let Some(icon) = icon {
                    valid_icon(icon)?;
                }
                let project = self.resolve(project)?;
                let meta = self.meta(&project)?;
                meta.colour = *colour;
                meta.icon.clone_from(icon);
                meta.styled = true;
                Ok(Outcome::of(project))
            }
            Change::Attach {
                project,
                identifier,
            } => {
                let project = self.resolve(project)?;
                let key = identifier.key()?;
                self.exclusions.remove(&(key.clone(), project.clone()));
                let moved = if self.confirmed_in(&key, &project) {
                    Vec::new()
                } else {
                    vec![self.hold(&key, &project, Source::Confirmed, Reason::Person)]
                };
                Ok(Outcome {
                    project: Some(project),
                    moved,
                })
            }
            Change::Detach { identifier } => {
                let key = identifier.key()?;
                let Some(held) = self.identifiers.remove(&key) else {
                    return Ok(Outcome::default());
                };
                self.exclusions.insert((key, held.project.clone()));
                Ok(Outcome {
                    project: Some(held.project.clone()),
                    moved: vec![Moved {
                        identifier: identifier_of(identifier)?,
                        project: Some(held.project),
                        source: Some(held.source),
                        reason: Some(held.reason),
                    }],
                })
            }
            Change::Merge { from, into } => self.merge(from, into),
            Change::Restore { project } => self.restore(project, &merged(project)),
            Change::Split {
                project,
                identifiers,
                name,
            } => self.split(project, identifiers, name, id),
            Change::KeepSeparate { identifier, other } => {
                let (first, second) = (identifier.key()?, other.key()?);
                let (a, b) = (self.owned(&first), self.owned(&second));
                if let Some(project) = b {
                    self.exclusions.insert((first.clone(), project));
                }
                if let Some(project) = a {
                    self.exclusions.insert((second, project));
                }
                Ok(Outcome::default())
            }
            Change::AskAgain { identifier, other } => {
                let (first, second) = (identifier.key()?, other.key()?);
                self.exclusions
                    .retain(|(key, _)| *key != first && *key != second);
                Ok(Outcome::default())
            }
        }
    }

    fn meta(&mut self, project: &str) -> Result<&mut Meta, AppError> {
        self.projects
            .get_mut(project)
            .ok_or_else(|| AppError::usage(format!("no project {project}")))
    }

    fn owned(&self, key: &Key) -> Option<String> {
        self.project_of(key).map(str::to_owned)
    }

    fn confirmed_in(&self, key: &Key, project: &str) -> bool {
        self.identifiers
            .get(key)
            .is_some_and(|held| held.project == project && held.source == Source::Confirmed)
    }

    fn merge(&mut self, from: &str, into: &str) -> Result<Outcome, AppError> {
        let into = self.resolve(into)?;
        // Merging again a project already merged there changes nothing.
        let from = self.resolve(from)?;
        if from == into {
            return Ok(Outcome::of(into));
        }
        let mut moved = Vec::new();
        for (key, held) in &mut self.identifiers {
            if held.project == from {
                moved.push(Moved {
                    identifier: Identifier::from(key),
                    project: Some(from.clone()),
                    source: Some(held.source),
                    reason: Some(held.reason),
                });
                held.project.clone_from(&into);
            }
        }
        // Joined by the person: no earlier "not this project" stands between them.
        self.exclusions
            .retain(|(key, project)| !(*project == into && moved_holds(&moved, key)));
        self.meta(&from)?.merged_into = Some(into.clone());
        Ok(Outcome {
            project: Some(into),
            moved,
        })
    }

    fn restore(&mut self, project: &str, moved: &[Moved]) -> Result<Outcome, AppError> {
        let Some(into) = self
            .projects
            .get(project)
            .ok_or_else(|| AppError::usage(format!("no project {project}")))?
            .merged_into
            .clone()
        else {
            return Ok(Outcome::of(project.to_owned()));
        };
        let into = self.resolve(&into)?;
        let mut back = Vec::new();
        for item in moved {
            let key = item.identifier.key()?;
            // Only what is still where the merge put it returns.
            if self.project_of(&key) != Some(into.as_str()) {
                continue;
            }
            back.push(self.hold(
                &key,
                project,
                item.source.unwrap_or(Source::Detected),
                item.reason.unwrap_or(Reason::Unknown),
            ));
        }
        self.meta(project)?.merged_into = None;
        Ok(Outcome {
            project: Some(project.to_owned()),
            moved: back,
        })
    }

    fn split(
        &mut self,
        project: &str,
        identifiers: &[Identifier],
        name: &str,
        id: &mut dyn FnMut() -> String,
    ) -> Result<Outcome, AppError> {
        let name = valid_name(name)?;
        let project = self.resolve(project)?;
        let keys: Vec<Key> = identifiers
            .iter()
            .map(Identifier::key)
            .collect::<Result<_, _>>()?;
        if keys.is_empty()
            || keys
                .iter()
                .any(|key| self.project_of(key) != Some(project.as_str()))
        {
            return Err(AppError::usage(
                "split names one or more identifiers of the project",
            ));
        }
        let new = self.create(&name, id);
        self.meta(&new)?.named = true;
        let moved = keys
            .iter()
            .map(|key| self.hold(key, &new, Source::Confirmed, Reason::Person))
            .collect();
        Ok(Outcome {
            project: Some(new),
            moved,
        })
    }
}

impl Outcome {
    fn of(project: String) -> Self {
        Self {
            project: Some(project),
            moved: Vec::new(),
        }
    }
}

/// The identifier in the form answers show: its key.
fn identifier_of(identifier: &Identifier) -> Result<Identifier, AppError> {
    Ok(Identifier::from(&identifier.key()?))
}

fn moved_holds(moved: &[Moved], key: &Key) -> bool {
    moved
        .iter()
        .any(|item| item.identifier == Identifier::from(key))
}
