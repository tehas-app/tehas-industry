//! Settings' own checks, which `load` asks of each file: what looks like a
//! secret in an `instance.env`, a `models.json` or a `settings.json`, what
//! the shell reader follows, the concurrency an instance may not set, the
//! shapes of a user and a platform, whether host sites are apart, and the
//! names that make one secret. The integration tests see each through
//! `load`; these pin the rules case by case.

use super::*;

const ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice bob\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n# TEHAS_SECRET=commented out\n";

#[test]
fn millwright_does_not_decide_for_a_factory_without_its_repository() {
    let e = decides_in_env(&ENV.replace("TEHAS_REPO=acme/web", "TEHAS_REPO=")).unwrap_err();
    assert!(e.iter().any(|p| p == "TEHAS_REPO is not set"), "{e:#?}");
    assert!(decides_in_env(ENV).is_ok());
}

#[test]
fn millwright_does_not_need_a_control_issue_to_decide() {
    let no_control = ENV.replace("TEHAS_CONTROL_ISSUE=1\n", "");
    assert!(decides_in_env(&no_control).is_ok());
    let e = decides_in_env(&no_control.replace("TEHAS_REPO=acme/web", "TEHAS_REPO=")).unwrap_err();
    assert!(e.iter().any(|p| p == "TEHAS_REPO is not set"), "{e:#?}");
}

#[test]
fn which_variables_look_like_secrets() {
    let env = "TEHAS_REPO=a/b\nGH_TOKEN=x\nexport TEHAS_MODEL_KEY_MAIN=k\n  DB_PASSWORD=p\n\
               #COMMENTED_TOKEN=x\nTEHAS_KEYBOARD=1\nNOT A VAR=1\nAPI_SECRET =s\n";
    assert_eq!(
        secrets_in_env(env),
        [
            "GH_TOKEN",
            "TEHAS_MODEL_KEY_MAIN",
            "DB_PASSWORD",
            "API_SECRET"
        ]
    );
}

#[test]
fn every_way_the_shell_sets_a_variable_is_seen() {
    for env in [
        "TEHAS_MCP_KEYS=k",
        "  TEHAS_MCP_KEYS=k",
        "export TEHAS_MCP_KEYS=k",
        "export   TEHAS_MCP_KEYS=k",
        "export\tTEHAS_MCP_KEYS=k",
        "\texport\t\tTEHAS_MCP_KEYS=k",
        "export \\\n  TEHAS_MCP_KEYS=k",
        "TEHAS_MCP_\\\nKEYS=k",
        "TEHAS_MCP_KEYS+=k",
        "A=1 TEHAS_MCP_KEYS=k",
        "A=\"1 2\" TEHAS_MCP_KEYS=k",
        "export A=1 TEHAS_MCP_KEYS=k",
        "A=1; TEHAS_MCP_KEYS=k",
        "true && TEHAS_MCP_KEYS=k",
        "(TEHAS_MCP_KEYS=k)",
        "if true; then TEHAS_MCP_KEYS=k; fi",
        "declare -x TEHAS_MCP_KEYS=k",
        "readonly TEHAS_MCP_KEYS=k",
        "typeset -x TEHAS_MCP_KEYS=k",
        "eval \"TEHAS_MCP_KEYS=k\"",
        "eval 'TEHAS_MCP_KEYS=k'",
        ": ${TEHAS_MCP_KEYS:=k}",
        "A=\"$(TEHAS_MCP_KEYS=k true)\"",
        "read TEHAS_MCP_KEYS <<< k",
        "printf -v TEHAS_MCP_KEYS k",
        // A quote that opens on one line and closes on the next: the second
        // line looks like a comment to a reader of lines.
        "A=\"x\n#\"; TEHAS_MCP_KEYS=k",
        "A='x\n#'; TEHAS_MCP_KEYS=k",
        // $'' takes a backslash, so its quote ends later than a plain one.
        "A=$'\\'' TEHAS_MCP_KEYS=k",
        // A comment does not continue on the next line.
        "# note \\\nTEHAS_MCP_KEYS=k",
        // An element of an array named like a secret.
        "TEHAS_MCP_KEYS[0]=k",
        "TEHAS_MCP_KEYS[1+1]+=k",
        "TEHAS_MCP_KEYS[1 + 1]=k",
        // A name in quotes, whole or in part.
        "export TEHAS_MCP_KEY\"S\"=k",
        "printf -v 'TEHAS_MCP_KEYS' k",
        "read \"TEHAS_MCP_KEYS\" <<< k",
        "read TEHAS'_MCP_KEYS' <<< k",
        "read \\TEHAS_MCP_KEYS <<< k",
        "read $'TEHAS_MCP_KEYS' <<< k",
        // A name stuck to its option.
        "printf -vTEHAS_MCP_KEYS k",
        "read -aTEHAS_MCP_KEYS <<< k",
        "read -raTEHAS_MCP_KEYS <<< k",
        // A name a reference points at.
        "declare -n R=TEHAS_MCP_KEYS; R=k",
        // A command in a quoted string.
        "eval 'read TEHAS_MCP_KEYS <<< k'",
        "eval 'printf -v TEHAS_MCP_KEYS k'",
        "eval $'A=1\\nTEHAS_MCP_KEYS=k'",
        // Commands that take a name without a `=`.
        "for TEHAS_MCP_KEYS in k; do :; done",
        "mapfile -t TEHAS_MCP_KEYS <<< k",
        // A `#` that opens no comment: a reader that takes it for one stops
        // reading the line.
        ": ${X:-a #}; TEHAS_MCP_KEYS=k",
        "X=a\u{a0}#;TEHAS_MCP_KEYS=k",
        "X=a\u{c}#;TEHAS_MCP_KEYS=k",
        "X=a\u{b}#;TEHAS_MCP_KEYS=k",
        "(( # )); TEHAS_MCP_KEYS=k",
        ": `echo #`; TEHAS_MCP_KEYS=k",
        // A quote nested in a command in a quote is not the end of either.
        ": \"$(echo \"a'b\")\"; TEHAS_MCP_KEYS=k",
        // After a here document, and from inside one.
        "cat <<EOF\nit's\nEOF\nTEHAS_MCP_KEYS=k",
        ": <<EOF\n${TEHAS_MCP_KEYS:=k}\nEOF",
        "eval \"$(cat <<'EOF'\nTEHAS_MCP_KEYS=k\nEOF\n)\"",
        "eval \"$(cat <<'EOF'\nread TEHAS_MCP_KEYS\nEOF\n)\"",
    ] {
        assert_eq!(secrets_in_env(env), ["TEHAS_MCP_KEYS"], "{env:?}");
    }
}

