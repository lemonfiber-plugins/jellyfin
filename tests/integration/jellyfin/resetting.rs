use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use jellyfin_adapter::jellyfin::Jellyfin;
use lemonfiber_fixtures::http::{Answer, Fake};
use lemonfiber_fixtures::passwords::{a_password, another_password};
use lemonfiber_fixtures::scratch::Scratch;
use lemonfiber_ports::http::{Method, Request, Response};
use lemonfiber_ports::service::{Failure, HoldAside, Household as _};

use super::{administrator, reader, SIGNED_IN};

const ANA: &str = "a7f3a7f3a7f3a7f3a7f3a7f3a7f3a7f3";

const OWNER: &str = "b8e4b8e4b8e4b8e4b8e4b8e4b8e4b8e4";

const OWN: &str = "Jellyfin.Server.Implementations.Users.DefaultAuthenticationProvider";

const REFUSING: &str = "Jellyfin.Server.Implementations.Users.InvalidAuthProvider";

static OLD: LazyLock<String> = LazyLock::new(a_password);

static NEW: LazyLock<String> = LazyLock::new(another_password);

fn no_password() -> String {
    String::new()
}

/// One account at a Jellyfin.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Account {
    id: String,
    name: String,
    password: String,
    provider: String,
    administers: bool,
    off: bool,
    wrong: i64,
    allowed: i64,
    outside_its_hours: bool,
    used: Option<&'static str>,
    sessions: Vec<String>,
}

impl Account {
    fn named(id: &str, name: &str, password: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            password: password.to_owned(),
            provider: OWN.to_owned(),
            administers: false,
            off: false,
            wrong: 0,
            allowed: 5,
            outside_its_hours: false,
            used: None,
            sessions: Vec::new(),
        }
    }

    fn opens(&self, password: &str) -> bool {
        !self.off && !self.outside_its_hours && self.provider == OWN && self.password == password
    }

    fn written(&self) -> serde_json::Value {
        let mut held = serde_json::json!({
            "Id": self.id, "Name": self.name, "HasPassword": true,
            "Policy": {
                "IsAdministrator": self.administers, "IsDisabled": self.off,
                "AuthenticationProviderId": self.provider,
                "InvalidLoginAttemptCount": self.wrong,
                "LoginAttemptsBeforeLockout": self.allowed, "EnableRemoteAccess": false,
            },
        });
        if let (Some(held), Some(at)) = (held.as_object_mut(), self.used) {
            held.insert("LastActivityDate".to_owned(), at.into());
        }
        held
    }
}

/// A Jellyfin keeping its accounts as the pinned one does, which stops answering once it was
/// asked for a number of changes.
struct House {
    accounts: Vec<Account>,
    changes: usize,
    cut_after: Option<usize>,
    opened: usize,
    loses_the_making: bool,
    keeps_the_right: bool,
    /// Whether somebody signs in to an account as soon as it has its name.
    visited: bool,
}

type Shared = Arc<Mutex<House>>;

fn house(ana: Account) -> Shared {
    let mut owner = Account::named(OWNER, "admin", &administrator().password);
    owner.administers = true;
    Arc::new(Mutex::new(House {
        accounts: vec![owner, ana],
        changes: 0,
        cut_after: None,
        opened: 0,
        loses_the_making: false,
        keeps_the_right: false,
        visited: false,
    }))
}

fn seen<T>(house: &Shared, look: impl FnOnce(&mut House) -> T) -> T {
    let mut house = house.lock().unwrap_or_else(PoisonError::into_inner);
    look(&mut house)
}

fn ana(house: &Shared) -> Account {
    seen(house, |house| {
        house
            .accounts
            .iter()
            .find(|one| one.id == ANA)
            .cloned()
            .unwrap_or_else(|| Account::named("", "", &no_password()))
    })
}

