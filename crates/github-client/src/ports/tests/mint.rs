//! When the factory's token is minted: again when the kept one is near its
//! `until`, and never for a repository the App is not installed on.

use tehas_ports::laws::TokenLog;
use tehas_ports::{
    Actor, At, Covers, Got, Kept, Outcome, Scope, Secret, SiteId, Token, TokenStore,
};

use super::super::bridge::blocking;
use super::super::identity::TOKEN_LEFT;
use super::{C, REPO, Rig, rig};
use crate::fake;

/// GitHub's path of the App's installation on `repo`, as the adapter
/// builds it.
fn installation(repo: &str) -> String {
    crate::app::installation_path(repo).expect("a repository name")
}

/// The site's own token, as the factory's account asks for it.
async fn token(r: &Rig) -> Got<Token> {
    blocking(&r.site, C, |h| {
        h.identity(&Actor::Ours(Scope::Full))?.token(Scope::Read)
    })
    .await
}

#[tokio::test]
async fn a_kept_token_near_its_until_is_minted_again_and_one_well_before_is_not() {
    let r = rig(|_| {});
    let site = Covers::Site(SiteId::new(REPO));
    // A second under the adapter's bound for what a kept token must have
    // left, so the test follows TOKEN_LEFT.
    let near = net::now() + i64::from(TOKEN_LEFT) - 1;
    assert!(r.tokens.keep(
        &site,
        Scope::Read,
        &Token::new(Secret::new("ghs_nearitsuntil"), At::new(near))
    ));
    let minted = token(&r).await.expect("a token minted again");
    assert_eq!(minted.secret.expose(), fake::TOKEN);
    assert_eq!(r.fake.mints(), 1, "near its until: one mint");
    // The installation look-up, then the one mint the count above is of.
    assert_eq!(r.fake.requests().len(), 2);
    assert_eq!(r.fake.requests()[0], format!("GET {}", installation(REPO)));
    // The minted token has hours left: asked again, it is kept, not minted.
    let again = token(&r).await.expect("the kept token");
    assert_eq!(again.secret.expose(), fake::TOKEN);
    assert_eq!(again.until, minted.until);
    assert_eq!(r.fake.mints(), 1, "the minted token is kept");
    // Well over the bound: an hour more than TOKEN_LEFT.
    let well_before = net::now() + i64::from(TOKEN_LEFT) + 3600;
    assert!(r.tokens.keep(
        &site,
        Scope::Read,
        &Token::new(Secret::new("ghs_wellbefore"), At::new(well_before))
    ));
    let kept = token(&r).await.expect("the kept token");
    assert_eq!(kept.secret.expose(), "ghs_wellbefore");
    assert_eq!(r.fake.mints(), 1, "well before its until: no mint");
    assert_eq!(r.fake.requests().len(), 2, "nothing more was asked");
}

/// GitHub has no installation of the App for the repository (404): the
/// mint is `NotFound` and the one request names that repository. Nothing
/// is minted and nothing kept, neither a token nor an installation.
#[tokio::test]
async fn a_mint_for_a_repository_the_app_is_not_on_is_not_found_and_mints_nothing() {
    // `unlisted` is a repository the owner's installation does not select;
    // `nobody` an owner the App is not installed on.
    for repo in ["acme/unlisted", "nobody/x"] {
        let r = rig(|o| o.repo = repo.to_owned());
        let got = token(&r).await;
        assert_eq!(got.map(|_| ()), Err(Outcome::NotFound), "{repo}");
        assert_eq!(r.fake.mints(), 0, "{repo}: nothing minted");
        assert_eq!(
            r.fake.requests(),
            [format!("GET {}", installation(repo))],
            "{repo}: the one request names the repository"
        );
        assert!(r.fake.requests()[0].contains(repo), "{repo}");
        assert!(
            TokenLog::kept(&*r.tokens).is_empty(),
            "{repo}: no token kept"
        );
        let site = SiteId::new(repo);
        assert!(
            TokenStore::kept(&*r.tokens, &Covers::Site(site.clone()), Scope::Read, 0).is_none()
        );
        assert_eq!(r.tokens.fact(&site, Kept::Grant), None, "{repo}");
    }
}
