use connectome_core::{
    CoreError, GeminiSessionTokens, build_batchexecute_form_body, build_batchexecute_url,
    extract_wiz_global_data,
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
