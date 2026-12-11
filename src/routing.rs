//! Shared webhook routing and diagnostics, including authenticated UI tests.
use crate::{
    auth, db_error, err, hash, message, recipient_rules, ApiResult, AppState, Channel, Timestamp,
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use base64::Engine;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::Digest;
use sqlx::FromRow;
use subtle::ConstantTimeEq;
use uuid::Uuid;

#[derive(FromRow)]
struct Endpoint {
    id: Uuid,
    name: String,
    enabled: bool,
    min_priority: i32,
    required_tag: Option<String>,
    token_hash: String,
    template_id: Option<Uuid>,
    payload_rules: Value,
    rate_limit_per_minute: i32,
    delivery_settings: Value,
    recipient_rules: Value,
    source_kind: String,
    github_config: Value,
    github_secrets_encrypted: bool,
    gitlab_config: Value,
    gitlab_secrets_encrypted: bool,
}

struct Event {
    title: String,
    message: String,
    priority: i32,
    tags: Vec<String>,
}

fn parse_event(payload: &Value) -> Result<Event, &'static str> {
    if !payload.is_object() {
        return Err("Webhook payload must be a JSON object");
    }
    let title = crate::message::event_title(payload).to_owned();
    let message = crate::message::event_message(payload).to_owned();
    let priority = match payload.get("priority") {
        None | Some(Value::Null) => 3,
        Some(value) => value
            .as_i64()
            .ok_or("priority must be an integer")?
            .clamp(1, 5) as i32,
    };
    let tags = match payload.get("tags") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(|tag| tag.trim().to_owned())
                    .ok_or("tags must be an array of strings")
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err("tags must be an array of strings or omitted"),
    };
    if title.len() > 256 || message.len() > 10000 {
        return Err("Title or message is too long");
    }
    if tags.len() > 32 || tags.iter().any(|tag| tag.is_empty() || tag.len() > 64) {
        return Err("Use at most 32 nonempty tags, each at most 64 bytes");
    }
    Ok(Event {
        title,
        message,
        priority,
        tags,
    })
}

#[derive(FromRow)]
struct Destination {
    id: Uuid,
    name: String,
    kind: String,
    enabled: bool,
}

#[derive(Serialize)]
struct Recipient {
    id: Uuid,
    name: String,
    kind: String,
    enabled: bool,
    queued: bool,
    reason: &'static str,
    explanation: Option<String>,
}

#[derive(Serialize)]
struct Report {
    route_id: Uuid,
    route_name: String,
    matched: bool,
    reason: &'static str,
    route_enabled: bool,
    priority: i32,
    min_priority: i32,
    priority_match: bool,
    route_tag: Option<String>,
    tag_filter_applied: bool,
    destinations: usize,
    active_destinations: usize,
    recipients: Vec<Recipient>,
}

fn report(
    endpoint: &Endpoint,
    event: &Event,
    payload: &Value,
    rules: &recipient_rules::Rules,
    destinations: Vec<Destination>,
) -> Report {
    let route_tag = endpoint
        .required_tag
        .as_deref()
        .map(str::trim)
        .filter(|tag| !tag.is_empty());
    let priority_match = event.priority >= endpoint.min_priority;
    // The legacy required_tag column is a UI label, never a delivery condition.
    let matched = endpoint.enabled && priority_match;
    let total = destinations.len();
    let enabled = destinations
        .iter()
        .filter(|destination| destination.enabled)
        .count();
    let active = destinations
        .iter()
        .filter(|destination| {
            destination.enabled
                && recipient_rules::evaluate(rules.get(&destination.id), payload).is_none()
        })
        .count();
    let reason = if !endpoint.enabled {
        "route_disabled"
    } else if !priority_match {
        "priority_below_minimum"
    } else if total == 0 {
        "no_destinations"
    } else if enabled == 0 {
        "no_active_destinations"
    } else if active == 0 {
        "no_matching_destinations"
    } else {
        "queued"
    };
    let recipients = destinations
        .into_iter()
        .map(|destination| {
            let explanation = recipient_rules::evaluate(rules.get(&destination.id), payload);
            let queued = matched && destination.enabled && explanation.is_none();
            let recipient_reason = if !destination.enabled {
                "destination_disabled"
            } else if explanation.is_some() {
                "rule_mismatch"
            } else if queued {
                "queued"
            } else {
                reason
            };
            Recipient {
                id: destination.id,
                name: destination.name,
                kind: destination.kind,
                enabled: destination.enabled,
                queued,
                reason: recipient_reason,
                explanation,
            }
        })
        .collect();
    Report {
        route_id: endpoint.id,
        route_name: endpoint.name.clone(),
        matched,
        reason,
        route_enabled: endpoint.enabled,
        priority: event.priority,
        min_priority: endpoint.min_priority,
        priority_match,
        route_tag: route_tag.map(str::to_owned),
        tag_filter_applied: false,
        destinations: total,
        active_destinations: active,
        recipients,
    }
}