#[test]
fn a_lower_case_name_counts_where_a_command_takes_a_name() {
    for env in [
        "read api_token <<< k",
        "read -r \"api_token\" <<< k",
        "printf -v api_token k",
        "printf -vapi_token k",
        "read -akey <<< k",
        "mapfile api_token <<< k",
        "for api_token in k; do :; done",
        "declare -n r=api_token",
        "eval 'read api_token <<< k'",
    ] {
        assert_eq!(secrets_in_env(env).len(), 1, "{env:?}");
    }
    assert_eq!(secrets_in_env("read API_TOKENS <<< k"), ["API_TOKENS"]);
    for env in [
        // The name ends with its command.
        "read a; echo the key",
        "read a\necho secret",
        "read a && echo private",
        // Lower case with no such command is a word, not a name.
        "echo the key",
        "echo -n secret",
    ] {
        assert!(secrets_in_env(env).is_empty(), "{env:?}");
    }
}

#[test]
fn nesting_without_end_stops_the_reader_and_not_the_process() {
    let deep = "$(".repeat(20_000);
    assert!(!env_is_readable(&deep));
    assert!(!env_is_readable(&"\"${".repeat(20_000)));
    assert!(secrets_in_env(&deep).is_empty());
}

#[test]
fn what_only_looks_like_a_secret_is_left_alone() {
    for env in [
        "# TEHAS_MCP_KEYS=k",
        "   # TEHAS_MCP_KEYS=k",
        "A=1 # TEHAS_MCP_KEYS=k",
        "A=1; # TEHAS_MCP_KEYS=k",
        "A='# x' # TEHAS_MCP_KEYS=k",
        "TEHAS_ALLOWED_LABELERS=\"alice bob\"",
        "MW_TRAITS=\"lang=rust ui=no\"",
        "TEHAS_REPO=acme/private_key_store",
        "TEHAS_REPO=acme/secret",
        // The count of tokens a model keeps free, not a list of them.
        "PI_RESERVE_TOKENS=16384",
        "PI_RESERVE_TOKENS=\"16384\"",
        // tehas's own instance reads a file outside the repository this way.
        "if [ -r \"$HOME/.config/tehas/private.env\" ]; then\n  \
         . \"$HOME/.config/tehas/private.env\"\nfi\n",
        "if [ \"$GH_TOKEN\" = x ]; then A=1; fi",
        "PI_RESERVE_TOKENS=16384\nexport PI_RESERVE_TOKENS",
        "A=\"$GH_TOKEN\"",
    ] {
        assert!(secrets_in_env(env).is_empty(), "{env:?}");
    }
    assert_eq!(secrets_in_env("A_TOKENS=abc"), ["A_TOKENS"]);
}

#[test]
fn which_concurrency_settings_are_refused() {
    let env = "TEHAS_CONCURRENCY=\"1\"\n# TEHAS_MAX_CYCLES=2\n";
    assert!(concurrency_in_env(env, 4).is_empty());
    assert_eq!(concurrency_in_env("TEHAS_CONCURRENCY=3\n", 2).len(), 1);
    assert!(concurrency_in_env("TEHAS_CONCURRENCY=3\n", 1).is_empty());
    assert_eq!(concurrency_in_env(" TEHAS_MAX_CYCLES=1\n", 1).len(), 1);
}

#[test]
fn which_api_keys_are_allowed() {
    let models = r#"{"providers":{
        "a":{"apiKey":"$TEHAS_MODEL_KEY_MAIN","backupApiKey":"${TEHAS_MODEL_KEY_FLEET}"},
        "b":{"apiKey":"unused"},
        "c":{"apiKey":"$OTHER_VAR"},
        "d":{"apiKey":"abcdefghijklmnopq"},
        "e":{"apiKey":"sk-1"},
        "f":{"backupApiKey":7},
        "g":{}
    }}"#;
    assert_eq!(
        secrets_in_models(models).unwrap(),
        ["c.apiKey", "d.apiKey", "e.apiKey", "f.backupApiKey"]
    );
    assert!(secrets_in_models("{}").unwrap().is_empty());
}

