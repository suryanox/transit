use actix_web::http::header::{HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MockRule {
    pub id: String,
    pub enabled: bool,
    /// Empty matches any method.
    pub method: String,
    /// Matched against the path without its query. `*` matches any text.
    pub path: String,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub delay_ms: u64,
}

fn glob_matches(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

pub fn request_matches(rule_method: &str, rule_path: &str, method: &str, path: &str) -> bool {
    (rule_method.is_empty() || rule_method.eq_ignore_ascii_case(method))
        && glob_matches(rule_path, path)
}

/// The first enabled rule that matches wins.
pub fn find<'a>(rules: &'a [MockRule], method: &str, path: &str) -> Option<&'a MockRule> {
    rules
        .iter()
        .find(|rule| rule.enabled && request_matches(&rule.method, &rule.path, method, path))
}

pub fn validate(rule: &MockRule) -> Result<(), String> {
    if !rule.path.starts_with('/') {
        return Err("Path must start with /".to_string());
    }
    if !(200..=599).contains(&rule.status) {
        return Err("Status must be between 200 and 599".to_string());
    }
    if !rule.method.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return Err("Method must be letters only, or empty for any method".to_string());
    }
    for (name, value) in &rule.headers {
        HeaderName::from_bytes(name.as_bytes()).map_err(|_| format!("Invalid header name: {name}"))?;
        HeaderValue::from_str(value).map_err(|_| format!("Invalid value for header {name}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(method: &str, path: &str, enabled: bool) -> MockRule {
        MockRule {
            id: path.to_string(),
            enabled,
            method: method.to_string(),
            path: path.to_string(),
            status: 200,
            headers: vec![],
            body: String::new(),
            delay_ms: 0,
        }
    }

    #[test]
    fn matches_wildcards_anywhere_in_the_path() {
        assert!(glob_matches("/users", "/users"));
        assert!(!glob_matches("/users", "/users/1"));
        assert!(glob_matches("/users/*", "/users/42"));
        assert!(glob_matches("/users/*", "/users/"));
        assert!(!glob_matches("/users/*", "/user"));
        assert!(glob_matches("/api/*/items", "/api/v1/x/items"));
        assert!(!glob_matches("/api/*/items", "/api/v1/items/extra"));
        assert!(glob_matches("*", "/anything"));
        assert!(glob_matches("/a*b*c", "/a-b-c"));
        assert!(!glob_matches("/a*bc", "/abc/x"));
    }

    #[test]
    fn picks_the_first_enabled_rule_for_the_method() {
        let rules = [
            rule("POST", "/users/*", true),
            rule("", "/users/*", false),
            rule("get", "/users/*", true),
            rule("", "/users/7", true),
        ];
        assert_eq!(find(&rules, "GET", "/users/7").unwrap().id, "/users/*");
        assert_eq!(find(&rules, "GET", "/users/7").unwrap().method, "get");
        assert_eq!(find(&rules, "PUT", "/users/7").unwrap().path, "/users/7");
        assert!(find(&rules, "GET", "/orders").is_none());
    }

    #[test]
    fn rejects_rules_that_could_not_be_served() {
        assert!(validate(&rule("GET", "/ok", true)).is_ok());
        assert!(validate(&rule("", "no-slash", true)).is_err());
        assert!(validate(&rule("GE T", "/ok", true)).is_err());
        let mut bad = rule("", "/ok", true);
        bad.status = 99;
        assert!(validate(&bad).is_err());
        bad.status = 200;
        bad.headers = vec![("bad name".into(), "x".into())];
        assert!(validate(&bad).is_err());
        bad.headers = vec![("x-ok".into(), "line\nbreak".into())];
        assert!(validate(&bad).is_err());
    }
}
