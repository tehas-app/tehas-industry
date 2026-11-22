//! The names the industry MCP server's caller key may not take (#1196).

/// The rule asks the names industry makes, from the functions that make
/// them, so a change to any of them is seen here.
#[test]
fn the_caller_key_is_named_apart_from_every_other_key() {
    let none: [&str; 0] = [];
    let caller = settings::mcp_caller_key_env();
    assert_eq!(settings::other_key_of(&caller, ["acme-web"], none), None);
    for other in [
        settings::mcp_key_env("acme-web"),
        settings::mcp_key_env("anything"),
        settings::concierge_mcp_key_env("acme-web"),
        settings::gateway_key_env("acme-web"),
        settings::gateway_key_env(settings::MILLWRIGHT),
        settings::gateway_key_env(settings::CONCIERGE),
        settings::developer_key_env("alice"),
        settings::sender_key_env("obeya"),
        settings::ENGINEER_GATEWAY_KEY.to_owned(),
        settings::WIZARD_KEY.to_owned(),
        settings::OBEYA_KEY.to_owned(),
        settings::GITHUB_APP_KEY.to_owned(),
        settings::FACTORY_APP_KEY.to_owned(),
        settings::WAREHOUSE_ARCHIVE_KEY.to_owned(),
        settings::DEPLOY_TOKEN.to_owned(),
    ] {
        assert!(
            settings::other_key_of(&other, ["acme-web"], none).is_some(),
            "{other}"
        );
    }
    // A model server's token.
    assert!(
        settings::other_key_of(
            "INDUSTRY_MODEL_TOKEN_MAIN",
            none,
            ["INDUSTRY_MODEL_TOKEN_MAIN"]
        )
        .is_some()
    );
    assert_eq!(
        settings::other_key_of("INDUSTRY_MODEL_TOKEN_MAIN", none, none),
        None
    );
}

/// A name `industry upgrade` unsets holds no live key: the upgrade would
/// delete it. The per-role apps' secrets, millwright's token and every
/// secret under the workshop's names before the renames are each refused.
#[test]
fn a_name_the_upgrade_unsets_is_named() {
    let none: [&str; 0] = [];
    for unset in [
        "INDUSTRY_GITHUB_APP_INSTALLATION",
        "INDUSTRY_WORKSHOP_APP_KEY",
        "INDUSTRY_WORKSHOP_CLIENT_ID",
        "INDUSTRY_WORKSHOP_CLIENT_SECRET",
        "INDUSTRY_CONCIERGE_APP_KEY",
        "INDUSTRY_OAUTH_CLIENT_SECRET",
        "INDUSTRY_MILLWRIGHT_TOKEN",
        "INDUSTRY_FOREMAN_APP_KEY",
        "INDUSTRY_CHAT_ANYTHING",
    ] {
        assert!(settings::is_unused_secret(unset), "{unset}");
        let held = settings::other_key_of(unset, ["acme-web"], none);
        assert_eq!(
            held.as_deref(),
            Some("a name industry upgrade unsets, which 2.0 does not read"),
            "{unset}"
        );
    }
    assert!(settings::is_unused_secret("GH_CYCLE_TOKEN"));
    for kept in [
        "INDUSTRY_WORKSHOP_GATE_KEY",
        "INDUSTRY_CHAT",
        "INDUSTRY_MODEL_TOKEN_MAIN",
    ] {
        assert!(!settings::is_unused_secret(kept), "{kept}");
    }
}

/// A factory named `mcp-caller` folds to the caller's own name, so that
/// factory's gateway key would open the MCP server.
#[test]
fn a_factory_whose_gateway_key_is_the_caller_s_name_is_named() {
    let none: [&str; 0] = [];
    let caller = settings::mcp_caller_key_env();
    assert_eq!(settings::gateway_key_env("mcp-caller"), caller);
    let held = settings::other_key_of(&caller, ["acme-web", "mcp-caller"], none).unwrap();
    assert!(held.contains("mcp-caller"), "{held}");
}
