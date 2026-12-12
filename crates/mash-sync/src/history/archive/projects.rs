//! Projects in a machine's archive: the names the person gave and the
//! aliases that say what belongs to what. They belong to the group, so an
//! archive carries those that name only repository addresses and the
//! archived machine's own folders, and an import adds them to the group
//! beside what it already decided, which stays. A folder is written without
//! its machine and restored as the destination machine's, as its chats are.
use super::format::Frame;
use super::{format::Writer, invalid};
use crate::projects::{Colour, Key, Kind, Source, valid_name};
use crate::{AppError, history::database, shared::server::Identity};
use mash_model::topic_icon::TopicIcon;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

/// An address, or a folder of the archived machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Place {
    Repository { address: String },
    Folder { path: String },
}

impl Place {
    /// The place a stored key names, when it is an address or one of
    /// `node`'s folders.
    fn of(key: &Key, node: &str) -> Option<Self> {
        match key.kind {
            Kind::Repository => Some(Self::Repository {
                address: key.value.clone(),
            }),
            Kind::Folder if key.node == node => Some(Self::Folder {
                path: key.value.clone(),
            }),
            Kind::Folder => None,
        }
    }

    fn key(&self, node: &str) -> Result<Key, AppError> {
        match self {
            Self::Repository { address } => Key::repository(address),
            Self::Folder { path } => Key::folder(node, path),
        }
        .ok_or_else(|| invalid("invalid project address or folder"))
    }
}

type Described = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
    i64,
);
type Aliased = (String, String, String, String, String, i64);

pub(super) async fn export(
    connection: &mut PgConnection,
    identity: &Identity,
    writer: &mut Writer,
) -> Result<(), AppError> {
    let node = &identity.node_id;
    let described: Vec<Described> = sqlx::query_as("SELECT key,name,colour,icon,created_at,updated_at FROM mash.projects WHERE group_id=$1 ORDER BY key")
        .bind(&identity.group_id).fetch_all(&mut *connection).await.map_err(database)?;
    for (key, name, colour, icon, created_at, updated_at) in described {
        let Some(project) = Key::of_label(&key).and_then(|key| Place::of(&key, node)) else {
            continue;
        };
        writer
            .write(&Frame::Project {
                project,
                name,
                colour: colour.as_deref().and_then(Colour::parse),
                icon: icon
                    .and_then(|icon| serde_json::from_value::<TopicIcon>(icon.into()).ok())
                    .filter(|icon| icon.known()),
                created_at,
                updated_at,
            })
            .await?;
    }
    let aliases: Vec<Aliased> = sqlx::query_as("SELECT kind,node_id,value,project_key,source,created_at FROM mash.project_aliases WHERE group_id=$1 ORDER BY kind DESC,node_id,value")
        .bind(&identity.group_id).fetch_all(&mut *connection).await.map_err(database)?;
    for (kind, alias_node, value, project, source, created_at) in aliases {
        let Some(kind) = Kind::parse(&kind) else {
            continue;
        };
        let identifier = Place::of(
            &Key {
                kind,
                node: alias_node,
                value,
            },
            node,
        );
        let project = Key::of_label(&project).and_then(|key| Place::of(&key, node));
        if let (Some(identifier), Some(project)) = (identifier, project) {
            writer
                .write(&Frame::ProjectAlias {
                    identifier,
                    project,
                    source: Source::parse(&source),
                    created_at,
                })
                .await?;
        }
    }
    Ok(())
}

/// Add one archived project or alias to the group, unless the group
/// already says something about it.
pub(super) async fn import(
    connection: &mut PgConnection,
    identity: &Identity,
    frame: &Frame,
) -> Result<(), AppError> {
    let node = &identity.node_id;
    match frame {
        Frame::Project {
            project,
            name,
            colour,
            icon,
            created_at,
            updated_at,
        } => {
            let key = project.key(node)?;
            let name = name.as_deref().map(valid_name).transpose()?;
            TopicIcon::check(*icon, "icon")?;
            if name.is_none() && colour.is_none() && icon.is_none() {
                return Err(invalid("a described project has a name, colour or icon"));
            }
            sqlx::query("INSERT INTO mash.projects(group_id,key,name,colour,icon,created_at,updated_at) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING")
                .bind(&identity.group_id).bind(key.label()).bind(name).bind(colour.map(Colour::name)).bind(icon.map(TopicIcon::name)).bind(created_at).bind(updated_at)
                .execute(connection).await.map_err(database)?;
        }
        Frame::ProjectAlias {
            identifier,
            project,
            source,
            created_at,
        } => {
            let (key, project) = (identifier.key(node)?, project.key(node)?);
            sqlx::query("INSERT INTO mash.project_aliases(group_id,kind,node_id,value,project_key,source,created_at) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT DO NOTHING")
                .bind(&identity.group_id).bind(key.kind.name()).bind(&key.node).bind(&key.value).bind(project.label()).bind(source.name()).bind(created_at)
                .execute(connection).await.map_err(database)?;
        }
        _ => return Err(invalid("not a project row")),
    }
    Ok(())
}
