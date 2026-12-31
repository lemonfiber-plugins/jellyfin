use super::{reader, SIGNED_IN};
use lemonfiber_fixtures::http::{Answer, Fake};
use lemonfiber_ports::http::Method;
use lemonfiber_ports::service::{Failure, FiledAt, Furnished, Furnishing as _};

const MOVIES: &str = "/data/media/movies";

const TV: &str = "/data/media/tv";

const READING_TV: &str = r#"[{"Name":"Shows","Locations":["/data/media/tv/"],"CollectionType":"tvshows","ItemId":"shows"}]"#;

const READING_BOTH: &str = r#"[
    {"Name":"Shows","Locations":["/data/media/tv/"],"CollectionType":"tvshows","ItemId":"shows"},
    {"Name":"Movies","Locations":["/data/media/movies"],"CollectionType":"movies","ItemId":"movies"},
    {"Name":"Home","Locations":["/elsewhere"],"CollectionType":"movies","ItemId":"home"}
]"#;

const MADE: &str = r#"{"Items":[
    {"Id":"shows","DateCreated":"2026-12-29T02:01:00.8542222Z"},
    {"Id":"movies","DateCreated":"2026-12-29T02:01:04.184Z"}
]}"#;

const BEFORE: &str = "2026-12-29T02:01:00.9226115Z";

const AFTER: &str = "2026-12-29T02:01:04.1845265Z";

/// Jellyfin's tasks where its look over the libraries is `doing` something, and the last
/// one that ended `began` then and came to `status`.
fn look(doing: &str, began: &str, status: &str) -> Answer {
    Answer::reply(
        200,
        serde_json::json!([
            { "Id": "other", "Key": "CleanLogFiles", "State": "Running" },
            {
                "Id": "the-look",
                "Key": "RefreshLibrary",
                "State": doing,
                "LastExecutionResult": { "StartTimeUtc": began, "Status": status }
            }
        ])
        .to_string(),
    )
}

/// The same where none ended yet.
fn first_look(doing: &str) -> Answer {
    let tasks = serde_json::json!([{ "Id": "the-look", "Key": "RefreshLibrary", "State": doing }]);
    Answer::reply(200, tasks.to_string())
}

fn filed(media_type: &str, folder: &str) -> FiledAt {
    FiledAt {
        media_type: media_type.to_owned(),
        folder: folder.to_owned(),
    }
}

fn furnished(media_type: &str, held: bool) -> Furnished {
    Furnished {
        media_type: media_type.to_owned(),
        held,
    }
}

/// A Jellyfin reading `before`, then `after` once a library is added, whose look answers
/// `looks` one after another, the last of them over and over.
struct House {
    before: &'static str,
    after: &'static str,
    folder_there: u16,
    added: u16,
    made: Answer,
    looks: Vec<Answer>,
}

impl Default for House {
    fn default() -> Self {
        Self {
            before: "[]",
            after: READING_BOTH,
            folder_there: 204,
            added: 204,
            made: Answer::reply(200, MADE),
            looks: vec![
                look("Idle", BEFORE, "Completed"),
                look("Idle", BEFORE, "Completed"),
                look("Idle", BEFORE, "Completed"),
                look("Running", BEFORE, "Completed"),
            ],
        }
    }
}

impl House {
    fn holding(self) -> std::sync::Arc<Fake> {
        let one = |answer| vec![answer];
        Fake::by_route_in_turn(vec![
            (
                Method::Post,
                "/Users/AuthenticateByName",
                one(Answer::reply(200, SIGNED_IN)),
            ),
            (
                Method::Get,
                "/Library/VirtualFolders",
                vec![
                    Answer::reply(200, self.before),
                    Answer::reply(200, self.after),
                ],
            ),
            (
                Method::Post,
                "/Environment/ValidatePath",
                one(Answer::reply(self.folder_there, "")),
            ),
            (
                Method::Post,
                "/Library/VirtualFolders?",
                one(Answer::reply(self.added, "")),
            ),
            (Method::Get, "/Items?Ids=", one(self.made)),
            (Method::Get, "/ScheduledTasks", self.looks),
            (
                Method::Delete,
                "/ScheduledTasks/Running/the-look",
                one(Answer::reply(204, "")),
            ),
            (
                Method::Post,
                "/Library/Refresh",
                one(Answer::reply(204, "")),
            ),
        ])
    }
}