/// What `body` holds under `key`, where it is text.
fn text(body: &serde_json::Value, key: &str) -> String {
    let held = body.get(key).and_then(serde_json::Value::as_str);
    held.unwrap_or_default().to_owned()
}

fn reply(status: u16, body: impl Into<String>) -> Response {
    Response {
        status,
        headers: Vec::new(),
        body: body.into(),
    }
}

impl House {
    fn answer(&mut self, request: &Request) -> Response {
        let path = request.url.trim_start_matches("http://127.0.0.1:8096");
        let body: serde_json::Value =
            serde_json::from_str(request.body.as_deref().unwrap_or("null")).unwrap_or_default();
        if self.cut_after.is_some_and(|most| self.changes >= most) {
            return reply(503, "");
        }
        let id = path.split('/').nth(2).unwrap_or_default().to_owned();
        match (request.method, path) {
            (Method::Post, "/Users/AuthenticateByName") => self.signed_in(&body),
            (Method::Post, "/Sessions/Logout") => {
                let carried: String = request
                    .headers
                    .iter()
                    .map(|(_, value)| value.as_str())
                    .collect();
                for account in &mut self.accounts {
                    account
                        .sessions
                        .retain(|token| !carried.contains(token.as_str()));
                }
                reply(204, "")
            }
            (Method::Get, "/System/Info/Public") => Response {
                headers: vec![(
                    "Date".to_owned(),
                    "Tue, 29 Dec 2026 00:48:15 GMT".to_owned(),
                )],
                ..reply(200, r#"{"Id":"here","Version":"12.4.0"}"#)
            },
            (Method::Get, "/Auth/Providers") => {
                reply(200, format!(r#"[{{"Name":"Default","Id":"{OWN}"}}]"#))
            }
            (Method::Get, "/Users") => {
                let held: Vec<_> = self.accounts.iter().map(Account::written).collect();
                reply(200, serde_json::Value::from(held).to_string())
            }
            (Method::Post, "/Users/New") => {
                self.changes += 1;
                let id = "c1d2".repeat(8);
                self.accounts.push(Account::named(
                    &id,
                    &text(&body, "Name"),
                    &text(&body, "Password"),
                ));
                if self.loses_the_making {
                    return reply(503, "");
                }
                self.read(&id)
            }
            (Method::Get, "/System/ActivityLog/Entries?StartIndex=0&Limit=100") => reply(
                200,
                serde_json::json!({ "Items": [{
                    "Id": 1, "Type": "UserCreated", "Date": "2026-12-29T00:48:15.9Z",
                    "UserId": "c1d2".repeat(8),
                }] })
                .to_string(),
            ),
            (Method::Get, path) if path.starts_with("/System/ActivityLog/Entries") => {
                reply(200, r#"{"Items":[]}"#)
            }
            (Method::Get, _) => self.read(&id),
            (Method::Delete, _) => {
                self.accounts.retain(|one| one.id != id);
                reply(204, "")
            }
            (Method::Post, path) if path.ends_with("/Policy") => {
                self.changes += 1;
                self.policy(&id, &body)
            }
            (Method::Post, path) if path == format!("/Users/{id}") => {
                self.changes += 1;
                self.called(&id, &text(&body, "Name"))
            }
            _ => {
                self.changes += 1;
                self.worded(&id, &text(&body, "NewPw"))
            }
        }
    }

    fn signed_in(&mut self, body: &serde_json::Value) -> Response {
        let (name, password) = (text(body, "Username"), text(body, "Pw"));
        self.opened += 1;
        let token = format!("token{}", self.opened);
        let Some(account) = self.accounts.iter_mut().find(|one| one.name == name) else {
            return reply(401, "");
        };
        if account.off || account.outside_its_hours {
            return reply(403, "");
        }
        if !account.opens(&password) {
            account.wrong += 1;
            return reply(401, "");
        }
        account.sessions.push(token.clone());
        reply(
            200,
            serde_json::json!({ "AccessToken": token, "User": { "Id": account.id } }).to_string(),
        )
    }

    fn read(&self, id: &str) -> Response {
        self.accounts.iter().find(|one| one.id == id).map_or_else(
            || reply(404, ""),
            |one| reply(200, one.written().to_string()),
        )
    }

    fn policy(&mut self, id: &str, policy: &serde_json::Value) -> Response {
        let keeps = self.keeps_the_right;
        let Some(account) = self.accounts.iter_mut().find(|one| one.id == id) else {
            return reply(404, "");
        };
        let is = |key: &str| policy[key].as_bool().unwrap_or_default();
        if account.administers && (is("IsDisabled") || (keeps && !is("IsAdministrator"))) {
            return reply(403, "");
        }
        assert_eq!(
            policy["EnableRemoteAccess"], false,
            "what nobody asked to change was changed"
        );
        account.administers = is("IsAdministrator");
        account.off = is("IsDisabled");
        account.provider = text(policy, "AuthenticationProviderId");
        account.wrong = policy["InvalidLoginAttemptCount"]
            .as_i64()
            .unwrap_or_default();
        account.allowed = policy["LoginAttemptsBeforeLockout"]
            .as_i64()
            .unwrap_or_default();
        if account.off {
            account.sessions.clear();
        }
        reply(204, "")
    }

    fn called(&mut self, id: &str, name: &str) -> Response {
        if self.accounts.iter().any(|one| one.name == name) {
            return reply(400, "that name is taken");
        }
        if let Some(account) = self.accounts.iter_mut().find(|one| one.id == id) {
            name.clone_into(&mut account.name);
            if self.visited {
                account.used = Some("2026-12-29T00:48:16Z");
                account.sessions.push("visitor".to_owned());
            }
        }
        reply(204, "")
    }

    fn worded(&mut self, id: &str, password: &str) -> Response {
        if let Some(account) = self.accounts.iter_mut().find(|one| one.id == id) {
            if account.provider == OWN {
                password.clone_into(&mut account.password);
                account.sessions.clear();
            }
        }
        reply(204, "")
    }
}

fn asking(house: &Shared) -> Jellyfin {
    let house = Arc::clone(house);
    let fake = Fake::handing(move |request| {
        let answered = seen(&house, |house| house.answer(&request));
        Box::pin(async move { Ok(answered) })
    });
    reader(&fake)
}

/// The same, with the notes of its adapter in `dir`.
fn noting(house: &Shared, dir: &Scratch) -> Jellyfin {
    asking(house).resetting_beneath(dir.path())
}

fn detail(outcome: Result<(), Failure>) -> String {
    match outcome {
        Err(Failure::Refused { detail, .. }) => detail,
        other => format!("not refused: {other:?}"),
    }
}

/// An account in each state a reset may meet, and whether it is owed the right.
fn met() -> Vec<(&'static str, Account, bool)> {
    let plain = || {
        let mut ana = Account::named(ANA, "ana", &OLD);
        ana.sessions.push("television".to_owned());
        ana
    };
    let with = |change: fn(&mut Account)| {
        let mut ana = plain();
        change(&mut ana);
        ana
    };
    vec![
        ("plain", plain(), false),
        ("off", with(|ana| ana.off = true), false),
        (
            "held",
            with(|ana| {
                REFUSING.clone_into(&mut ana.provider);
                ana.wrong = 9;
            }),
            false,
        ),
        (
            "without a password",
            with(|ana| ana.password.clear()),
            false,
        ),
        ("an administrator", with(|ana| ana.administers = true), true),
        (
            "a held administrator",
            with(|ana| {
                ana.administers = true;
                REFUSING.clone_into(&mut ana.provider);
            }),
            true,
        ),
        ("one that lost the right half-way", plain(), true),
    ]
}

#[tokio::test(start_paused = true)]
async fn a_reset_leaves_the_new_password_alone_and_ends_every_session() {
    for (what, ana_before, owed) in met() {
        let house = house(ana_before);
        let dir = Scratch::new("jellyfin-reset");
        assert!(
            noting(&house, &dir).reset(ANA, &NEW, owed).await.is_ok(),
            "{what}"
        );
        let after = ana(&house);
        assert!(
            after.opens(&NEW) && !after.opens(&OLD) && !after.opens(&no_password()),
            "{what}"
        );
        assert_eq!(after.sessions, Vec::<String>::new(), "{what}");
        assert_eq!((after.administers, after.wrong), (owed, 0), "{what}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_reset_cut_off_at_any_change_opens_to_no_empty_password_and_is_finished_by_the_same() {
    for (what, before, owed) in met() {
        for cut in 0..7 {
            let dir = Scratch::new("jellyfin-cut-off");
            let house = house(before.clone());
            seen(&house, |house| house.cut_after = Some(cut));
            let _ = noting(&house, &dir).reset(ANA, &NEW, owed).await;
            let left = ana(&house);
            let is_untouched = left.password == before.password
                && left.off == before.off
                && left.provider == before.provider;
            assert!(
                is_untouched || !left.opens(&no_password()),
                "{what}, cut off after {cut}: {left:?}"
            );

            seen(&house, |house| house.cut_after = None);
            let again = noting(&house, &dir).reset(ANA, &NEW, owed).await;
            let after = ana(&house);
            assert!(again.is_ok(), "{what}, cut off after {cut}: {again:?}");
            assert!(
                after.opens(&NEW) && !after.opens(&OLD) && !after.opens(&no_password()),
                "{what}, cut off after {cut}: {after:?}"
            );
            assert_eq!(after.administers, owed, "{what}, cut off after {cut}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn what_a_reset_may_not_touch_is_refused_and_left_as_it_was() {
    let mut administrator = Account::named(ANA, "ana", &OLD);
    administrator.administers = true;
    let house_of_one = house(administrator.clone());
    let told = detail(asking(&house_of_one).reset(ANA, &NEW, false).await);
    assert!(told.contains("nothing was changed"), "{told}");
    assert_eq!(ana(&house_of_one), administrator);

    let told = detail(asking(&house_of_one).reset(ANA, &NEW, true).await);
    assert!(told.contains("nowhere to note"), "{told}");
    assert_eq!(ana(&house_of_one), administrator);

    seen(&house_of_one, |house| house.keeps_the_right = true);
    let dir = Scratch::new("jellyfin-kept");
    let told = detail(noting(&house_of_one, &dir).reset(ANA, &NEW, true).await);
    assert!(told.contains("nothing was changed"), "{told}");
    assert_eq!(ana(&house_of_one), administrator);

    let mut elsewhere = Account::named(ANA, "ana", &OLD);
    elsewhere.provider = "A.Plugin.Of.Its.Own".to_owned();
    let outside = house(elsewhere.clone());
    assert!(matches!(
        asking(&outside).reset(ANA, &NEW, false).await,
        Err(Failure::Unsupported { detail, .. }) if detail.contains("not kept at Jellyfin")
    ));
    assert_eq!(ana(&outside), elsewhere);

    let plain = house(Account::named(ANA, "ana", &OLD));
    let told = detail(asking(&plain).reset(OWNER, &NEW, true).await);
    assert!(told.contains("lemonfiber itself"), "{told}");
    assert!(detail(asking(&plain).reset(ANA, &no_password(), false).await).contains("no password"));
    assert!(detail(asking(&plain).reset("../ana", &NEW, false).await).contains("an account"));
    assert_eq!(seen(&plain, |house| house.changes), 0);
}

#[tokio::test(start_paused = true)]
async fn a_right_that_could_not_be_asked_for_is_told_as_not_known() {
    let mut administrator = Account::named(ANA, "ana", &OLD);
    administrator.administers = true;
    let house = house(administrator);
    let shared = Arc::clone(&house);
    let fake = Fake::handing(move |request| {
        let is_policy = request.url.ends_with("/Policy");
        let answered = if is_policy {
            reply(503, "")
        } else {
            seen(&shared, |house| house.answer(&request))
        };
        Box::pin(async move {
            if is_policy {
                Err(lemonfiber_ports::http::Unreachable {
                    url: request.url,
                    reason: "gone".to_owned(),
                    attempts: 1,
                    connected: true,
                    timed_out: false,
                })
            } else {
                Ok(answered)
            }
        })
    });
    let dir = Scratch::new("jellyfin-no-answer");
    let client = reader(&fake).resetting_beneath(dir.path());
    let told = detail(client.reset(ANA, &NEW, true).await);
    assert!(told.contains("could not be seen"), "{told}");
}

#[tokio::test(start_paused = true)]
async fn an_administrator_whose_reset_was_cut_off_is_kept_off_and_said_until_it_is_run_again() {
    let mut administrator = Account::named(ANA, "ana", &OLD);
    administrator.administers = true;
    let house = house(administrator);
    let dir = Scratch::new("jellyfin-owed");
    seen(&house, |house| house.cut_after = Some(3));
    assert!(noting(&house, &dir).reset(ANA, &NEW, true).await.is_err());
    seen(&house, |house| house.cut_after = None);

    let heard = Arc::new(lemonfiber_fixtures::heard::Heard::default());
    let restarted = Arc::new(noting(&house, &dir));
    let round = Arc::clone(&restarted).giving_back(heard.clone());
    let _ = tokio::time::timeout(std::time::Duration::from_secs(30), round).await;
    assert!(ana(&house).off);
    assert_eq!(heard.said().len(), 1);

    assert!(restarted.reset(ANA, &NEW, false).await.is_ok());
    let after = ana(&house);
    assert!(after.administers && after.opens(&NEW) && !after.opens(&OLD));

    Arc::new(asking(&house)).giving_back(heard.clone()).await;
    assert_eq!(heard.said().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_account_whose_new_password_is_refused_is_switched_off_again() {
    let mut ana_before = Account::named(ANA, "ana", &OLD);
    ana_before.outside_its_hours = true;
    let shut = house(ana_before);

    let told = detail(asking(&shut).reset(ANA, &NEW, false).await);

    assert!(
        told.contains("switched off") && !told.contains(NEW.as_str()),
        "{told}"
    );
    assert!(ana(&shut).off);

    let mut ana_before = Account::named(ANA, "ana", &OLD);
    ana_before.outside_its_hours = true;
    let stuck = house(ana_before);
    let shared = Arc::clone(&stuck);
    let fake = Fake::handing(move |request| {
        let is_late = request.url.ends_with("/Policy") && seen(&shared, |house| house.changes) >= 3;
        let answered = if is_late {
            reply(500, "")
        } else {
            seen(&shared, |house| house.answer(&request))
        };
        Box::pin(async move { Ok(answered) })
    });
    let told = detail(reader(&fake).reset(ANA, &NEW, false).await);
    assert!(told.contains("could not be switched off"), "{told}");
}

fn aside(provider: &str) -> HoldAside {
    HoldAside {
        provider: provider.to_owned(),
        allowed: 7,
    }
}

#[tokio::test]
async fn lifting_a_hold_puts_back_what_was_set_aside_and_switches_nothing_on() {
    for off in [false, true] {
        let mut held = Account::named(ANA, "ana", &OLD);
        held.provider = REFUSING.to_owned();
        held.wrong = 9;
        held.allowed = -1;
        held.off = off;
        let house = house(held.clone());

        assert!(asking(&house).unhold(ANA, &aside(OWN)).await.is_ok());

        held.provider = OWN.to_owned();
        held.wrong = 0;
        held.allowed = 7;
        assert_eq!(ana(&house), held);
    }
}

#[tokio::test]
async fn an_account_never_locked_is_locked_after_the_number_counted_from_none() {
    for off in [false, true] {
        let mut never = Account::named(ANA, "ana", &OLD);
        never.allowed = -1;
        never.wrong = 7;
        never.off = off;
        let house = house(never.clone());

        assert!(asking(&house).lock_after(ANA, 5).await.is_ok());

        never.allowed = 5;
        never.wrong = 0;
        assert_eq!(ana(&house), never);
    }
}

#[tokio::test]
async fn a_number_that_is_there_stays_and_an_account_held_closed_is_refused() {
    let mut numbered = Account::named(ANA, "ana", &OLD);
    numbered.allowed = 9;
    numbered.wrong = 3;
    let mut closed = Account::named(ANA, "ana", &OLD);
    closed.allowed = -1;
    REFUSING.clone_into(&mut closed.provider);

    let there = house(numbered.clone());
    assert!(asking(&there).lock_after(ANA, 5).await.is_ok());
    assert_eq!(ana(&there), numbered);
    assert!(detail(asking(&there).lock_after(ANA, 0).await).contains("at the least"));
    assert!(detail(asking(&there).lock_after("../ana", 5).await).contains("an account"));

    let held = house(closed.clone());
    assert!(detail(asking(&held).lock_after(ANA, 5).await).contains("held closed"));
    assert_eq!(ana(&held), closed);

    let mut unread = Account::named(ANA, "ana", &OLD);
    unread.allowed = -7;
    let odd = house(unread.clone());
    assert!(detail(asking(&odd).lock_after(ANA, 5).await).contains("does not read"));
    assert_eq!(ana(&odd), unread);
    for house in [there, held, odd] {
        assert_eq!(seen(&house, |house| house.changes), 0);
    }
}

#[tokio::test]
async fn a_number_set_between_the_reading_and_the_write_stays() {
    let mut never = Account::named(ANA, "ana", &OLD);
    never.allowed = -1;
    never.wrong = 3;
    let house = house(never);
    let shared = Arc::clone(&house);
    let reads = Mutex::new(0);
    let fake = Fake::handing(move |request| {
        let is_read = request.method == Method::Get && request.url.ends_with(ANA);
        let mut reads = reads.lock().unwrap_or_else(PoisonError::into_inner);
        *reads += usize::from(is_read);
        let is_second = is_read && *reads == 2;
        let answered = seen(&shared, |house| {
            for account in house
                .accounts
                .iter_mut()
                .filter(|one| is_second && one.id == ANA)
            {
                account.allowed = 9;
            }
            house.answer(&request)
        });
        Box::pin(async move { Ok(answered) })
    });
    assert!(reader(&fake).lock_after(ANA, 5).await.is_ok());
    assert_eq!((ana(&house).allowed, ana(&house).wrong), (9, 3));
}

/// An administrator with a limit of wrong passwords.
fn limited() -> Account {
    let mut limited = Account::named(ANA, "ana", &OLD);
    limited.administers = true;
    limited.allowed = 5;
    limited.wrong = 3;
    limited
}

#[tokio::test]
async fn an_administrator_with_a_limit_is_never_locked_any_more_and_one_without_is_left() {
    let house = house(limited());
    for _ in 0..2 {
        assert!(asking(&house).never_lock(ANA).await.is_ok());
        let ana = ana(&house);
        assert_eq!((ana.allowed, ana.wrong, ana.administers), (-1, 0, true));
        assert_eq!(seen(&house, |house| house.changes), 1);
    }
}

#[tokio::test]
async fn only_an_administrator_whose_limit_reads_loses_it() {
    let mut member = limited();
    member.administers = false;
    let mut closed = limited();
    REFUSING.clone_into(&mut closed.provider);
    for (account, why) in [(member, "does not administer"), (closed, "held closed")] {
        let house = house(account.clone());
        let told = asking(&house).never_lock(ANA).await;
        assert!(
            told.as_ref()
                .is_err_and(|refused| format!("{refused:?}").contains(why)),
            "{told:?}"
        );
        assert_eq!(ana(&house), account);
        assert_eq!(seen(&house, |house| house.changes), 0);
    }
    let unnumbered = format!(r#"{{"Id":"{ANA}","Policy":{{"IsAdministrator":true}}}}"#);
    let fake = Fake::by_path(vec![
        (
            "/System/Info/Public",
            Answer::reply(200, r#"{"Version":"12.4.0"}"#),
        ),
        ("/Users/AuthenticateByName", Answer::reply(200, SIGNED_IN)),
        (ANA, Answer::reply(200, unnumbered)),
    ]);
    assert!(detail(reader(&fake).never_lock(ANA).await).contains("does not read"));
}

/// Somebody takes the role from the account between the reading and the write.
#[tokio::test]
async fn an_account_that_lost_the_role_meanwhile_keeps_its_limit() {
    let house = house(limited());
    let shared = Arc::clone(&house);
    let reads = Mutex::new(0);
    let fake = Fake::handing(move |request| {
        let is_read = request.method == Method::Get && request.url.ends_with(ANA);
        let mut reads = reads.lock().unwrap_or_else(PoisonError::into_inner);
        *reads += usize::from(is_read);
        let is_second = is_read && *reads == 2;
        let answered = seen(&shared, |house| {
            for account in &mut house.accounts {
                account.administers &= !(is_second && account.id == ANA);
            }
            house.answer(&request)
        });
        Box::pin(async move { Ok(answered) })
    });
    assert!(reader(&fake).never_lock(ANA).await.is_ok());
    assert_eq!((ana(&house).allowed, ana(&house).wrong), (5, 3));
}

#[tokio::test]
async fn a_release_that_keeps_no_lock_is_not_given_a_number() {
    for release in ["10.11.11", "10.10.7"] {
        let named = format!(r#"{{"Version":"{release}"}}"#);
        let fake = naming(Answer::reply(200, named));
        assert!(matches!(
            reader(&fake).lock_after(ANA, 5).await,
            Err(Failure::Unsupported { .. })
        ));
        assert!(matches!(
            reader(&fake).never_lock(ANA).await,
            Err(Failure::Unsupported { .. })
        ));
        assert_eq!(fake.requests().len(), 2);
    }
}

/// A Jellyfin answering what it is with `answer`.
fn naming(answer: Answer) -> Arc<Fake> {
    Fake::by_path(vec![("/System/Info/Public", answer)])
}

#[tokio::test]
async fn a_jellyfin_that_does_not_say_its_release_is_not_said_to_keep_no_lock() {
    let silent = naming(Answer::Silent);
    assert!(matches!(
        reader(&silent).lock_after(ANA, 5).await,
        Err(Failure::Unavailable { .. })
    ));
    for unread in ["{}", r#"{"Version":"twelve"}"#] {
        let fake = naming(Answer::reply(200, unread));
        assert!(detail(reader(&fake).lock_after(ANA, 5).await).contains("release"));
        assert_eq!(fake.requests().len(), 1);
    }
}

#[tokio::test]
async fn an_account_not_held_is_left_alone_and_no_provider_is_put_back_that_takes_no_password() {
    let mut plain = Account::named(ANA, "ana", &OLD);
    plain.wrong = 3;
    let house = house(plain.clone());
    let client = asking(&house);

    assert!(client.unhold(ANA, &aside(OWN)).await.is_ok());
    for provider in [REFUSING, "own", ""] {
        let told = detail(client.unhold(ANA, &aside(provider)).await);
        assert!(told.contains("signs accounts in by a password"), "{told}");
    }
    assert!(detail(client.unhold("../ana", &aside(OWN)).await).contains("an account"));

    assert_eq!(ana(&house), plain);
    assert_eq!(seen(&house, |house| house.changes), 0);
}

fn bea(house: &Shared) -> Option<Account> {
    seen(house, |house| {
        let bea = "c1d2".repeat(8);
        house.accounts.iter().find(|one| one.id == bea).cloned()
    })
}

#[tokio::test(start_paused = true)]
async fn an_account_made_with_a_password_opens_with_that_alone() {
    for visited in [false, true] {
        let dir = Scratch::new("jellyfin-invited");
        let house = house(Account::named(ANA, "ana", &OLD));
        let client = asking(&house).inviting_beneath(dir.path());
        seen(&house, |house| house.visited = visited);

        let made = client.invite("bea", Some(NEW.as_str())).await.ok();

        assert!(made.is_some_and(|made| made.name == "bea" && made.claimed));
        assert!(bea(&house).is_some_and(|bea| bea.opens(&NEW)
            && !bea.opens(&no_password())
            && bea.sessions.is_empty()));

        let told = client.invite("ANA", Some(NEW.as_str())).await.err();
        assert!(told.is_some_and(|why| why.to_string().contains("already")));
    }
}

#[tokio::test]
async fn an_account_is_given_no_empty_password_and_none_is_made_that_cannot_be_noted() {
    let house = house(Account::named(ANA, "ana", &OLD));
    let client = asking(&house);
    assert!(client.invite("bea", Some("")).await.is_err());
    assert!(client.invite("bea", Some(NEW.as_str())).await.is_err());
    assert_eq!(seen(&house, |house| house.changes), 0);
}

#[tokio::test(start_paused = true)]
async fn an_account_whose_making_was_cut_off_is_put_right_while_the_adapter_runs() {
    for used in [false, true] {
        let dir = Scratch::new("jellyfin-put-right");
        let house = house(Account::named(ANA, "ana", &OLD));
        let client = Arc::new(asking(&house).inviting_beneath(dir.path()));
        seen(&house, |house| house.cut_after = Some(1));
        assert!(client.invite("bea", Some(NEW.as_str())).await.is_err());
        assert!(bea(&house).is_some_and(|bea| bea.name != "bea"));
        seen(&house, |house| {
            house.cut_after = None;
            if let Some(made) = house.accounts.last_mut() {
                made.used = used.then_some("2026-12-01T00:00:00Z");
            }
        });
        let heard = Arc::new(lemonfiber_fixtures::heard::Heard::default());

        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            client.putting_right(heard.clone()),
        )
        .await;

        if used {
            assert!(bea(&house).is_some_and(|left| left.off));
            assert_eq!(heard.said().len(), 1);
        } else {
            assert_eq!(bea(&house), None);
            assert!(heard.said().is_empty());
        }
    }
    let nowhere = Arc::new(asking(&house(Account::named(ANA, "ana", &OLD))));
    nowhere
        .putting_right(Arc::new(lemonfiber_fixtures::heard::Heard::default()))
        .await;
}

#[tokio::test(start_paused = true)]
async fn an_account_whose_making_was_never_answered_is_taken_away_and_may_be_made_again() {
    let dir = Scratch::new("jellyfin-unanswered");
    let house = house(Account::named(ANA, "ana", &OLD));
    let client = asking(&house).inviting_beneath(dir.path());
    seen(&house, |house| house.loses_the_making = true);

    assert!(client.invite("bea", Some(NEW.as_str())).await.is_err());
    assert_eq!(bea(&house), None);

    seen(&house, |house| house.loses_the_making = false);
    assert!(client.invite("bea", Some(NEW.as_str())).await.is_ok());
    assert!(bea(&house).is_some_and(|bea| bea.opens(&NEW) && !bea.opens(&no_password())));
    assert_eq!(seen(&house, |house| house.accounts.len()), 3);
}
