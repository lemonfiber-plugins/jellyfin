use std::sync::Arc;
use std::time::Duration;

use jellyfin_adapter::credential::{Credential, Holding};
use jellyfin_adapter::jellyfin::Jellyfin;
use lemonfiber_fixtures::http::{Answer, Fake};
use lemonfiber_ports::http::{Http, Method, Request};
use lemonfiber_ports::service::{
    Answering, ApprovalCode, Connecting, Failure, FolderSeen, Guessing, LetIn, LetInBy, OwnAccount,
};

use super::{administrator, reader, BASE};

const SERVER: &str = "0a9fda55d5564c658c47d67ce8df987b";

const OWNER: &str = "a7f3a7f3a7f3a7f3a7f3a7f3a7f3a7f3";

const OURS: &str = "b7f3b7f3b7f3b7f3b7f3b7f3b7f3b7f3";

const ISSUED: &str = r#"{"Code":"482913","Secret":"the-secret"}"#;

const INFO: &str = "/System/Info/Public";

const BY_CODE: &str = "/Users/AuthenticateWithQuickConnect";

const BY_NAME: &str = "/Users/AuthenticateByName";

/// What a connected adapter holds before it was let in: which server, and no account.
struct Unlet;

impl Holding for Unlet {
    fn credential(&self) -> Result<Credential, String> {
        Err("upstream.json names no username".to_owned())
    }

    fn server(&self) -> Result<Option<String>, String> {
        Ok(Some(SERVER.to_owned()))
    }
}

fn unlet(fake: &Arc<Fake>) -> Jellyfin {
    Jellyfin::new(Arc::clone(fake) as Arc<dyn Http>, BASE, Arc::new(Unlet))
}

