use super::*;

#[test]
fn oauth_needs_https_or_a_private_network_address() {
    assert_eq!(oauth_blocker("https://looptake.com"), None);
    assert_eq!(oauth_blocker("http://localhost:4321"), None);
    assert_eq!(oauth_blocker("http://127.0.0.1:8080"), None);
    assert_eq!(oauth_blocker("http://[::1]:8080"), None);
    assert_eq!(oauth_blocker("http://192.168.1.20:8080"), None);
    assert_eq!(oauth_blocker("http://10.0.0.5"), None);
    assert_eq!(oauth_blocker("http://[fd12:3456::1]:8080"), None);
    assert_eq!(oauth_blocker("http://studio.local:8080"), None);
    assert!(oauth_blocker("http://looptake.lan").is_some());
    assert!(oauth_blocker("http://8.8.8.8").is_some());
    assert!(oauth_blocker("http://example.com").is_some());
    assert!(oauth_blocker("http://.local").is_some());
    assert!(oauth_blocker("not a url").is_some());
}

#[test]
fn the_return_page_is_an_app_path_and_nothing_else() {
    assert_eq!(
        return_path(Some("/app/posts?view=week")),
        "/app/posts?view=week"
    );
    assert_eq!(return_path(Some("/app")), "/app");
    for refused in [
        None,
        Some("https://evil.example/app/x"),
        Some("//evil.example/app"),
        Some("/app//evil.example"),
        Some("/app\\evil"),
        Some("/apply"),
        Some("/app/a b"),
        Some(""),
    ] {
        assert_eq!(return_path(refused), DEFAULT_RETURN, "{refused:?}");
    }
    let long = format!("/app/{}", "a".repeat(MAX_RETURN_LEN));
    assert_eq!(return_path(Some(&long)), DEFAULT_RETURN);
}

#[test]
fn the_outcome_joins_the_query_and_keeps_the_fragment() {
    assert_eq!(
        with_result("/app/accounts", "connected"),
        "/app/accounts?vicevox=connected"
    );
    assert_eq!(
        with_result("/app/posts?view=week", "denied"),
        "/app/posts?view=week&vicevox=denied"
    );
    assert_eq!(
        with_result("/app/accounts#vicevox-connect", "failed"),
        "/app/accounts?vicevox=failed#vicevox-connect"
    );
}

#[test]
fn a_key_must_look_like_a_vicevox_key() {
    let good = format!("btk1_{}_{}", "a".repeat(11), "b".repeat(43));
    assert_eq!(good.len(), 60);
    assert!(parse_key(&format!("  {good}\n")).is_ok());
    for bad in [
        "",
        "btk1_short",
        &good.replace("btk1_", "lt_k_"),
        &format!("{good}x"),
    ] {
        assert!(parse_key(bad).is_err(), "{bad}");
    }
}