#[test]
fn a_credential_in_models_json_is_found() {
    let models = r#"{"providers":{
        "a":{"baseUrl":"https://user:hunter2@models.example/v1"},
        "b":{"baseUrl":"https://user@models.example/v1"},
        "c":{"baseUrl":"https://models.example/v1?api_key=hunter2"},
        "d":{"baseUrl":"https://models.example/v1#hunter2"},
        "e":{"backupBaseUrl":"https://user:hunter2@fleet.example/v1"},
        "f":{"baseUrl":"https://models.example/v1","headers":{"Authorization":"Bearer hunter2"}},
        "g":{"baseUrl":"https://models.example/v1","headers":{"X-Api-Key":"hunter2"}},
        "h":{"baseUrl":"https://models.example/v1","models":[{"id":"m","headers":{"X":"y"}}]},
        "i":{"baseUrl":"https://models.example/v1","models":[{"id":"m","apiKey":"hunter2"}]},
        "j":{"baseUrl":"https://models.example/v1","token":"hunter2"},
        "k":{"baseUrl":"https://models.example/v1","note":"Bearer hunter2"}
    }}"#;
    assert_eq!(
        credentials_in_models(models).unwrap(),
        [
            "providers.a.baseUrl",
            "providers.b.baseUrl",
            "providers.c.baseUrl",
            "providers.d.baseUrl",
            "providers.e.backupBaseUrl",
            "providers.f.headers",
            "providers.g.headers",
            "providers.h.models[0].headers",
            "providers.i.models[0].apiKey",
            "providers.j.token",
            "providers.k.note",
        ]
    );
}

#[test]
fn a_clean_models_json_has_no_credential() {
    let models = r#"{"providers":{"fleet":{
        "api":"openai-completions",
        "baseUrl":"http://models.example:8080/v1",
        "backupBaseUrl":"https://fleet.example/v1",
        "apiKey":"$TEHAS_MODEL_KEY_MAIN",
        "backupApiKey":"unused",
        "authHeader":true,
        "headers":{},
        "models":[{"id":"m","contextWindow":262144,"maxTokens":32768,
                   "compat":{"maxTokensField":"max_tokens"}}]
    }}}"#;
    assert!(credentials_in_models(models).unwrap().is_empty());
    assert!(credentials_in_models("{}").unwrap().is_empty());
    assert!(credentials_in_models("{not json").is_err());
}

#[test]
fn a_credential_in_settings_json_is_found() {
    let settings = r#"{
        "token":"hunter2",
        "provider":{"clientSecret":"hunter2"},
        "packages":["git+https://user:hunter2@git.example/pack"],
        "extra":{"url":"https://models.example/v1?token=hunter2"},
        "login":{"credentials":{"user":"u"}},
        "apiKey":"sk-hunter2",
        "providers":{"x":{"apiKey":"sk-hunter2"}}
    }"#;
    assert_eq!(
        credentials_in_settings(settings).unwrap(),
        [
            "apiKey",
            "extra.url",
            "login.credentials",
            "packages[0]",
            "provider.clientSecret",
            "providers.x.apiKey",
            "token",
        ]
    );
}

#[test]
fn a_clean_settings_json_has_no_credential() {
    let settings = r#"{
        "retry":{"maxRetries":10,"provider":{"timeoutMs":600000}},
        "defaultProvider":"fleet",
        "defaultModel":"qwen3.8-flash-next",
        "compaction":{"reserveTokens":16384,"keepRecentTokens":20000},
        "packages":["git+ssh://git@github.com/acme/pack","https://acme.example/pack?v=1"],
        "hideThinkingBlock":true
    }"#;
    assert!(credentials_in_settings(settings).unwrap().is_empty());
}

/// Two owners of one variable are refused, whatever the names: the folding
/// of case and `-` into `_` is where two names become one secret (#1171).
#[test]
fn two_names_that_make_one_secret_are_refused() {
    let owners = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(v, w)| ((*v).to_owned(), (*w).to_owned()))
            .collect()
    };
    let clash = secret_clashes(&owners(&[
        (&gateway_key_env("dev-alice"), "factory dev-alice"),
        (&developer_key_env("alice"), "developer alice"),
    ]));
    assert_eq!(clash.len(), 1, "{clash:?}");
    assert!(
        clash[0].contains("INDUSTRY_GATEWAY_KEY_DEV_ALICE")
            && clash[0].contains("factory dev-alice")
            && clash[0].contains("developer alice"),
        "{clash:?}"
    );
    let folded = secret_clashes(&owners(&[
        (&mcp_key_env("mcp-key-tehas"), "factory mcp-key-tehas"),
        (&mcp_key_env("mcp_key_tehas"), "factory mcp_key_tehas"),
    ]));
    assert_eq!(folded.len(), 1, "{folded:?}");
    assert!(
        secret_clashes(&owners(&[
            ("INDUSTRY_MCP_KEY_ACME_WEB", "factory acme-web"),
            ("INDUSTRY_GATEWAY_KEY_ACME_WEB", "factory acme-web"),
            ("INDUSTRY_GATEWAY_KEY_ACME_WEB", "factory acme-web"),
            ("INDUSTRY_GATEWAY_KEY_DEV_BOB", "developer bob"),
        ]))
        .is_empty(),
        "one owner may hold a variable more than once"
    );
}

