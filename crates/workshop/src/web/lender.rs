//! The lender the adapter hosts ask for a person's token (I-P15b, #2926).
//!
//! A press opens its handle as the person; the host asks this lender for
//! their token at every call, and a key of no sign-in answers signed-out
//! with nothing sent. The token lives in the memory of this process alone,
//! in the web's session or the program's sign-in that holds it: it rides
//! once, on the press call to the adapter host, and in no log, page, URL,
//! error or session record. The agent's shell and the factory's adapters
//! inherit neither it nor the workshop's open sockets: the lender is reached
//! only in-process, and what it lends is that sign-in's own token, for the
//! pass alone.

use std::sync::Arc;

use tehas_adapter_api::site::Lender;
use tehas_ports::{AccountId, At, PersonKey, PersonToken, Secret, Token};

use workshop_auth::Auth;

use crate::people::{Moment, People};

/// The workshop's lender: it knows persons only as the sessions of `auth`
/// and the sign-ins of `people` do, by the key of the one that holds them.
pub(crate) struct Sessions {
    auth: Arc<Auth>,
    people: Arc<People>,
}

impl Sessions {
    pub(crate) fn new(auth: Arc<Auth>, people: Arc<People>) -> Arc<Sessions> {
        Arc::new(Sessions { auth, people })
    }
}

impl Lender for Sessions {
    fn lend(&self) -> Option<Token> {
        // The App's own token is the seam's business, not this lender's.
        None
    }

