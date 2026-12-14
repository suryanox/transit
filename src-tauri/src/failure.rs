use serde::{Deserialize, Serialize};

use crate::mock::request_matches;

const MAX_LATENCY_MS: u64 = 5 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FailureKind {
    /// Waits, then forwards the request as usual.
    Latency,
    /// Answers with an error status without contacting the server.
    Error,
    /// Closes the connection without sending a response.
    Drop,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FailureRule {
    pub id: String,
    pub enabled: bool,
    /// Empty matches any method.
    pub method: String,
    /// Matched against the path without its query. `*` matches any text.
    pub path: String,
    pub kind: FailureKind,
    pub latency_ms: u64,
    pub status: u16,
    /// Percent of matching requests that are affected, from 1 to 100.
    pub probability: u8,
}

/// Each matching rule is tried in order, and the first one whose roll succeeds applies.
/// `roll` gives a number from 0 to 99.
pub fn pick<'a>(
    rules: &'a [FailureRule],
    method: &str,
    path: &str,
    mut roll: impl FnMut() -> u8,
) -> Option<&'a FailureRule> {
    rules.iter().find(|rule| {
        rule.enabled
            && request_matches(&rule.method, &rule.path, method, path)
            && roll() < rule.probability
    })
}

pub fn validate(rule: &FailureRule) -> Result<(), String> {
    if !rule.path.starts_with('/') {
        return Err("Path must start with /".to_string());
    }
    if !rule.method.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return Err("Method must be letters only, or empty for any method".to_string());
    }
    if !(1..=100).contains(&rule.probability) {
        return Err("Chance must be between 1 and 100 percent".to_string());
    }
    match rule.kind {
        FailureKind::Latency if rule.latency_ms == 0 || rule.latency_ms > MAX_LATENCY_MS => {
            Err("Delay must be between 1 ms and 5 minutes".to_string())
        }
        FailureKind::Error if !(400..=599).contains(&rule.status) => {
            Err("Error status must be between 400 and 599".to_string())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(path: &str, kind: FailureKind, probability: u8) -> FailureRule {
        FailureRule {
            id: path.to_string(),
            enabled: true,
            method: String::new(),
            path: path.to_string(),
            kind,
            latency_ms: 100,
            status: 503,
            probability,
        }
    }

    #[test]
    fn applies_a_rule_only_when_its_roll_succeeds() {
        let rules = [rule("/api/*", FailureKind::Error, 30)];
        assert!(pick(&rules, "GET", "/api/x", || 29).is_some());
        assert!(pick(&rules, "GET", "/api/x", || 30).is_none());
        assert!(pick(&rules, "GET", "/other", || 0).is_none());
        let always = [rule("/api/*", FailureKind::Drop, 100)];
        assert!(pick(&always, "GET", "/api/x", || 99).is_some());
    }

    #[test]
    fn falls_through_to_the_next_rule_when_a_roll_fails() {
        let mut disabled = rule("/api/*", FailureKind::Drop, 100);
        disabled.enabled = false;
        let rules = [
            disabled,
            rule("/api/*", FailureKind::Error, 10),
            rule("/api/*", FailureKind::Latency, 100),
        ];
        let picked = pick(&rules, "GET", "/api/x", || 50).unwrap();
        assert_eq!(picked.kind, FailureKind::Latency);
        let picked = pick(&rules, "GET", "/api/x", || 5).unwrap();
        assert_eq!(picked.kind, FailureKind::Error);
    }

    #[test]
    fn rejects_rules_that_make_no_sense() {
        assert!(validate(&rule("/ok", FailureKind::Latency, 50)).is_ok());
        assert!(validate(&rule("no-slash", FailureKind::Drop, 50)).is_err());
        assert!(validate(&rule("/ok", FailureKind::Drop, 0)).is_err());
        assert!(validate(&rule("/ok", FailureKind::Drop, 101)).is_err());
        let mut bad = rule("/ok", FailureKind::Error, 50);
        bad.status = 200;
        assert!(validate(&bad).is_err());
        let mut bad = rule("/ok", FailureKind::Latency, 50);
        bad.latency_ms = 0;
        assert!(validate(&bad).is_err());
    }
}
