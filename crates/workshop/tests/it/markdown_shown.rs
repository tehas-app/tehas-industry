//! The workshop shows the one renderer's markup (`site::markdown`): a chat
//! line comes with its HTML. That no page script renders Markdown is held by
//! the Interface, whose scripts they are.

use workshop::web;
use workshop_sessions::{Kind, Line};

fn line(kind: Kind, text: &str) -> Line {
    Line {
        kind,
        text: text.to_owned(),
        links: Vec::new(),
        at: 1,
        from: None,
    }
}

#[test]
fn a_chat_line_written_in_markdown_comes_as_html() {
    for kind in [Kind::Millwright, Kind::Question, Kind::Admin, Kind::Sender] {
        let v = web::shown(4, &line(kind, "**#9** <img>"), false);
        assert_eq!(v["seq"], 4);
        assert_eq!(v["line"]["text"], "**#9** <img>");
        assert_eq!(
            v["html"], "<p><strong>#9</strong> &lt;img&gt;</p>",
            "{kind:?}"
        );
    }
    for kind in [Kind::Factory, Kind::Folded, Kind::Working, Kind::Note] {
        let v = web::shown(4, &line(kind, "**x**"), false);
        assert!(v.get("html").is_none(), "{kind:?}: {v}");
    }
}
