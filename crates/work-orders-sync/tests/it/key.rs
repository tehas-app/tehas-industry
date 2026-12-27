//! One spelling of a ticket's key.

use work_orders_sync::key;

#[test]
fn one_spelling() {
    assert_eq!(key("acme/web", 12), "acme/web#12");
    assert_eq!(key(" Acme/Web\n", 12), "acme/web#12");
    assert_ne!(key("acme/web", 12), key("acme/api", 12));
}