struct Submission {
    schedule: crate::delivery_policy::Schedule,
    files: Vec<crate::attachments::File>,
}
async fn enqueue(
    s: &AppState,
    endpoint: Endpoint,
    payload: Value,
    test: bool,
    preview_role: Option<&str>,
    idempotency: Option<String>,
    submission: Submission,
) -> ApiResult<Value> {
    let Submission { schedule, files } = submission;
    let mut event = parse_event(&payload).map_err(|message| {
        tracing::warn!(route_id=%endpoint.id, reason="invalid_payload", error=message, test, "webhook payload rejected");
        err(StatusCode::BAD_REQUEST, message)
    })?;
    let now = Timestamp::now();
    let requested = schedule
        .requested_time(now)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let policy =
        crate::delivery_policy::Settings::parse(&endpoint.delivery_settings).map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Invalid route delivery settings",
            )
        })?;
    let expires_at = schedule.expiry(policy.ttl_seconds, now);
    let mut tx = s.db.begin().await.map_err(db_error)?;
    let payload_hash = hash(&if !files.is_empty() {
        json!({"payload":payload,"schedule":schedule,"files":files}).to_string()
    } else if schedule.explicit() {
        json!({"payload":payload,"schedule":schedule}).to_string()
    } else {
        payload.to_string()
    });
    if let Some(ref key_hash) = idempotency {
        // Serialize requests with the same route/key, including concurrent retries.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(format!("{}:{key_hash}", endpoint.id))
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        let existing: Option<(Uuid, Option<String>, Value)> = sqlx::query_as(
            "SELECT id,payload_hash,routing FROM events WHERE route_id=$1 AND idempotency_hash=$2",
        )
        .bind(endpoint.id)
        .bind(key_hash)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?;
        if let Some((id, previous_hash, routing)) = existing {
            if previous_hash.as_deref() != Some(&payload_hash) {
                return Err(err(
                    StatusCode::CONFLICT,
                    "Idempotency-Key was already used with a different payload",
                ));
            }
            let queued = routing["recipients"]
                .as_array()
                .map(|items| items.iter().filter(|r| r["queued"] == true).count())
                .unwrap_or(0);
            tx.commit().await.map_err(db_error)?;
            let mut result =
                json!({"event_id":id,"queued":queued,"routing":routing,"duplicate":true});
            if !files.is_empty() {
                result["attachments"] = json!(crate::attachments::metadata(&s.db, id)
                    .await
                    .map_err(db_error)?);
            }
            return Ok(Json(result));
        }
    }
    let rules: Vec<crate::payload_rules::Rule> =
        serde_json::from_value(endpoint.payload_rules.clone()).map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Invalid route validation configuration",
            )
        })?;
    let fields = crate::payload_rules::check(&rules, &payload);
    if !fields.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"Invalid payload","fields":fields})),
        ));
    }
    let recipient_rules: recipient_rules::Rules =
        serde_json::from_value(endpoint.recipient_rules.clone()).map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Invalid recipient rule configuration",
            )
        })?;
    let mut effective = payload.clone();
    let mut snapshot: Option<Value> = None;
    let mut template_result: Option<Value> = None;
    if let Some(id) = endpoint.template_id {
        if let Some(template) = sqlx::query_as::<_, crate::templates::Template>(
            "SELECT id,name,title,body,link_label,link_url,link_failure_only,computed_status,passed_field,failed_field,version,created_at,updated_at FROM message_templates WHERE id=$1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_error)?
        {
            let (rendered, result) = crate::templates::render(&template, &payload)
                .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
            if crate::message::event_title(&rendered).trim().is_empty()
                && crate::message::event_message(&rendered).trim().is_empty()
                && files.is_empty()
            {
                return Err(err(StatusCode::BAD_REQUEST,"Template could not produce a message; provide its required fields or an original title/message"));
            }
            event = parse_event(&rendered).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
            effective = rendered;
            snapshot = Some(serde_json::to_value(template).unwrap());
            template_result = Some(result);
        }
    }
    let destinations = sqlx::query_as::<_, Destination>(
        "SELECT c.id,c.name,c.kind,c.enabled FROM channels c JOIN route_channels rc ON rc.channel_id=c.id WHERE rc.route_id=$1 AND relay_route_send($1,c.id) ORDER BY c.created_at,c.id")
        .bind(endpoint.id).fetch_all(&mut *tx).await.map_err(db_error)?;
    let routing = report(&endpoint, &event, &payload, &recipient_rules, destinations);
    let fallback:Vec<(Uuid,String,bool)>=sqlx::query_as("SELECT c.id,c.name,c.enabled FROM channels c JOIN route_fallback_channels f ON f.channel_id=c.id WHERE f.route_id=$1 AND relay_route_send($1,c.id) ORDER BY c.id")
        .bind(endpoint.id).fetch_all(&mut *tx).await.map_err(db_error)?;
    let mut routing = serde_json::to_value(routing).unwrap();
    routing["fallback_recipients"] = json!(fallback.iter().map(|(id,name,enabled)| {
        let explanation=recipient_rules::evaluate(recipient_rules.get(id),&payload);
        json!({"id":id,"name":name,"enabled":enabled,"eligible":*enabled&&explanation.is_none(),"reason":if !enabled{"destination_disabled"}else if explanation.is_some(){"rule_mismatch"}else{"fallback_if_needed"},"explanation":explanation})
    }).collect::<Vec<_>>());
    if let Some(result) = &template_result {
        routing["template"] = result.clone();
    }
    if !files.is_empty() && routing["matched"] == true {
        let eligible: std::collections::HashSet<Uuid> = routing["recipients"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|recipient| recipient["queued"] == true)
            .filter_map(|recipient| {
                recipient["id"]
                    .as_str()
                    .and_then(|id| Uuid::parse_str(id).ok())
            })
            .chain(
                routing["fallback_recipients"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|recipient| recipient["eligible"] == true)
                    .filter_map(|recipient| {
                        recipient["id"]
                            .as_str()
                            .and_then(|id| Uuid::parse_str(id).ok())
                    }),
            )
            .collect();
        let targets:Vec<(Uuid,String,Value)>=sqlx::query_as("SELECT c.id,c.kind,c.config FROM channels c WHERE c.enabled AND (EXISTS(SELECT 1 FROM route_channels r WHERE r.route_id=$1 AND r.channel_id=c.id) OR EXISTS(SELECT 1 FROM route_fallback_channels f WHERE f.route_id=$1 AND f.channel_id=c.id))")
            .bind(endpoint.id).fetch_all(&mut *tx).await.map_err(db_error)?;
        if targets.iter().any(|(id, kind, cfg)| {
            eligible.contains(id) && !crate::attachments::supported(kind, cfg)
        }) {
            return Err(err(StatusCode::BAD_REQUEST,"Files require Telegram or Mattermost bot/API mode for every enabled recipient and fallback"));
        }
    }
    let mut scheduled_at = policy.allowed_at(requested, event.priority);
    let grouping = if routing["matched"] == true {
        policy.grouping(event.priority)
    } else {
        None
    };
    if let Some((_, seconds)) = grouping {
        let closes = Timestamp::from_unix_timestamp(
            (now.unix_timestamp().div_euclid(seconds) + 1) * seconds,
        )
        .unwrap();
        scheduled_at = policy.allowed_at(scheduled_at.max(closes), event.priority);
    }
    if policy.quiet_enabled || grouping.is_some() || schedule.explicit() || expires_at.is_some() {
        routing["delivery_policy"] = json!({"not_before":scheduled_at,"quiet_hours":policy.quiet_enabled,"timezone":policy.timezone,"grouping":grouping.map(|v|v.0),"window_seconds":grouping.map(|v|v.1)});
    }
    if expires_at.is_some() {
        routing["delivery_policy"]["expires_at"] = json!(expires_at);
    }
    if let Some(role) = preview_role {
        let would_queue = routing["recipients"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["queued"] == true)
            .count();
        for recipient in routing["recipients"].as_array_mut().unwrap() {
            recipient["would_queue"] = recipient["queued"].clone();
            recipient["queued"] = json!(false);
            if recipient["would_queue"] == true {
                recipient["reason"] = json!("would_queue");
            }
        }
        if would_queue > 0 {
            routing["reason"] = json!("would_queue");
        }
        let channels: Vec<Channel> = sqlx::query_as("SELECT c.id,c.name,c.kind,c.config,c.enabled,c.manual_paused,c.manual_pause_until,c.created_at,c.secrets_encrypted FROM channels c WHERE EXISTS(SELECT 1 FROM route_channels r WHERE r.route_id=$1 AND r.channel_id=c.id) OR EXISTS(SELECT 1 FROM route_fallback_channels f WHERE f.route_id=$1 AND f.channel_id=c.id) ORDER BY LOWER(c.name),c.id")
            .bind(endpoint.id).fetch_all(&mut *tx).await.map_err(db_error)?;
        let presentations = channels.into_iter().map(|c| {
            let presentation = message::preview(&c.kind, &c.config, &event.title, &event.message, event.priority, role=="admin")
                .unwrap_or_else(|_| json!({"error":"Unable to render this channel; check its template settings"}));
            json!({"id":c.id,"name":c.name,"kind":c.kind,"enabled":c.enabled,"paused":c.manual_paused && c.manual_pause_until.is_none_or(|at|at>Timestamp::now()),"is_fallback":fallback.iter().any(|r|r.0==c.id),"presentation":presentation})
        }).collect::<Vec<_>>();
        return Ok(Json(
            json!({"preview":true,"queued":0,"would_queue":would_queue,"routing":routing,"channel_previews":presentations,"rendered":{"title":event.title,"message":event.message}}),
        ));
    }
    if !endpoint.enabled {
        tracing::info!(route_id=%endpoint.id, reason=%routing["reason"], test, "webhook routing rejected");
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Route disabled","queued":0,"routing":routing})),
        ));
    }
    let group_key=grouping.map(|(kind,seconds)|{
        let content=if kind=="dedup"{json!({"title":event.title,"message":event.message,"priority":event.priority,"tags":event.tags})}else{json!("digest")};
        let mut key=json!({"kind":kind,"bucket":now.unix_timestamp().div_euclid(seconds),"content":content,"recipients":routing["recipients"],"fallback":routing["fallback_recipients"],"policy":endpoint.delivery_settings,"schedule":schedule});
        if !files.is_empty() {key["files"]=json!(files);}
        crate::hash(&key.to_string())
    });
    let existing_group = if let Some(key) = &group_key {
        crate::event_groups::find(&mut tx, endpoint.id, key)
            .await
            .map_err(|_| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to prepare delivery group",
                )
            })?
    } else {
        None
    };
    if existing_group.is_none() && endpoint.rate_limit_per_minute > 0 {
        let admitted: Option<Uuid> = sqlx::query_scalar("INSERT INTO route_rate_windows(route_id) VALUES($1) ON CONFLICT(route_id) DO UPDATE SET window_started_at=CASE WHEN route_rate_windows.window_started_at<=NOW()-INTERVAL '1 minute' THEN NOW() ELSE route_rate_windows.window_started_at END,requests=CASE WHEN route_rate_windows.window_started_at<=NOW()-INTERVAL '1 minute' THEN 1 ELSE route_rate_windows.requests+1 END WHERE route_rate_windows.window_started_at<=NOW()-INTERVAL '1 minute' OR route_rate_windows.requests<$2 RETURNING route_id")
            .bind(endpoint.id).bind(endpoint.rate_limit_per_minute).fetch_optional(&mut *tx).await.map_err(db_error)?;
        if admitted.is_none() {
            return Err(err(
                StatusCode::TOO_MANY_REQUESTS,
                "Route rate exceeded; retry in 60 seconds",
            ));
        }
    }
    if let Some(group) = &existing_group {
        routing["reason"] = json!("coalesced");
        routing["group_leader_id"] = json!(group.leader);
        for recipient in routing["recipients"].as_array_mut().unwrap() {
            recipient["queued"] = json!(false);
            recipient["reason"] = json!("coalesced");
        }
    }
    let event_id = Uuid::new_v4();
    sqlx::query("INSERT INTO events(id,route_id,title,message,priority,tags,payload,routing,idempotency_hash,payload_hash,rendered_payload,template_snapshot,template_result) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)")
        .bind(event_id).bind(endpoint.id).bind(&event.title).bind(&event.message).bind(event.priority)
        .bind(json!(event.tags)).bind(&payload).bind(&routing).bind(idempotency).bind(payload_hash).bind(if snapshot.is_some(){Some(effective)}else{None}).bind(snapshot).bind(template_result).execute(&mut *tx).await.map_err(db_error)?;
    sqlx::query("UPDATE events SET deliver_at=$2,expires_at=$3 WHERE id=$1")
        .bind(event_id)
        .bind(scheduled_at)
        .bind(expires_at)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    crate::attachments::store(&mut tx, event_id, &files).await?;
    if let Some(group) = existing_group {
        sqlx::query("UPDATE events SET group_id=$2 WHERE id=$1")
            .bind(event_id)
            .bind(group.id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        let count: i32 = sqlx::query_scalar(
            "UPDATE event_groups SET occurrences=occurrences+1 WHERE id=$1 RETURNING occurrences",
        )
        .bind(group.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        sqlx::query("UPDATE deliveries SET not_before=GREATEST(not_before,$2),next_attempt_at=GREATEST(next_attempt_at,$2) WHERE event_id=$1 AND status='queued'")
            .bind(group.leader).bind(scheduled_at).execute(&mut *tx).await.map_err(db_error)?;
        tx.commit().await.map_err(db_error)?;
        let mut result = json!({"event_id":event_id,"queued":0,"grouped":true,"group_id":group.id,"group_leader_id":group.leader,"occurrences":count,"routing":routing});
        if !files.is_empty() {
            result["attachments"] = json!(crate::attachments::metadata(&s.db, event_id)
                .await
                .map_err(db_error)?);
        }
        return Ok(Json(result));
    }
    if let (Some((kind, seconds)), Some(key)) = (grouping, group_key) {
        let group = Uuid::new_v4();
        let closes = Timestamp::from_unix_timestamp(
            (now.unix_timestamp().div_euclid(seconds) + 1) * seconds,
        )
        .unwrap();
        sqlx::query("INSERT INTO event_groups(id,route_id,leader_event_id,group_key,kind,closes_at) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(group).bind(endpoint.id).bind(event_id).bind(key).bind(kind).bind(closes).execute(&mut *tx).await.map_err(db_error)?;
        sqlx::query("UPDATE events SET group_id=$2 WHERE id=$1")
            .bind(event_id)
            .bind(group)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
    }
    let mut queued = 0;
    for recipient in routing["recipients"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|recipient| recipient["queued"] == true)
    {
        sqlx::query("INSERT INTO deliveries(id,event_id,channel_id,not_before,next_attempt_at,expires_at) VALUES($1,$2,$3,$4,$4,$5)")
            .bind(Uuid::new_v4())
            .bind(event_id)
            .bind(Uuid::parse_str(recipient["id"].as_str().unwrap()).unwrap())
            .bind(scheduled_at)
            .bind(expires_at)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        queued += 1;
    }
    for (id, _, _) in fallback.into_iter().filter(|(id, _, enabled)| {
        *enabled && recipient_rules::evaluate(recipient_rules.get(id), &payload).is_none()
    }) {
        sqlx::query("INSERT INTO event_fallback_channels(event_id,channel_id) VALUES($1,$2)")
            .bind(event_id)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
    }
    tx.commit().await.map_err(db_error)?;
    tracing::info!(%event_id, route_id=%endpoint.id, reason=%routing["reason"], matched=%routing["matched"],
        priority=event.priority, min_priority=endpoint.min_priority, tag_filter_applied=false,
        destinations=%routing["destinations"], active_destinations=%routing["active_destinations"], queued, test,
        "webhook routing evaluated");
    for recipient in routing["recipients"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|recipient| recipient["queued"] != true)
    {
        tracing::info!(%event_id, route_id=%endpoint.id, channel_id=%recipient["id"],
            reason=%recipient["reason"], test, "webhook destination excluded");
    }
    let mut result = json!({"event_id":event_id,"queued":queued,"routing":routing});
    if !files.is_empty() {
        result["attachments"] = json!(crate::attachments::metadata(&s.db, event_id)
            .await
            .map_err(db_error)?);
    }
    Ok(Json(result))
}

pub async fn ingest(
    State(s): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let mut response = ingest_inner(State(s), Path(slug), headers, Json(payload))
        .await
        .into_response();
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        response
            .headers_mut()
            .insert("retry-after", axum::http::HeaderValue::from_static("60"));
    }
    response
}

fn hmac_sha256(secret: &[u8], body: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 64];
    if secret.len() > key.len() {
        key[..32].copy_from_slice(&sha2::Sha256::digest(secret));
    } else {
        key[..secret.len()].copy_from_slice(secret);
    }
    let mut inner = [0x36u8; 64];
    let mut outer = [0x5cu8; 64];
    for index in 0..64 {
        inner[index] ^= key[index];
        outer[index] ^= key[index];
    }
    let mut digest = sha2::Sha256::new();
    digest.update(inner);
    digest.update(body);
    let inner_hash = digest.finalize();
    let mut digest = sha2::Sha256::new();
    digest.update(outer);
    digest.update(inner_hash);
    let result = digest.finalize();
    let mut output = [0u8; 32];
    output.copy_from_slice(&result);
    output
}

