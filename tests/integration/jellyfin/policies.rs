use lemonfiber_ports::service::{Allowed, Failure, Household as _, Unrated};

use super::changing::{asked, changing, Takes};
use super::reader;

const ANA: &str = "a7f3a7f3a7f3a7f3a7f3a7f3a7f3a7f3";

const HELD: &str =
    r#"{"Policy":{"EnableAllFolders":true,"IsDisabled":true,"EnableRemoteAccess":false}}"#;

async fn written(
    edit: impl AsyncFnOnce(&jellyfin_adapter::jellyfin::Jellyfin) -> bool,
) -> serde_json::Value {
    let fake = changing(HELD, Vec::new());
    assert!(edit(&reader(&fake)).await, "the edit was not accepted");
    let mut asked = asked(&fake);
    assert_eq!(asked.len(), 1, "{asked:?}");
    asked.pop().unwrap_or_default()
}

#[tokio::test]
async fn suspending_switches_the_account_off_and_keeps_every_other_key() {
    let policy = written(async |client| client.suspend(ANA).await.is_ok()).await;
    assert_eq!(policy.get("IsDisabled"), Some(&serde_json::json!(true)));
    assert_eq!(
        policy.get("EnableRemoteAccess"),
        Some(&serde_json::json!(false))
    );
}

/// What suspending the account `held` came to each of `times`, where Jellyfin does with each
/// change what `takes` says, and what it was asked each time: to administer, and to be off.
async fn suspended(
    held: &str,
    takes: Vec<Takes>,
    times: usize,
) -> (Vec<Result<(), String>>, Vec<(bool, bool)>) {
    let fake = changing(held, takes);
    let client = reader(&fake);
    let mut came = Vec::new();
    for _ in 0..times {
        came.push(client.suspend(ANA).await.map_err(|why| why.to_string()));
    }
    let said = |policy: &serde_json::Value, key: &str| {
        policy
            .get(key)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or_default()
    };
    let written = asked(&fake)
        .iter()
        .map(|policy| (said(policy, "IsAdministrator"), said(policy, "IsDisabled")))
        .collect();
    (came, written)
}

const ADMINISTERS: &str = r#"{"Policy":{"IsAdministrator":true,"IsDisabled":false}}"#;

const A_MEMBER: &str = r#"{"Policy":{"IsAdministrator":false,"IsDisabled":false}}"#;

/// How often a change is written before it is said not to stand.
const TRIES: usize = 5;

#[tokio::test(start_paused = true)]
async fn an_administrator_loses_the_role_and_is_then_switched_off() {
    let (came, written) = suspended(ADMINISTERS, Vec::new(), 1).await;
    assert_eq!(came, [Ok(())]);
    assert_eq!(written, [(false, false), (false, true)]);

    let (came, written) = suspended(A_MEMBER, Vec::new(), 1).await;
    assert_eq!(came, [Ok(())]);
    assert_eq!(written, [(false, true)]);

    let broken = vec![Takes::Answers(500); TRIES];
    let (came, written) = suspended(A_MEMBER, broken, 1).await;
    assert!(
        matches!(came.as_slice(), [Err(why)] if why.contains("HTTP 500")
            && !why.contains("administers")),
        "{came:?}"
    );
    assert_eq!(written, [(false, true); TRIES]);
}

