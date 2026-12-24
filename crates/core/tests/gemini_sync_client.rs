use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use connectome_core::{
    CoreError, GeminiSessionTokens, GoogleAccountRecord, GoogleAccountsStore,
    build_batchexecute_form_body, build_batchexecute_url, extract_account_email_from_html,
    extract_wiz_global_data, is_default_account_label, load_google_accounts,
    parse_list_accounts_email, save_google_accounts, update_account_label_if_default,
};
use serde_json::json;

#[test]
fn extracts_wiz_global_data_tokens() {
    let html = r#"
    <!doctype html>
    <html>
    <head>
      <script>
        window.WIZ_global_data = {
          "cfb2h": "boq_gemini-web-uiserver_20261208.03_p0",
          "FdrFJe": "1314303148493170181",
          "SNlM0e": "APq42X_test_token\u003d123"
        };
      </script>
    </head>
    </html>
    "#;

    let tokens = extract_wiz_global_data(html).expect("should extract WIZ_global_data");
    assert_eq!(tokens.at_token, "APq42X_test_token=123");
    assert_eq!(tokens.bl, "boq_gemini-web-uiserver_20261208.03_p0");
    assert_eq!(tokens.f_sid, "1314303148493170181");
}

#[test]
fn returns_auth_error_when_snlm0e_missing() {
    let html = r#"<html><script>window.WIZ_global_data = {"cfb2h": "abc"};</script></html>"#;
    let err = extract_wiz_global_data(html).unwrap_err();
    assert!(matches!(err, CoreError::Auth(_)));
    assert!(err.to_string().contains("Сессия истекла"));
}

#[test]
fn builds_batchexecute_url_and_form_body() {
    let tokens = GeminiSessionTokens {
        at_token: "token+with/special=chars".to_string(),
        bl: "boq_test".to_string(),
        f_sid: "998877".to_string(),
    };

    let url = build_batchexecute_url("MaZiqc", &tokens, 200_000);
    assert!(url.contains("rpcids=MaZiqc"));
    assert!(url.contains("bl=boq_test"));
    assert!(url.contains("f.sid=998877"));
    assert!(url.contains("_reqid=200000"));

    let body = build_batchexecute_form_body("MaZiqc", &json!([100, null]), &tokens.at_token);
    assert!(body.starts_with("f.req="));
    assert!(body.contains("&at=token%2Bwith%2Fspecial%3Dchars"));
    assert!(body.contains("MaZiqc"));
}

#[test]
fn extracts_account_email_from_wiz_and_list_accounts() {
    let html = r#"
    <script>
      window.WIZ_global_data = {
        "SNlM0e": "token123",
        "oPEP7c": "alice.smith\u0040gmail.com"
      };
    </script>
    "#;
    assert_eq!(
        extract_account_email_from_html(html).as_deref(),
        Some("alice.smith@gmail.com")
    );

    let list_resp = r#"<script>window.parent.postMessage('["gaia.l.a.r",[["gaia.l.a",1,"Bob","bob.work\x40company.io","https://img",1]]]', 'https://gemini.google.com');</script>"#;
    assert_eq!(
        parse_list_accounts_email(list_resp).as_deref(),
        Some("bob.work@company.io")
    );
}

#[test]
fn auto_renames_only_default_account_labels() {
    assert!(is_default_account_label(""));
    assert!(is_default_account_label("Аккаунт 1"));
    assert!(is_default_account_label("Google Аккаунт 4"));
    assert!(is_default_account_label("Аккаунт Google"));
    assert!(!is_default_account_label("Рабочий"));
    assert!(!is_default_account_label("user@gmail.com"));

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let cache_dir = std::env::temp_dir().join(format!("connectome_acc_test_{nanos}"));
    fs::create_dir_all(&cache_dir).expect("temp dir");

    let store = GoogleAccountsStore {
        active_account_id: Some("acc_1".to_string()),
        accounts: vec![
            GoogleAccountRecord {
                id: "acc_1".to_string(),
                label: "Аккаунт 1".to_string(),
                email: None,
                source: "webview".to_string(),
                cookie_header: "__Secure-1PSID=one".to_string(),
                myactivity_cookie_header: None,
                updated_at: "2026-12-13T00:00:00Z".to_string(),
            },
            GoogleAccountRecord {
                id: "acc_2".to_string(),
                label: "Личный".to_string(),
                email: None,
                source: "manual".to_string(),
                cookie_header: "__Secure-1PSID=two".to_string(),
                myactivity_cookie_header: None,
                updated_at: "2026-12-13T00:00:00Z".to_string(),
            },
        ],
    };
    save_google_accounts(&cache_dir, &store).expect("save accounts");

    assert!(update_account_label_if_default(
        &cache_dir,
        "acc_1",
        "first@gmail.com"
    ));
    assert!(!update_account_label_if_default(
        &cache_dir,
        "acc_2",
        "second@gmail.com"
    ));

    let reloaded = load_google_accounts(&cache_dir);
    assert_eq!(reloaded.accounts[0].label, "first@gmail.com");
    assert_eq!(reloaded.accounts[1].label, "Личный");

    let _ = fs::remove_dir_all(&cache_dir);
}
