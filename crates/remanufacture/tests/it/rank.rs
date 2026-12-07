use std::collections::BTreeSet;

use remanufacture::{
    At, Commit, ROOT, Ranked, Report, Rule, Verdict, history, lines_of, module_of, name_of,
    parse_log, rank, repo_of_url, table, words,
};

use queue::milestone::newest_final;

use crate::common::{DAY, NOW, module};

fn paths(r: &[Ranked]) -> Vec<&str> {
    r.iter().map(|m| m.module.path.as_str()).collect()
}

#[test]
fn old_and_large_ranks_high() {
    let ranked = rank(
        &[
            module("crates/new", 5000, 2, 1),
            module("crates/old-small", 10, 300, 1),
            module("crates/old-large", 2000, 300, 1),
            module("crates/middle", 1000, 100, 1),
        ],
        NOW,
        Rule::default(),
    );
    assert_eq!(
        paths(&ranked),
        [
            "crates/old-large",
            "crates/middle",
            "crates/new",
            "crates/old-small"
        ]
    );
    assert_eq!(ranked[0].idle_days, 300);
    assert_eq!(ranked[0].score, 600_000);
    assert!(ranked.iter().all(|m| m.verdict == Verdict::Remanufacture));
}

#[test]
fn long_idle_and_unnamed_is_for_removal_not_remanufacture() {
    let ranked = rank(
        &[
            module("crates/forgotten", 9000, 400, 0),
            module("crates/old-but-read", 100, 400, 2),
            module("crates/unnamed-but-recent", 100, 30, 0),
        ],
        NOW,
        Rule::default(),
    );
    // The removal candidate is listed last, however large it is.
    assert_eq!(
        paths(&ranked),
        [
            "crates/old-but-read",
            "crates/unnamed-but-recent",
            "crates/forgotten"
        ]
    );
    assert_eq!(ranked[2].verdict, Verdict::Remove);
    assert_eq!(ranked[0].verdict, Verdict::Remanufacture);
    assert_eq!(ranked[1].verdict, Verdict::Remanufacture);
}

#[test]
fn removal_starts_at_the_rule_s_days() {
    let rule = Rule {
        remove_after_days: 100,
    };
    let ranked = rank(&[module("a", 1, 99, 0), module("b", 1, 100, 0)], NOW, rule);
    let verdict = |p: &str| ranked.iter().find(|m| m.module.path == p).unwrap().verdict;
    assert_eq!(verdict("a"), Verdict::Remanufacture);
    assert_eq!(verdict("b"), Verdict::Remove);
}

#[test]
fn the_root_is_never_for_removal() {
    let ranked = rank(&[module(ROOT, 50, 2000, 0)], NOW, Rule::default());
    assert_eq!(ranked[0].verdict, Verdict::Remanufacture);
}

#[test]
fn an_unknown_last_commit_is_not_called_old() {
    let mut m = module("crates/x", 500, 0, 0);
    m.last_commit = None;
    let ranked = rank(&[m], NOW, Rule::default());
    assert_eq!(ranked[0].idle_days, 0);
    assert_eq!(ranked[0].score, 0);
    assert_eq!(ranked[0].verdict, Verdict::Remanufacture);
}

#[test]
fn a_commit_after_now_counts_as_today() {
    let mut m = module("crates/x", 500, 0, 1);
    m.last_commit = Some(NOW + 10 * DAY);
    assert_eq!(rank(&[m], NOW, Rule::default())[0].idle_days, 0);
}

#[test]
fn the_order_does_not_depend_on_the_input_s() {
    let a = vec![
        module("b", 10, 10, 1),
        module("a", 10, 10, 1),
        module("c", 20, 5, 1),
        module("d", 1, 900, 0),
        module("e", 1, 900, 0),
    ];
    let mut b = a.clone();
    b.reverse();
    assert_eq!(
        rank(&a, NOW, Rule::default()),
        rank(&b, NOW, Rule::default())
    );
    // Equal scores: more lines first, then by path.
    assert_eq!(
        paths(&rank(&a, NOW, Rule::default())),
        ["c", "a", "b", "d", "e"]
    );
}