/// The house whose libraries read both folders already.
fn furnished_already(looks: Vec<Answer>) -> std::sync::Arc<Fake> {
    House {
        before: READING_BOTH,
        looks,
        ..House::default()
    }
    .holding()
}

const ADD_MOVIES: &str = "http://127.0.0.1:8096/Library/VirtualFolders?name=Movies&collectionType=movies&paths=%2Fdata%2Fmedia%2Fmovies&refreshLibrary=false";

const LOOK: &str = "http://127.0.0.1:8096/Library/Refresh";

const STOP: &str = "http://127.0.0.1:8096/ScheduledTasks/Running/the-look";

const VALIDATE: &str = "http://127.0.0.1:8096/Environment/ValidatePath";

fn both() -> [FiledAt; 2] {
    [filed("movies", MOVIES), filed("tv", TV)]
}

fn written(fake: &Fake) -> Vec<(Method, String)> {
    fake.requests()
        .into_iter()
        .filter(|asked| {
            asked.method != Method::Get && !asked.url.contains("/Users/AuthenticateByName")
        })
        .map(|asked| (asked.method, asked.url))
        .collect()
}

#[tokio::test]
async fn a_library_is_added_for_a_folder_no_library_reads_and_one_that_does_is_left_alone() {
    let fake = House {
        before: READING_TV,
        ..House::default()
    }
    .holding();

    assert_eq!(
        reader(&fake).furnish(&both()).await.ok(),
        Some(vec![furnished("movies", true), furnished("tv", true)])
    );
    assert_eq!(
        written(&fake),
        vec![
            (Method::Post, VALIDATE.to_owned()),
            (Method::Post, ADD_MOVIES.to_owned()),
            (Method::Post, LOOK.to_owned()),
        ]
    );
    let options = fake
        .requests()
        .into_iter()
        .find(|asked| asked.url.contains("/Library/VirtualFolders?"))
        .and_then(|asked| asked.body)
        .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok());
    assert_eq!(
        options,
        Some(serde_json::json!({ "LibraryOptions": { "EnableRealtimeMonitor": true } }))
    );
}

#[tokio::test]
async fn a_folder_that_is_not_there_is_not_held_and_nothing_is_added() {
    let fake = House {
        after: "[]",
        folder_there: 404,
        ..House::default()
    }
    .holding();

    assert_eq!(
        reader(&fake).furnish(&[filed("movies", MOVIES)]).await.ok(),
        Some(vec![furnished("movies", false)])
    );
    assert!(!written(&fake)
        .iter()
        .any(|(_, url)| url.contains("/Library/VirtualFolders")));
}

#[tokio::test]
async fn a_type_jellyfin_does_not_take_or_a_name_already_taken_is_not_held_and_nothing_changes() {
    let elsewhere = r#"[{"Name":"movies","Locations":["/elsewhere"],"CollectionType":"movies"}]"#;
    let fake = House {
        before: elsewhere,
        after: elsewhere,
        ..House::default()
    }
    .holding();

    assert_eq!(
        reader(&fake)
            .furnish(&[
                filed("podcasts", "/data/media/podcasts"),
                filed("movies", MOVIES)
            ])
            .await
            .ok(),
        Some(vec![
            furnished("podcasts", false),
            furnished("movies", false)
        ])
    );
    assert!(written(&fake).is_empty());
    assert!(!fake
        .requests()
        .iter()
        .any(|asked| asked.method == Method::Delete));
}

#[tokio::test]
async fn libraries_that_cannot_be_read_or_an_add_refused_are_failures() {
    let unread = House {
        before: "not json",
        ..House::default()
    }
    .holding();
    assert!(reader(&unread)
        .furnish(&[filed("movies", MOVIES)])
        .await
        .is_err());

    let refusing = House {
        after: "[]",
        added: 500,
        ..House::default()
    }
    .holding();
    assert!(matches!(
        reader(&refusing).furnish(&[filed("movies", MOVIES)]).await,
        Err(Failure::Refused { .. })
    ));
}

