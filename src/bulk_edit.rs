//! Explicit partial edits, committed atomically for a bounded selection.
use crate::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    ids: Vec<Uuid>,
    changes: Value,
}

fn selection(ids: &mut [Uuid]) -> Result<()> {
    if ids.is_empty() || ids.len() > 100 {
        return Err(anyhow!("Select 1–100 items"));
    }
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(anyhow!("Duplicate selected items are not allowed"));
    }
    Ok(())
}

fn changes(value: &Value, allowed: &[&str]) -> Result<()> {
    let fields = value
        .as_object()
        .filter(|fields| !fields.is_empty())
        .ok_or_else(|| anyhow!("Choose at least one field to change"))?;
    if fields.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(anyhow!("Unsupported bulk edit field"));
    }
    Ok(())
}

fn merge_config(old: &Value, patch: &Value) -> Result<Value> {
    let fields = patch
        .as_object()
        .ok_or_else(|| anyhow!("Configuration changes must be an object"))?;
    let mut result = old.clone();
    let object = result
        .as_object_mut()
        .ok_or_else(|| anyhow!("Stored configuration must be an object"))?;
    for (key, value) in fields {
        if value.is_null() {
            object.remove(key);
        } else {
            object.insert(key.clone(), value.clone());
        }
    }
    Ok(result)
}

fn channel_patch(old: &Value, patch: &Value) -> Result<Value> {
    let mut masked = old.clone();
    channel_api::mask(&mut masked);
    merge_config(&masked, patch)
}

pub async fn channels(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(mut input): Json<Input>,
) -> ApiResult<Value> {
    let actor = auth::authenticated(&h, &s).await?;
    selection(&mut input.ids).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    changes(&input.changes, &["config", "enabled"]).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    if input
        .changes
        .get("enabled")
        .is_some_and(|v| !v.is_boolean())
    {
        return Err(err(StatusCode::BAD_REQUEST, "Enabled must be a boolean"));
    }
    if input.changes.get("config") == Some(&json!({})) && input.changes.get("enabled").is_none() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Choose at least one field to change",
        ));
    }
    let mut tx = s.db.begin().await.map_err(db_error)?;
    for id in &input.ids {
        access::channel(&mut *tx, &actor, *id, "edit").await?;
        let row: Option<(String, String, Value, bool, bool)> = sqlx::query_as(
            "SELECT name,kind,config,enabled,secrets_encrypted FROM channels WHERE id=$1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
        let (name, kind, stored, enabled, encrypted) =
            row.ok_or_else(|| err(StatusCode::NOT_FOUND, "Channel not found"))?;
        let old = secrets::open_config(*id, &kind, &stored, encrypted).map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to decrypt channel credentials",
            )
        })?;
        let config = match input.changes.get("config") {
            Some(patch) => {
                channel_patch(&old, patch).map_err(|e| err(StatusCode::BAD_REQUEST, e))?
            }
            None => {
                let mut config = old;
                channel_api::mask(&mut config);
                config
            }
        };
        let update = ChannelInput {
            name,
            kind,
            config,
            enabled: Some(input.changes["enabled"].as_bool().unwrap_or(enabled)),
        };
        channel_api::update_channel_in(&s, &actor, &mut tx, *id, update).await?;
    }
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"updated":input.ids.len()})))
}

fn route_patch(current: &mut Value, patch: &Value) -> Result<()> {
    changes(
        patch,
        &[
            "enabled",
            "min_priority",
            "rate_limit_per_minute",
            "required_tag",
            "icon",
            "template_id",
            "payload_rules",
            "channel_ids",
            "fallback_channel_ids",
            "delivery_settings",
        ],
    )?;
    for (key, value) in patch.as_object().unwrap() {
        if value.is_null() && !matches!(key.as_str(), "required_tag" | "template_id") {
            return Err(anyhow!(
                "Only tags and message templates can be cleared with null"
            ));
        }
        if key == "delivery_settings" {
            current[key] = merge_config(&current[key], value)?;
        } else {
            current[key] = value.clone();
        }
    }
    if current["min_priority"]
        .as_i64()
        .is_none_or(|v| !(1..=5).contains(&v))
    {
        return Err(anyhow!("Minimum priority must be between 1 and 5"));
    }
    Ok(())
}

pub async fn routes(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(mut input): Json<Input>,
) -> ApiResult<Value> {
    let actor = auth::authenticated(&h, &s).await?;
    selection(&mut input.ids).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let mut tx = s.db.begin().await.map_err(db_error)?;
    for id in &input.ids {
        access::route(&mut *tx, &actor, *id, true).await?;
        let route: Route = sqlx::query_as("SELECT id,name,slug,enabled,min_priority,required_tag,icon,message_template_id AS template_id,payload_rules,source_kind,recipient_rules,gitlab_config ? 'signing_token' AS gitlab_signing_configured,gitlab_config ? 'webhook_secret' AS gitlab_legacy_configured,rate_limit_per_minute,delivery_settings,created_at FROM routes WHERE id=$1 FOR UPDATE")
            .bind(id).fetch_one(&mut *tx).await.map_err(db_error)?;
        let primary: Vec<Uuid> = sqlx::query_scalar(
            "SELECT channel_id FROM route_channels WHERE route_id=$1 ORDER BY channel_id",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_error)?;
        let fallback: Vec<Uuid> = sqlx::query_scalar(
            "SELECT channel_id FROM route_fallback_channels WHERE route_id=$1 ORDER BY channel_id",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_error)?;
        let mut current = json!(route);
        current["channel_ids"] = json!(primary);
        current["fallback_channel_ids"] = json!(fallback);
        route_patch(&mut current, &input.changes).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
        let update: RouteInput = serde_json::from_value(current)
            .map_err(|_| err(StatusCode::BAD_REQUEST, "Invalid route field value"))?;
        route_api::update_route_in(&actor, &mut tx, *id, update).await?;
    }
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"updated":input.ids.len()})))
}

