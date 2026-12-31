//! The password of the account lemonfiber signs in to Jellyfin with, replaced and seen to hold.
//!
//! Jellyfin writes an account back whole as it had it in memory once a device that was quiet
//! for over a minute is active again, and with it the password it had. So every other session
//! of the account is ended first, by setting the password in force to itself, which ends no
//! session of anybody else. The new password then has to open and the one before to be
//! refused, and a minute later that is looked at once more. Once the new one was set, a sign-in
//! that says neither leaves it unknown which one is in force, whatever kept it from saying so.

use std::sync::Arc;
use std::time::Duration;

use adapter_kit_jellyfin::client::{Opened, ADAPTER_DEVICE, SETUP_DEVICE};
use lemonfiber_ports::http::Method;
use lemonfiber_ports::narration::Narrator;
use lemonfiber_ports::service::Failure;
use serde::Deserialize;
use tokio::sync::{Mutex, Notify};
use tokio::time::Instant;

use super::{Family, Jellyfin, SERVICE};
use crate::credential::Credential;
use crate::shape::an_id;

/// How often the other sessions are ended before the password is replaced although one is
/// open: somebody who keeps signing in opens another each time.
const ENDINGS: usize = 3;

/// How often the new password is set before it is said not to hold.
const SETS: usize = 3;

/// How long after a replacement it is looked at once more.
const AGAIN_AFTER: Duration = Duration::from_secs(60);

const NOT_IN_FORCE: &str = "Jellyfin did not take the password in force, so nothing was changed";

const NOT_TAKEN: &str = "Jellyfin did not take the new password at a sign-in";

const NOT_HELD: &str = "Jellyfin still opens with the password before after the new one was set \
     several times, so the new one is not in force";

/// A replacement to look at once more, which is the last one alone.
struct Look {
    before: String,
    set: String,
    due: Instant,
}

/// The replacement to look at once more, held by whoever changes the password while it does.
#[derive(Default)]
pub(super) struct Replacing {
    look: Mutex<Option<Look>>,
    noted: Notify,
}

#[derive(Deserialize)]
struct Devices {
    #[serde(rename = "Items")]
    items: Vec<Device>,
}

/// One device, as somebody signed in on it.
#[derive(Deserialize)]
struct Device {
    #[serde(rename = "Id", default)]
    id: String,
    #[serde(rename = "LastUserId", default)]
    user: String,
}

impl Jellyfin {
    /// Look at each replaced password once more a minute later, for as long as this runs, and
    /// set it again where the one before it opens again, saying so through `narrator`.
    pub async fn looking_again(self: Arc<Self>, narrator: Arc<dyn Narrator>) {
        loop {
            let look = self.replacing.look.lock().await;
            let due = look.as_ref().map(|look| look.due);
            drop(look);
            let Some(due) = due else {
                self.replacing.noted.notified().await;
                continue;
            };
            tokio::time::sleep_until(due).await;
            if let Some(said) = looked(&self).await {
                narrator.say(&said).await;
            }
        }
    }
}

/// Replace the password in force with `replacement`, and note that to look at once more.
pub(super) async fn replaced(jellyfin: &Jellyfin, replacement: &str) -> Result<(), Failure> {
    if replacement.is_empty() {
        return Err(jellyfin
            .endpoint()
            .refused_itself("no replacement password was given"));
    }
    let mut look = jellyfin.replacing.look.lock().await;
    let in_force = jellyfin.credential()?;
    let session = jellyfin.server.signed_in(&in_force, SETUP_DEVICE).await?;
    put(jellyfin, &in_force, session, replacement).await?;
    *look = Some(Look {
        before: in_force.password,
        set: replacement.to_owned(),
        due: Instant::now() + AGAIN_AFTER,
    });
    jellyfin.replacing.noted.notify_one();
    Ok(())
}

/// Look at the last replacement where it is due, and what is to be said of it. One that
/// lemonfiber does not hold any more is let go, and one Jellyfin does not answer is looked at
/// again later.
async fn looked(jellyfin: &Jellyfin) -> Option<String> {
    let mut waiting = jellyfin.replacing.look.lock().await;
    let look = waiting.take_if(|look| look.due <= Instant::now())?;
    let held = jellyfin.credential().ok()?;
    if held.password != look.set {
        return None;
    }
    let before = Credential {
        username: held.username,
        password: look.before.clone(),
    };
    jellyfin.server.ask_again(&before);
    match opened(jellyfin, &before).await {
        Ok(None) => None,
        Ok(Some(session)) => Some(match put(jellyfin, &before, session, &look.set).await {
            Ok(()) => "Jellyfin opened again with the administrator's password before, so the one \
                       in force was set again"
                .to_owned(),
            Err(why) => format!(
                "Jellyfin opened again with the administrator's password before, and the one in \
                 force could not be set again: {why}"
            ),
        }),
        Err(_) => {
            *waiting = Some(Look {
                due: Instant::now() + AGAIN_AFTER,
                ..look
            });
            None
        }
    }
}

