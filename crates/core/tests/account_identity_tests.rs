use std::fs;

use connectome_core::{
    collect_all_service_accounts, load_chatgpt_session_file, load_google_accounts,
    summarize_google_accounts, update_account_label_if_default, update_chatgpt_session_identity,
};

#[test]
fn chatgpt_session_backward_compat_and_identity_persistence() {
    let dir = std::env::temp_dir().join(format!("ct_stage2_gpt_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");

    // Legacy chatgpt_session.json without email/label fields
    fs::write(
        dir.join("chatgpt_session.json"),
        r#"{"cookie_header":"__Secure-next-auth.session-token=fake","access_token":null,"user_agent":null,"source":"webview","updated_at":"2026-12-01T00:00:00Z"}"#,
    )
    .expect("write legacy");

    let loaded = load_chatgpt_session_file(&dir).expect("load legacy");
    assert_eq!(loaded.email, None);
    assert_eq!(loaded.effective_label(), "ChatGPT");

    assert!(update_chatgpt_session_identity(&dir, Some("user@example.com"), Some("user@example.com")));
    let updated = load_chatgpt_session_file(&dir).expect("load updated");
    assert_eq!(updated.email.as_deref(), Some("user@example.com"));
    assert_eq!(updated.effective_label(), "user@example.com");

    let accounts = collect_all_service_accounts(&dir);
    let gpt = accounts.iter().find(|a| a.provider == "chatgpt").expect("gpt account");
    assert_eq!(gpt.label, "user@example.com");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn google_account_keeps_email_even_when_label_is_customized() {
    let dir = std::env::temp_dir().join(format!("ct_stage2_gg_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");

    fs::write(
        dir.join("google_accounts.json"),
        r#"{"active_account_id":"acc_1","accounts":[{"id":"acc_1","label":"Work Profile","source":"webview","cookie_header":"a=b","updated_at":"2026-12-01T00:00:00Z"}]}"#,
    )
    .expect("write legacy");

    // Returns false because custom label was preserved, while still persisting email
    assert!(!update_account_label_if_default(&dir, "acc_1", "work@example.com"));
    let store = load_google_accounts(&dir);
    let summaries = summarize_google_accounts(&store);
    assert_eq!(summaries[0].label, "Work Profile");
    assert_eq!(summaries[0].email.as_deref(), Some("work@example.com"));

    // Updating again with same email is a no-op
    assert!(!update_account_label_if_default(&dir, "acc_1", "work@example.com"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn deepseek_and_perplexity_sessions_and_providers_snapshot() {
    use connectome_core::{
        all_provider_descriptors, load_auto_sync_config, load_deepseek_session_file,
        load_perplexity_session_file, save_deepseek_session_file, save_perplexity_session_file,
        update_deepseek_session_identity, update_perplexity_session_identity,
    };

    let dir = std::env::temp_dir().join(format!("ct_stage34_dspx_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");

    save_deepseek_session_file(&dir, "ds_session_id=fake", Some("tok_fake"), None, "cdp")
        .expect("save ds");
    assert!(update_deepseek_session_identity(
        &dir,
        Some("ds@example.com"),
        Some("ds@example.com")
    ));
    let ds = load_deepseek_session_file(&dir).expect("load ds");
    assert_eq!(ds.effective_label(), "ds@example.com");

    save_perplexity_session_file(&dir, "__Secure-next-auth.session-token=fake", None, "cdp")
        .expect("save px");
    assert!(update_perplexity_session_identity(
        &dir,
        Some("px@example.com"),
        Some("px@example.com")
    ));
    let px = load_perplexity_session_file(&dir).expect("load px");
    assert_eq!(px.effective_label(), "px@example.com");

    let accounts = collect_all_service_accounts(&dir);
    assert!(accounts.iter().any(|a| a.provider == "deepseek" && a.label == "ds@example.com"));
    assert!(accounts.iter().any(|a| a.provider == "perplexity" && a.label == "px@example.com"));

    let descs = all_provider_descriptors();
    for id in ["deepseek", "perplexity"] {
        let d = descs.iter().find(|p| p.id == id).expect("desc");
        assert!(d.supports_sync);
        assert!(d.supports_webview_login);
        assert!(d.supports_manual_auth);
        assert!(d.supports_json_import);
    }

    // Legacy auto_sync.json without sync_deepseek/sync_perplexity defaults to true
    fs::write(
        dir.join("auto_sync.json"),
        r#"{"enabled":true,"interval_minutes":10,"sync_gemini":true,"sync_chatgpt":true,"sync_antigravity":false}"#,
    )
    .expect("write auto_sync");
    let cfg = load_auto_sync_config(&dir);
    assert!(cfg.sync_deepseek);
    assert!(cfg.sync_perplexity);
    assert!(!cfg.sync_antigravity);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn new_login_does_not_inherit_identity_of_the_previous_account() {
    use connectome_core::{
        load_deepseek_session_file, save_chatgpt_session_file, save_deepseek_session_file,
        update_deepseek_session_identity,
    };
    let dir = std::env::temp_dir().join(format!("ct_identity_reset_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);

    let cookie = |v: &str| format!("cf=1; __Secure-next-auth.session-token={v}");
    save_chatgpt_session_file(&dir, &cookie("a"), None, None, "manual").expect("save");
    assert!(update_chatgpt_session_identity(&dir, Some("a@example.com"), None));
    save_chatgpt_session_file(&dir, &format!("{}; x=2", cookie("a")), None, None, "manual")
        .expect("save same login");
    let same = load_chatgpt_session_file(&dir).expect("load");
    assert_eq!(same.email.as_deref(), Some("a@example.com"));
    save_chatgpt_session_file(&dir, &cookie("b"), None, None, "manual").expect("save other");
    let other = load_chatgpt_session_file(&dir).expect("load");
    assert_eq!((other.email, other.label), (None, None));

    save_deepseek_session_file(&dir, "ds_session_id=s", Some("tok1"), None, "cdp").expect("save");
    assert!(update_deepseek_session_identity(&dir, Some("d@example.com"), None));
    save_deepseek_session_file(&dir, "ds_session_id=s", Some("tok2"), None, "cdp").expect("save");
    assert_eq!(load_deepseek_session_file(&dir).expect("load").email, None);

    let _ = fs::remove_dir_all(&dir);
}
