use std::collections::BTreeMap;

use async_trait::async_trait;

use super::item::EPISODE;
use super::{item_type, Jellyfin};
use lemonfiber_adapter_kit::endpoint::form_encoded;
use lemonfiber_ports::http::Method;
use lemonfiber_ports::media::Kind;
use lemonfiber_ports::service::{Failure, SeriesHeld, Upkeep};

const COUNTED: &str = "ChildCount,RecursiveItemCount";

const PAGE: u32 = 1_000;

const REFRESHED: [(&str, &str); 5] = [
    ("Recursive", "false"),
    ("MetadataRefreshMode", "None"),
    ("ImageRefreshMode", "None"),
    ("ReplaceAllMetadata", "false"),
    ("ReplaceAllImages", "false"),
];

#[derive(serde::Deserialize)]
struct SeriesPage {
    #[serde(rename = "Items", default)]
    items: Vec<Series>,
}

#[derive(serde::Deserialize)]
struct Series {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "ChildCount")]
    seasons: u32,
    #[serde(rename = "RecursiveItemCount", default)]
    episodes: Option<u32>,
}

#[derive(serde::Deserialize)]
struct Counted {
    #[serde(rename = "TotalRecordCount")]
    total: u32,
}

#[derive(serde::Deserialize)]
struct EpisodePage {
    #[serde(rename = "Items")]
    items: Vec<Episode>,
}

#[derive(serde::Deserialize)]
struct Episode {
    #[serde(rename = "SeriesId", default)]
    series: Option<String>,
}

#[async_trait]
impl Upkeep for Jellyfin {
    async fn series_held(&self, most: u32) -> Result<Vec<SeriesHeld>, Failure> {
        held(self, most).await
    }

    async fn refresh(&self, id: &str) -> Result<(), Failure> {
        refreshed(self, id).await
    }
}

async fn held(jellyfin: &Jellyfin, most: u32) -> Result<Vec<SeriesHeld>, Failure> {
    let asked = form_encoded(&[
        ("Recursive", "true"),
        ("IncludeItemTypes", item_type(Kind::Tv)),
        ("Fields", COUNTED),
        ("SortBy", "SortName"),
        ("Limit", &most.to_string()),
    ]);
    let response = jellyfin
        .as_admin(Method::Get, &format!("/Items?{asked}"), None)
        .await?;
    let page: SeriesPage = jellyfin
        .endpoint()
        .decode(&response, "the series the library holds could not be read")?;
    let mut held = Vec::with_capacity(page.items.len());
    for series in page.items {
        let episodes = match series.seasons {
            0 => filed_under(jellyfin, &series.id).await?,
            _ => series.episodes.unwrap_or_default(),
        };
        held.push(SeriesHeld {
            id: series.id,
            title: series.name,
            seasons: series.seasons,
            episodes,
        });
    }
    if held.iter().any(uncounted) {
        let naming = naming_a_series(jellyfin).await?;
        for series in held.iter_mut().filter(|series| uncounted(series)) {
            series.episodes = naming.get(&series.id).copied().unwrap_or_default();
        }
    }
    Ok(held)
}

const fn uncounted(series: &SeriesHeld) -> bool {
    series.seasons == 0 && series.episodes == 0
}

async fn naming_a_series(jellyfin: &Jellyfin) -> Result<BTreeMap<String, u32>, Failure> {
    let mut naming = BTreeMap::new();
    for page in 0.. {
        let asked = form_encoded(&[
            ("Recursive", "true"),
            ("IncludeItemTypes", EPISODE),
            ("IsMissing", "false"),
            ("EnableImages", "false"),
            ("EnableUserData", "false"),
            ("EnableTotalRecordCount", "false"),
            ("SortBy", "DateCreated,SortName"),
            ("StartIndex", &(page * PAGE).to_string()),
            ("Limit", &PAGE.to_string()),
        ]);
        let response = jellyfin
            .as_admin(Method::Get, &format!("/Items?{asked}"), None)
            .await?;
        let read: EpisodePage = jellyfin.endpoint().decode(
            &response,
            "the episodes the library holds could not be read",
        )?;
        let last = read.items.len() < PAGE as usize;
        for series in read.items.into_iter().filter_map(|episode| episode.series) {
            *naming.entry(series).or_default() += 1;
        }
        if last {
            break;
        }
    }
    Ok(naming)
}

async fn filed_under(jellyfin: &Jellyfin, id: &str) -> Result<u32, Failure> {
    let asked = form_encoded(&[
        ("ParentId", id),
        ("Recursive", "true"),
        ("IncludeItemTypes", EPISODE),
        ("IsMissing", "false"),
        ("Limit", "0"),
    ]);
    let response = jellyfin
        .as_admin(Method::Get, &format!("/Items?{asked}"), None)
        .await?;
    let counted: Counted = jellyfin.endpoint().decode(
        &response,
        "the episodes a series holds could not be counted",
    )?;
    Ok(counted.total)
}

async fn refreshed(jellyfin: &Jellyfin, id: &str) -> Result<(), Failure> {
    if !crate::shape::an_id(id) {
        return Err(jellyfin
            .endpoint()
            .refused("that names nothing the media server holds"));
    }
    let asked = form_encoded(&REFRESHED);
    let response = jellyfin
        .as_admin(Method::Post, &format!("/Items/{id}/Refresh?{asked}"), None)
        .await?;
    jellyfin.endpoint().expect_success(&response)
}