#[tokio::test(start_paused = true)]
async fn a_look_that_runs_is_stopped_before_a_library_is_added() {
    let fake = House {
        looks: vec![
            first_look("Running"),
            first_look("Cancelling"),
            look("Idle", BEFORE, "Cancelled"),
            look("Idle", BEFORE, "Cancelled"),
            look("Idle", BEFORE, "Cancelled"),
            look("Running", BEFORE, "Cancelled"),
        ],
        ..House::default()
    }
    .holding();
    assert!(reader(&fake)
        .furnish(&[filed("movies", MOVIES)])
        .await
        .is_ok());
    assert_eq!(
        written(&fake),
        vec![
            (Method::Post, VALIDATE.to_owned()),
            (Method::Delete, STOP.to_owned()),
            (Method::Post, ADD_MOVIES.to_owned()),
            (Method::Post, LOOK.to_owned()),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_is_added_while_a_look_does_not_stop() {
    let fake = House {
        after: "[]",
        looks: vec![look("Running", BEFORE, "Completed")],
        ..House::default()
    }
    .holding();
    let told = reader(&fake).furnish(&[filed("movies", MOVIES)]).await;
    assert!(matches!(
        told,
        Err(Failure::Refused { detail, .. })
            if detail == "Jellyfin is still busy; films and series that are already there show up later"
    ));
    assert!(!written(&fake).contains(&(Method::Post, ADD_MOVIES.to_owned())));
}

#[tokio::test]
async fn libraries_a_look_covers_are_not_looked_over_again() {
    let fake = furnished_already(vec![look("Idle", AFTER, "Completed")]);
    assert!(reader(&fake).furnish(&both()).await.is_ok());
    assert!(written(&fake).is_empty());
    assert!(fake.asked_for("/Items?Ids=shows%2Cmovies&Fields=DateCreated"));
}

#[tokio::test]
async fn a_library_newer_than_the_last_look_or_whose_look_was_cut_off_is_looked_over() {
    for (began, status) in [(BEFORE, "Completed"), (AFTER, "Cancelled")] {
        let fake = furnished_already(vec![
            look("Idle", began, status),
            look("Idle", began, status),
            look("Running", began, status),
        ]);
        assert!(reader(&fake).furnish(&both()).await.is_ok());
        assert_eq!(written(&fake), vec![(Method::Post, LOOK.to_owned())]);
    }
}

#[tokio::test]
async fn a_look_that_was_over_before_it_was_asked_about_counts_as_begun() {
    let fake = furnished_already(vec![
        look("Idle", BEFORE, "Completed"),
        look("Idle", BEFORE, "Completed"),
        look("Idle", AFTER, "Completed"),
    ]);
    assert!(reader(&fake).furnish(&both()).await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_look_that_does_not_begin_is_told_and_asked_for_again_next_time() {
    let fake = furnished_already(vec![look("Idle", BEFORE, "Completed")]);
    let jellyfin = reader(&fake);
    for asked in 1..=2 {
        assert!(matches!(
            jellyfin.furnish(&both()).await,
            Err(Failure::Refused { detail, .. }) if detail.contains("still busy")
        ));
        assert_eq!(written(&fake).len(), asked);
    }
}

#[tokio::test]
async fn a_running_look_is_left_to_it_only_where_this_adapter_had_it_begin() {
    let fake = furnished_already(vec![look("Running", BEFORE, "Completed")]);
    let jellyfin = reader(&fake);
    for _ in 0..2 {
        assert!(jellyfin.furnish(&both()).await.is_ok());
        assert_eq!(written(&fake), vec![(Method::Post, LOOK.to_owned())]);
    }
}

#[tokio::test]
async fn a_look_or_a_library_jellyfin_does_not_name_whole_is_a_failure() {
    let without_look = furnished_already(vec![Answer::reply(200, "[]")]);
    let undated = |made| {
        House {
            before: READING_BOTH,
            made: Answer::reply(200, made),
            ..House::default()
        }
        .holding()
    };
    let nameless = r#"[{"Name":"Shows","Locations":["/data/media/tv"]}]"#;
    let unidentified = House {
        before: nameless,
        after: nameless,
        ..House::default()
    }
    .holding();
    for fake in [
        without_look,
        undated(r#"{"Items":[]}"#),
        undated("not json"),
        unidentified,
    ] {
        assert!(matches!(
            reader(&fake).furnish(&[filed("tv", TV)]).await,
            Err(Failure::Refused { .. })
        ));
        assert!(written(&fake).is_empty());
    }
}
