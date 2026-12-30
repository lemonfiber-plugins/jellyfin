//! A Jellyfin somebody runs themselves, let in to by its owner: which one answers, a code its
//! owner approves or one sign-in of theirs, the account lemonfiber makes for itself with it,
//! and that account's own leaving.
//!
//! Whatever session lets lemonfiber in is used to make that account alone and is signed out
//! before anything is answered. The secret behind a code opens a session of the owner's for
//! as long as Jellyfin keeps it, so it is held in memory alone and dropped once the account
//! is made.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use adapter_kit_jellyfin::client::{Opened, PUBLIC_INFO};
use async_trait::async_trait;
use lemonfiber_ports::http::Method;
use lemonfiber_ports::service::{
    Answering, ApprovalCode, Connecting, Failure, FolderSeen, Guessing, LetIn, LetInBy, OwnAccount,
};
use serde::Deserialize;
use tokio::time::Instant;

use super::furnishing::{Library, NOT_THERE, VALIDATE_PATH};
use super::{Family, Jellyfin, Speaking, AUTHORIZATION_HEADER};
use crate::credential::Credential;
use crate::shape::an_id;
use adapter_kit_jellyfin::client::Dialect;

/// The device lemonfiber is let in as, apart from the ones it signs in as itself.
const LETTING_IN_DEVICE: &str = "lemonfiber-letting-in";

const INITIATE: &str = "/QuickConnect/Initiate";

const BY_CODE: &str = "/Users/AuthenticateWithQuickConnect";

/// What Jellyfin answers where Quick Connect is off, or a sign-in is refused.
const REFUSED: [u16; 2] = [401, 403];

/// How long Jellyfin keeps a code.
const CODE_KEPT: Duration = Duration::from_secs(600);

/// The oldest minor of Jellyfin 10 this adapter is made for.
const OLDEST_OF_TEN: u32 = 11;

/// The code last asked for.
#[derive(Default)]
pub(super) struct Codes(Mutex<Option<Code>>);

struct Code {
    secret: String,
    asked: Instant,
}

impl Codes {
    fn keep(&self, code: Option<Code>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = code;
    }

    /// The secret of the code last asked for, where Jellyfin still keeps it.
    fn standing(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|code| code.asked.elapsed() < CODE_KEPT)
            .map(|code| code.secret.clone())
    }
}

#[derive(Deserialize)]
struct PublicInfo {
    #[serde(rename = "Id", default)]
    id: String,
    #[serde(rename = "ServerName", default)]
    name: String,
    #[serde(rename = "Version", default)]
    version: String,
    #[serde(rename = "StartupWizardCompleted")]
    set_up: Option<bool>,
}

#[derive(Deserialize)]
struct Issued {
    #[serde(rename = "Code", default)]
    code: String,
    #[serde(rename = "Secret", default)]
    secret: String,
}

#[derive(Deserialize)]
struct Entered {
    #[serde(rename = "AccessToken", default)]
    token: String,
    #[serde(rename = "User", default)]
    user: Named,
}

#[derive(Deserialize, Default)]
struct Named {
    #[serde(rename = "Id", default)]
    id: String,
    #[serde(rename = "Name", default)]
    name: String,
    #[serde(rename = "Policy", default)]
    policy: serde_json::Map<String, serde_json::Value>,
}

const ADMINISTRATOR: &str = "IsAdministrator";

const HIDDEN: &str = "IsHidden";

const EVERY_LIBRARY: &str = "EnableAllFolders";

/// The major and minor `version` starts with, where it starts with numbers.
fn numbered(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    Some((major, parts.next()?.parse().ok()?))
}

/// What a session could be opened to.
enum Session {
    Opened(Opened),
    Not(LetIn),
}

#[async_trait]
impl Connecting for Jellyfin {
    async fn who(&self) -> Result<Answering, Failure> {
        let response = self
            .endpoint()
            .send(&self.request(Method::Get, PUBLIC_INFO, None))
            .await?;
        let info: PublicInfo = self
            .endpoint()
            .decode(&response, "the public system info could not be read")?;
        let set_up =
            info.set_up
                .filter(|_| an_id(&info.id))
                .ok_or_else(|| Failure::Unavailable {
                    service: super::SERVICE.to_owned(),
                })?;
        Ok(Answering {
            supported: matches!(
                numbered(&info.version),
                Some((10, OLDEST_OF_TEN..) | (12, _))
            ),
            id: info.id,
            name: info.name,
            version: info.version,
            set_up,
        })
    }

    async fn guessing(&self, version: &str) -> Result<Guessing, Failure> {
        Ok(match numbered(version) {
            Some((10, OLDEST_OF_TEN..)) => Guessing::LocksNone,
            Some((12, _)) => Guessing::LocksWhereSet,
            _ => Guessing::NotKnown,
        })
    }