#[test]
fn a_huge_score_saturates() {
    let ranked = rank(&[module("x", u64::MAX, 10, 1)], NOW, Rule::default());
    assert_eq!(ranked[0].score, u64::MAX);
}

#[test]
fn a_module_is_a_directory_cut_at_the_depth() {
    assert_eq!(module_of("README.md", 2), ROOT);
    assert_eq!(module_of("src/main.rs", 2), "src");
    assert_eq!(
        module_of("crates/industry/src/main.rs", 2),
        "crates/industry"
    );
    assert_eq!(module_of("crates/industry/src/main.rs", 1), "crates");
    assert_eq!(
        module_of("crates/industry/src/host/cli.rs", 3),
        "crates/industry/src"
    );
    assert_eq!(
        module_of("crates/industry/Cargo.toml", 6),
        "crates/industry"
    );
}

#[test]
fn the_newest_release_tag_is_by_version_not_by_text() {
    assert_eq!(
        newest_final(["v0.9.0", "v0.10.0", "v0.2.1"]),
        Some("v0.10.0")
    );
    assert_eq!(
        newest_final(["v1.0.0-rc1", "v0.9.0", "release", "v1.0", "v1.0.0.1"]),
        Some("v0.9.0")
    );
    assert_eq!(newest_final(["vx.1.2", "v+1.2.3", ""]), None);
    assert_eq!(newest_final(std::iter::empty()), None);
}

#[test]
fn the_newest_release_tag_wants_the_v_and_no_leading_zero() {
    assert_eq!(newest_final(["1.0.0", "v0.9.0"]), Some("v0.9.0"));
    assert_eq!(newest_final(["v01.0.0", "v0.9.0"]), Some("v0.9.0"));
}

#[test]
fn the_repo_is_read_from_a_github_remote_only() {
    for url in [
        "https://github.com/acme/app.git",
        "https://github.com/acme/app",
        "https://github.com/acme/app/",
        "git@github.com:acme/app.git",
        "ssh://git@github.com/acme/app.git",
    ] {
        assert_eq!(repo_of_url(url).as_deref(), Some("acme/app"), "{url}");
    }
    for url in [
        "https://example.com/acme/app.git",
        "https://github.com/acme",
        "https://github.com/acme/app/extra",
        "https://user:token@github.com/acme/app.git",
        "/srv/acme/app.git",
        "https://github.com/../app",
    ] {
        assert_eq!(repo_of_url(url), None, "{url}");
    }
}

#[test]
fn the_repo_of_a_github_remote_keeps_its_case_and_one_git() {
    for (url, repo) in [
        ("https://github.com/acme/app.git/", "acme/app"),
        ("https://github.com/acme/app//", "acme/app"),
        ("git@github.com:acme/app", "acme/app"),
        ("git@github.com:acme/app/", "acme/app"),
        ("ssh://git@github.com/acme/app", "acme/app"),
        ("ssh://git@github.com/acme/app.git/", "acme/app"),
        ("https://github.com/Acme/App", "Acme/App"),
        ("https://github.com/acme/app.git.git", "acme/app.git"),
    ] {
        assert_eq!(repo_of_url(url).as_deref(), Some(repo), "{url}");
    }
    for url in [
        "",
        "http://github.com/acme/app.git",
        "https://GitHub.com/acme/app.git",
        "https://github.com:443/acme/app.git",
        "ssh://git@github.com:22/acme/app.git",
        "ssh://github.com/acme/app.git",
        "git@ssh.github.com:acme/app.git",
        "https://gitlab.com/acme/app.git",
        "https://github.com.evil.example/acme/app.git",
        "https://github.com//acme/app.git",
        "https://github.com/acme/app/tree/main",
    ] {
        assert_eq!(repo_of_url(url), None, "{url}");
    }
}

