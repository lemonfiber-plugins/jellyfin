//! What an account may do and watch, changed and seen to stand.
//!
//! Jellyfin 10.11 writes an account back whole as it had it in memory once one of its devices
//! is active again, which undoes a change made at that moment although it was answered as done.
//! So an account is read back after each change and compared whole with what it was and what
//! was asked, and the change is written again where it does not stand.

use std::time::Duration;

use super::super::Jellyfin;
use super::AccountResource;
use lemonfiber_ports::http::{Method, Response};
use lemonfiber_ports::service::{Allowed, Failure, HoldAside, Unrated};

const EVERY_LIBRARY: &str = "EnableAllFolders";

const CHOSEN_LIBRARIES: &str = "EnabledFolders";

const AGE_LIMIT: &str = "MaxParentalRating";

const UNRATED_KINDS: [&str; 9] = [
    "Movie",
    "Trailer",
    "Series",
    "Music",
    "Book",
    "LiveTvChannel",
    "LiveTvProgram",
    "ChannelContent",
    "Other",
];

const UNRATED: &str = "BlockUnratedItems";

type Policy = serde_json::Map<String, serde_json::Value>;

/// How often a change is written before it is said not to stand.
const TRIES: usize = 5;

/// How long is waited before a change is written again.
const BETWEEN: Duration = Duration::from_millis(200);

const UNSTOOD: &str = "the account does not hold the change it was asked to take, so ask again";