fn github_signature(secret: &str, body: &[u8]) -> String {
    format!(
        "sha256={}",
        hex::encode(hmac_sha256(secret.as_bytes(), body))
    )
}

pub async fn ingest_github(
    State(s): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let mut response = ingest_github_inner(s, slug, headers, body)
        .await
        .into_response();
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        response
            .headers_mut()
            .insert("retry-after", axum::http::HeaderValue::from_static("60"));
    }
    response
}

async fn ingest_github_inner(
    s: AppState,
    slug: String,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> ApiResult<Value> {
    let endpoint = sqlx::query_as::<_, Endpoint>("SELECT id,name,enabled,min_priority,required_tag,token_hash,message_template_id AS template_id,payload_rules,rate_limit_per_minute,delivery_settings,recipient_rules,source_kind,github_config,github_secrets_encrypted,gitlab_config,gitlab_secrets_encrypted FROM routes WHERE slug=$1")
        .bind(&slug).fetch_optional(&s.db).await.map_err(db_error)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND,"Unknown route"))?;
    if endpoint.source_kind != "github" {
        return Err(err(StatusCode::NOT_FOUND, "Unknown GitHub route"));
    }
    let config = crate::secrets::open_config(
        endpoint.id,
        "github",
        &endpoint.github_config,
        endpoint.github_secrets_encrypted,
    )
    .map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to read GitHub webhook secret",
        )
    })?;
    let secret = config
        .get("webhook_secret")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "GitHub webhook secret is not configured",
            )
        })?;
    let signature = headers
        .get("x-hub-signature-256")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let expected = github_signature(secret, &body);
    if signature.len() != expected.len()
        || !bool::from(signature.as_bytes().ct_eq(expected.as_bytes()))
    {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "Invalid GitHub webhook signature",
        ));
    }
    let event_type = headers
        .get("x-github-event")
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
        })
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Invalid GitHub event type"))?;
    let delivery = headers
        .get("x-github-delivery")
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Invalid GitHub delivery ID"))?;
    if event_type == "ping" {
        return Ok(Json(json!({"ok":true,"event_type":"ping"})));
    }
    let original: Value = serde_json::from_slice(&body)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "Invalid GitHub JSON payload"))?;
    if !original.is_object() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "GitHub payload must be a JSON object",
        ));
    }
    let action = original.get("action").and_then(Value::as_str).unwrap_or("");
    let repository = original
        .pointer("/repository/full_name")
        .and_then(Value::as_str)
        .unwrap_or("");
    let subject = match event_type {
        "pull_request" => original
            .pointer("/pull_request/title")
            .and_then(Value::as_str),
        "release" => original
            .pointer("/release/name")
            .and_then(Value::as_str)
            .or_else(|| {
                original
                    .pointer("/release/tag_name")
                    .and_then(Value::as_str)
            }),
        "push" => original
            .pointer("/head_commit/message")
            .and_then(Value::as_str),
        _ => None,
    }
    .unwrap_or("");
    let title = format!(
        "GitHub {event_type}{}{}",
        if repository.is_empty() {
            String::new()
        } else {
            format!(" · {repository}")
        },
        if action.is_empty() {
            String::new()
        } else {
            format!(" · {action}")
        }
    );
    let url = original
        .pointer("/pull_request/html_url")
        .or_else(|| original.pointer("/release/html_url"))
        .or_else(|| original.pointer("/repository/html_url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let message = format!(
        "{}{}",
        if subject.is_empty() {
            title.as_str()
        } else {
            subject
        },
        if url.is_empty() {
            String::new()
        } else {
            format!("\n{url}")
        }
    );
    let normalized = json!({"title":title,"message":message,"priority":3,"event_type":event_type,"action":action,"repository":repository,"github":original});
    let schedule = crate::delivery_policy::Schedule::parse(&headers)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    enqueue(
        &s,
        endpoint,
        normalized,
        false,
        None,
        Some(hash(delivery)),
        Submission {
            schedule,
            files: vec![],
        },
    )
    .await
}

