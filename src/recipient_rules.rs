//! Optional delivery conditions on individual route recipients.
use crate::*;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule {
    #[serde(default)]
    pub(crate) event_type: Option<String>,
    #[serde(default)]
    pub(crate) action: Option<String>,
    #[serde(default)]
    pub(crate) repository: Option<String>,
}

pub(crate) type Rules = HashMap<Uuid, Rule>;

pub(crate) fn validate(rules: &Rules, recipients: &[Uuid]) -> Result<()> {
    if rules.len() > 200 {
        return Err(anyhow!("Too many recipient rules"));
    }
    for (id, rule) in rules {
        if !recipients.contains(id) {
            return Err(anyhow!("Recipient rule refers to an unselected channel"));
        }
        for value in [&rule.event_type, &rule.action, &rule.repository] {
            if value
                .as_ref()
                .is_some_and(|text| text.len() > 128 || text.chars().any(char::is_control))
            {
                return Err(anyhow!(
                    "Recipient conditions must be at most 128 printable characters"
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn evaluate(rule: Option<&Rule>, payload: &Value) -> Option<String> {
    let rule = rule?;
    for (field, expected) in [
        ("event_type", &rule.event_type),
        ("action", &rule.action),
        ("repository", &rule.repository),
    ] {
        if let Some(expected) = expected.as_ref().filter(|value| !value.trim().is_empty()) {
            let actual = payload.get(field).and_then(Value::as_str).unwrap_or("");
            if !actual.eq_ignore_ascii_case(expected.trim()) {
                return Some(format!("{field} is {actual:?}; expected {expected:?}"));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_type_is_optional_and_each_condition_is_independent() {
        let rule = Rule {
            action: Some("published".into()),
            ..Rule::default()
        };
        assert!(evaluate(Some(&rule), &json!({"action":"published"})).is_none());
        assert!(evaluate(
            Some(&rule),
            &json!({"event_type":"release","action":"opened"})
        )
        .is_some());
        assert!(evaluate(None, &json!({})).is_none());
    }
}
