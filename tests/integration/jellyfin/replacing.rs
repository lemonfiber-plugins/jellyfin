use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use jellyfin_adapter::credential::{Credential, Holding};
use jellyfin_adapter::jellyfin::Jellyfin;
use lemonfiber_fixtures::heard::Heard;
use lemonfiber_fixtures::http::Fake;
use lemonfiber_fixtures::passwords::another_password;
use lemonfiber_ports::http::{Request, Response, Unreachable};
use lemonfiber_ports::service::{Failure, MediaServer as _};

use super::{a_word, administrator, jellyfin, BASE};

const OWNER: &str = "a7f3a7f3a7f3a7f3a7f3a7f3a7f3a7f3";

const ANOTHER: &str = "b8e4b8e4b8e4b8e4b8e4b8e4b8e4b8e4";

/// A session: its token, its device and whose it is.
type Session = (String, String, String);

/// What the server was asked to set a password to, and from which.
type Set = (String, String);

/// A Jellyfin with one administrator, whose password it keeps well or badly.
#[derive(Default)]
struct Room {
    password: String,
    sessions: Vec<Session>,
    opened: usize,
    /// How many devices sign in again once every other session was ended.
    returning: usize,
    /// How many new passwords it loses, saying that it took each.
    loses: usize,
    /// Whether nothing answers any more.
    gone: bool,
    /// Whether it says that it took a password and opens with none.
    shuts: bool,
    /// Whether it answers no sign-in once a new password was set.
    dazed: bool,
    /// Whether it cannot say who is signed in where.
    unread: bool,
    set: Vec<Set>,
}

/// The administrator's password as lemonfiber wrote it last.
struct Written(Mutex<Credential>);

impl Holding for Written {
    fn credential(&self) -> Result<Credential, &'static str> {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(held.clone())
    }
}

impl Written {
    fn now(&self, password: &str) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        password.clone_into(&mut held.password);
    }
}

struct House {
    room: Arc<Mutex<Room>>,
    fake: Arc<Fake>,
    held: Arc<Written>,
    client: Arc<Jellyfin>,
}

fn house(room: Room) -> House {
    let room = Arc::new(Mutex::new(Room {
        password: administrator().password,
        ..room
    }));
    let shared = Arc::clone(&room);
    let fake = Fake::handing(move |request| {
        let mut room = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let answered = (!room.gone).then(|| room.answer(&request));
        Box::pin(async move {
            answered
                .map(|(status, body)| Response {
                    status,
                    headers: Vec::new(),
                    body,
                })
                .ok_or(Unreachable {
                    url: request.url,
                    reason: "gone".to_owned(),
                    attempts: 1,
                    connected: false,
                    timed_out: false,
                })
        })
    });
    let held = Arc::new(Written(Mutex::new(administrator())));
    let client = Arc::new(Jellyfin::new(
        Arc::clone(&fake) as _,
        BASE,
        Arc::clone(&held) as _,
    ));
    House {
        room,
        fake,
        held,
        client,
    }
}