    async fn ask_in(&self) -> Result<Option<ApprovalCode>, Failure> {
        self.is_the_one_held_for().await?;
        self.codes.keep(None);
        let response = self
            .endpoint()
            .send(&letting_in(self, INITIATE, None))
            .await?;
        if REFUSED.contains(&response.status) {
            return Ok(None);
        }
        let issued: Issued = self
            .endpoint()
            .decode(&response, "Jellyfin would not issue a code")?;
        if issued.code.is_empty() || issued.secret.is_empty() {
            return Err(self.endpoint().refused("Jellyfin issued an empty code"));
        }
        self.codes.keep(Some(Code {
            secret: issued.secret,
            asked: Instant::now(),
        }));
        Ok(Some(ApprovalCode {
            code: issued.code,
            lasts_s: u32::try_from(CODE_KEPT.as_secs()).unwrap_or(u32::MAX),
        }))
    }

    async fn let_in(&self, by: &LetInBy, account: &OwnAccount) -> Result<LetIn, Failure> {
        let session = match by {
            LetInBy::Code {} => by_code(self).await?,
            LetInBy::SigningIn { name, password } => signing_in(self, name, password).await?,
        };
        let session = match session {
            Session::Opened(session) => session,
            Session::Not(came) => return Ok(came),
        };
        let made = made(self, &session, account).await;
        super::setup::left(self, &session).await;
        let made = made?;
        if !matches!(made, LetIn::NameTaken {}) {
            self.codes.keep(None);
        }
        Ok(made)
    }

    async fn sees(&self, folder: &str, entry: &str) -> Result<FolderSeen, Failure> {
        let body = serde_json::json!({
            "Path": beneath(folder, entry), "ValidateWritable": false, "IsFile": true,
        });
        let response = self
            .as_admin(Method::Post, VALIDATE_PATH, Some(body.to_string()))
            .await?;
        let seen = response.status != NOT_THERE;
        if seen {
            self.endpoint().expect_success(&response)?;
        }
        Ok(FolderSeen {
            seen,
            read_by: self
                .libraries()
                .await
                .map_err(|failure| self.unquoted(failure))?
                .into_iter()
                .filter(|library| reads_within(library, folder))
                .map(|library| library.name)
                .collect(),
        })
    }

    async fn leave(&self, id: &str) -> Result<(), Failure> {
        if !an_id(id) {
            return Err(self.misshapen("an account"));
        }
        let response = self.as_admin(Method::Get, "/Users/Me", None).await?;
        let me: Named = self
            .endpoint()
            .decode(&response, "the account signed in as could not be read")?;
        if me.id != id {
            return Err(self
                .endpoint()
                .refused("that is not the account lemonfiber signs in as"));
        }
        let response = self
            .as_admin(Method::Delete, &format!("/Users/{id}"), None)
            .await?;
        self.endpoint().expect_success(&response)
    }
}

/// Whether the machine that names `path` so is one that writes `\\` between the steps of a path
/// and reads its letters without their case.
fn on_windows(path: &str) -> bool {
    !path.starts_with('/')
}

/// `entry`, its steps joined with `/`, in `folder`, written as the machine that names `folder`
/// so writes a path.
fn beneath(folder: &str, entry: &str) -> String {
    if on_windows(folder) && folder.contains('\\') {
        format!("{}\\{}", folder.trim_end_matches('\\'), entry.replace('/', "\\"))
    } else {
        format!("{}/{entry}", folder.trim_end_matches('/'))
    }
}

/// The steps of `path`, as the machine that names it so tells them apart.
fn steps(path: &str) -> Vec<String> {
    let windows = on_windows(path);
    path.split(|letter| letter == '/' || (windows && letter == '\\'))
        .filter(|step| !step.is_empty())
        .map(|step| {
            if windows {
                step.to_lowercase()
            } else {
                step.to_owned()
            }
        })
        .collect()
}

/// Whether `library` reads `folder`, or a folder it is in: a path is another's only where each
/// of its steps is.
fn reads_within(library: &Library, folder: &str) -> bool {
    let asked = steps(folder);
    library.locations.iter().any(|location| {
        !location.is_empty()
            && on_windows(location) == on_windows(folder)
            && asked.starts_with(&steps(location))
    })
}

impl Jellyfin {
    /// `failure`, without the words the server refused with, which may name a library that has
    /// nothing to do with the stack.
    fn unquoted(&self, failure: Failure) -> Failure {
        match failure {
            Failure::Refused { .. } => self
                .endpoint()
                .refused("the libraries the server holds could not be read"),
            other => other,
        }
    }
}

/// A request to `path` from [`LETTING_IN_DEVICE`].
fn letting_in(
    jellyfin: &Jellyfin,
    path: &str,
    body: Option<String>,
) -> lemonfiber_ports::http::Request {
    let mut request = jellyfin.request(Method::Post, path, body);
    request.headers.push((
        AUTHORIZATION_HEADER.to_owned(),
        Speaking::signing_in(LETTING_IN_DEVICE),
    ));
    request
}