#[test]
fn an_array_element_names_its_variable_for_the_concurrency() {
    assert_eq!(concurrency_in_env("TEHAS_MAX_CYCLES[0]=2", 1).len(), 1);
}

#[test]
fn a_here_document_hides_no_setting_from_the_checks() {
    for doc in [
        "cat <<EOF\nit's\nEOF\n",
        "cat <<\"EOF\"\nit's\nEOF\n",
        "cat <<'EOF'\nit's\nEOF\n",
        "cat <<'E F'\nit's\nE F\n",
        "cat <<\\EOF\nit's\nEOF\n",
        "cat <<-EOF\n\tit's\n\tEOF\n",
        "cat <<EOF >/dev/null\nit's\nEOF\n",
        "cat <<A <<B\nit's\nA\nit's\nB\n",
        "A=\"$(cat <<EOF\nit's\nEOF\n)\"\n",
        // `<<` that opens nothing.
        "cat <<< it\n",
        "A=$((1<<2))\n",
        "A=\"$((1<<2))\"\n",
        "A=$[1<<2]\n",
        "((1<<2))\n",
        ": ${X:-<<EOF}\n",
    ] {
        let env = format!("{doc}TEHAS_REPO=a/b\nTEHAS_MAX_CYCLES=2\nTEHAS_CONCURRENCY=8\n");
        assert_eq!(concurrency_in_env(&env, 2).len(), 2, "{env:?}");
        assert!(env_is_readable(&env), "{env:?}");
    }
}

#[test]
fn which_files_the_reader_can_follow() {
    for env in [
        "A='x\nTEHAS_REPO=a/b\n",
        "A=\"x\nTEHAS_REPO=a/b\n",
        "A=$(x\nTEHAS_REPO=a/b\n",
        "A=${x\nTEHAS_REPO=a/b\n",
        "A=`x\nTEHAS_REPO=a/b\n",
        // A here document that never ends: the shell warns and takes the
        // rest of the file as text.
        "cat <<EOF\nTEHAS_REPO=a/b\n",
    ] {
        assert!(!env_is_readable(env), "{env:?}");
    }
    assert!(env_is_readable("A='x'\n# it's\nTEHAS_REPO=a/b\n"));
}

#[test]
fn platforms_and_users() {
    for good in [
        "git@github.com:acme/tehas.git",
        "https://git.example.org/acme/tehas.git",
        "ssh://git@github.com/acme/tehas.git",
        "/srv/git/tehas",
    ] {
        assert!(is_platform(good), "{good}");
    }
    for bad in [
        "",
        "--upload-pack=x",
        "https://bot:ghp_x@github.com/acme/tehas.git",
        "/srv/a b",
    ] {
        assert!(!is_platform(bad), "{bad}");
    }
    for good in ["tehas", "_t", "a-1"] {
        assert!(is_user(good), "{good}");
    }
    for bad in ["", "Tehas", "1a", "-a", "a b", "a;b", &"a".repeat(33)] {
        assert!(!is_user(bad), "{bad}");
    }
}

#[test]
fn host_sites_are_apart_on_https_or_under_one_label() {
    for (url, apart) in [
        ("https://industry.example.org", true),
        ("https://industry.tehas", true),
        ("http://industry.tehas", true),
        ("http://industry.tehas:8490", true),
        ("http://industry.example.org", false),
        ("http://industry", false),
        ("http://chat.tehas", false),
    ] {
        assert_eq!(host_sites_apart(url), apart, "{url}");
    }
}

/// A gateway with the pools and servers given, each server with the models
/// it names, or `None` for every model.
fn gateway(pools: &[(&str, &[Option<&[&str]>])]) -> Gateway {
    Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: pools
            .iter()
            .map(|(pool, servers)| {
                let servers = servers
                    .iter()
                    .map(|models| Server {
                        url: "http://fleet.example/v1".to_owned(),
                        token_env: None,
                        models: models.map(|m| m.iter().map(|s| (*s).to_owned()).collect()),
                    })
                    .collect();
                ((*pool).to_owned(), servers)
            })
            .collect(),
        models: String::new(),
        catalog: None,
        adapter_listen: None,
        adapter_cert: None,
        adapter_cert_key: None,
        adapter_name: None,
        adapter_cert_next: None,
        adapter_server_spki: Vec::new(),
    }
}

#[test]
fn a_server_takes_the_models_it_names_or_every_model() {
    let g = gateway(&[
        ("main", &[Some(&["coder"]), Some(&["small-model"])]),
        ("slow", &[None]),
    ]);
    assert!(g.serves("main", "coder") && g.serves("main", "small-model"));
    assert!(!g.serves("main", "reviewer"));
    assert!(
        g.serves("slow", "reviewer"),
        "a server with no list takes all"
    );
    assert!(
        !g.serves("nope", "coder"),
        "a pool without servers serves nothing"
    );
}

