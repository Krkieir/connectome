use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use lol_html::{HtmlRewriter, Settings, element};

use crate::WidgetError;

/// Returns `true` if `url` is an external HTTP(S) or protocol-relative (`//...`) URL
/// that should be harvested. Ignores `data:`, `blob:`, `mailto:`, fragments, and local paths.
pub fn is_external_vendor_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || trimmed.starts_with("//")
}

/// Normalizes a protocol-relative URL (`//cdn...`) to `https://cdn...` for fetching.
pub fn normalize_fetch_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.starts_with("//") {
        format!("https:{trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn is_harvestable_link_rel(rel: &str) -> bool {
    rel.split_whitespace()
        .any(|tok| tok.eq_ignore_ascii_case("stylesheet") || tok.eq_ignore_ascii_case("modulepreload"))
}

/// Scans HTML via `lol_html` and collects unique external vendor URLs from
/// `<script src>`, `<link rel="stylesheet" href>`, and `<link rel="modulepreload" href>`.
pub fn collect_external_urls(html: &str) -> Result<Vec<String>, WidgetError> {
    let urls: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let seen: Rc<RefCell<HashSet<String>>> = Rc::new(RefCell::new(HashSet::new()));

    let urls_script = Rc::clone(&urls);
    let seen_script = Rc::clone(&seen);
    let urls_link = Rc::clone(&urls);
    let seen_link = Rc::clone(&seen);

    let mut output = Vec::with_capacity(html.len());
    let mut rewriter = HtmlRewriter::new(
        Settings {
            element_content_handlers: vec![
                element!("script[src]", move |el| {
                    if let Some(src) = el.get_attribute("src")
                        && is_external_vendor_url(&src)
                        && seen_script.borrow_mut().insert(src.clone())
                    {
                        urls_script.borrow_mut().push(src);
                    }
                    Ok(())
                }),
                element!("link[rel][href]", move |el| {
                    if let (Some(rel), Some(href)) =
                        (el.get_attribute("rel"), el.get_attribute("href"))
                        && is_harvestable_link_rel(&rel)
                        && is_external_vendor_url(&href)
                        && seen_link.borrow_mut().insert(href.clone())
                    {
                        urls_link.borrow_mut().push(href);
                    }
                    Ok(())
                }),
            ],
            ..Settings::new()
        },
        |c: &[u8]| output.extend_from_slice(c),
    );

    rewriter
        .write(html.as_bytes())
        .map_err(|e| WidgetError::HtmlRewrite(e.to_string()))?;
    rewriter
        .end()
        .map_err(|e| WidgetError::HtmlRewrite(e.to_string()))?;

    let result = urls.borrow().clone();
    Ok(result)
}

/// Rewrites external `<script src>` and `<link rel="stylesheet|modulepreload" href>` URLs
/// to local relative paths (`../vendor/<sha256>.<ext>`).
pub fn rewrite_widget_html(
    html: &str,
    url_to_local_rel: &HashMap<String, String>,
) -> Result<String, WidgetError> {
    let mut output = Vec::with_capacity(html.len());
    let mut rewriter = HtmlRewriter::new(
        Settings {
            element_content_handlers: vec![
                element!("script[src]", |el| {
                    if let Some(src) = el.get_attribute("src")
                        && let Some(local) = url_to_local_rel.get(&src)
                    {
                        el.set_attribute("src", local)?;
                    }
                    Ok(())
                }),
                element!("link[rel][href]", |el| {
                    if let (Some(rel), Some(href)) =
                        (el.get_attribute("rel"), el.get_attribute("href"))
                        && is_harvestable_link_rel(&rel)
                        && let Some(local) = url_to_local_rel.get(&href)
                    {
                        el.set_attribute("href", local)?;
                    }
                    Ok(())
                }),
            ],
            ..Settings::new()
        },
        |c: &[u8]| output.extend_from_slice(c),
    );

    rewriter
        .write(html.as_bytes())
        .map_err(|e| WidgetError::HtmlRewrite(e.to_string()))?;
    rewriter
        .end()
        .map_err(|e| WidgetError::HtmlRewrite(e.to_string()))?;

    String::from_utf8(output).map_err(|e| WidgetError::HtmlRewrite(e.to_string()))
}