pub async fn clone_channel(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
    Json(mut input): Json<ChannelInput>,
) -> ApiResult<Value> {
    let actor = auth::authenticated(&h, &s).await?;
    let mut tx = s.db.begin().await.map_err(db_error)?;
    access::channel(&mut *tx, &actor, id, "edit").await?;
    access::channel(&mut *tx, &actor, id, "send").await?;
    let (kind, stored, encrypted): (String, Value, bool) =
        sqlx::query_as("SELECT kind,config,secrets_encrypted FROM channels WHERE id=$1 FOR SHARE")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_error)?;
    // Sharing changes also lock the source row; recheck after any lock wait.
    access::channel(&mut *tx, &actor, id, "edit").await?;
    access::channel(&mut *tx, &actor, id, "send").await?;
    let old = secrets::open_config(id, &kind, &stored, encrypted).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to decrypt channel credentials",
        )
    })?;
    channel_api::require_template_editor(&actor.role, &input.config, Some(&old))?;
    channel_api::restore_masked(&mut input.config, &old, &input.kind, &kind)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let result = channel_api::create_channel_in(&s, &actor, &mut tx, input).await?;
    tx.commit().await.map_err(db_error)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulk_channel_edits_preserve_secrets_and_require_reentry_for_destinations() {
        let old = json!({"bot_token":"private", "chat_id":"123", "proxy_type":"none"});
        let mut patched = channel_patch(&old, &json!({"message_thread_id":"42"})).unwrap();
        assert_eq!(patched["bot_token"], "********");
        restore_masked(&mut patched, &old, "telegram", "telegram").unwrap();
        assert_eq!(patched["bot_token"], "private");
        assert_eq!(patched["message_thread_id"], "42");
        let mut proxied = channel_patch(&old, &json!({"proxy_type":"http"})).unwrap();
        restore_masked(&mut proxied, &old, "telegram", "telegram").unwrap();
        assert_eq!(proxied["bot_token"], "private");
        let mut explicit = channel_patch(
            &old,
            &json!({"proxy_type":"http", "bot_token":"replacement"}),
        )
        .unwrap();
        restore_masked(&mut explicit, &old, "telegram", "telegram").unwrap();
        assert_eq!(explicit["bot_token"], "replacement");
        let service = json!({"url":"https://old.example.org", "token":"private"});
        let mut redirected =
            channel_patch(&service, &json!({"url":"https://new.example.org"})).unwrap();
        assert!(restore_masked(&mut redirected, &service, "gotify", "gotify").is_err());
        assert!(channel_patch(&old, &Value::Null).is_err());
        assert!(channel_patch(&old, &json!([])).is_err());
    }

    #[test]
    fn bulk_proxy_changes_keep_each_channels_own_token_and_topic() {
        let patch = json!({"proxy_host":"203.0.113.10", "proxy_port":8080, "proxy_username":"new-user", "proxy_password":"new-password"});
        for index in 0..13 {
            let old = json!({
                "bot_token":format!("private-bot-{index}"), "chat_id":format!("chat-{index}"),
                "message_thread_id":index+1, "proxy_type":"http",
                "proxy_host":"proxy.example.org", "proxy_port":3128,
                "proxy_username":format!("old-user-{index}"), "proxy_password":format!("old-password-{index}")
            });
            let mut config = channel_patch(&old, &patch).unwrap();
            restore_masked(&mut config, &old, "telegram", "telegram").unwrap();
            let mut expected = old;
            for key in [
                "proxy_host",
                "proxy_port",
                "proxy_username",
                "proxy_password",
            ] {
                expected[key] = patch[key].clone();
            }
            assert_eq!(config, expected);
        }
    }

    #[test]
    fn bulk_routes_preserve_unselected_fields_and_reject_identity_changes() {
        let mut route = json!({"name":"Original", "slug":"keep", "min_priority":1,
            "delivery_settings":{"ttl_seconds":60,"timezone":"UTC"}, "template_id":Uuid::new_v4()});
        route_patch(
            &mut route,
            &json!({"delivery_settings":{"ttl_seconds":120}, "template_id":null}),
        )
        .unwrap();
        assert_eq!(route["name"], "Original");
        assert_eq!(
            route["delivery_settings"],
            json!({"ttl_seconds":120,"timezone":"UTC"})
        );
        assert!(route["template_id"].is_null());
        for patch in [
            json!({"slug":"new"}),
            json!({"token":"new"}),
            json!({"enabled":null}),
            json!({}),
        ] {
            assert!(route_patch(&mut route, &patch).is_err());
        }
        let id = Uuid::new_v4();
        assert!(selection(&mut []).is_err());
        assert!(selection(&mut [id, id]).is_err());
        assert!(selection(&mut [id; 101]).is_err());
    }
}