pub async fn ingest_gitlab(
    State(s): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let mut response = ingest_gitlab_inner(s, slug, headers, body)
        .await
        .into_response();
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        response
            .headers_mut()
            .insert("retry-after", axum::http::HeaderValue::from_static("60"));
    }
    response
}

async fn ingest_gitlab_inner(
    s: AppState,
    slug: String,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> ApiResult<Value> {
    let endpoint = sqlx::query_as::<_, Endpoint>("SELECT id,name,enabled,min_priority,required_tag,token_hash,message_template_id AS template_id,payload_rules,rate_limit_per_minute,delivery_settings,recipient_rules,source_kind,github_config,github_secrets_encrypted,gitlab_config,gitlab_secrets_encrypted FROM routes WHERE slug=$1")
        .bind(&slug).fetch_optional(&s.db).await.map_err(db_error)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND,"Unknown route"))?;
    if endpoint.source_kind != "gitlab" {
        return Err(err(StatusCode::NOT_FOUND, "Unknown GitLab route"));
    }
    let config = crate::secrets::open_config(
        endpoint.id,
        "gitlab",
        &endpoint.gitlab_config,
        endpoint.gitlab_secrets_encrypted,
    )
    .map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to read GitLab webhook secret",
        )
    })?;
    let header = |name| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    };
    let message_id = header("webhook-id");
    if let Some(token) = config.get("signing_token").and_then(Value::as_str) {
        let timestamp = header("webhook-timestamp");
        let seconds = timestamp
            .parse::<i64>()
            .map_err(|_| err(StatusCode::UNAUTHORIZED, "Invalid GitLab webhook timestamp"))?;
        if message_id.is_empty()
            || message_id.len() > 128
            || !message_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || Timestamp::now().unix_timestamp().abs_diff(seconds) > 300
        {
            return Err(err(
                StatusCode::UNAUTHORIZED,
                "Invalid GitLab webhook timestamp or ID",
            ));
        }
        let key = base64::engine::general_purpose::STANDARD
            .decode(token.strip_prefix("whsec_").unwrap_or(""))
            .map_err(|_| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Invalid stored GitLab signing token",
                )
            })?;
        let mut signed = Vec::with_capacity(message_id.len() + timestamp.len() + body.len() + 2);
        signed.extend_from_slice(message_id.as_bytes());
        signed.push(b'.');
        signed.extend_from_slice(timestamp.as_bytes());
        signed.push(b'.');
        signed.extend_from_slice(&body);
        let expected = format!(
            "v1,{}",
            base64::engine::general_purpose::STANDARD.encode(hmac_sha256(&key, &signed))
        );
        let valid = header("webhook-signature")
            .split_ascii_whitespace()
            .any(|signature| {
                signature.len() == expected.len()
                    && bool::from(signature.as_bytes().ct_eq(expected.as_bytes()))
            });
        if !valid {
            return Err(err(
                StatusCode::UNAUTHORIZED,
                "Invalid GitLab webhook signature",
            ));
        }
    } else {
        let secret = config
            .get("webhook_secret")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "GitLab webhook secret is not configured",
                )
            })?;
        let supplied = header("x-gitlab-token");
        if supplied.len() != secret.len()
            || !bool::from(supplied.as_bytes().ct_eq(secret.as_bytes()))
        {
            return Err(err(
                StatusCode::UNAUTHORIZED,
                "Invalid GitLab webhook token",
            ));
        }
    }
    let event = header("x-gitlab-event");
    let event_name = event
        .strip_suffix(" Hook")
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "Invalid GitLab event type"))?;
    if event_name.is_empty()
        || event_name.len() > 100
        || !event_name
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || byte == b' ')
    {
        return Err(err(StatusCode::BAD_REQUEST, "Invalid GitLab event type"));
    }
    let event_type = event_name.to_ascii_lowercase().replace(' ', "_");
    let delivery = if !message_id.is_empty() {
        message_id
    } else if !header("idempotency-key").is_empty() {
        header("idempotency-key")
    } else {
        header("x-gitlab-event-uuid")
    };
    if delivery.is_empty()
        || delivery.len() > 128
        || !delivery
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(err(StatusCode::BAD_REQUEST, "Invalid GitLab delivery ID"));
    }
    let original: Value = serde_json::from_slice(&body)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "Invalid GitLab JSON payload"))?;
    if !original.is_object() {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "GitLab payload must be a JSON object",
        ));
    }
    let action = original
        .pointer("/object_attributes/action")
        .or_else(|| original.pointer("/object_attributes/status"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let repository = original
        .pointer("/project/path_with_namespace")
        .or_else(|| original.pointer("/repository/path_with_namespace"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let subject = match event_type.as_str() {
        "merge_request" => original.pointer("/object_attributes/title"),
        "release" => original.get("name").or_else(|| original.get("tag")),
        "push" => original.pointer("/commits/0/message"),
        "tag_push" => original.get("ref"),
        _ => original.pointer("/object_attributes/name"),
    }
    .and_then(Value::as_str)
    .unwrap_or("");
    let title = format!(
        "GitLab {event_type}{}{}",
        if repository.is_empty() {
            String::new()
        } else {
            format!(" · {repository}")
        },
        if action.is_empty() {
            String::new()
        } else {
            format!(" · {action}")
        }
    );
    let url = original
        .pointer("/object_attributes/url")
        .or_else(|| original.pointer("/project/web_url"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let message = format!(
        "{}{}",
        if subject.is_empty() {
            title.as_str()
        } else {
            subject
        },
        if url.is_empty() {
            String::new()
        } else {
            format!("\n{url}")
        }
    );
    let normalized = json!({"title":title,"message":message,"priority":3,"event_type":event_type,"action":action,"repository":repository,"gitlab":original});
    let schedule = crate::delivery_policy::Schedule::parse(&headers)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    enqueue(
        &s,
        endpoint,
        normalized,
        false,
        None,
        Some(hash(delivery)),
        Submission {
            schedule,
            files: vec![],
        },
    )
    .await
}

async fn ingest_inner(
    State(s): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> ApiResult<Value> {
    let endpoint = upload_endpoint(&s, &slug, &headers).await?;
    let idempotency = match headers.get("idempotency-key") {
        None => None,
        Some(value) => {
            let value = value
                .to_str()
                .map_err(|_| err(StatusCode::BAD_REQUEST, "Invalid Idempotency-Key"))?;
            if value.is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
                return Err(err(
                    StatusCode::BAD_REQUEST,
                    "Idempotency-Key must contain 1–256 characters",
                ));
            }
            Some(hash(value))
        }
    };
    let schedule = crate::delivery_policy::Schedule::parse(&headers)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    enqueue(
        &s,
        endpoint,
        payload,
        false,
        None,
        idempotency,
        Submission {
            schedule,
            files: vec![],
        },
    )
    .await
}

async fn upload_endpoint(
    s: &AppState,
    slug: &str,
    headers: &HeaderMap,
) -> std::result::Result<Endpoint, (StatusCode, Json<Value>)> {
    let endpoint = sqlx::query_as::<_, Endpoint>(
        "SELECT id,name,enabled,min_priority,required_tag,token_hash,message_template_id AS template_id,payload_rules,rate_limit_per_minute,delivery_settings,recipient_rules,source_kind,github_config,github_secrets_encrypted,gitlab_config,gitlab_secrets_encrypted FROM routes WHERE slug=$1")
        .bind(slug).fetch_optional(&s.db).await.map_err(db_error)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "Unknown route"))?;
    let supplied = headers
        .get("x-relay-key")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if supplied.is_empty()
        || !bool::from(
            hash(supplied)
                .as_bytes()
                .ct_eq(endpoint.token_hash.as_bytes()),
        )
    {
        return Err(err(StatusCode::UNAUTHORIZED, "Invalid route key"));
    }
    Ok(endpoint)
}
pub async fn ingest_files(
    State(s): State<AppState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let mut response = ingest_files_inner(s, slug, headers, request)
        .await
        .into_response();
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        response
            .headers_mut()
            .insert("retry-after", axum::http::HeaderValue::from_static("60"));
    }
    response
}
async fn ingest_files_inner(
    s: AppState,
    slug: String,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> ApiResult<Value> {
    use axum::extract::FromRequest;
    let endpoint = upload_endpoint(&s, &slug, &headers).await?;
    crate::attachment_policy::admission(&s.db).await?;
    static UPLOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let _permit = UPLOADS.try_acquire().map_err(|_| {
        err(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many concurrent file uploads",
        )
    })?;
    let multipart = axum::extract::Multipart::from_request(request, &s)
        .await
        .map_err(|_| {
            err(
                StatusCode::BAD_REQUEST,
                "Use multipart/form-data with files and an optional JSON payload field",
            )
        })?;
    let (payload, files) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        crate::attachments::parse(multipart),
    )
    .await
    .map_err(|_| err(StatusCode::REQUEST_TIMEOUT, "File upload timed out"))??;
    let schedule = crate::delivery_policy::Schedule::parse(&headers)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let idempotency = headers
        .get("idempotency-key")
        .map(|value| {
            let value = value
                .to_str()
                .map_err(|_| err(StatusCode::BAD_REQUEST, "Invalid Idempotency-Key"))?;
            if value.is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
                return Err(err(
                    StatusCode::BAD_REQUEST,
                    "Idempotency-Key must contain 1–256 characters",
                ));
            }
            Ok(hash(value))
        })
        .transpose()?;
    enqueue(
        &s,
        endpoint,
        payload,
        false,
        None,
        idempotency,
        Submission { schedule, files },
    )
    .await
}

pub async fn test_route(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> ApiResult<Value> {
    let actor = auth::authenticated(&headers, &s).await?;
    crate::access::route_recipients(&s.db, &actor, id).await?;
    let endpoint = sqlx::query_as::<_, Endpoint>(
        "SELECT id,name,enabled,min_priority,required_tag,token_hash,message_template_id AS template_id,payload_rules,rate_limit_per_minute,delivery_settings,recipient_rules,source_kind,github_config,github_secrets_encrypted,gitlab_config,gitlab_secrets_encrypted FROM routes WHERE id=$1")
        .bind(id).fetch_optional(&s.db).await.map_err(db_error)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "Route not found"))?;
    let schedule = crate::delivery_policy::Schedule::parse(&headers)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    enqueue(
        &s,
        endpoint,
        payload,
        true,
        None,
        None,
        Submission {
            schedule,
            files: vec![],
        },
    )
    .await
}