    /// The person of the session or the sign-in `key` names, with the account
    /// id and the true end the gateway answered. Nothing is lent after the
    /// kept end.
    fn person(&self, key: &PersonKey) -> Option<PersonToken> {
        let now = Moment::now();
        let of_program = self.people.person_by_key(key.as_str(), now);
        let person = of_program.or_else(|| self.auth.person_by_key(key.as_str(), now.wall))?;
        Some(PersonToken::new(
            Token::new(
                Secret::new(person.token().to_owned()),
                At::new(person.ends()),
            ),
            AccountId::new(person.account().to_owned()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use workshop_auth::{Person, Sites};

    use super::*;
    use crate::web::App;

    const LANDING: &str = "https://industry.example.org";

    fn person(token: &str) -> Person {
        let ends = net::now() + 3600;
        Person::signed_in("person-1".into(), "7".into(), token.into(), ends)
    }

    /// The person's session of the web on `app`, by its key.
    struct Web {
        auth: Arc<Auth>,
        cookie: String,
        person: Person,
    }

    impl Web {
        fn of(auth: &Arc<Auth>, token: &str) -> Web {
            let person = person(token);
            let id = auth.session_for(person.clone(), net::now()).unwrap();
            Web {
                auth: Arc::clone(auth),
                cookie: format!("{}={id}", workshop_auth::cookie_names(LANDING).0),
                person,
            }
        }

        fn is_in(&self) -> bool {
            self.auth.person(Some(&self.cookie), net::now()).is_some()
        }
    }

    fn auth() -> Arc<Auth> {
        let origin = LANDING.to_owned();
        Arc::new(Auth::new(Sites { origin }))
    }

    fn token_of(lender: &Sessions, key: &str) -> Option<String> {
        let lent = lender.person(&PersonKey::new(key.to_owned()))?;
        assert_eq!(lent.who.as_str(), "7");
        let left = lent.token.until.secs() - net::now();
        assert!((3500..=3600).contains(&left), "the token's own end: {left}");
        Some(lent.token.secret.expose().to_owned())
    }

    /// Each key is lent the token of its own sign-in, while that one lasts, and
    /// a handle is no key.
    #[test]
    fn a_key_is_lent_the_token_of_its_own_sign_in() {
        let (auth, people) = (auth(), Arc::<People>::default());
        let lender = Sessions::new(Arc::clone(&auth), Arc::clone(&people));
        let web = Web::of(&auth, "of-the-web");
        let one = person("of-one");
        let two = person("of-two");
        let (key_one, key_two) = (one.key().to_owned(), two.key().to_owned());
        let handle = people.open(one, Moment::now()).unwrap();
        people.open(two, Moment::now()).unwrap();
        let web_key = web.person.key();
        assert_eq!(token_of(&lender, web_key).as_deref(), Some("of-the-web"));
        assert_eq!(token_of(&lender, &key_one).as_deref(), Some("of-one"));
        assert_eq!(token_of(&lender, &key_two).as_deref(), Some("of-two"));
        assert_eq!(token_of(&lender, handle.expose()), None);
        people.end(handle.expose());
        assert_eq!(token_of(&lender, &key_one), None);
        assert_eq!(token_of(&lender, &key_two).as_deref(), Some("of-two"));
        assert!(web.is_in());
    }

    /// Whoever holds the person of a frame is lent a token for as long as the
    /// sign-in the frame came from lasts, and none after it, however it ended.
    #[test]
    fn a_frame_s_person_is_lent_nothing_once_the_handle_has_ended() {
        type End = fn(&People, &str, &str);
        let ends: [End; 2] = [
            |people, handle, _| people.end(handle),
            |people, _, key| {
                let asked = people.person_by_key(key, Moment::now()).unwrap();
                people.end_refused(&asked, Moment::now());
            },
        ];
        for end in ends {
            let (auth, people) = (auth(), Arc::<People>::default());
            let lender = Sessions::new(auth, Arc::clone(&people));
            let now = Moment::now();
            let handle = people.open(person("of-one"), now).unwrap();
            let verifier = "a".repeat(43);
            let asked = workshop_auth::challenge(&verifier);
            let code = people.frame_code(handle.expose(), "crane", &asked, now);
            let id = people.frame_take("crane", code.unwrap().expose(), &verifier, now);
            let id = id.unwrap();
            let held = people.frame_person("crane", id.expose(), now).unwrap();
            assert_eq!(token_of(&lender, held.key()).as_deref(), Some("of-one"));
            end(&people, handle.expose(), held.key());
            assert_eq!(token_of(&lender, held.key()), None);
            assert!(people.frame_person("crane", id.expose(), now).is_none());
        }
    }

    #[test]
    fn a_refused_token_ends_the_sign_ins_of_its_person() {
        let dir = testing::TestDir::new("lender-refused");
        let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = App::new(Arc::new(store), notify, Vec::new());
        let (auth, people) = (auth(), app.people());
        let handle_of = |person: &Person| people.open(person.clone(), Moment::now()).unwrap();
        let lives = |handle: &redact::Secret| {
            let now = Moment::now();
            people.person(handle.expose(), now).is_some()
        };
        let (one, two) = (person("of-one"), person("of-two"));
        let ends = net::now() + 3600;
        let other = Person::signed_in("person-2".into(), "8".into(), "of-other".into(), ends);
        let (first, second) = (handle_of(&one), handle_of(&two));
        let others = handle_of(&other);
        let web = Web::of(&auth, "of-the-web");

        // As a call has the person, by the handle.
        let asked = |handle: &redact::Secret| {
            let now = Moment::now();
            people.person(handle.expose(), now).unwrap()
        };
        let of_first = asked(&first);

        // A handle that was given back before its question was asked.
        let given_back = handle_of(&person("of-three"));
        let of_given_back = asked(&given_back);
        people.end(given_back.expose());
        let lender = Sessions::new(Arc::clone(&auth), app.people());
        assert_eq!(token_of(&lender, of_given_back.key()), None);
        app.refused_by_provider(&auth, &of_given_back);
        assert!(lives(&first) && lives(&second) && web.is_in());
        app.refused_by_provider(&auth, &of_first);
        assert!(!lives(&first) && !lives(&second));
        assert!(lives(&others) && web.is_in());
        // Its second refused call comes after the person signed in again: an
        // ended handle does nothing else.
        let again = handle_of(&person("of-four"));
        app.refused_by_provider(&auth, &of_first);
        assert!(lives(&again) && lives(&others) && web.is_in());
        app.refused_by_provider(&auth, &web.person);
        assert!(!web.is_in() && lives(&others));
    }
    /// Whether somebody is still signed in is no question of the code host. A
    /// refusal that comes after it, for a sign-in that ended meanwhile, still
    /// ends the others of the account that were there, on either door.
    #[test]
    fn a_look_at_who_is_signed_in_hides_no_refusal() {
        let dir = testing::TestDir::new("lender-looked");
        let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = App::new(Arc::new(store), notify, Vec::new());
        let (auth, people) = (auth(), app.people());
        app.sign_in_with(Arc::clone(&auth));

        let open = |token| people.open(person(token), Moment::now()).unwrap();
        let (one, beside) = (open("of-one"), open("of-two"));
        let person_of = |handle: &redact::Secret| people.person(handle.expose(), Moment::now());
        let asked = person_of(&one).unwrap();
        assert!(app.is_signed_in(&asked));
        people.end(one.expose());
        assert!(!app.is_signed_in(&asked));
        app.refused_by_provider(&auth, &asked);
        assert!(person_of(&beside).is_none(), "the program's");

        let (one, beside) = (Web::of(&auth, "of-one"), Web::of(&auth, "of-two"));
        let asked = auth.person(Some(&one.cookie), net::now()).unwrap();
        assert!(app.is_signed_in(&asked));
        auth.sign_out(Some(&one.cookie), net::now());
        assert!(!app.is_signed_in(&asked));
        app.refused_by_provider(&auth, &asked);
        assert!(!beside.is_in(), "the web's");
    }
}
