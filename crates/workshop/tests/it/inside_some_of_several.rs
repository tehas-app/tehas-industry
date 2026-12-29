//! Somebody who may read one of two factories, and somebody who is not signed in
//! where one of the two is public: no answer of the Interface's program over this
//! workshop names the other factory anywhere.

use std::time::Duration;

use interface_pages::routes::{Site, core_routes};

use crate::inside::Workshop;
use crate::inside_reads::SECOND;
use crate::inside_routes::{COPIES, Front, Who, request_of};
use crate::inside_states::Found;
use crate::support::FACTORY;

/// Asks for each address that is read, of both factories, and looks for `hidden` in
/// what is not about it.
async fn every(found: &mut Found, front: &mut Front, hidden: Option<&str>) {
    let mut named = 0;
    for site in Site::ALL {
        for f in [FACTORY, SECOND] {
            let cookie = front.cookie_of(site, f).await;
            for route in core_routes(site) {
                let of_f = route.registration.prefix.as_str().contains("{factory}");
                if !route.registration.methods.admits("GET")
                    || f == SECOND && !of_f && site != Site::Host
                {
                    continue;
                }
                let (_, path) = request_of(&route, f);
                let got = front.ask_at((site, f), ("GET", &path), &cookie, &[]).await;
                found.keep(front.who, &got);
                let whole = format!("{got:?}");
                named += usize::from(whole.contains(SECOND));
                if let Some(hidden) = hidden.filter(|hidden| *hidden != f) {
                    assert!(!whole.contains(hidden), "{hidden} on {path}: {whole}");
                }
            }
        }
    }
    // Where nothing is hidden, the board names the second in many places.
    assert!(hidden.is_some() || named > 8, "{named}");
}

#[tokio::test]
async fn who_reads_some_of_the_factories_hears_of_no_other() {
    let mut found = Found::default();
    for (who, hidden) in [
        (Who::Operator, None),
        (Who::Operator, Some(SECOND)),
        (Who::Reader, Some(SECOND)),
        (Who::Stranger, Some(FACTORY)),
        (Who::Visitor, Some(SECOND)),
    ] {
        let w = Workshop::of_two(SECOND).await;
        let mut front = Front::in_front_of(w, who, COPIES.as_ref()).await;
        front.r.second.hide(hidden == Some(SECOND));
        every(&mut found, &mut front, hidden).await;
        found.over(front).await;
    }
    found.is("some_of_several");
    found.met(&[
        &format!("/factory/{SECOND}\""),
        &format!("It was next in {SECOND}."),
        &format!("one of {SECOND}"),
    ]);
}

/// A right that is given and taken while the person is signed in changes what they
/// are told of, by the next answer of the code host.
#[tokio::test]
async fn a_right_that_comes_and_goes_changes_the_bar() {
    let w = Workshop::of_two(SECOND).await;
    let mut front = Front::in_front_of(w, Who::Reader, COPIES.as_ref()).await;
    let cookie = front.cookie(Site::Landing).await;
    for hidden in [true, false, true] {
        front.r.second.hide(hidden);
        front.r.w.app.rights_run_out();
        let bar = async {
            // The first answers may still be by the rights before it.
            loop {
                let asked = front.ask_at((Site::Landing, FACTORY), ("GET", "/"), &cookie, &[]);
                let got = asked.await;
                assert_eq!(got.status, 200, "{got:?}");
                assert!(got.body.contains(FACTORY), "{got:?}");
                if got.body.contains(SECOND) != hidden {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let said = tokio::time::timeout(Duration::from_secs(20), bar).await;
        said.unwrap_or_else(|_| panic!("the bar does not change: {hidden}"));
    }
    front.program.stop().await;
}