pub async fn preview_route(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> ApiResult<Value> {
    let principal = auth::authenticated(&headers, &s).await?;
    crate::access::route_recipients(&s.db, &principal, id).await?;
    let endpoint=sqlx::query_as::<_,Endpoint>("SELECT id,name,enabled,min_priority,required_tag,token_hash,message_template_id AS template_id,payload_rules,rate_limit_per_minute,delivery_settings,recipient_rules,source_kind,github_config,github_secrets_encrypted,gitlab_config,gitlab_secrets_encrypted FROM routes WHERE id=$1")
        .bind(id).fetch_optional(&s.db).await.map_err(db_error)?.ok_or_else(||err(StatusCode::NOT_FOUND,"Route not found"))?;
    let schedule = crate::delivery_policy::Schedule::parse(&headers)
        .map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    enqueue(
        &s,
        endpoint,
        payload,
        true,
        Some(&principal.role),
        None,
        Submission {
            schedule,
            files: vec![],
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    fn endpoint(tag: Option<&str>, minimum: i32) -> Endpoint {
        Endpoint {
            id: Uuid::new_v4(),
            name: "Test route".to_owned(),
            enabled: true,
            min_priority: minimum,
            required_tag: tag.map(str::to_owned),
            token_hash: String::new(),
            template_id: None,
            payload_rules: json!([]),
            rate_limit_per_minute: 0,
            delivery_settings: json!({}),
            recipient_rules: json!({}),
            source_kind: "generic".into(),
            github_config: json!({}),
            github_secrets_encrypted: false,
            gitlab_config: json!({}),
            gitlab_secrets_encrypted: false,
        }
    }
    #[test]
    fn optional_fields_and_configured_filters() {
        for payload in [
            json!({"title":"Test"}),
            json!({"priority":null,"tags":null}),
            json!({"tags":[]}),
        ] {
            let event = parse_event(&payload).unwrap();
            assert_eq!(event.priority, 3);
            assert!(event.tags.is_empty());
            assert!(
                report(
                    &endpoint(None, 1),
                    &event,
                    &payload,
                    &Default::default(),
                    vec![]
                )
                .matched
            );
            assert!(
                report(
                    &endpoint(Some("  "), 1),
                    &event,
                    &payload,
                    &Default::default(),
                    vec![]
                )
                .matched
            );
            assert!(
                report(
                    &endpoint(Some("Deploy"), 1),
                    &event,
                    &payload,
                    &Default::default(),
                    vec![]
                )
                .matched
            );
            assert!(
                !report(
                    &endpoint(Some("Deploy"), 1),
                    &event,
                    &payload,
                    &Default::default(),
                    vec![]
                )
                .tag_filter_applied
            );
            assert_eq!(
                report(
                    &endpoint(None, 4),
                    &event,
                    &payload,
                    &Default::default(),
                    vec![]
                )
                .reason,
                "priority_below_minimum"
            );
        }
        assert!(parse_event(&json!({"tags":"prod"})).is_err());
        assert!(parse_event(&json!({"tags":[1]})).is_err());
        assert!(parse_event(&json!({"priority":"high"})).is_err());
        assert!(
            report(
                &endpoint(Some("prod"), 3),
                &parse_event(&json!({"tags":[" prod "]})).unwrap(),
                &json!({"tags":[" prod "]}),
                &Default::default(),
                vec![]
            )
            .matched
        );
    }
}
