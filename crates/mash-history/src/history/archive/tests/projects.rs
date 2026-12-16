use super::super::format::{Frame, Writer};
use super::*;
use crate::projects::{Change, Identifier};

async fn rows(store: &HistoryStore, group: &str) -> (Vec<(String, Option<String>)>, Vec<String>) {
    let described =
        sqlx::query_as("SELECT key,name FROM mash.projects WHERE group_id=$1 ORDER BY key")
            .bind(group)
            .fetch_all(&store.pool)
            .await
            .unwrap();
    let aliases = sqlx::query_scalar(
        "SELECT kind||' '||node_id||' '||value||' -> '||project_key||' '||source FROM mash.project_aliases WHERE group_id=$1 ORDER BY 1",
    )
    .bind(group)
    .fetch_all(&store.pool)
    .await
    .unwrap();
    (described, aliases)
}

/// A machine's archive carries the group's projects that name addresses and
/// that machine's folders, and the import makes those folders the
/// destination machine's. An archive of the earlier format, without them,
/// still imports.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one archive is followed from export through two imports"
)]
async fn postgres_archive_carries_projects_and_aliases_to_another_group() {
    let (store, source, _, dir) = fixture().await;
    populate(&store, &source).await;
    sqlx::query("UPDATE mash.chats SET main_project=$3 WHERE group_id=$1 AND node_id=$2")
        .bind(&source.group_id)
        .bind(&source.node_id)
        .bind(b"/src/atlas".as_slice())
        .execute(&store.pool)
        .await
        .unwrap();
    let folder = |node: &str, path: &str| Identifier::Folder {
        node_id: node.into(),
        path: path.into(),
    };
    let address = |address: &str| Identifier::Repository {
        address: address.into(),
    };
    for change in [
        Change::Join {
            identifier: address("sam/atlas"),
            project: address("atlas/atlas"),
        },
        Change::Join {
            identifier: folder("source", "/tmp/scratch"),
            project: address("atlas/atlas"),
        },
        // Another machine's folder is not this machine's to carry.
        Change::Join {
            identifier: folder("elsewhere", "/x"),
            project: address("atlas/atlas"),
        },
        Change::Describe {
            project: address("atlas/atlas"),
            name: Some("Atlas".into()),
            colour: Some(crate::projects::Colour::Chart2),
            icon: None,
        },
        Change::Describe {
            project: folder("source", "/src/notes"),
            name: Some("Notes".into()),
            colour: None,
            icon: None,
        },
    ] {
        store.change_project(&source, &change).await.unwrap();
    }
    let path = dir.path().join("projects.ndjson");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    assert_eq!(manifest.format_version, 2);

    let elsewhere = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "target".into(),
        ..source.clone()
    };
    store.admit(&elsewhere).await.unwrap();
    store
        .import_archive(
            &elsewhere,
            &protocol::Import {
                operation_id: "restore".into(),
                digest: manifest.digest,
            },
            &path,
        )
        .await
        .unwrap();
    let (described, aliases) = rows(&store, &elsewhere.group_id).await;
    assert_eq!(
        described,
        [
            (
                "github.com/atlas/atlas".to_owned(),
                Some("Atlas".to_owned())
            ),
            ("target:/src/notes".to_owned(), Some("Notes".to_owned())),
        ]
    );
    assert_eq!(
        aliases,
        [
            "folder target /tmp/scratch -> github.com/atlas/atlas confirmed",
            "repository  github.com/sam/atlas -> github.com/atlas/atlas confirmed",
        ]
    );
    let main: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT main_project FROM mash.chats WHERE group_id=$1 AND node_id=$2")
            .bind(&elsewhere.group_id)
            .bind(&elsewhere.node_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(main.as_deref(), Some(b"/src/atlas".as_slice()));
    // Resolution is derived again for the destination machine, including
    // project frames restored after the chats. The lookup is not archived.
    let restored: Vec<(String, Vec<u8>, String, String)> = sqlx::query_as(
        "SELECT kind,value,project_key,project_name FROM mash.project_lookup WHERE group_id=$1 AND node_id=$2 ORDER BY kind,value",
    ).bind(&elsewhere.group_id).bind(&elsewhere.node_id).fetch_all(&store.pool).await.unwrap();
    let exported: Vec<(String, Vec<u8>, String, String)> = sqlx::query_as(
        "SELECT kind,value,replace(project_key,'source:','target:'),project_name FROM mash.project_lookup WHERE group_id=$1 AND node_id=$2 ORDER BY kind,value",
    ).bind(&source.group_id).bind(&source.node_id).fetch_all(&store.pool).await.unwrap();
    assert_ne!(restored, Vec::new());
    assert_eq!(restored, exported);

    // The same archive written as format 1, which had no projects and no
    // main checkouts, imports into a fresh group with neither.
    let original = tokio::fs::read_to_string(&path).await.unwrap();
    assert!(!original.contains("project_lookup"));
    let earlier = dir.path().join("format-1.ndjson");
    let mut writer = Writer::new(tokio::fs::File::create(&earlier).await.unwrap());
    for line in original.lines() {
        let mut frame: Frame = serde_json::from_str(line).unwrap();
        match &mut frame {
            Frame::End { .. } | Frame::Project { .. } | Frame::ProjectAlias { .. } => continue,
            Frame::Header(header) => header.format_version = 1,
            Frame::Chat { main_project, .. } => *main_project = None,
            _ => {}
        }
        writer.write(&frame).await.unwrap();
    }
    let manifest = writer.finish().await.unwrap();
    let fresh = Identity {
        group_id: crate::history::token().unwrap(),
        ..elsewhere.clone()
    };
    store.admit(&fresh).await.unwrap();
    let receipt = store
        .import_archive(
            &fresh,
            &protocol::Import {
                operation_id: "restore-1".into(),
                digest: manifest.digest,
            },
            &earlier,
        )
        .await
        .unwrap();
    assert_eq!(receipt.chats, 1);
    assert_eq!(
        rows(&store, &fresh.group_id).await,
        (Vec::new(), Vec::new())
    );
    for identity in [&fresh, &elsewhere] {
        clean(&store, identity).await;
    }
    clean(&store, &source).await;
}