fn info(id: &str, version: &str, set_up: &str) -> Answer {
    Answer::reply(
        200,
        format!(r#"{{"Id":"{id}","ServerName":"Living room","Version":"{version}"{set_up}}}"#),
    )
}

fn there() -> Answer {
    info(SERVER, "10.11.11", r#","StartupWizardCompleted":true"#)
}

fn session(user: &str) -> Answer {
    Answer::reply(
        200,
        format!(r#"{{"AccessToken":"theirs","User":{{"Id":"{user}"}}}}"#),
    )
}

fn me(administrator: bool) -> Answer {
    Answer::reply(
        200,
        format!(
            r#"{{"Id":"{OWNER}","Name":"ana","Policy":{{"IsAdministrator":{administrator}}}}}"#
        ),
    )
}

fn made() -> Answer {
    Answer::reply(
        200,
        format!(r#"{{"Id":"{OURS}","Name":"lemonfiber-a1b2c3"}}"#),
    )
}

/// The account made, as it is read back before its rights are written.
fn read_back() -> Answer {
    Answer::reply(
        200,
        format!(r#"{{"Id":"{OURS}","Policy":{{"IsAdministrator":false,"MaxActiveSessions":0}}}}"#),
    )
}

fn own() -> OwnAccount {
    OwnAccount {
        name: "lemonfiber-a1b2c3".to_owned(),
        password: ('h'..='z').collect(),
    }
}

/// Each request `fake` was sent, as its method and its path.
fn asked(fake: &Fake) -> Vec<(Method, String)> {
    fake.requests()
        .into_iter()
        .map(|one| (one.method, one.url.trim_start_matches(BASE).to_owned()))
        .collect()
}

fn last_to(fake: &Fake, path: &str) -> Option<Request> {
    fake.requests()
        .into_iter()
        .rfind(|one| one.url.ends_with(path))
}

/// A server that lets lemonfiber in with an approved code, answering what follows it with
/// `after`.
fn approved(after: Vec<Answer>) -> Arc<Fake> {
    let mut answers = vec![there(), Answer::reply(200, ISSUED), there(), session(OWNER)];
    answers.extend(after);
    Fake::in_turn(answers)
}

#[tokio::test]
async fn the_server_that_answers_is_told_with_no_credential() {
    for (version, supported) in [
        ("10.11.11", true),
        ("12.4.0", true),
        ("10.10.7", false),
        ("11.0.0", false),
        ("next", false),
    ] {
        let fake = Fake::in_turn(vec![info(
            SERVER,
            version,
            r#","StartupWizardCompleted":false"#,
        )]);
        assert_eq!(
            unlet(&fake).who().await.ok(),
            Some(Answering {
                id: SERVER.to_owned(),
                name: "Living room".to_owned(),
                version: version.to_owned(),
                supported,
                set_up: false,
            })
        );
        assert!(fake.request().is_some_and(|one| one.headers.is_empty()));
    }
}

#[tokio::test]
async fn one_still_starting_or_naming_no_id_is_unavailable() {
    for answer in [
        info(SERVER, "12.4.0", ""),
        info("", "12.4.0", r#","StartupWizardCompleted":true"#),
    ] {
        let told = unlet(&Fake::in_turn(vec![answer])).who().await;
        assert!(matches!(told, Err(Failure::Unavailable { .. })), "{told:?}");
    }
}

#[tokio::test]
async fn what_a_release_does_with_wrong_passwords_is_known_by_its_number_alone() {
    let fake = Fake::silent();
    let jellyfin = unlet(&fake);
    for (version, guessing) in [
        ("10.11.11", Guessing::LocksNone),
        ("12.4.0", Guessing::LocksWhereSet),
        ("10.10.7", Guessing::NotKnown),
        ("13.0.0", Guessing::NotKnown),
        ("", Guessing::NotKnown),
    ] {
        assert_eq!(
            jellyfin.guessing(version).await.ok(),
            Some(guessing),
            "{version}"
        );
    }
    assert!(fake.requests().is_empty());
}

#[tokio::test]
async fn an_approved_code_makes_one_administrator_and_its_session_is_ended() {
    let fake = approved(vec![
        me(true),
        Answer::reply(200, format!(r#"[{{"Id":"{OWNER}","Name":"ana"}}]"#)),
        made(),
        read_back(),
        Answer::reply(204, ""),
        Answer::reply(204, ""),
    ]);
    let jellyfin = unlet(&fake);

    assert_eq!(
        jellyfin.ask_in().await.ok(),
        Some(Some(ApprovalCode {
            code: "482913".to_owned(),
            lasts_s: 600,
        }))
    );
    assert_eq!(
        jellyfin.let_in(&LetInBy::Code {}, &own()).await.ok(),
        Some(LetIn::Made {
            id: OURS.to_owned()
        })
    );

    assert_eq!(
        asked(&fake),
        [
            (Method::Get, INFO.to_owned()),
            (Method::Post, "/QuickConnect/Initiate".to_owned()),
            (Method::Get, INFO.to_owned()),
            (Method::Post, BY_CODE.to_owned()),
            (Method::Get, "/Users/Me".to_owned()),
            (Method::Get, "/Users".to_owned()),
            (Method::Post, "/Users/New".to_owned()),
            (Method::Get, format!("/Users/{OURS}")),
            (Method::Post, format!("/Users/{OURS}/Policy")),
            (Method::Post, "/Sessions/Logout".to_owned()),
        ]
    );
    let policy: serde_json::Value = last_to(&fake, "/Policy")
        .and_then(|one| serde_json::from_str(&one.body?).ok())
        .unwrap_or_default();
    assert_eq!(
        policy,
        serde_json::json!({
            "IsAdministrator": true, "IsHidden": true, "EnableAllFolders": true,
            "MaxActiveSessions": 0,
        })
    );
    assert_eq!(
        jellyfin.let_in(&LetInBy::Code {}, &own()).await.ok(),
        Some(LetIn::Lapsed {}),
        "the secret is gone once the account is made"
    );
}

#[tokio::test(start_paused = true)]
async fn a_code_nobody_approved_waits_until_jellyfin_has_forgotten_it() {
    let fake = Fake::in_turn(vec![
        there(),
        Answer::reply(200, ISSUED),
        there(),
        Answer::reply(404, ""),
    ]);
    let jellyfin = unlet(&fake);
    assert!(jellyfin.ask_in().await.is_ok());

    assert_eq!(
        jellyfin.let_in(&LetInBy::Code {}, &own()).await.ok(),
        Some(LetIn::Waiting {})
    );
    let sent = fake.requests().len();
    tokio::time::advance(Duration::from_secs(600)).await;
    assert_eq!(
        jellyfin.let_in(&LetInBy::Code {}, &own()).await.ok(),
        Some(LetIn::Lapsed {})
    );
    assert_eq!(fake.requests().len(), sent, "a lapsed code is not sent");
}

#[tokio::test]
async fn a_server_with_quick_connect_off_offers_no_code_and_an_empty_one_is_refused() {
    let off = Fake::in_turn(vec![there(), Answer::reply(401, "")]);
    assert_eq!(unlet(&off).ask_in().await.ok(), Some(None));

    let empty = Fake::in_turn(vec![there(), Answer::reply(200, "{}")]);
    assert!(unlet(&empty).ask_in().await.is_err());

    let opened_nothing = Fake::in_turn(vec![
        there(),
        Answer::reply(200, ISSUED),
        there(),
        Answer::reply(200, "{}"),
    ]);
    let jellyfin = unlet(&opened_nothing);
    assert!(jellyfin.ask_in().await.is_ok());
    assert!(jellyfin.let_in(&LetInBy::Code {}, &own()).await.is_err());
}

#[tokio::test]
async fn another_server_is_sent_neither_a_code_s_secret_nor_a_password() {
    let another = || info(OWNER, "10.11.11", r#","StartupWizardCompleted":true"#);
    let fake = Fake::in_turn(vec![there(), Answer::reply(200, ISSUED), another()]);
    let jellyfin = unlet(&fake);
    assert!(jellyfin.ask_in().await.is_ok());

    assert!(jellyfin.let_in(&LetInBy::Code {}, &own()).await.is_err());
    let signing_in = LetInBy::SigningIn {
        name: "ana".to_owned(),
        password: ('c'..='m').collect(),
    };
    assert!(jellyfin.let_in(&signing_in, &own()).await.is_err());
    assert!(last_to(&fake, BY_CODE).is_none() && last_to(&fake, BY_NAME).is_none());
}

#[tokio::test]
async fn a_sign_in_that_is_refused_or_no_administrator_s_makes_nothing() {
    let signing_in = LetInBy::SigningIn {
        name: "ana".to_owned(),
        password: ('c'..='m').collect(),
    };
    let refused = Fake::in_turn(vec![there(), Answer::reply(401, "")]);
    assert_eq!(
        unlet(&refused).let_in(&signing_in, &own()).await.ok(),
        Some(LetIn::NotTheirs {})
    );

    let member = Fake::in_turn(vec![
        there(),
        session(OWNER),
        me(false),
        Answer::reply(204, ""),
    ]);
    assert_eq!(
        unlet(&member).let_in(&signing_in, &own()).await.ok(),
        Some(LetIn::NoAdministrator {})
    );
    assert_eq!(
        asked(&member).last().map(|(_, path)| path.as_str()),
        Some("/Sessions/Logout")
    );

    let silent = Fake::in_turn(vec![there(), Answer::reply(500, "")]);
    assert!(unlet(&silent).let_in(&signing_in, &own()).await.is_err());
}

#[tokio::test]
async fn a_name_somebody_else_has_is_left_and_the_code_stands_for_another_name() {
    let taken = Answer::reply(
        200,
        format!(r#"[{{"Id":"{OURS}","Name":"Lemonfiber-A1B2C3"}}]"#),
    );
    let fake = approved(vec![
        me(true),
        taken,
        there(),
        Answer::reply(401, ""),
        Answer::reply(204, ""),
        there(),
        session(OWNER),
        me(false),
        Answer::reply(204, ""),
    ]);
    let jellyfin = unlet(&fake);
    assert!(jellyfin.ask_in().await.is_ok());

    assert_eq!(
        jellyfin.let_in(&LetInBy::Code {}, &own()).await.ok(),
        Some(LetIn::NameTaken {})
    );
    assert!(last_to(&fake, "/Policy").is_none());
    assert_eq!(
        jellyfin.let_in(&LetInBy::Code {}, &own()).await.ok(),
        Some(LetIn::NoAdministrator {})
    );
}

#[tokio::test]
async fn an_account_of_ours_a_run_cut_off_left_there_is_taken_up_again() {
    let fake = approved(vec![
        me(true),
        Answer::reply(
            200,
            format!(r#"[{{"Id":"{OURS}","Name":"lemonfiber-a1b2c3"}}]"#),
        ),
        there(),
        session(OURS),
        Answer::reply(204, ""),
        read_back(),
        Answer::reply(204, ""),
        Answer::reply(204, ""),
    ]);
    let jellyfin = unlet(&fake);
    assert!(jellyfin.ask_in().await.is_ok());

    assert_eq!(
        jellyfin.let_in(&LetInBy::Code {}, &own()).await.ok(),
        Some(LetIn::Made {
            id: OURS.to_owned()
        })
    );
    assert!(last_to(&fake, "/Users/New").is_none());
}

#[tokio::test]
async fn an_account_jellyfin_does_not_name_is_a_failure_and_the_session_is_ended() {
    let fake = approved(vec![
        me(true),
        Answer::reply(200, "[]"),
        Answer::reply(200, "{}"),
        Answer::reply(204, ""),
    ]);
    let jellyfin = unlet(&fake);
    assert!(jellyfin.ask_in().await.is_ok());
    assert!(jellyfin.let_in(&LetInBy::Code {}, &own()).await.is_err());
    assert!(last_to(&fake, "/Sessions/Logout").is_some());
}

#[tokio::test]
async fn a_folder_is_seen_by_a_file_in_it_and_by_the_libraries_it_is_within() {
    let libraries = r#"[
        {"Name":"Films","Locations":["/media/films/"]},
        {"Name":"Everything","Locations":["/media"]},
        {"Name":"Other","Locations":["/media/films-old"]}
    ]"#;
    let looked = |found: u16| {
        Fake::in_turn(vec![
            session(OWNER),
            Answer::reply(found, ""),
            Answer::reply(200, libraries),
        ])
    };
    for (found, seen) in [(204, true), (404, false)] {
        let fake = looked(found);
        assert_eq!(
            reader(&fake).sees("/media/films", "Sintel.mkv").await.ok(),
            Some(FolderSeen {
                seen,
                read_by: vec!["Films".to_owned(), "Everything".to_owned()],
                exactly: true,
            })
        );
        assert!(last_to(&fake, "/Environment/ValidatePath")
            .and_then(|one| one.body)
            .is_some_and(|body| body.contains(r#""Path":"/media/films/Sintel.mkv""#)
                && body.contains(r#""IsFile":true"#)));
    }

    let windows = looked(204);
    assert!(reader(&windows)
        .sees(r"D:\Films", "Sintel (2010)/Sintel.mkv")
        .await
        .is_ok());
    assert!(last_to(&windows, "/Environment/ValidatePath")
        .and_then(|one| one.body)
        .is_some_and(|body| body.contains(r"D:\\Films\\Sintel (2010)\\Sintel.mkv")));

    let refused = Fake::in_turn(vec![session(OWNER), Answer::reply(500, "")]);
    assert!(reader(&refused).sees("/media", "Sintel.mkv").await.is_err());
}

/// A library reads a folder only where its own path is that folder's or a folder's above it,
/// letter for letter, whichever system the path is written for.
#[tokio::test]
async fn a_library_is_named_only_where_it_reads_that_very_folder_or_one_it_is_in() {
    for (folder, location, reads) in [
        ("/media", "/media", true),
        ("/media", "/media/", true),
        ("/media/films", "/media", true),
        ("/media/films", "/", true),
        ("/media2", "/media", false),
        ("/media", "/media2", false),
        ("/media", "/media/films", false),
        ("/media", "/Media", false),
        ("/media", "", false),
        (r"/media\films", "/media", false),
        (r"D:\Media\films", r"D:\Media", true),
        (r"D:\Media\films", r"D:\", true),
        (r"D:\Media\films", r"d:\media", false),
        (r"D:\Media\films", "D:/Media/", false),
        ("D:/Media/films", "D:/Media", true),
        (r"D:\Media2", r"D:\Media", false),
        (r"D:\media", "/media", false),
        (r"\\nas\media\films", r"\\nas\media", true),
    ] {
        let libraries = serde_json::json!([{ "Name": "One", "Locations": [location] }]);
        let fake = Fake::in_turn(vec![
            session(OWNER),
            Answer::reply(204, ""),
            Answer::reply(200, libraries.to_string()),
        ]);
        let read_by = reader(&fake)
            .sees(folder, "a.mkv")
            .await
            .map(|seen| seen.read_by)
            .ok();
        let expected = if reads {
            vec!["One".to_owned()]
        } else {
            Vec::new()
        };
        assert_eq!(read_by, Some(expected), "{location} for {folder}");
    }
}

/// Nothing of a library that does not read the stack's folder is handed on, whatever the
/// server answers.
#[tokio::test]
async fn a_library_that_is_none_of_the_stacks_is_in_no_answer_and_no_failure() {
    let foreign = ["Marigold cellar tapes", "/vault/marigold"];
    let libraries = serde_json::json!([
        { "Name": "Films", "Locations": ["/media/films"] },
        { "Name": foreign[0], "Locations": [foreign[1]] },
    ])
    .to_string();
    let broken = libraries.trim_end_matches(']').to_owned();
    let said = serde_json::json!({ "message": libraries }).to_string();
    for (answer, answered) in [
        (Answer::reply(200, libraries.clone()), true),
        (Answer::reply(200, broken), false),
        (Answer::reply(500, libraries), false),
        (Answer::reply(500, said), false),
        (Answer::reply(403, foreign.join(" ")), false),
    ] {
        let fake = Fake::in_turn(vec![session(OWNER), Answer::reply(204, ""), answer]);
        let outcome = reader(&fake).sees("/media/films", "a.mkv").await;
        assert_eq!(outcome.is_ok(), answered);
        let handed = match &outcome {
            Ok(seen) => serde_json::to_string(seen).unwrap_or_default(),
            Err(failure) => format!("{failure} {failure:?}"),
        };
        assert!(!handed.is_empty());
        for part in foreign {
            assert!(!handed.contains(part), "{handed}");
        }
    }
}

#[tokio::test]
async fn it_leaves_by_removing_the_account_it_signs_in_as_and_no_other() {
    let ours = Answer::reply(200, format!(r#"{{"Id":"{OURS}"}}"#));
    let fake = Fake::in_turn(vec![session(OURS), ours.clone(), Answer::reply(204, "")]);
    assert_eq!(reader(&fake).leave(OURS).await.ok(), Some(()));
    assert_eq!(
        asked(&fake).last(),
        Some(&(Method::Delete, format!("/Users/{OURS}")))
    );

    let another = Fake::in_turn(vec![session(OURS), ours]);
    assert!(reader(&another).leave(OWNER).await.is_err());
    assert!(asked(&another)
        .iter()
        .all(|(method, _)| *method != Method::Delete));

    let silent = Fake::silent();
    assert!(reader(&silent).leave("../ana").await.is_err());
    assert!(silent.requests().is_empty());
    assert_eq!(administrator().username, "admin");
}