pub(super) enum Edit<'a> {
    /// What the operator chose it may watch.
    Allow(&'a Allowed),
    /// Switched on, its wrong passwords forgotten, bounded from here on, and narrowed to
    /// what was chosen.
    Claimable(&'a Allowed),
    /// Switched off, and kept, its wrong passwords forgotten: no administrator any more
    /// first, where it was one.
    Suspend,
    /// An administrator no more, and otherwise as it was.
    Demote,
    /// Signed in by the server's own passwords, and switched off in the same write.
    Shut,
    /// Switched on, its wrong passwords forgotten.
    Open,
    /// An administrator, and otherwise as it was.
    Promote,
    /// What a hold set aside put back, its wrong passwords forgotten.
    Unhold(&'a HoldAside),
}

pub(super) async fn rewritten(
    jellyfin: &Jellyfin,
    id: &str,
    edit: &Edit<'_>,
) -> Result<(), Failure> {
    if !crate::shape::an_id(id) {
        return Err(jellyfin.misshapen("an account"));
    }
    let mut policy = held(jellyfin, id).await?;
    let administered = matches!(edit, Edit::Suspend)
        && policy.get(ADMINISTRATOR) == Some(&serde_json::Value::Bool(true));
    if administered {
        policy.insert(ADMINISTRATOR.to_owned(), false.into());
        if let Some(refusal) = stood(jellyfin, id, &policy).await? {
            if refusal.status == KEPT {
                return Err(jellyfin.endpoint().refused(STILL_ADMINISTERS));
            }
            return jellyfin.endpoint().expect_success(&refusal);
        }
    }
    edited(&mut policy, edit);

    let done = stood(jellyfin, id, &policy)
        .await
        .and_then(|refusal| match refusal {
            Some(refusal) => jellyfin.endpoint().expect_success(&refusal),
            None => Ok(()),
        });
    done.map_err(|why| {
        if administered {
            let detail = format!("{STILL_ON}: {why}");
            jellyfin.endpoint().refused(&detail)
        } else {
            why
        }
    })
}

async fn held(jellyfin: &Jellyfin, id: &str) -> Result<Policy, Failure> {
    let response = jellyfin
        .as_admin(Method::Get, &format!("/Users/{id}"), None)
        .await?;
    jellyfin
        .endpoint()
        .decode(&response, "what the account is allowed could not be read")
        .map(|held: AccountResource| held.policy)
}

/// Write `policy` on the account `id` until the account reads so, answering Jellyfin's refusal
/// where it refuses. One it did not answer, or failed at, may stand all the same, so it is
/// read back like any other.
async fn stood(
    jellyfin: &Jellyfin,
    id: &str,
    policy: &Policy,
) -> Result<Option<Response>, Failure> {
    let mut last = jellyfin.endpoint().refused(UNSTOOD);
    for tried in 0..TRIES {
        if tried > 0 {
            tokio::time::sleep(BETWEEN).await;
        }
        let failed = match written(jellyfin, id, policy).await {
            Ok(refusal) if (400..500).contains(&refusal.status) => return Ok(Some(refusal)),
            Ok(response) => jellyfin.endpoint().expect_success(&response).err(),
            Err(why) => Some(why),
        };
        match held(jellyfin, id).await {
            Ok(now) if stands(&now, policy) => return Ok(None),
            Ok(_) => last = failed.unwrap_or_else(|| jellyfin.endpoint().refused(UNSTOOD)),
            Err(why) => return Err(failed.unwrap_or(why)),
        }
    }
    Err(last)
}

/// Whether `now` holds all of `policy`, but for how many wrong passwords were counted, which
/// moves with whoever signs in.
fn stands(now: &Policy, policy: &Policy) -> bool {
    policy
        .iter()
        .filter(|(key, _)| *key != WRONG_SO_FAR)
        .all(|(key, value)| alike(now.get(key).unwrap_or(&serde_json::Value::Null), value))
}

/// Whether two values are one to Jellyfin, which writes an id with dashes or without.
fn alike(one: &serde_json::Value, other: &serde_json::Value) -> bool {
    use serde_json::Value::{Array, String};
    match (one, other) {
        (Array(one), Array(other)) => {
            one.len() == other.len() && one.iter().zip(other).all(|(one, other)| alike(one, other))
        }
        (String(one), String(other)) => one
            .replace('-', "")
            .eq_ignore_ascii_case(&other.replace('-', "")),
        _ => one == other,
    }
}

async fn written(jellyfin: &Jellyfin, id: &str, policy: &Policy) -> Result<Response, Failure> {
    let body = serde_json::Value::Object(policy.clone()).to_string();
    let path = format!("/Users/{id}/Policy");
    jellyfin.as_admin(Method::Post, &path, Some(body)).await
}

fn edited(policy: &mut Policy, edit: &Edit<'_>) {
    match edit {
        Edit::Allow(allowed) => narrowed(policy, allowed),
        Edit::Claimable(allowed) => {
            narrowed(policy, allowed);
            policy.insert(DISABLED.to_owned(), false.into());
            policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
            policy.insert(WRONG_BEFORE_LOCKOUT.to_owned(), WRONG_ALLOWED.into());
        }
        Edit::Suspend => {
            policy.insert(DISABLED.to_owned(), true.into());
            policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
        }
        Edit::Demote => {
            policy.insert(ADMINISTRATOR.to_owned(), false.into());
        }
        Edit::Shut => {
            policy.insert(PROVIDER.to_owned(), super::OWN_PROVIDER.into());
            policy.insert(DISABLED.to_owned(), true.into());
        }
        Edit::Open => {
            policy.insert(DISABLED.to_owned(), false.into());
            policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
        }
        Edit::Promote => {
            policy.insert(ADMINISTRATOR.to_owned(), true.into());
        }
        Edit::Unhold(aside) => {
            policy.insert(PROVIDER.to_owned(), aside.provider.clone().into());
            policy.insert(WRONG_BEFORE_LOCKOUT.to_owned(), aside.allowed.into());
            policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
        }
    }
}

fn narrowed(policy: &mut Policy, allowed: &Allowed) {
    if let Some(libraries) = &allowed.libraries {
        policy.insert(EVERY_LIBRARY.to_owned(), false.into());
        policy.insert(CHOSEN_LIBRARIES.to_owned(), libraries.clone().into());
    }
    if let Some(limit) = allowed.age_limit {
        policy.insert(AGE_LIMIT.to_owned(), limit.into());
    }
    if let Some(unrated) = allowed.unrated {
        let kinds = match unrated {
            Unrated::HeldBack => UNRATED_KINDS.to_vec(),
            Unrated::LetThrough => Vec::new(),
        };
        policy.insert(UNRATED.to_owned(), kinds.into());
    }
}

const ADMINISTRATOR: &str = "IsAdministrator";

/// What Jellyfin answers where the role is asked of the only account that has it.
const KEPT: u16 = 403;

const STILL_ADMINISTERS: &str = "the account administers Jellyfin and is still switched on: \
     Jellyfin did not let the role be taken from it, as it does not from the only account \
     that has it";

const STILL_ON: &str = "the account administers Jellyfin no more and is still switched on, so \
     ask again";

const DISABLED: &str = "IsDisabled";

const PROVIDER: &str = "AuthenticationProviderId";

const WRONG_SO_FAR: &str = "InvalidLoginAttemptCount";

const WRONG_BEFORE_LOCKOUT: &str = "LoginAttemptsBeforeLockout";

const WRONG_ALLOWED: i64 = 5;