/// The serde name of each `Gone` field in lib.rs, by its struct, read from
/// the source: serde cannot take the names from the tables, so this is how
/// a test sees the fields.
fn gone_fields() -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let (mut name, mut rename) = (None, None);
    for line in include_str!("lib.rs").lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("struct ") {
            name = rest.split([' ', '{', '<', '(']).next().map(str::to_owned);
        }
        if let Some(r) = l.strip_prefix("#[serde(rename = \"") {
            rename = r.split('"').next().map(str::to_owned);
        } else if let Some(field) = l.strip_suffix(": Gone,") {
            let key = rename
                .take()
                .unwrap_or_else(|| panic!("{field} has no serde name"));
            assert_eq!(field, format!("gone_{key}"), "a Gone field is gone_<key>");
            let held = name
                .clone()
                .unwrap_or_else(|| panic!("{field} is in no struct"));
            out.entry(held).or_default().insert(key);
        } else if !l.starts_with("///") && !l.starts_with("#[expect(") {
            rename = None;
        }
    }
    out
}

/// Each struct's `Gone` fields are its table's keys exactly, and each table
/// is read for its file's notes once: a `Gone` field missing from its table
/// would load with no note.
#[test]
fn each_gone_field_is_in_its_structs_table_and_back() {
    let tables: [(&str, &[Ignored]); 5] = [
        ("IndustryFile", &INDUSTRY_FILE_GONE),
        ("DiskFile", &DISK_FILE_GONE),
        ("WorkshopFile", &WORKSHOP_FILE_GONE),
        ("FactoryFile", &FACTORY_FILE_GONE),
        ("FactoryWorkshopFile", &FACTORY_WORKSHOP_FILE_GONE),
    ];
    let fields = gone_fields();
    let named: BTreeSet<String> = tables.iter().map(|(s, _)| (*s).to_owned()).collect();
    assert_eq!(fields.keys().cloned().collect::<BTreeSet<_>>(), named);
    for (held, table) in tables {
        let keys: BTreeSet<String> = table
            .iter()
            .map(|(k, _, _)| k.trim_matches(['[', ']']).to_owned())
            .collect();
        assert_eq!(keys.len(), table.len(), "{held}: a key twice");
        assert_eq!(fields[held], keys, "{held}");
        let read = INDUSTRY_IGNORED
            .iter()
            .chain(&FACTORY_IGNORED)
            .filter(|(_, t)| std::ptr::eq(*t, table))
            .count();
        assert_eq!(read, 1, "{held}'s table is read for notes once");
    }
}

/// Each ignored key, alone under its section, gives its one note whatever
/// it holds, and its file struct takes it there: a struct that did not know
/// it would refuse it as an unknown field, and a live field would refuse a
/// value of another type. A struct that needs more than the one key says
/// only that a field is missing.
#[test]
fn each_ignored_key_alone_gives_its_note_whatever_it_holds() {
    let parse = |file: &str, text: &str| -> Result<(), String> {
        let parsed = if file == "industry.toml" {
            toml::from_str::<IndustryFile>(text).map(|_| ())
        } else {
            toml::from_str::<FactoryFile>(text).map(|_| ())
        };
        parsed.map_err(|e| e.to_string())
    };
    let files: [(&str, &IgnoredIn); 2] = [
        ("industry.toml", &INDUSTRY_IGNORED),
        ("factory.toml", &FACTORY_IGNORED),
    ];
    for (file, tables) in files {
        for (section, keys) in tables {
            for (key, why, tail) in keys.iter() {
                let name = key.trim_matches(['[', ']']);
                for value in ["1", "\"x\"", "[]", "{ held = true }"] {
                    let text = if section.is_empty() {
                        format!("{name} = {value}\n")
                    } else {
                        format!("[{section}]\n{name} = {value}\n")
                    };
                    let notes = ignored_notes(file, &text, tables);
                    let label = if section.is_empty() {
                        (*key).to_owned()
                    } else {
                        format!("[{section}] {key}")
                    };
                    assert_eq!(notes.len(), 1, "{text}: {notes:#?}");
                    assert_eq!(
                        notes[0],
                        format!("{file}: {label} is ignored, since {why}; {tail}"),
                        "{text}"
                    );
                    if let Err(e) = parse(file, &text) {
                        assert!(e.contains("missing field"), "{text}: {e}");
                    }
                }
            }
        }
    }
}

/// The floor of the Obeya pin is a fact of this file's const: the check
/// in `obeya_floor` compares through `Tag`, so a floor that does not
/// parse would let every pin through.
#[test]
fn the_obeya_floor_is_a_tag_that_orders() {
    assert!(
        Tag::parse(OBEYA_LOWEST).is_some(),
        "{OBEYA_LOWEST} does not order"
    );
}