#[tokio::test(start_paused = true)]
async fn one_who_lost_the_role_and_is_still_on_is_said_and_finished_when_asked_again() {
    for failing in [
        vec![Takes::Answers(500); TRIES],
        vec![Takes::Answers(403); 2],
        vec![Takes::Silent; TRIES],
        vec![Takes::Loses; TRIES],
    ] {
        let demoted: serde_json::Value = serde_json::from_str(A_MEMBER).unwrap_or_default();
        let demoted = demoted.get("Policy").cloned().unwrap_or_default();
        let mut expected = vec![(false, false)];
        expected.extend(failing.iter().map(|_| (false, true)));
        let mut takes = vec![Takes::PutsBack(demoted)];
        let refused = failing.len() < TRIES;
        takes.extend(failing);
        if !refused {
            expected.push((false, true));
        }
        let (came, written) = suspended(ADMINISTERS, takes, if refused { 3 } else { 2 }).await;
        assert!(
            matches!(came.first(), Some(Err(why))
                if why.contains("administers Jellyfin no more and is still switched on")),
            "{came:?}"
        );
        assert_eq!(came.last(), Some(&Ok(())), "{came:?}");
        if refused {
            expected.push((false, true));
        }
        assert_eq!(written, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn the_only_administrator_keeps_the_role_and_is_not_switched_off() {
    let refused = vec![Takes::Answers(403)];
    let (came, written) = suspended(ADMINISTERS, refused, 1).await;
    assert!(
        matches!(came.as_slice(), [Err(why)] if why.contains("the only account that has it")
            && why.contains("still switched on")),
        "{came:?}"
    );
    assert_eq!(written, [(false, false)]);

    let broken = vec![Takes::Answers(500); TRIES];
    let (came, written) = suspended(ADMINISTERS, broken, 1).await;
    assert!(
        matches!(came.as_slice(), [Err(why)] if why.contains("HTTP 500")),
        "{came:?}"
    );
    assert_eq!(written, [(false, false); TRIES]);

    let (came, written) = suspended(ADMINISTERS, vec![Takes::Answers(400)], 1).await;
    assert!(
        matches!(came.as_slice(), [Err(why)] if why.contains("HTTP 400")),
        "{came:?}"
    );
    assert_eq!(written, [(false, false)]);
}

const LIMITED: Allowed = Allowed {
    libraries: None,
    age_limit: Some(12),
    unrated: None,
};

/// What setting a limit came to where Jellyfin does with each change what `takes` says, and
/// every policy it was asked to keep.
async fn limited(takes: Vec<Takes>) -> (Result<(), Failure>, Vec<serde_json::Value>) {
    let fake = changing(HELD, takes);
    let came = reader(&fake).allow(ANA, &LIMITED).await;
    (came, asked(&fake))
}

#[tokio::test(start_paused = true)]
async fn a_change_jellyfin_says_it_took_and_does_not_hold_is_written_again() {
    let (came, asked) = limited(vec![Takes::Loses; TRIES - 1]).await;
    assert!(came.is_ok(), "{came:?}");
    assert_eq!(asked.len(), TRIES);
    let limits = |policy: &serde_json::Value| policy.get("MaxParentalRating") == Some(&12.into());
    assert!(asked.iter().all(limits), "{asked:?}");

    let (came, asked) = limited(vec![Takes::Loses; TRIES]).await;
    assert!(
        matches!(&came, Err(Failure::Refused { detail, .. })
            if detail.contains("does not hold the change")),
        "{came:?}"
    );
    assert_eq!(asked.len(), TRIES);
}

#[tokio::test(start_paused = true)]
async fn what_was_changed_before_is_put_right_where_jellyfin_undoes_it_with_a_change() {
    let undone = serde_json::json!({
        "EnableAllFolders": true, "IsDisabled": true, "EnableRemoteAccess": true,
        "MaxParentalRating": 12,
    });
    let (came, asked) = limited(vec![Takes::PutsBack(undone)]).await;
    assert!(came.is_ok(), "{came:?}");
    let remote: Vec<_> = asked
        .iter()
        .map(|policy| policy.get("EnableRemoteAccess").cloned())
        .collect();
    assert_eq!(remote, [Some(false.into()), Some(false.into())]);
}

#[tokio::test(start_paused = true)]
async fn a_change_that_got_no_answer_is_read_back_before_anything_is_said() {
    let (came, asked) = limited(vec![Takes::KeepsSilent]).await;
    assert!(came.is_ok(), "{came:?}");
    assert_eq!(asked.len(), 1);

    let (came, asked) = limited(vec![Takes::Silent; TRIES]).await;
    assert!(matches!(came, Err(Failure::Unavailable { .. })), "{came:?}");
    assert_eq!(asked.len(), TRIES);

    let (came, asked) = limited(vec![Takes::GoesDark]).await;
    assert!(came.is_err(), "{came:?}");
    assert_eq!(asked.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_library_jellyfin_writes_without_dashes_is_the_one_asked_for() {
    let chosen = Allowed {
        libraries: Some(vec!["F137A2DD-21BB-C1B9-9AA5-C0F6BF02A805".to_owned()]),
        age_limit: None,
        unrated: None,
    };
    let held = |libraries: serde_json::Value| {
        Takes::PutsBack(serde_json::json!({
            "EnableAllFolders": false, "IsDisabled": true, "EnableRemoteAccess": false,
            "EnabledFolders": libraries, "InvalidLoginAttemptCount": 3,
        }))
    };
    for (libraries, writes) in [
        (serde_json::json!(["f137a2dd21bbc1b99aa5c0f6bf02a805"]), 1),
        (serde_json::json!([]), 2),
    ] {
        let fake = changing(HELD, vec![held(libraries)]);
        assert!(reader(&fake).allow(ANA, &chosen).await.is_ok());
        assert_eq!(asked(&fake).len(), writes);
    }
}

#[tokio::test]
async fn a_claimable_account_is_switched_on_bounded_and_narrowed() {
    let chosen = Allowed {
        libraries: Some(vec!["films".to_owned()]),
        age_limit: None,
        unrated: Some(Unrated::HeldBack),
    };
    let policy = written(async |client| client.claimable(ANA, &chosen).await.is_ok()).await;
    assert_eq!(policy.get("IsDisabled"), Some(&serde_json::json!(false)));
    assert_eq!(
        policy.get("InvalidLoginAttemptCount"),
        Some(&serde_json::json!(0))
    );
    assert_eq!(
        policy.get("LoginAttemptsBeforeLockout"),
        Some(&serde_json::json!(5))
    );
    assert_eq!(
        policy.get("EnableAllFolders"),
        Some(&serde_json::json!(false))
    );
    assert_eq!(
        policy.get("EnabledFolders"),
        Some(&serde_json::json!(["films"]))
    );
    assert_eq!(
        policy
            .get("BlockUnratedItems")
            .and_then(serde_json::Value::as_array)
            .map(Vec::len),
        Some(9)
    );
    assert_eq!(
        policy.get("EnableRemoteAccess"),
        Some(&serde_json::json!(false))
    );
}

#[tokio::test]
async fn letting_unrated_things_through_holds_none_back() {
    let chosen = Allowed {
        libraries: None,
        age_limit: None,
        unrated: Some(Unrated::LetThrough),
    };
    let policy = written(async |client| client.allow(ANA, &chosen).await.is_ok()).await;
    assert_eq!(
        policy.get("BlockUnratedItems"),
        Some(&serde_json::json!([]))
    );
}
