//! The one Markdown renderer: Markdown as a GitHub comment writes it, to
//! HTML on the server, with every run of text escaped and links to http and
//! https only.

use workshop::line::{self, Kind, Line};
use workshop::markdown::{Refs, render};

fn plain(text: &str) -> String {
    render(text, Refs::Plain)
}

#[test]
fn a_reply_reads_as_github_writes_it() {
    let text = [
        "## Plan",
        "Two things, **both** small, and *one* is `cargo test`:",
        "",
        "1. Merge [#9](https://github.com/acme/acme-web/pull/9)",
        "2. Then:",
        "   - read snake_case_names",
        "   - see https://example.org/a.",
        "",
        "| issue | state |",
        "|---|---|",
        "| #9 | ~~open~~ |",
        "",
        "```",
        "**not bold**",
        "```",
        "> [x](javascript:alert(1))",
    ]
    .join("\n");
    let a = "target=\"_blank\" rel=\"noopener noreferrer\"";
    assert_eq!(
        plain(&text),
        format!(
            "<h3>Plan</h3>\
             <p>Two things, <strong>both</strong> small, and <em>one</em> is <code>cargo test</code>:</p>\
             <ol><li>Merge <a href=\"https://github.com/acme/acme-web/pull/9\" {a}>#9</a></li>\
             <li>Then:<ul><li>read snake_case_names</li>\
             <li>see <a href=\"https://example.org/a\" {a}>https://example.org/a</a>.</li></ul></li></ol>\
             <div class=\"table\"><table><thead><tr><th>issue</th><th>state</th></tr></thead>\
             <tbody><tr><td>#9</td><td><del>open</del></td></tr></tbody></table></div>\
             <pre><code>**not bold**</code></pre>\
             <blockquote><p>[x](javascript:alert(1))</p></blockquote>"
        )
    );
}

#[test]
fn markup_in_the_text_is_shown_as_text() {
    let out =
        plain("**mine**\nnext line\n\n<img src=x onerror=boom>\n\n- [x](javascript:alert(1))");
    assert_eq!(
        out,
        "<p><strong>mine</strong><br>next line</p>\
         <p>&lt;img src=x onerror=boom&gt;</p>\
         <ul><li>[x](javascript:alert(1))</li></ul>"
    );
}

#[test]
fn no_text_leaves_an_attribute_or_a_tag() {
    for hostile in [
        "[a](https://x.org/\"onmouseover=\"boom)",
        "https://x.org/\"><script>boom()</script>",
        "`<script>`",
        "```\n</code><script>\n```",
        "| <b> | x |\n|---|---|\n| y | <i> |",
        "# <h1>",
        "> <iframe>",
        "*<em>*",
    ] {
        let out = plain(hostile);
        for tag in [
            "<script",
            "<b>",
            "<i>",
            "<h1",
            "<iframe",
            "<em><em>",
            "\"onmouseover",
        ] {
            assert!(!out.contains(tag), "{hostile:?} gave {out}");
        }
    }
}

#[test]
fn a_link_goes_to_the_web_only() {
    for text in [
        "[x](javascript:alert(1))",
        "[x](data:text/html,boom)",
        "[x](//evil.example)",
        "javascript:alert(1)",
    ] {
        assert!(!plain(text).contains("<a"), "{text:?} gave {}", plain(text));
    }
    assert_eq!(
        plain("see http://example.org/a?b=1&c=2), then"),
        "<p>see <a href=\"http://example.org/a?b=1&amp;c=2\" target=\"_blank\" rel=\"noopener noreferrer\">\
         http://example.org/a?b=1&amp;c=2</a>), then</p>"
    );
}

#[test]
fn a_link_holds_no_other_link() {
    let out = plain("[https://example.org/a](https://example.org/b)");
    assert_eq!(out.matches("<a ").count(), 1, "{out}");
    let out = render("[see #12](https://example.org/b)", Refs::Tickets);
    assert_eq!(out.matches("<a ").count(), 1, "{out}");
}

#[test]
fn underscores_inside_a_word_are_no_emphasis() {
    assert_eq!(plain("snake_case_name"), "<p>snake_case_name</p>");
    assert_eq!(plain("a __b__ c"), "<p>a <strong>b</strong> c</p>");
    assert_eq!(plain("a _b_ c"), "<p>a <em>b</em> c</p>");
    assert_eq!(plain("a * b * c"), "<p>a * b * c</p>");
}

#[test]
fn headings_rules_and_numbered_lists() {
    assert_eq!(plain("# One ##"), "<h3>One</h3>");
    assert_eq!(plain("### Three"), "<h4>Three</h4>");
    assert_eq!(plain("####### Seven"), "<p>####### Seven</p>");
    assert_eq!(plain("#nospace"), "<p>#nospace</p>");
    assert_eq!(plain("- - -"), "<hr>");
    assert_eq!(plain("    ---"), "<p>    ---</p>");
    assert_eq!(
        plain("3. three\n4. four"),
        "<ol start=\"3\"><li>three</li><li>four</li></ol>"
    );
    assert_eq!(
        plain("- one\n  more of one\n\n- two"),
        "<ul><li>one<br>more of one</li><li>two</li></ul>"
    );
}