/// Have the account of `session`, which `before` opens, open with `password` alone, and sign
/// out at the end.
async fn put(
    jellyfin: &Jellyfin,
    before: &Credential,
    mut session: Opened,
    password: &str,
) -> Result<(), Failure> {
    let done = held_to(jellyfin, before, &mut session, password).await;
    left(jellyfin, &session).await;
    done
}

/// [`put`], leaving in `session` the one that is open.
async fn held_to(
    jellyfin: &Jellyfin,
    before: &Credential,
    session: &mut Opened,
    password: &str,
) -> Result<(), Failure> {
    if !an_id(&session.user) {
        return Err(jellyfin
            .endpoint()
            .refused_itself("the sign-in named no account Jellyfin could hold"));
    }
    for _ in 0..ENDINGS {
        changed(jellyfin, session, &before.password, &before.password).await?;
        if alone(jellyfin, session).await? {
            break;
        }
    }
    let after = Credential {
        username: before.username.clone(),
        password: password.to_owned(),
    };
    for _ in 0..SETS {
        changed(jellyfin, session, &before.password, password).await?;
        jellyfin.server.given(&after);
        let new = opened(jellyfin, &after).await.map_err(|_| unknown())?;
        let old = if before.password == password {
            None
        } else {
            opened(jellyfin, before).await.map_err(|_| unknown())?
        };
        match (new, old) {
            (_, Some(old)) => *session = old,
            (Some(new), None) => {
                *session = new;
                return Ok(());
            }
            (None, None) => return Err(jellyfin.endpoint().refused_itself(NOT_TAKEN)),
        }
    }
    Err(jellyfin.endpoint().refused_itself(NOT_HELD))
}

/// The new password set, and whether it is in force not known.
fn unknown() -> Failure {
    Failure::Unavailable {
        service: SERVICE.to_owned(),
    }
}

/// Set the password of the account of `session` from `current` to `password`, which ends every
/// other session of that account.
async fn changed(
    jellyfin: &Jellyfin,
    session: &Opened,
    current: &str,
    password: &str,
) -> Result<(), Failure> {
    let body = serde_json::json!({ "CurrentPw": current, "NewPw": password }).to_string();
    let path = format!("/Users/{}/Password", session.user);
    let changing = Family::carried(
        &jellyfin.request(Method::Post, &path, Some(body)),
        &session.token,
    );
    let response = jellyfin.endpoint().send(&changing).await?;
    match jellyfin.endpoint().expect_success(&response) {
        Err(Failure::Unauthorised { .. }) => Err(jellyfin.endpoint().refused_itself(NOT_IN_FORCE)),
        answered => answered,
    }
}

/// Whether the account of `session` is signed in on no device but the adapter's own.
async fn alone(jellyfin: &Jellyfin, session: &Opened) -> Result<bool, Failure> {
    let looking = Family::carried(
        &jellyfin.request(Method::Get, "/Devices", None),
        &session.token,
    );
    let response = jellyfin.endpoint().send(&looking).await?;
    let devices: Devices = jellyfin
        .endpoint()
        .decode(&response, "who is signed in where could not be read")?;
    let named = |id: &str| id.replace('-', "").to_lowercase();
    Ok(!devices.items.iter().any(|device| {
        named(&device.user) == named(&session.user)
            && ![ADAPTER_DEVICE, SETUP_DEVICE].contains(&device.id.as_str())
    }))
}

/// The session signing in with `credential` opens, or nothing where Jellyfin refuses it.
async fn opened(jellyfin: &Jellyfin, credential: &Credential) -> Result<Option<Opened>, Failure> {
    match jellyfin.server.signed_in(credential, SETUP_DEVICE).await {
        Err(why) if why.is_unauthorised() => Ok(None),
        signed => signed.map(Some),
    }
}

/// `session` signed out, which takes the device it was opened as out of the devices
/// Jellyfin shows its administrator. Not being signed out undoes nothing that was done.
pub(super) async fn left(jellyfin: &Jellyfin, session: &Opened) {
    let leaving = Family::carried(
        &jellyfin.request(Method::Post, "/Sessions/Logout", None),
        &session.token,
    );
    let _ = jellyfin.endpoint().send(&leaving).await;
}