/// `roll_of` reads the words through `Roll`'s `Deserialize`, and nothing
/// else is their owner: the words it takes are the enum's, `None` is off,
/// and a word it does not take gets `roll_of`'s message, byte for byte,
/// never serde's.
#[test]
fn roll_of_takes_the_rolls_words_with_its_own_error() {
    for (value, roll) in [
        (None, Roll::Off),
        (Some("off"), Roll::Off),
        (Some("prepare"), Roll::Prepare),
    ] {
        let mut problems = Vec::new();
        assert_eq!(
            roll_of("factory.toml [release]", value, &mut problems),
            Some(roll),
            "{value:?}"
        );
        assert!(problems.is_empty(), "{value:?}: {problems:?}");
    }
    for bad in ["merge", "on", "Prepare", ""] {
        let mut problems = Vec::new();
        assert_eq!(
            roll_of("factory.toml [release]", Some(bad), &mut problems),
            None,
            "{bad:?}"
        );
        assert_eq!(
            problems,
            [format!(
                "factory.toml [release]: release roll {bad:?} is not off or prepare; take it out to keep the default (off)"
            )],
            "{bad:?}: serde's error must not show",
        );
    }
}

/// The lines a caller may drop by the names they set: a line of assignments
/// alone, `export` or not, names them; a line of a here document, a quote
/// over lines, a command, and a line that goes on name none.
#[test]
fn each_line_names_what_it_sets_only_as_a_command_of_assignments() {
    let text = "export A=1\nB=2 C=3\ncat <<EOF\nD=4\nEOF\nE=\"x\nF=5\"\nG=6 run\nH=7 \\\nI=8\n# J=9\nK=(a b)\n";
    let got: Vec<(&str, Vec<String>)> = env_lines(text);
    let names: Vec<(&str, Vec<&str>)> = got
        .iter()
        .map(|(l, n)| (*l, n.iter().map(String::as_str).collect()))
        .collect();
    let want: Vec<(&str, Vec<&str>)> = vec![
        ("export A=1\n", vec!["A"]),
        ("B=2 C=3\n", vec!["B", "C"]),
        ("cat <<EOF\n", vec![]),
        ("D=4\n", vec![]),
        ("EOF\n", vec![]),
        ("E=\"x\n", vec![]),
        ("F=5\"\n", vec![]),
        ("G=6 run\n", vec![]),
        ("H=7 \\\n", vec![]),
        ("I=8\n", vec![]),
        ("# J=9\n", vec![]),
        ("K=(a b)\n", vec![]),
    ];
    assert_eq!(names, want);
    assert_eq!(got.iter().map(|(l, _)| *l).collect::<String>(), text);
}

/// Each App secret pair has its one deprecation notice: it names the
/// variable under its old spelling and the name it became, says that the
/// old one is still read, and names no release that ends it. The line holds
/// no value a read could have met: a sentinel set under the old spelling
/// answers the read and enters no pair's line. The run says a line once: the
/// first read of the old spelling says it, and a read after it says nothing.
/// No other law of this crate's own tests reads the client secret.
#[test]
fn every_secret_pair_notices_with_both_spellings_and_no_value() {
    let all = [AppSecret::Key, AppSecret::ClientId, AppSecret::ClientSecret];
    for which in all {
        let [new, old] = which.names();
        assert_eq!(
            which.notice(),
            format!(
                "variable `{old}` is deprecated since 2.2: use `{new}`. The old name is still \
                 read; a later release ends that and says so one release ahead."
            )
        );
    }
    assert!(secret_notice(AppSecret::ClientSecret), "the first says it");
    assert!(!secret_notice(AppSecret::ClientSecret), "the next does not");
    // The line names the variable, never a value it holds.
    let sentinel = "sentinel-value-no-notice-holds-it";
    for which in all {
        let [_, old] = which.names();
        let secrets = format!("{old}={sentinel}\n");
        assert_eq!(
            app_secret(&secrets, which).as_deref(),
            Some(sentinel),
            "the old spelling answers the read"
        );
        for other in all {
            assert!(
                !other.notice().contains(sentinel),
                "a notice holds no value"
            );
        }
    }
}

/// deploy/README.md, "The app's key from 2.1": a host from 2.1 keeps its key
/// under the old spelling, which 2.1 alone reads. The guide's words follow
/// the readers: the section quotes the key's notice as the run says it and
/// says that the old names are still read, and names no release that ends
/// them; it says where the key's file comes from
/// when the host never had one (2.1's `github setup` stored the key and gave
/// no file), a new key made on the app's page; each line that sets the key
/// takes the value from the file on standard input, never on the command
/// line; the move unsets the old spelling on the same line as the set, after
/// `&&`, so it goes only once the new one is stored; the way back writes the
/// old spelling itself: the section asks for no set of it before the
/// downgrade, quotes the line the downgrade says when it writes it, and says
/// both names may stay set. A factory keeps its copy of the
/// key until industry pushes to it again, which an upgrade does only when it
/// moves the factory's tag with a drain: the section names `--no-drain`, and
/// for a factory at its tag the drain, `factory create` and the undrain, the
/// three commands in that order. Out of the section, no line sets
/// the old spelling. The secrets table has a row for each pair, which gives the
/// new one first and the old one as still read, and nowhere does the guide
/// name a release until which something holds.
#[test]
fn the_guide_moves_the_app_key_as_the_readers_read_it() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/README.md");
    let readme = std::fs::read_to_string(path).unwrap();
    the_key_guide_holds(&readme).unwrap();
}

