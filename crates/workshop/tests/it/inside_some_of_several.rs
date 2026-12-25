//! Somebody who may read one of two factories, and somebody who is not signed in
//! where one of the two is public: what the workshop and the Interface's program
//! answer is the same, and neither names the other factory anywhere.

use interface_pages::routes::{Handler, Site, core_routes};

use crate::inside::Workshop;
use crate::inside_reads::SECOND;
use crate::inside_routes::{Both, NO_TICKET_SETUP, Who, request_of};
use crate::inside_states::{Found, same};
use crate::support::FACTORY;

/// Asks both for each address that is read, of both factories, and looks for
/// `hidden` in what is not about it.
async fn every(found: &mut Found, both: &mut Both, hidden: Option<&str>) {
    let mut named = [0, 0];
    for site in Site::ALL {
        for f in [FACTORY, SECOND] {
            let cookies = both.cookies_of(site, f).await;
            for route in core_routes(site) {
                let of_f = route.registration.prefix.as_str().contains("{factory}");
                if !route.registration.methods.admits("GET")
                    || f == SECOND && !of_f && site != Site::Host
                {
                    continue;
                }
                let (_, path) = request_of(&route, f);
                let asked = (route.handler, "GET", path.as_str());
                let got = same(both, (site, f), asked, &[], &cookies).await;
                found.keep(both.who, &got);
                for (n, got) in got.iter().enumerate() {
                    let whole = format!("{got:?}");
                    named[n] += usize::from(whole.contains(SECOND));
                    if let Some(hidden) = hidden.filter(|hidden| *hidden != f) {
                        assert!(!whole.contains(hidden), "{hidden} on {path}: {whole}");
                    }
                }
            }
        }
    }
    // Where nothing is hidden, the board names the second in many places.
    assert!(
        hidden.is_some() || named.iter().all(|n| *n > 8),
        "{named:?}"
    );
}

#[tokio::test]
async fn who_reads_some_of_the_factories_hears_of_no_other_from_both() {
    let mut found = Found::default();
    for (who, hidden) in [
        (Who::Operator, None),
        (Who::Operator, Some(SECOND)),
        (Who::Reader, Some(SECOND)),
        (Who::Stranger, Some(FACTORY)),
        (Who::Visitor, Some(SECOND)),
    ] {
        let copies = std::path::Path::new(interface_program::views::COPIES_FOLDER);
        let w = Workshop::of_two(SECOND).await;
        let mut both = Both::in_front_of(w, who, copies).await;
        both.aside = &[&NO_TICKET_SETUP];
        both.r.second.hide(hidden == Some(SECOND));
        every(&mut found, &mut both, hidden).await;
        found.over(both).await;
    }
    found.same();
    found.met(&[
        &format!("/factory/{SECOND}\""),
        &format!("It was next in {SECOND}."),
        &format!("one of {SECOND}"),
    ]);
}

/// A right that is given and taken while the person is signed in changes what they
/// are told of, at both alike, by the next answer of the code host.
#[tokio::test]
async fn a_right_that_comes_and_goes_changes_the_bar_of_both() {
    let mut found = Found::default();
    let copies = std::path::Path::new(interface_program::views::COPIES_FOLDER);
    let w = Workshop::of_two(SECOND).await;
    let mut both = Both::in_front_of(w, Who::Reader, copies).await;
    let cookies = both.cookies(Site::Landing).await;
    for hidden in [true, false, true] {
        both.r.second.hide(hidden);
        both.r.w.app.rights_run_out();
        let asked = (Handler::Landing, "GET", "/");
        // The first answer of each may still be by the rights before it.
        let bars = async {
            loop {
                let got = both
                    .ask_at((Site::Landing, FACTORY), asked, &cookies, &[])
                    .await;
                let names = got.each_ref().map(|got| got.body.contains(SECOND));
                if names == [!hidden; 2] {
                    return got;
                }
                both.wrong.clear();
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        };
        let soon = std::time::Duration::from_secs(20);
        let got = tokio::time::timeout(soon, bars).await;
        found.keep(Who::Reader, &got.expect("both say so"));
    }
    found.over(both).await;
    found.same();
}
