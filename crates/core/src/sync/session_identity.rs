//! Decides whether a newly saved session belongs to the same login as the stored one,
//! so that the cached email/label is never carried over to a different account.

/// Returns the sorted `name=value` pairs whose cookie name starts with one of `prefixes`,
/// or all pairs when none match. `None` for an empty header.
fn credential_cookies<'a>(header: &'a str, prefixes: &[&str]) -> Option<Vec<&'a str>> {
    let all: Vec<&str> = header
        .split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let mut session: Vec<&str> = all
        .iter()
        .copied()
        .filter(|p| prefixes.iter().any(|prefix| p.starts_with(prefix)))
        .collect();
    if session.is_empty() {
        session = all;
    }
    session.sort_unstable();
    (!session.is_empty()).then_some(session)
}

fn non_empty(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

/// True when at least one credential (session cookie or token) is present on both sides
/// and none of the comparable credentials differ.
pub(crate) fn is_same_login(
    cookie_prefixes: &[&str],
    old: (&str, Option<&str>),
    new: (&str, Option<&str>),
) -> bool {
    let cookies = credential_cookies(old.0, cookie_prefixes)
        .zip(credential_cookies(new.0, cookie_prefixes))
        .map(|(a, b)| a == b);
    let tokens = non_empty(old.1).zip(non_empty(new.1)).map(|(a, b)| a == b);
    match (cookies, tokens) {
        (None, None) => false,
        (c, t) => c.unwrap_or(true) && t.unwrap_or(true),
    }
}

/// Applies a freshly detected identity. The label is replaced when it is empty or merely
/// mirrors the previous email; a custom label is kept.
pub(crate) fn apply_identity(
    email: &mut Option<String>,
    label: &mut Option<String>,
    new_email: Option<&str>,
    new_label: Option<&str>,
) -> bool {
    let new_email = non_empty(new_email);
    let next_label = non_empty(new_label).or(new_email);
    let email_changed = new_email.is_some_and(|em| email.as_deref() != Some(em));
    let label_is_auto = match non_empty(label.as_deref()) {
        None => true,
        Some(current) => email_changed && email.as_deref() == Some(current),
    };
    let mut changed = false;
    if label_is_auto
        && let Some(lbl) = next_label
        && label.as_deref() != Some(lbl)
    {
        *label = Some(lbl.to_string());
        changed = true;
    }
    if email_changed {
        *email = new_email.map(str::to_string);
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &[&str] = &["sess"];

    #[test]
    fn same_login_ignores_unrelated_cookies() {
        assert!(is_same_login(PREFIX, ("a=1; sess=x", None), ("sess=x; a=2", None)));
        assert!(!is_same_login(PREFIX, ("sess=x", None), ("sess=y", None)));
    }

    #[test]
    fn same_login_requires_matching_tokens_and_something_to_compare() {
        assert!(!is_same_login(PREFIX, ("sess=x", Some("t1")), ("sess=x", Some("t2"))));
        assert!(is_same_login(PREFIX, ("", Some("t1")), ("sess=x", Some("t1"))));
        assert!(!is_same_login(PREFIX, ("sess=x", None), ("", Some("t1"))));
    }

    #[test]
    fn identity_replaces_mirrored_label_but_keeps_custom_one() {
        let (mut em, mut lbl) = (Some("a@x.io".to_string()), Some("a@x.io".to_string()));
        assert!(apply_identity(&mut em, &mut lbl, Some("b@x.io"), None));
        assert_eq!(lbl.as_deref(), Some("b@x.io"));
        lbl = Some("Work".to_string());
        assert!(apply_identity(&mut em, &mut lbl, Some("c@x.io"), None));
        assert_eq!((em.as_deref(), lbl.as_deref()), (Some("c@x.io"), Some("Work")));
        assert!(!apply_identity(&mut em, &mut lbl, Some("c@x.io"), None));
    }
}