/// What the guide says of the old names, each of which is still read.
const STILL_READ: &str = "The old names are still read, each with a notice. Rename them now: a \
                          later release ends them and says so one release ahead.";

/// What [`the_guide_moves_the_app_key_as_the_readers_read_it`] asks of
/// `readme`, the first broken rule as the error.
fn the_key_guide_holds(readme: &str) -> Result<(), String> {
    let [new, old] = AppSecret::Key.names();
    let lines: Vec<&str> = readme.lines().collect();
    let heading = "### The app's key from 2.1";
    let at = lines
        .iter()
        .position(|l| *l == heading)
        .ok_or("the guide has no heading for the key from 2.1")?;
    let end = lines[at + 1..]
        .iter()
        .position(|l| l.starts_with("## ") || l.starts_with("### "))
        .map_or(lines.len(), |n| at + 1 + n);
    let section = &lines[at + 1..end];
    let text = section.join("\n");
    let notice = AppSecret::Key.notice();
    if !section.iter().any(|l| l.trim() == notice) {
        return Err(format!("the section does not quote the notice: {notice}"));
    }
    for want in ["Generate a private key", "app's page"] {
        if !text.contains(want) {
            return Err(format!("the section does not say {want:?}"));
        }
    }
    // A factory at the tag it runs takes the new key from these three, in
    // this order; an upgrade at that tag pushes nothing, and one with
    // `--no-drain` pushes no key.
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !words.contains(STILL_READ) {
        return Err(format!("the section does not say {STILL_READ:?}"));
    }
    if let Some(end) = until_a_release(readme) {
        return Err(format!("the guide names a release as an end: {end}"));
    }
    let push = ["drain", "create", "undrain"].map(|op| {
        let cmd = format!("`sudo industry factory {op} <project>`");
        words
            .find(&cmd)
            .ok_or(format!("the section does not say {cmd}"))
    });
    match push {
        [Ok(d), Ok(c), Ok(u)] if d < c && c < u => {}
        [Ok(_), Ok(_), Ok(_)] => {
            return Err("the section drains, runs factory create, then undrains".to_owned());
        }
        [d, c, u] => return Err(d.and(c).and(u).unwrap_err()),
    }
    for want in ["`sudo industry factory upgrade <project>`", "`--no-drain`"] {
        if !words.contains(want) {
            return Err(format!("the section does not say {want}"));
        }
    }
    let set = |name: &str| format!("base64 -w0 app.pem | sudo industry secrets set {name}");
    let unset = format!("sudo industry secrets unset {old}");
    for l in section.iter().map(|l| l.trim()) {
        let piped = |name: &str| {
            l == set(name)
                || l.strip_prefix(&set(name))
                    .is_some_and(|r| r.starts_with(" && "))
        };
        // The doctor's own line, quoted as it says it, is no step of the
        // move: it reads the value from a variable, not from the file.
        let doctor =
            format!("{new} is not set: printf '%s' \"$VALUE\" | sudo industry secrets set {new}");
        let sets = [new, old]
            .iter()
            .any(|n| l.contains(&format!("secrets set {n}")));
        if sets && l != doctor && !piped(new) && !piped(old) {
            return Err(format!(
                "a set of the key that is not from app.pem on standard input: {l}"
            ));
        }
        if l.contains(&unset) && l != format!("{} && {unset}", set(new)) {
            return Err(format!(
                "an unset of {old} that does not follow the set with &&: {l}"
            ));
        }
    }
    let guarded = format!("{} && {unset}", set(new));
    let first = |want: &str| section.iter().position(|l| l.trim() == want);
    let back = section
        .iter()
        .position(|l| l.trim().starts_with("sudo industry upgrade --version"));
    // The line the way back says when it writes the old name itself
    // (industry-host's `upgrade::old_secret_names`), for any 2.1 tag.
    let said = format!(
        "{old} set in industry.env with the value of {new}: <the 2.1 tag> reads the old name alone"
    );
    let set_old = section.iter().position(|l| l.trim() == set(old));
    match (first(&guarded), back, first(&said)) {
        (Some(n), Some(b), Some(s)) if n < b && b < s && set_old.is_none_or(|o| o > b) => {}
        found => {
            return Err(format!(
                "the move sets {new} and, after &&, unsets {old}; the way back downgrades with \
                 no set of {old} before it and says it wrote {old}: {found:?}, set of {old} at \
                 {set_old:?}"
            ));
        }
    }
    if !words.contains("may stay set") {
        return Err(format!(
            "the section does not say both names may stay set after the way back writes {old}"
        ));
    }
    if !text.contains("doctor") {
        return Err("the section does not say what doctor says".to_owned());
    }
    let outside = lines[..at].iter().chain(&lines[end..]);
    if let Some(l) = outside
        .clone()
        .find(|l| l.contains(&format!("secrets set {old}")))
    {
        return Err(format!("a line outside the section sets {old}: {l}"));
    }
    for (old, new) in APP_SECRET_PAIRS {
        let row = format!("| `{new}`, or the older `{old}`, still read | ");
        if !outside.clone().any(|l| l.starts_with(&row)) {
            return Err(format!("the secrets table has no row that begins {row}"));
        }
    }
    Ok(())
}

