use super::super::Jellyfin;
use super::AccountResource;
use lemonfiber_adapter_kit::endpoint::describe;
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

pub(super) enum Edit<'a> {
    /// What the operator chose it may watch.
    Allow(&'a Allowed),
    /// Switched on, its wrong passwords forgotten, and narrowed to what was chosen. How many
    /// it allows stays as it is.
    Claimable(&'a Allowed),
    /// Switched off, and kept, its wrong passwords forgotten: no administrator any more
    /// first, where it was one.
    Suspend,
    /// Switched off, and allowing [`WRONG_ALLOWED`] wrong passwords where it allows any number.
    Bound,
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
    let mut policy = held(jellyfin, id).await?;
    let administered = matches!(edit, Edit::Suspend)
        && policy.get(ADMINISTRATOR) == Some(&serde_json::Value::Bool(true));
    if administered {
        role_taken(jellyfin, id, &mut policy, STILL_ADMINISTERS).await?;
    }
    edited(&mut policy, edit);

    let done = written(jellyfin, id, &policy)
        .await
        .and_then(|response| taken(jellyfin, &response));
    done.map_err(|why| {
        if administered {
            let detail = format!("{STILL_ON}: {why}");
            jellyfin.endpoint().refused(&detail)
        } else {
            why
        }
    })
}

/// Take the administrator's right from the account `id`, and leave it otherwise as it was,
/// saying `kept` where Jellyfin does not let it be taken.
pub(super) async fn demoted(jellyfin: &Jellyfin, id: &str, kept: &str) -> Result<(), Failure> {
    let mut policy = held(jellyfin, id).await?;
    role_taken(jellyfin, id, &mut policy, kept).await
}

async fn role_taken(
    jellyfin: &Jellyfin,
    id: &str,
    policy: &mut Policy,
    kept: &str,
) -> Result<(), Failure> {
    policy.insert(ADMINISTRATOR.to_owned(), false.into());
    let response = written(jellyfin, id, policy).await?;
    if response.status == FORBIDDEN {
        return Err(jellyfin.endpoint().refused(kept));
    }
    taken(jellyfin, &response)
}

/// Nothing where Jellyfin took a change, and otherwise why not: in its own words where it
/// forbids one and says why, which is no credential refused.
pub(super) fn taken(jellyfin: &Jellyfin, response: &Response) -> Result<(), Failure> {
    let said = serde_json::from_str(&response.body).unwrap_or_else(|_| response.body.clone());
    if response.status != FORBIDDEN || said.trim().is_empty() {
        return jellyfin.endpoint().expect_success(response);
    }
    let answered = Response {
        body: said,
        ..response.clone()
    };
    Err(jellyfin.endpoint().refused(&describe(&answered)))
}

type Policy = serde_json::Map<String, serde_json::Value>;

/// What the account `id` is allowed, as Jellyfin holds it.
async fn held(jellyfin: &Jellyfin, id: &str) -> Result<Policy, Failure> {
    if !crate::shape::an_id(id) {
        return Err(jellyfin.misshapen("an account"));
    }
    let response = jellyfin
        .as_admin(Method::Get, &format!("/Users/{id}"), None)
        .await?;
    let held: AccountResource = jellyfin
        .endpoint()
        .decode(&response, "what the account is allowed could not be read")?;
    Ok(held.policy)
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
        }
        Edit::Suspend => {
            policy.insert(DISABLED.to_owned(), true.into());
            policy.insert(WRONG_SO_FAR.to_owned(), 0.into());
        }
        Edit::Bound => {
            policy.insert(DISABLED.to_owned(), true.into());
            let allows = policy
                .get(WRONG_BEFORE_LOCKOUT)
                .and_then(serde_json::Value::as_i64);
            if allows.is_none_or(|most| most == ANY_NUMBER) {
                policy.insert(WRONG_BEFORE_LOCKOUT.to_owned(), WRONG_ALLOWED.into());
            }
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

/// What Jellyfin answers to a change it lets nobody make, as to the role of the only account
/// that has it.
const FORBIDDEN: u16 = 403;

const STILL_ADMINISTERS: &str = "the account administers Jellyfin and is still switched on: \
     Jellyfin did not let the role be taken from it, as it does not from the only account \
     that has it";

const STILL_ON: &str = "the account administers Jellyfin no more and is still switched on, so \
     ask again";

const DISABLED: &str = "IsDisabled";

const PROVIDER: &str = "AuthenticationProviderId";

const WRONG_SO_FAR: &str = "InvalidLoginAttemptCount";

const WRONG_BEFORE_LOCKOUT: &str = "LoginAttemptsBeforeLockout";

/// How many wrong passwords an account allows that is made here.
const WRONG_ALLOWED: i64 = 5;

/// What Jellyfin writes where an account allows any number of wrong passwords.
const ANY_NUMBER: i64 = -1;