impl House {
    fn seen<T>(&self, look: impl FnOnce(&mut Room) -> T) -> T {
        look(&mut self.room.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn password(&self) -> String {
        self.seen(|room| room.password.clone())
    }

    /// Replace the password, and write the new one down where that is done, as lemonfiber
    /// does.
    async fn replaced(&self, password: &str) -> Result<(), Failure> {
        self.client.replace_admin_password(password).await?;
        self.held.now(password);
        Ok(())
    }

    /// Let the adapter's own round run for `seconds`, and what it said.
    async fn passing(&self, seconds: u64) -> Vec<String> {
        let heard = Arc::new(Heard::default());
        let round = Arc::clone(&self.client).looking_again(heard.clone());
        let _ = tokio::time::timeout(Duration::from_secs(seconds), round).await;
        heard.said()
    }
}

impl Room {
    fn answer(&mut self, request: &Request) -> (u16, String) {
        let carried: String = request
            .headers
            .iter()
            .filter(|(name, _)| name == "Authorization")
            .map(|(_, value)| value.clone())
            .collect();
        let path = request.url.trim_start_matches(BASE);
        let body: serde_json::Value =
            serde_json::from_str(request.body.as_deref().unwrap_or("null")).unwrap_or_default();
        let text = |key: &str| {
            let held = body.get(key).and_then(serde_json::Value::as_str);
            held.unwrap_or_default().to_owned()
        };
        if path == "/Users/AuthenticateByName" {
            return self.signed_in(&text("Pw"), &carried);
        }
        let Some(asking) = self
            .sessions
            .iter()
            .find(|(token, _, _)| carried.contains(&format!("\"{token}\"")))
            .cloned()
        else {
            return (401, String::new());
        };
        match path {
            "/Sessions/Logout" => {
                self.sessions.retain(|session| *session != asking);
                (204, String::new())
            }
            "/Devices" if self.unread => (500, String::new()),
            "/Devices" => {
                let items: Vec<_> = self
                    .sessions
                    .iter()
                    .map(
                        |(_, device, user)| serde_json::json!({ "Id": device, "LastUserId": user }),
                    )
                    .collect();
                (200, serde_json::json!({ "Items": items }).to_string())
            }
            _ => self.changed(&asking, &text("CurrentPw"), &text("NewPw")),
        }
    }

    fn signed_in(&mut self, password: &str, carried: &str) -> (u16, String) {
        if self.dazed && self.set.iter().any(|(from, to)| from != to) {
            return (500, String::new());
        }
        if password != self.password {
            return (401, String::new());
        }
        let device = carried
            .split("DeviceId=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or_default()
            .to_owned();
        self.opened += 1;
        let token = format!("token{}", self.opened);
        self.sessions
            .retain(|(_, at, user)| *at != device || user != OWNER);
        self.sessions
            .push((token.clone(), device, OWNER.to_owned()));
        let answered = serde_json::json!({ "AccessToken": token, "User": { "Id": OWNER } });
        (200, answered.to_string())
    }

    fn changed(&mut self, asking: &Session, current: &str, password: &str) -> (u16, String) {
        if current != self.password {
            return (403, String::new());
        }
        self.set.push((current.to_owned(), password.to_owned()));
        self.sessions
            .retain(|session| session == asking || session.2 != OWNER);
        if current == password && self.returning > 0 {
            self.returning -= 1;
            self.sessions.push((
                format!("back{}", self.returning),
                "sofa".to_owned(),
                OWNER.to_owned(),
            ));
        }
        if self.shuts && current != password {
            self.password = another_password();
        } else if current != password && self.loses > 0 {
            self.loses -= 1;
        } else {
            password.clone_into(&mut self.password);
        }
        (204, String::new())
    }
}

fn signed_in(device: &str, user: &str) -> Session {
    (format!("of-{device}"), device.to_owned(), user.to_owned())
}

fn detail(outcome: Result<(), Failure>) -> String {
    match outcome {
        Err(Failure::Refused { detail, .. }) => detail,
        other => format!("not refused: {other:?}"),
    }
}

#[tokio::test]
async fn every_other_session_of_the_account_ends_before_its_password_is_replaced() {
    let (old, new) = (administrator().password, a_word());
    let house = house(Room {
        sessions: vec![
            signed_in("tablet", OWNER),
            signed_in("tablet", ANOTHER),
            signed_in("sofa", ANOTHER),
        ],
        ..Room::default()
    });

    assert!(house.replaced(&new).await.is_ok());

    assert_eq!(house.password(), new);
    house.seen(|room| {
        assert_eq!(room.set, [(old.clone(), old.clone()), (old, new)]);
        let left: Vec<_> = room.sessions.iter().map(|one| one.2.as_str()).collect();
        assert_eq!(left, [ANOTHER, ANOTHER]);
    });
}

#[tokio::test]
async fn sessions_that_come_back_are_ended_again_and_do_not_keep_the_password_from_changing() {
    for (returning, endings) in [(1, 2), (9, 3)] {
        let house = house(Room {
            returning,
            ..Room::default()
        });
        assert!(house.replaced(&a_word()).await.is_ok());
        house.seen(|room| {
            let to_itself = room.set.iter().filter(|(from, to)| from == to).count();
            assert_eq!(to_itself, endings);
            assert_eq!(room.password, a_word());
        });
    }
}

#[tokio::test]
async fn a_new_password_jellyfin_loses_is_set_again_and_one_it_keeps_losing_is_not_in_force() {
    let twice = house(Room {
        loses: 2,
        ..Room::default()
    });
    assert!(twice.replaced(&a_word()).await.is_ok());
    assert_eq!(twice.password(), a_word());

    let always = house(Room {
        loses: 3,
        ..Room::default()
    });
    let told = detail(always.replaced(&a_word()).await);
    assert!(told.contains("not in force"), "{told}");
    assert_eq!(always.password(), administrator().password);
    assert!(always.seen(|room| room.sessions.is_empty()));
}

#[tokio::test]
async fn nothing_is_changed_where_the_password_in_force_or_the_look_is_refused() {
    let moved = house(Room::default());
    moved.seen(|room| room.password = another_password());
    assert!(matches!(
        moved.replaced(&a_word()).await,
        Err(Failure::Unauthorised { .. })
    ));
    assert!(moved.seen(|room| room.set.is_empty()));

    let unread = house(Room {
        unread: true,
        ..Room::default()
    });
    let told = detail(unread.replaced(&a_word()).await);
    assert!(told.contains("HTTP 500"), "{told}");
    assert_eq!(unread.password(), administrator().password);

    let empty = house(Room::default());
    assert!(detail(empty.replaced("").await).contains("no replacement"));
    assert!(empty.fake.requests().is_empty());

    let fake = Fake::silent();
    assert!(jellyfin(&fake)
        .replace_admin_password(&a_word())
        .await
        .is_err());
    assert!(fake.requests().is_empty());
}

#[tokio::test]
async fn a_password_in_force_refused_at_the_change_stops_there() {
    let signed_in = format!(r#"{{"AccessToken":"token","User":{{"Id":"{OWNER}"}}}}"#);
    let fake = Fake::in_turn(vec![
        lemonfiber_fixtures::http::Answer::reply(200, signed_in),
        lemonfiber_fixtures::http::Answer::reply(403, ""),
        lemonfiber_fixtures::http::Answer::reply(204, ""),
    ]);
    let told = detail(super::reader(&fake).replace_admin_password(&a_word()).await);
    assert!(told.contains("nothing was changed"), "{told}");
    assert_eq!(fake.requests().len(), 3);

    let nameless = Fake::in_turn(vec![
        lemonfiber_fixtures::http::Answer::reply(200, r#"{"AccessToken":"token"}"#),
        lemonfiber_fixtures::http::Answer::reply(204, ""),
    ]);
    let told = detail(
        super::reader(&nameless)
            .replace_admin_password(&a_word())
            .await,
    );
    assert!(told.contains("no account"), "{told}");
    assert_eq!(nameless.requests().len(), 2);
}

#[tokio::test]
async fn a_new_password_that_opens_nothing_is_refused_and_not_unauthorised() {
    let house = house(Room {
        shuts: true,
        ..Room::default()
    });
    let told = detail(house.replaced(&a_word()).await);
    assert!(told.contains("did not take the new password"), "{told}");
}

#[tokio::test]
async fn a_sign_in_that_proves_nothing_after_the_change_leaves_it_unknown() {
    let house = house(Room {
        dazed: true,
        ..Room::default()
    });
    let came = house.replaced(&a_word()).await;
    assert!(matches!(came, Err(Failure::Unavailable { .. })), "{came:?}");
    assert_eq!(house.password(), a_word());
}

#[tokio::test]
async fn the_password_in_force_may_be_set_once_more() {
    let house = house(Room::default());
    assert!(house.replaced(&administrator().password).await.is_ok());
    assert_eq!(house.password(), administrator().password);
}

#[tokio::test(start_paused = true)]
async fn a_password_undone_within_the_minute_is_set_again_and_said_without_either() {
    let house = house(Room::default());
    assert!(house.passing(5).await.is_empty());
    assert!(house.replaced(&a_word()).await.is_ok());
    house.seen(|room| room.password = administrator().password);

    assert!(house.passing(59).await.is_empty());
    assert_eq!(house.password(), administrator().password);
    let said = house.passing(2).await;

    assert_eq!(house.password(), a_word());
    assert!(
        matches!(said.as_slice(), [one] if one.contains("was set again")
            && !one.contains(&a_word()) && !one.contains(&administrator().password)),
        "{said:?}"
    );
    let asked = house.fake.requests().len();
    assert!(house.passing(600).await.is_empty());
    assert_eq!(house.fake.requests().len(), asked);
}

#[tokio::test(start_paused = true)]
async fn a_password_that_cannot_be_set_again_is_said() {
    let house = house(Room::default());
    assert!(house.replaced(&a_word()).await.is_ok());
    house.seen(|room| {
        room.password = administrator().password;
        room.loses = 3;
    });
    let said = house.passing(61).await;
    assert!(
        matches!(said.as_slice(), [one] if one.contains("could not be set again")
            && !one.contains(&a_word())),
        "{said:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn only_the_last_of_two_replacements_is_looked_at_and_holds() {
    let house = house(Room::default());
    let second = another_password();
    assert!(house.replaced(&a_word()).await.is_ok());
    assert!(house.passing(30).await.is_empty());
    assert!(house.replaced(&second).await.is_ok());

    assert!(house.passing(120).await.is_empty());

    assert_eq!(house.password(), second);
    house.seen(|room| {
        let last = room.set.last().map(|(_, to)| to.clone());
        assert_eq!(last, Some(second));
    });
}

#[tokio::test(start_paused = true)]
async fn a_look_leaves_alone_what_lemonfiber_holds_no_more_and_waits_for_an_answer() {
    let moved = house(Room::default());
    assert!(moved.replaced(&a_word()).await.is_ok());
    moved.held.now(&another_password());
    let asked = moved.fake.requests().len();
    assert!(moved.passing(61).await.is_empty());
    assert_eq!(moved.fake.requests().len(), asked);

    let gone = house(Room::default());
    assert!(gone.replaced(&a_word()).await.is_ok());
    gone.seen(|room| {
        room.password = administrator().password;
        room.gone = true;
    });
    assert!(gone.passing(61).await.is_empty());
    gone.seen(|room| room.gone = false);
    assert_eq!(gone.passing(61).await.len(), 1);
    assert_eq!(gone.password(), a_word());
}
