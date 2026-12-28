//! The prefix, the short form and the name of a work order.

use tehas_ports::{At, WorkOrderId};
use work_orders::{Error, Name, Prefix, Short};

use crate::support::{dir, made, new, now, task, ticket};

const ID: &str = "0193a1b2-c3d4-7e5f-8a6b-7c8d9e0f1a2b";

#[test]
fn a_prefix_is_two_to_five_capital_letters() {
    for good in ["TA", "ABC", "ABCDE"] {
        assert_eq!(Prefix::new(good).unwrap().as_str(), good);
    }
    for bad in [
        "", "T", "TOOLONG", "ABCDEF", "ta", "Ta", "T1", "T-", " TA", "ÄÖ",
    ] {
        assert!(Prefix::new(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_short_form_reads_back_and_refuses_the_rest() {
    for number in [1, 9, 10, 1042, u64::MAX] {
        let short = Short {
            prefix: Prefix::new("TA").unwrap(),
            number,
        };
        assert_eq!(short.to_string(), format!("TA-{number}"));
        assert_eq!(short.to_string().parse::<Short>().unwrap(), short);
    }
    for bad in [
        "",
        "TA",
        "TA-",
        "-1",
        "ta-1",
        "TA-0",
        "TA-01",
        "T-1",
        "TOOLONG-1",
        "TA-+1",
        "TA--1",
        "TA-1 ",
        "TA-1x",
        "TA-18446744073709551616",
    ] {
        assert!(bad.parse::<Short>().is_err(), "{bad:?}");
    }
}

#[test]
fn a_name_is_an_id_or_a_short_form() {
    assert_eq!(
        ID.parse::<Name>().unwrap(),
        Name::Id(WorkOrderId::new(ID).unwrap())
    );
    assert_eq!(
        "TA-7".parse::<Name>().unwrap(),
        Name::Short("TA-7".parse().unwrap())
    );
    for bad in ["", "7", "#7", &ID.to_uppercase()] {
        assert!(bad.parse::<Name>().is_err(), "{bad:?}");
    }
}

#[test]
fn a_minted_id_parses_as_the_ports_type_and_carries_the_given_time() {
    let d = dir();
    let mut store = made(&d);
    let ids = ["a/x#1", "a/x#2"].map(|key| new(&mut store, &ticket(key, None)).id);
    assert_ne!(ids[0], ids[1]);
    for id in ids {
        assert_eq!(WorkOrderId::new(id.as_str()), Ok(id.clone()));
        let hex: String = id.as_str().chars().filter(|c| *c != '-').collect();
        let millis = i64::from_str_radix(&hex[..12], 16).unwrap();
        assert_eq!(millis, now().secs() * 1000);
    }
    // The first 48 bits hold no later time than this, in milliseconds.
    let last = ((1_i64 << 48) - 1) / 1000;
    let origin = ticket("a/x#3", None);
    let answer = store.mint(&origin, &task(), At::new(last + 1));
    assert_eq!(answer, Err(Error::BadValue("time")));
    assert!(store.mint(&origin, &task(), At::new(last)).is_ok());
}
