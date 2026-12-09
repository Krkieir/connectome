use connectome_core::{
    myactivity_entries_to_chat_documents, parse_myactivity_html, parse_myactivity_json,
};

#[test]
fn parses_myactivity_html_af_init_data_and_media() {
    let html = r#"
    <html><head><script>
    AF_initDataCallback({key: 'ds:1', hash: '1', data: [
      [["Explain Rust lifetimes", "Lifetimes ensure references are valid.", 1733700000000000, "https://lh3.googleusercontent.com/test_image_1"]]
    ]});
    </script></head><body></body></html>
    "#;

    let (entries, _cursor) = parse_myactivity_html(html);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].prompt, "Explain Rust lifetimes");
    assert!(entries[0].response_md.contains("Lifetimes ensure"));
    assert_eq!(
        entries[0].media_urls,
        vec!["https://lh3.googleusercontent.com/test_image_1".to_string()]
    );

    let docs = myactivity_entries_to_chat_documents(&entries).expect("convert");
    assert_eq!(docs.len(), 1);
    assert!(docs[0].id.starts_with("gemini_myactivity_"));
    assert_eq!(docs[0].nodes["a_0"].attachments.len(), 1);
    assert_eq!(
        docs[0].nodes["a_0"].attachments[0].relative_path,
        "https://lh3.googleusercontent.com/test_image_1"
    );
}

#[test]
fn parses_takeout_myactivity_json() {
    let json = br#"[
      {
        "title": "Prompted Write a haiku",
        "time": "2025-11-10T12:00:00Z",
        "safeHtmlItem": [{"html": "<p>Silent code runs fast</p>"}]
      }
    ]"#;
    let entries = parse_myactivity_json(json).expect("parse json");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].prompt, "Write a haiku");
    assert_eq!(entries[0].response_md, "Silent code runs fast");
}
