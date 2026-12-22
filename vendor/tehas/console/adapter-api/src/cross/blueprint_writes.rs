//! The crossings the `blueprint-writes` resource reaches: the write's own
//! types, `to` and `from`, beside the ones `blueprints` and the ticket
//! writes already cross. What the ports check when a value is made,
//! `from` checks again.

/// The write's types as the world writes them.
pub mod to {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::to::{blueprint_no, body, marker};
    use tehas_ports as p;

    pub fn new_blueprint(v: &p::NewBlueprint) -> w::NewBlueprint {
        w::NewBlueprint {
            title: v.title.clone(),
            body: body(&v.body),
            markers: v.markers.iter().map(marker).collect(),
        }
    }

    pub fn posted_blueprint_no(v: &p::Posted<p::BlueprintNo>) -> w::PostedBlueprintNo {
        w::PostedBlueprintNo {
            id: blueprint_no(v.id),
            link: v.link.as_str().to_string(),
        }
    }
}

/// The write's types read back, each checked against what the ports' own
/// constructors demand.
pub mod from {
    use crate::bindings::tehas::adapter::outcome as w;
    use crate::cross::from::{blueprint_no, body, list, marker, web_link};
    use tehas_ports as p;

    pub fn new_blueprint(v: w::NewBlueprint) -> p::Got<p::NewBlueprint> {
        Ok(p::NewBlueprint {
            title: v.title,
            body: body(v.body)?,
            markers: list(v.markers, marker)?,
        })
    }

    pub fn posted_blueprint_no(v: w::PostedBlueprintNo) -> p::Got<p::Posted<p::BlueprintNo>> {
        Ok(p::Posted::new(blueprint_no(&v.id)?, web_link(v.link)?))
    }
}

/// Each write type crosses to the world's and back as itself.
#[cfg(test)]
mod tests {
    use super::{from, to};
    use tehas_ports as p;

    #[test]
    fn the_blueprint_write_types_cross_both_ways_as_themselves() {
        let new = p::NewBlueprint {
            title: "a plan".into(),
            body: p::Body::Text("its body".into()),
            markers: vec![p::Marker::HoldCleared],
        };
        assert_eq!(from::new_blueprint(to::new_blueprint(&new)).unwrap(), new);
        let summed = p::NewBlueprint {
            title: "summed".into(),
            body: p::Body::Summed(p::Sum {
                sha256: p::Sha256::new("0".repeat(64)).unwrap(),
                len: 3,
            }),
            markers: vec![],
        };
        assert_eq!(
            from::new_blueprint(to::new_blueprint(&summed)).unwrap(),
            summed
        );
        let posted = p::Posted::new(
            p::BlueprintNo::new(12).unwrap(),
            p::WebLink::new("https://example.test/12").unwrap(),
        );
        assert_eq!(
            from::posted_blueprint_no(to::posted_blueprint_no(&posted)).unwrap(),
            posted
        );
        let mut bad = to::posted_blueprint_no(&posted);
        bad.id = "0".into();
        assert_eq!(
            from::posted_blueprint_no(bad),
            Err(p::Outcome::Unread(p::Unread::Malformed))
        );
    }
}