#[test]
fn an_unclosed_fence_runs_to_the_end() {
    assert_eq!(plain("```\na\n<b>"), "<pre><code>a\n&lt;b&gt;</code></pre>");
}

#[test]
fn a_ticket_number_links_to_its_page_where_asked() {
    assert_eq!(
        render(
            "see #405, not a#406 or #407x or acme/web#408 or #0",
            Refs::Tickets
        ),
        "<p>see <a href=\"405\">#405</a>, not a#406 or #407x or acme/web#408 or #0</p>"
    );
    assert_eq!(
        render("**#9** and (#10)", Refs::Tickets),
        "<p><strong><a href=\"9\">#9</a></strong> and (<a href=\"10\">#10</a>)</p>"
    );
    assert_eq!(render("`#9`", Refs::Tickets), "<p><code>#9</code></p>");
    assert_eq!(plain("#9"), "<p>#9</p>");
    assert_eq!(
        render("#1234567890", Refs::Tickets),
        "<p>#1234567890</p>",
        "ten digits are no issue number"
    );
}

#[test]
fn text_that_is_not_ascii_keeps_its_letters() {
    assert_eq!(
        plain("**äö** _ü_ ~~ß~~ `€`"),
        "<p><strong>äö</strong> <em>ü</em> <del>ß</del> <code>€</code></p>"
    );
    assert_eq!(plain("*"), "<p>*</p>");
    assert_eq!(plain("**"), "<p>**</p>");
    assert_eq!(plain(""), "");
}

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
        let v = line::shown(4, &line(kind, "**#9** <img>"));
        assert_eq!(v["seq"], 4);
        assert_eq!(v["line"]["text"], "**#9** <img>");
        assert_eq!(
            v["html"], "<p><strong>#9</strong> &lt;img&gt;</p>",
            "{kind:?}"
        );
    }
    for kind in [Kind::Factory, Kind::Folded, Kind::Working, Kind::Note] {
        let v = line::shown(4, &line(kind, "**x**"));
        assert!(v.get("html").is_none(), "{kind:?}: {v}");
    }
}

/// The browser renders no Markdown: the one renderer is the server's, and
/// the chat page and the ticket page put its markup in place through
/// swap.js alone.
#[test]
fn no_page_script_renders_markdown_and_the_chat_pages_make_no_html() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert_ne!(name, "markdown.js", "the browser's renderer is back");
        if path.extension().is_none_or(|e| e != "js") {
            continue;
        }
        seen += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("Markdown."), "{name} renders Markdown");
        // The pages that show what GitHub, a model or a person wrote make
        // no HTML of their own. The landing page swaps in panels the server
        // drew, which hold no such text as it came.
        if name == "chat.js" || name == "ticket.js" || name.starts_with("industry-") {
            for sink in ["innerHTML", "outerHTML", "insertAdjacentHTML", "DOMParser"] {
                assert!(!text.contains(sink), "{name} has {sink}");
            }
        }
    }
    assert!(seen >= 5, "{seen} scripts");
}

/// `text` rendered on a thread with the stack of a tokio worker, 2 MiB. Too
/// deep a recursion there is no panic: it aborts the whole workshop.
fn on_a_worker_stack(text: String) -> String {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || render(&text, Refs::Tickets))
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_quote_nested_past_the_depth_reads_as_text() {
    let html = on_a_worker_stack(">".repeat(100_000));
    let opened = html.matches("<blockquote>").count();
    assert!((1..=16).contains(&opened), "{opened} quotes");
    assert!(html.contains("&gt;&gt;&gt;"), "the rest is not text");

    let html = on_a_worker_stack(format!("{} x", "> ".repeat(32_000)));
    assert!(html.matches("<blockquote>").count() <= 16);
    assert!(html.ends_with(&"</blockquote>".repeat(html.matches("<blockquote>").count())));
}

#[test]
fn a_list_nested_past_the_depth_keeps_the_rest_in_its_deepest_item() {
    // Each line one space in from the one before: 64 KiB in all.
    let lines: Vec<String> = (0..350)
        .map(|n| format!("{}- {n}", " ".repeat(n)))
        .collect();
    let text = lines.join("\n");
    assert!(text.len() >= 60 * 1024, "{}", text.len());
    let html = on_a_worker_stack(text);
    let opened = html.matches("<ul>").count();
    assert!((1..=16).contains(&opened), "{opened} lists");
    assert!(html.contains("<br>- 349</li>"), "the last item is lost");
    assert_eq!(opened, html.matches("</ul>").count());
}

#[test]
fn quotes_and_lists_nested_together_stop_at_the_depth() {
    let text: String = (0..20_000)
        .map(|n| format!("{}- {}x\n", " ".repeat(n % 64), "> ".repeat(n % 7)))
        .collect();
    on_a_worker_stack(text.repeat(3));
    on_a_worker_stack(format!("{}x", "> - ".repeat(16_000)));
}

#[test]
fn inline_marks_nested_deep_stay_on_the_stack() {
    for open in ["**", "__", "~~", "*", "_", "["] {
        on_a_worker_stack(format!("{}x", open.repeat(30_000)));
    }
    on_a_worker_stack(format!(
        "{}x{}",
        "**_~~[".repeat(10_000),
        "]~~_**".repeat(10_000)
    ));
}
