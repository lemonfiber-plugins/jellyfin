use super::{a_word, jellyfin};
use lemonfiber_fixtures::http::{Answer, Fake};
use lemonfiber_ports::http::Method;
use lemonfiber_ports::service::Failure;
use lemonfiber_ports::service::MediaServer;

#[tokio::test]
async fn a_completed_wizard_is_reported() {
    let fake = Fake::in_turn(vec![Answer::reply(
        200,
        r#"{"StartupWizardCompleted":true}"#,
    )]);
    assert_eq!(jellyfin(&fake).startup_completed().await.ok(), Some(true));
    assert!(fake
        .requests()
        .first()
        .is_some_and(|request| request.url.ends_with("/System/Info/Public")));
}

#[tokio::test]
async fn an_incomplete_wizard_reads_as_not_done() {
    let fake = Fake::in_turn(vec![Answer::reply(
        200,
        r#"{"StartupWizardCompleted":false}"#,
    )]);
    assert_eq!(jellyfin(&fake).startup_completed().await.ok(), Some(false));
}

#[tokio::test]
async fn a_start_up_page_that_answers_for_jellyfin_is_unavailable() {
    for page in [
        "{}",
        r#"{"localAddress":"http://127.0.0.1:8096","serverName":"room","version":"10.11.11","productName":"Jellyfin Server","operatingSystem":null,"id":"0","startupWizardCompleted":false}"#,
        r#"{"StartupWizardCompleted":null}"#,
    ] {
        let fake = Fake::in_turn(vec![Answer::reply(200, page)]);
        assert!(
            matches!(
                jellyfin(&fake).startup_completed().await,
                Err(Failure::Unavailable { .. })
            ),
            "{page}"
        );
    }
}

#[tokio::test]
async fn an_unreadable_public_info_is_refused() {
    let fake = Fake::in_turn(vec![Answer::reply(200, "not json")]);
    assert!(matches!(
        jellyfin(&fake).startup_completed().await,
        Err(Failure::Refused { .. })
    ));
}

#[tokio::test]
async fn a_refused_public_info_carries_the_status() {
    let fake = Fake::in_turn(vec![Answer::reply(500, "")]);
    assert!(matches!(
        jellyfin(&fake).startup_completed().await,
        Err(Failure::Refused { detail, .. }) if detail == "HTTP 500"
    ));
}

#[tokio::test]
async fn a_jellyfin_still_starting_is_unavailable() {
    let fake = Fake::in_turn(vec![Answer::reply(503, "<html>starting</html>")]);
    assert!(matches!(
        jellyfin(&fake).startup_completed().await,
        Err(Failure::Unavailable { .. })
    ));
}

#[tokio::test]
async fn an_unreachable_jellyfin_is_unavailable() {
    let fake = Fake::silent();
    assert!(matches!(
        jellyfin(&fake).startup_completed().await,
        Err(Failure::Unavailable { .. })
    ));
}

#[tokio::test]
async fn the_account_is_read_into_being_before_it_is_written() {
    let password = a_word();
    let fake = Fake::in_turn(vec![
        Answer::reply(200, r#"{"Name":"root"}"#),
        Answer::reply(204, ""),
        Answer::reply(204, ""),
    ]);
    assert!(jellyfin(&fake)
        .create_admin("admin", &password)
        .await
        .is_ok());

    let requests = fake.requests();
    let steps: Vec<(Method, &str)> = requests
        .iter()
        .map(|request| {
            let path = request
                .url
                .rsplit_once("/api")
                .map_or(request.url.as_str(), |(_, rest)| rest);
            (request.method, path)
        })
        .collect();
    assert!(
        matches!(
            steps.as_slice(),
            [
                (Method::Get, first),
                (Method::Post, second),
                (Method::Post, third)
            ] if first.ends_with("/Startup/User")
                && second.ends_with("/Startup/User")
                && third.ends_with("/Startup/Complete")
        ),
        "the account was not read before it was written: {steps:?}"
    );

    let written = requests
        .get(1)
        .and_then(|request| request.body.clone())
        .unwrap_or_default();
    assert!(
        written.contains(r#""Name":"admin""#),
        "the account written is not the one asked for"
    );
    assert!(
        written.contains(&format!(r#""Password":"{password}""#)),
        "the password written is not the one asked for"
    );
}

#[tokio::test]
async fn a_rejected_admin_creation_is_refused_and_setup_is_not_finished() {
    let password = a_word();
    let fake = Fake::in_turn(vec![
        Answer::reply(200, r#"{"Name":"root"}"#),
        Answer::reply(400, "user already exists"),
    ]);
    assert!(matches!(
        jellyfin(&fake).create_admin("admin", &password).await,
        Err(Failure::Refused { .. })
    ));
    assert_eq!(fake.requests().len(), 2);
}

/// The requests `fake` was asked, each by where it ends.
fn asked(fake: &Fake) -> Vec<String> {
    let requests = fake.requests().into_iter();
    requests
        .map(|one| {
            one.url
                .rsplitn(3, '/')
                .take(2)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

#[tokio::test]
async fn a_first_run_cut_off_before_its_last_step_is_finished_with_the_same_password() {
    let password = a_word();
    let fake = Fake::in_turn(vec![
        Answer::reply(200, r#"{"Name":"admin"}"#),
        Answer::reply(403, ""),
        Answer::reply(200, ADMIN_SIGNED_IN),
        Answer::reply(204, ""),
        Answer::reply(204, ""),
    ]);
    assert!(jellyfin(&fake)
        .create_admin("admin", &password)
        .await
        .is_ok());
    assert_eq!(
        asked(&fake),
        [
            "User Startup",
            "User Startup",
            "AuthenticateByName Users",
            "Logout Sessions",
            "Complete Startup"
        ]
    );
    assert!(fake
        .requests()
        .get(2)
        .and_then(|signing_in| signing_in.body.clone())
        .is_some_and(|body| body.contains(&password)));
}

#[tokio::test]
async fn a_first_account_another_password_opens_is_left_alone_and_said() {
    for (answer, unauthorised) in [(401, true), (500, false)] {
        let fake = Fake::in_turn(vec![
            Answer::reply(200, r#"{"Name":"admin"}"#),
            Answer::reply(403, ""),
            Answer::reply(answer, ""),
        ]);
        let refused = jellyfin(&fake).create_admin("admin", &a_word()).await;
        assert!(
            matches!(&refused, Err(Failure::Refused { detail, .. })
                if detail.contains("does not open it") == unauthorised),
            "{refused:?}"
        );
        assert_eq!(fake.requests().len(), 3, "nothing was finished");
    }
}

#[tokio::test]
async fn a_rejected_completion_is_refused() {
    let password = a_word();
    let fake = Fake::in_turn(vec![
        Answer::reply(200, r#"{"Name":"root"}"#),
        Answer::reply(204, ""),
        Answer::reply(500, "boom"),
    ]);
    assert!(matches!(
        jellyfin(&fake).create_admin("admin", &password).await,
        Err(Failure::Refused { .. })
    ));
}

#[tokio::test]
async fn creating_the_admin_on_an_unreachable_jellyfin_is_unavailable() {
    let password = a_word();
    let fake = Fake::silent();
    assert!(matches!(
        jellyfin(&fake).create_admin("admin", &password).await,
        Err(Failure::Unavailable { .. })
    ));
}
