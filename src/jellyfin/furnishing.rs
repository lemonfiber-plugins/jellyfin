//! A library for each media type the stack files that Jellyfin takes, added where its folder
//! exists and no library reads it, and none Jellyfin already holds renamed, re-pointed or
//! removed.
//!
//! No library is added with a look of its own. One look follows the last of them, and each
//! time this is asked, a library no look covers is looked over.

use async_trait::async_trait;
use lemonfiber_ports::http::Method;
use lemonfiber_ports::service::{Failure, FiledAt, Furnished, Furnishing};
use serde::Deserialize;

use super::Jellyfin;
use lemonfiber_adapter_kit::endpoint::form_encoded;

const LIBRARIES: &str = "/Library/VirtualFolders";

const VALIDATE_PATH: &str = "/Environment/ValidatePath";

const NOT_THERE: u16 = 404;

/// How Jellyfin makes a library of one media type: its name and collection type.
struct Kind {
    media_type: &'static str,
    name: &'static str,
    collection: &'static str,
}

const TAKEN: [Kind; 2] = [
    Kind {
        media_type: "movies",
        name: "Movies",
        collection: "movies",
    },
    Kind {
        media_type: "tv",
        name: "Shows",
        collection: "tvshows",
    },
];

#[derive(Deserialize)]
struct Library {
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "Locations", default)]
    locations: Vec<String>,
    #[serde(rename = "ItemId")]
    id: Option<String>,
}

impl Library {
    fn reads(&self, folder: &str) -> bool {
        self.locations
            .iter()
            .any(|location| location.trim_end_matches('/') == folder.trim_end_matches('/'))
    }
}

fn reads(libraries: &[Library], folder: &str) -> bool {
    libraries.iter().any(|library| library.reads(folder))
}

fn named(libraries: &[Library], name: &str) -> bool {
    libraries
        .iter()
        .any(|library| library.name.eq_ignore_ascii_case(name))
}

impl Jellyfin {
    async fn libraries(&self) -> Result<Vec<Library>, Failure> {
        let response = self.as_admin(Method::Get, LIBRARIES, None).await?;
        self.endpoint()
            .decode(&response, "the libraries Jellyfin holds could not be read")
    }

    /// Whether `folder` is a directory Jellyfin can read.
    async fn exists(&self, folder: &str) -> Result<bool, Failure> {
        let body =
            serde_json::json!({ "Path": folder, "ValidateWritable": false, "IsFile": false });
        let response = self
            .as_admin(Method::Post, VALIDATE_PATH, Some(body.to_string()))
            .await?;
        if response.status == NOT_THERE {
            return Ok(false);
        }
        self.endpoint().expect_success(&response).map(|()| true)
    }

    /// Add each library in `adding`, no look running meanwhile.
    async fn all_added(&self, adding: &[(&Kind, &FiledAt)]) -> Result<(), Failure> {
        if adding.is_empty() {
            return Ok(());
        }
        self.stand_still().await?;
        for (kind, one) in adding {
            self.added(kind, &one.folder).await?;
        }
        Ok(())
    }

    /// Have every library reading a folder in `filed` looked over that no look covers.
    async fn all_looked_over(&self, filed: &[FiledAt]) -> Result<(), Failure> {
        let libraries = self.libraries().await?;
        let ids = libraries
            .iter()
            .filter(|library| filed.iter().any(|one| library.reads(&one.folder)))
            .map(|library| library.id.as_deref())
            .collect::<Option<Vec<&str>>>()
            .ok_or_else(|| {
                self.endpoint()
                    .refused_itself("Jellyfin names a library without its id")
            })?;
        if ids.is_empty() {
            return Ok(());
        }
        self.looked_over_since(&ids).await
    }

    /// Add a library of `kind` reading `folder`.
    async fn added(&self, kind: &Kind, folder: &str) -> Result<(), Failure> {
        let asked = form_encoded(&[
            ("name", kind.name),
            ("collectionType", kind.collection),
            ("paths", folder),
            ("refreshLibrary", "false"),
        ]);
        let body = serde_json::json!({ "LibraryOptions": { "EnableRealtimeMonitor": true } });
        let response = self
            .as_admin(
                Method::Post,
                &format!("{LIBRARIES}?{asked}"),
                Some(body.to_string()),
            )
            .await?;
        self.endpoint().expect_success(&response)
    }
}

#[async_trait]
impl Furnishing for Jellyfin {
    async fn furnish(&self, filed: &[FiledAt]) -> Result<Vec<Furnished>, Failure> {
        let libraries = self.libraries().await?;
        let mut adding: Vec<(&Kind, &FiledAt)> = Vec::new();
        let mut held = Vec::with_capacity(filed.len());
        for one in filed {
            let kind = TAKEN.iter().find(|kind| kind.media_type == one.media_type);
            held.push(match kind {
                None => false,
                Some(_) if reads(&libraries, &one.folder) => true,
                Some(kind) if named(&libraries, kind.name) => false,
                Some(kind) => {
                    let there = self.exists(&one.folder).await?;
                    if there {
                        adding.push((kind, one));
                    }
                    there
                }
            });
        }
        let added = self.all_added(&adding).await;
        let looked = self.all_looked_over(filed).await;
        added?;
        looked?;
        Ok(filed
            .iter()
            .zip(held)
            .map(|(one, held)| Furnished {
                media_type: one.media_type.clone(),
                held,
            })
            .collect())
    }
}