/// The first place where `text` says that something holds until a release:
/// "until", then the release's number, with or without a `v`, "the" or the
/// name of the program before it. A line's end between them hides nothing.
fn until_a_release(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.iter().enumerate().find_map(|(i, w)| {
        if !w
            .trim_matches(|c: char| !c.is_alphanumeric())
            .eq_ignore_ascii_case("until")
        {
            return None;
        }
        let mut after = words[i + 1..].iter().skip_while(|w| {
            ["the", "release", "version", "industry", "tehas"]
                .contains(&w.to_ascii_lowercase().as_str())
        });
        let next = after
            .next()?
            .trim_start_matches(|c: char| !c.is_alphanumeric());
        let (major, minor) = next.trim_start_matches('v').split_once('.')?;
        let number = !major.is_empty() && major.bytes().all(|b| b.is_ascii_digit());
        (number && minor.starts_with(|c: char| c.is_ascii_digit())).then(|| format!("until {next}"))
    })
}

/// What [`until_a_release`] takes for an end, and what it does not.
#[test]
fn an_end_at_a_release_is_seen_in_each_of_its_forms() {
    for end in [
        "read until 2.4 |",
        "read\nuntil\n  2.4, then",
        "until v3.0.0",
        "Until tehas 2.4",
        "until the release 2.4",
        "until `2.4`",
    ] {
        assert!(until_a_release(end).is_some(), "{end}");
    }
    for none in ["until you make the move", "until 2 of them", "from 2.4", ""] {
        assert_eq!(until_a_release(none), None);
    }
}

/// `readme` with the first `from` in the key's section, after its heading,
/// made `to`.
fn section_edit(readme: &str, from: &str, to: &str) -> String {
    let at = readme.find("### The app's key from 2.1").unwrap();
    let (head, tail) = readme.split_at(at);
    format!("{head}{}", tail.replacen(from, to, 1))
}

/// The law above is red on a guide that breaks one of its rules.
#[test]
fn the_key_guide_law_is_red_on_a_broken_guide() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/README.md");
    let readme = std::fs::read_to_string(path).unwrap();
    let [new, old] = AppSecret::Key.names();
    let set = |name: &str| format!("base64 -w0 app.pem | sudo industry secrets set {name}");
    let unset = format!("sudo industry secrets unset {old}");
    let guarded = format!("\n{} && {unset}\n", set(new));
    let on_line = readme.replacen(
        &guarded,
        &format!("\nsudo industry secrets set {new} \"$(base64 -w0 app.pem)\" && {unset}\n"),
        1,
    );
    let unguarded = readme.replacen(&guarded, &format!("\n{}\n{unset}\n", set(new)), 1);
    let semicolon = readme.replacen(&guarded, &format!("\n{}; {unset}\n", set(new)), 1);
    let unset_first = readme.replacen(&guarded, &format!("\n{unset} && {}\n", set(new)), 1);
    let downgrade = "sudo industry upgrade --version <the 2.1 tag> --force";
    let set_first = section_edit(
        &readme,
        &format!("{downgrade}\n"),
        &format!("{}\n{downgrade}\n", set(old)),
    );
    let said = format!(
        "{old} set in industry.env with the value of {new}: <the 2.1 tag> reads the old name alone"
    );
    let unsaid = section_edit(&readme, &said, "the old name is written");
    let not_stay = section_edit(&readme, "may stay set", "go");
    let notice = readme.replace(&AppSecret::Key.notice(), "a notice");
    let ends = APP_SECRET_PAIRS.map(|(old, _)| {
        let row = |says: &str| format!("the older `{old}`, {says} |");
        [
            readme.replacen(&row("still read"), &row("read until 2.4"), 1),
            readme.replacen(&row("still read"), &row("read"), 1),
        ]
    });
    let said_elsewhere = format!("{readme}\nThe old name is read until\n2.4.\n");
    let no_file = readme.replace("Generate a private key", "make a key");
    let not_optional = section_edit(&readme, "Rename them now", "Rename them");
    let drain = "`sudo industry factory drain <project>`";
    let create = "`sudo industry factory create <project>`";
    let no_create = section_edit(&readme, create, "`sudo industry factory upgrade <project>`");
    let no_drain_step = section_edit(&readme, drain, "nothing");
    let create_first = section_edit(&section_edit(&readme, drain, "\u{0}"), create, drain)
        .replacen('\u{0}', create, 1);
    let flag = section_edit(&readme, "`--no-drain`", "a flag");
    let table = readme.replacen(
        &format!("| `{new}`, or the older `{old}`, still read |"),
        &format!("| `{old}` |"),
        1,
    );
    let workshop = readme.replacen(
        &format!("   {}\n", set(new)),
        &format!("   {}\n", set(old)),
        1,
    );
    for broken in [
        on_line,
        unguarded,
        semicolon,
        unset_first,
        set_first,
        said_elsewhere,
        unsaid,
        not_stay,
        notice,
        no_file,
        not_optional,
        no_create,
        no_drain_step,
        create_first,
        flag,
        table,
        workshop,
    ]
    .into_iter()
    .chain(ends.into_iter().flatten())
    {
        assert_ne!(broken, readme, "the edit took");
        assert!(the_key_guide_holds(&broken).is_err());
    }
}
