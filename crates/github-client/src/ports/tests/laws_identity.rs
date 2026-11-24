//! tehas-ports' identity laws, run against the adapter over the fake
//! GitHub, each inside a pass as a consumer would call them.

use std::sync::Arc;

use tehas_ports::{Actor, At, PersonKey, Scope, Secret, Token, laws};

use super::super::bridge::blocking;
use super::{C, project, rig, sent};

#[tokio::test]
async fn a_token_covers_its_set_alone() {
    let r = rig(|_| {});
    let tokens = Arc::clone(&r.tokens);
    let law = blocking(&r.site, C, move |h| {
        let mut id = h.identity(&Actor::Ours(Scope::Full))?;
        // The fake's installation covers every repository of acme but one
        // named `uninstalled`.
        Ok(laws::identity::a_token_covers_its_set_alone(
            &mut *id,
            &*tokens,
            Scope::Read,
            &[project("acme/web"), project("acme/tools")],
            &project("acme/uninstalled"),
        ))
    })
    .await;
    assert_eq!(law, Ok(Ok(())));
    assert_eq!(r.fake.mints(), 1, "the refused set minted nothing");
}

#[tokio::test]
async fn a_token_of_a_set_with_another_owners_project_asks_nothing() {
    let r = rig(|_| {});
    let refused = blocking(&r.site, C, |h| {
        h.identity(&Actor::Ours(Scope::Full))?.token_over(
            Scope::Read,
            &[project("acme/web"), project("other-owner/web")],
        )
    })
    .await;
    assert_eq!(refused.map(|_| ()), Err(tehas_ports::Outcome::Forbidden));
    assert_eq!(r.requests(), 0);
}

#[tokio::test]
async fn a_given_token_is_never_minted() {
    let r = rig(|_| {});
    let now = net::now();
    let given = Token::new(Secret::new("ghs_givenbythewizard"), At::new(now + 3600));
    r.keyring
        .give(PersonKey::new("wizard"), given.clone(), Scope::Read);
    r.keyring.give(
        PersonKey::new("late"),
        Token::new(Secret::new("ghs_pastitstime"), At::new(now - 10)),
        Scope::Read,
    );
    let tokens = Arc::clone(&r.tokens);
    let fake = Arc::clone(&r.fake);
    let told = Arc::clone(&r.told);
    let law = blocking(&r.site, C, move |h| {
        let mut id = h.identity(&Actor::Given(PersonKey::new("wizard")))?;
        Ok(laws::identity::a_given_token_is_never_minted(
            &mut *id,
            &*tokens,
            Scope::Read,
            &given,
            || h.identity(&Actor::Given(PersonKey::new("late"))),
            || told.load(std::sync::atomic::Ordering::SeqCst),
            || sent(&fake),
        ))
    })
    .await;
    assert_eq!(law, Ok(Ok(())));
    assert_eq!(r.told(), 1);
    assert_eq!(r.requests(), 0);
}

#[tokio::test]
async fn a_keyless_site_never_mints() {
    let r = rig(|o| o.app = None);
    let tokens = Arc::clone(&r.tokens);
    let fake = Arc::clone(&r.fake);
    let law = blocking(&r.site, C, move |h| {
        let mut id = h.identity(&Actor::Ours(Scope::Full))?;
        Ok(laws::identity::a_keyless_site_never_mints(
            &mut *id,
            &*tokens,
            Scope::Read,
            || sent(&fake),
        ))
    })
    .await;
    assert_eq!(law, Ok(Ok(())));
    assert_eq!(r.requests(), 0);
}

#[tokio::test]
async fn a_keyless_site_answers_from_the_store() {
    use tehas_ports::{Covers, SiteId, TokenStore};
    let r = rig(|o| o.app = None);
    let kept = Token::new(Secret::new("ghs_keptelsewhere"), At::new(net::now() + 3600));
    r.tokens
        .keep(&Covers::Site(SiteId::new(super::REPO)), Scope::Read, &kept);
    let token = blocking(&r.site, C, |h| {
        h.identity(&Actor::Ours(Scope::Full))?.token(Scope::Read)
    })
    .await;
    assert_eq!(
        token.expect("the kept token").secret.expose(),
        "ghs_keptelsewhere"
    );
    assert_eq!(r.requests(), 0);
}

/// What `sign_in_link` answers with no sign-in client, with one, and with
/// one too long for a link. It builds the link from the site's client, to
/// its callback, and asks GitHub nothing.
#[tokio::test]
async fn a_sign_in_link_needs_a_client_and_carries_the_state() {
    use super::super::site::SignInClient;
    use tehas_ports::{Outcome, Refusal, SignInState};
    let link = |id: Option<String>| async move {
        let r = rig(|o| {
            o.sign_in = id.map(|id| SignInClient {
                web: "https://github.com/".into(),
                exchange: "https://github.com/".into(),
                id,
                secret: Secret::new("never-shown"),
                callback: "http://chat.tehas/auth/callback".into(),
            });
        });
        let link = blocking(&r.site, C, |h| {
            h.identity(&Actor::Anonymous)?
                .sign_in_link(&SignInState::new("s 1"))
        })
        .await;
        assert_eq!(r.requests(), 0);
        link.map(|l| l.as_str().to_owned())
    };
    assert_eq!(
        link(None).await,
        Err(Outcome::Refused(Refusal::Unsupported))
    );
    assert_eq!(
        link(Some("Iv1.abc".into())).await,
        Ok("https://github.com/login/oauth/authorize?client_id=Iv1.abc\
            &redirect_uri=http%3A%2F%2Fchat.tehas%2Fauth%2Fcallback&state=s%201&allow_signup=false"
            .into())
    );
    assert_eq!(
        link(Some("a".repeat(tehas_ports::WEB_LINK_MAX))).await,
        Err(Outcome::Refused(Refusal::Invalid))
    );
}