/// The session the owner's approval of the code opens. Jellyfin answers a code nobody
/// approved and one it has forgotten alike, so which it was is read from when it was asked.
async fn by_code(jellyfin: &Jellyfin) -> Result<Session, Failure> {
    let Some(secret) = jellyfin.codes.standing() else {
        jellyfin.codes.keep(None);
        return Ok(Session::Not(LetIn::Lapsed {}));
    };
    jellyfin.is_the_one_held_for().await?;
    let body = serde_json::json!({ "Secret": secret }).to_string();
    let response = jellyfin
        .endpoint()
        .send(&letting_in(jellyfin, BY_CODE, Some(body)))
        .await?;
    if response.status == NOT_THERE || REFUSED.contains(&response.status) {
        return Ok(Session::Not(LetIn::Waiting {}));
    }
    let entered: Entered = jellyfin
        .endpoint()
        .decode(&response, "Jellyfin would not open a session for the code")?;
    if entered.token.is_empty() || !an_id(&entered.user.id) {
        return Err(jellyfin
            .endpoint()
            .refused("the approved code opened no session"));
    }
    Ok(Session::Opened(Opened {
        token: entered.token,
        user: entered.user.id,
    }))
}

/// The session one sign-in as `name` with `password` opens.
async fn signing_in(jellyfin: &Jellyfin, name: &str, password: &str) -> Result<Session, Failure> {
    let theirs = Credential {
        username: name.to_owned(),
        password: password.to_owned(),
    };
    match jellyfin.server.signed_in(&theirs, LETTING_IN_DEVICE).await {
        Ok(session) => Ok(Session::Opened(session)),
        Err(Failure::Unauthorised { .. }) => Ok(Session::Not(LetIn::NotTheirs {})),
        Err(failure) => Err(failure),
    }
}

/// `account` made as `session`, administering the server; the one there already where it is
/// the one lemonfiber made before, whose password it holds.
async fn made(
    jellyfin: &Jellyfin,
    session: &Opened,
    account: &OwnAccount,
) -> Result<LetIn, Failure> {
    let me: Named = asked(jellyfin, session, (Method::Get, "/Users/Me", None)).await?;
    if me.policy.get(ADMINISTRATOR) != Some(&true.into()) {
        return Ok(LetIn::NoAdministrator {});
    }
    let held: Vec<Named> = asked(jellyfin, session, (Method::Get, "/Users", None)).await?;
    let there = held
        .into_iter()
        .find(|one| one.name.to_lowercase() == account.name.to_lowercase());
    let id = match there {
        Some(there) if ours(jellyfin, account).await? => there.id,
        Some(_) => return Ok(LetIn::NameTaken {}),
        None => {
            let body = serde_json::json!({ "Name": account.name, "Password": account.password });
            let made: Named = asked(
                jellyfin,
                session,
                (Method::Post, "/Users/New", Some(body.to_string())),
            )
            .await?;
            made.id
        }
    };
    if !an_id(&id) {
        return Err(jellyfin
            .endpoint()
            .refused("Jellyfin made an account and did not say which"));
    }
    let path = format!("/Users/{id}");
    let mut policy = asked::<Named>(jellyfin, session, (Method::Get, &path, None))
        .await?
        .policy;
    for right in [ADMINISTRATOR, HIDDEN, EVERY_LIBRARY] {
        policy.insert(right.to_owned(), true.into());
    }
    let body = serde_json::Value::Object(policy).to_string();
    let request = jellyfin.request(Method::Post, &format!("{path}/Policy"), Some(body));
    let response = jellyfin
        .endpoint()
        .send(&Family::carried(&request, &session.token))
        .await?;
    jellyfin.endpoint().expect_success(&response)?;
    Ok(LetIn::Made { id })
}

/// Whether `account` signs in with the password lemonfiber holds for it.
async fn ours(jellyfin: &Jellyfin, account: &OwnAccount) -> Result<bool, Failure> {
    match signing_in(jellyfin, &account.name, &account.password).await? {
        Session::Opened(session) => {
            super::setup::left(jellyfin, &session).await;
            Ok(true)
        }
        Session::Not(_) => Ok(false),
    }
}

/// What Jellyfin answers `session` asking for a path.
async fn asked<T: serde::de::DeserializeOwned>(
    jellyfin: &Jellyfin,
    session: &Opened,
    (method, path, body): (Method, &str, Option<String>),
) -> Result<T, Failure> {
    let request = jellyfin.request(method, path, body);
    let response = jellyfin
        .endpoint()
        .send(&Family::carried(&request, &session.token))
        .await?;
    jellyfin
        .endpoint()
        .decode(&response, "what the session was answered could not be read")
}