/// `repo_of_url` has its own three prefixes, so an origin on GitHub's SSH
/// over HTTPS host is no GitHub remote to it; and it trims no whitespace,
/// which its caller does before it asks.
#[test]
fn the_repo_is_not_read_from_ssh_github_com_or_a_padded_remote_today() {
    for url in [
        "ssh://git@ssh.github.com:443/acme/app.git",
        "ssh://git@ssh.github.com/acme/app.git",
        "ssh://git@ssh.github.com/acme/app",
        " https://github.com/acme/app.git",
        "https://github.com/acme/app.git\n",
        "git@github.com:acme/app.git ",
    ] {
        assert_eq!(repo_of_url(url), None, "{url:?}");
    }
}

#[test]
fn the_log_is_read_commit_by_commit() {
    let out = b"\x011700000200\0\na/x.rs\0b/y.rs\0\x011700000100\0\x011700000000\0\nc.rs\0";
    assert_eq!(
        parse_log(out),
        Some(vec![
            Commit {
                time: 1_700_000_200,
                paths: vec!["a/x.rs".into(), "b/y.rs".into()],
            },
            Commit {
                time: 1_700_000_100,
                paths: vec![],
            },
            Commit {
                time: 1_700_000_000,
                paths: vec!["c.rs".into()],
            },
        ])
    );
    assert_eq!(parse_log(b""), Some(vec![]));
    // A path before any commit, or a time that is not one, is not a log.
    assert_eq!(parse_log(b"\na.rs\0"), None);
    assert_eq!(parse_log(b"\x01soon\0"), None);
}

#[test]
fn history_counts_each_commit_once_per_module() {
    let modules: BTreeSet<String> = ["crates/a", "crates/b", ROOT]
        .into_iter()
        .map(String::from)
        .collect();
    let commits = vec![
        Commit {
            time: 300,
            paths: vec!["crates/a/x.rs".into(), "crates/a/y.rs".into()],
        },
        Commit {
            time: 200,
            paths: vec!["crates/gone/z.rs".into(), "README.md".into()],
        },
        Commit {
            time: 100,
            paths: vec!["crates/a/x.rs".into(), "crates/b/w.rs".into()],
        },
    ];
    let h = history(&modules, &commits, 2, 150);
    assert_eq!(h["crates/a"], (Some(300), 1));
    assert_eq!(h["crates/b"], (Some(100), 0));
    assert_eq!(h[ROOT], (Some(200), 1));
    assert!(!h.contains_key("crates/gone"));
}

#[test]
fn lines_count_text_and_skip_binary() {
    assert_eq!(lines_of(b""), Some(0));
    assert_eq!(lines_of(b"a\nb\n"), Some(2));
    assert_eq!(lines_of(b"a\nb"), Some(2));
    assert_eq!(lines_of(b"\x89PNG\0\0"), None);
}

#[test]
fn words_take_dash_as_underscore() {
    let w: Vec<String> = words(b"use factory_api::x; see crates/factory-api.").collect();
    assert!(w.contains(&"factory_api".to_owned()));
    assert_eq!(w.iter().filter(|w| *w == "factory_api").count(), 2);
    assert_eq!(
        name_of("crates/factory-api").as_deref(),
        Some("factory_api")
    );
    assert_eq!(name_of(ROOT), None);
}

#[test]
fn the_table_has_one_line_per_module_in_rank_order() {
    let modules = rank(
        &[
            module("crates/a", 10, 400, 0),
            module("crates/bb", 20, 10, 1),
        ],
        NOW,
        Rule::default(),
    );
    let r = Report {
        factory: "tehas".into(),
        repo: "acme/app".into(),
        at: At {
            kind: "tag",
            name: "v1.2.3".into(),
            commit: "0123456789abcdef0123".into(),
        },
        depth: 2,
        now: NOW,
        modules,
    };
    let t = table(&r);
    let lines: Vec<&str> = t.lines().collect();
    assert_eq!(lines.len(), 4, "{t}");
    assert!(lines[0].starts_with("tehas (acme/app) at tag v1.2.3 (0123456789ab)"));
    assert!(lines[2].contains("crates/bb") && lines[2].ends_with("remanufacture"));
    assert!(lines[3].contains("crates/a") && lines[3].ends_with("remove"));
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["modules"][1]["verdict"], "remove");
    assert_eq!(json["modules"][1]["path"], "crates/a");
    assert_eq!(json["modules"][1]["idle_days"], 400);
}
