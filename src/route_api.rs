//! Route management and endpoint keys.
use crate::*;
use base64::Engine;

#[derive(Serialize, FromRow)]
pub(crate) struct Route {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) slug: String,
    pub(crate) enabled: bool,
    pub(crate) delivery_settings: Value,
    pub(crate) min_priority: i32,
    pub(crate) rate_limit_per_minute: i32,
    pub(crate) required_tag: Option<String>,
    pub(crate) icon: String,
    pub(crate) template_id: Option<Uuid>,
    pub(crate) payload_rules: Value,
    pub(crate) source_kind: String,
    pub(crate) recipient_rules: Value,
    pub(crate) gitlab_signing_configured: bool,
    pub(crate) gitlab_legacy_configured: bool,
    pub(crate) created_at: Timestamp,
}
#[derive(Serialize)]
pub(crate) struct RouteResponse {
    #[serde(flatten)]
    pub(crate) route: Route,
    pub(crate) can_manage: bool,
    pub(crate) channels: Vec<Uuid>,
    pub(crate) fallback_channel_ids: Vec<Uuid>,
}
#[derive(Deserialize)]
pub(crate) struct RouteInput {
    #[serde(default)]
    pub(crate) delivery_settings: Option<Value>,
    #[serde(default)]
    pub(crate) payload_rules: Vec<payload_rules::Rule>,
    #[serde(default = "default_source_kind")]
    pub(crate) source_kind: String,
    #[serde(default)]
    pub(crate) recipient_rules: recipient_rules::Rules,
    #[serde(default)]
    pub(crate) gitlab_signing_token: Option<String>,
    #[serde(default)]
    pub(crate) gitlab_clear_signing_token: bool,
    #[serde(default)]
    pub(crate) icon: Option<String>,
    #[serde(default)]
    pub(crate) template_id: Option<Uuid>,
    #[serde(default)]
    pub(crate) rate_limit_per_minute: Option<i32>,
    pub(crate) name: String,
    pub(crate) slug: Option<String>,
    pub(crate) enabled: Option<bool>,
    pub(crate) min_priority: Option<i32>,
    pub(crate) required_tag: Option<String>,
    pub(crate) channel_ids: Vec<Uuid>,
    #[serde(default)]
    pub(crate) fallback_channel_ids: Vec<Uuid>,
}
pub(crate) fn default_source_kind() -> String {
    "generic".to_owned()
}
pub(crate) fn slug_valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
pub(crate) fn generated_slug(name: &str, id: Uuid) -> String {
    let mut prefix = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            prefix.push(ch.to_ascii_lowercase())
        } else if !prefix.is_empty() && !prefix.ends_with('-') {
            prefix.push('-')
        }
        if prefix.len() >= 40 {
            break;
        }
    }
    let prefix = prefix.trim_matches('-');
    format!(
        "{}-{}",
        if prefix.is_empty() { "route" } else { prefix },
        id.simple()
    )
}
pub(crate) fn valid_route(input: &RouteInput) -> Result<()> {
    payload_rules::validate_rules(&input.payload_rules)?;
    if !matches!(input.source_kind.as_str(), "generic" | "github" | "gitlab") {
        return Err(anyhow!("Unknown webhook source"));
    }
    if let Some(token) = input
        .gitlab_signing_token
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        if input.source_kind != "gitlab"
            || token.len() > 128
            || !token.starts_with("whsec_")
            || base64::engine::general_purpose::STANDARD
                .decode(&token[6..])
                .map_or(true, |key| key.len() != 32)
        {
            return Err(anyhow!("Invalid GitLab signing token"));
        }
    }
    if input.gitlab_clear_signing_token
        && (input.source_kind != "gitlab"
            || input
                .gitlab_signing_token
                .as_deref()
                .is_some_and(|value| !value.is_empty()))
    {
        return Err(anyhow!("Invalid GitLab signing token change"));
    }
    recipient_rules::validate(
        &input.recipient_rules,
        &input
            .channel_ids
            .iter()
            .chain(&input.fallback_channel_ids)
            .copied()
            .collect::<Vec<_>>(),
    )?;
    if let Some(settings) = &input.delivery_settings {
        delivery_policy::Settings::parse(settings)?;
    }
    if input
        .rate_limit_per_minute
        .is_some_and(|n| !(0..=1_000_000).contains(&n))
    {
        return Err(anyhow!("Route rate limit must be between 0 and 1000000"));
    }
    if input
        .icon
        .as_deref()
        .is_some_and(|icon| !templates::ICONS.contains(&icon))
    {
        return Err(anyhow!("Unknown route icon"));
    }
    if input.channel_ids.len() > 100 || input.fallback_channel_ids.len() > 100 {
        return Err(anyhow!(
            "Use at most 100 primary and 100 fallback recipients"
        ));
    }
    if input
        .fallback_channel_ids
        .iter()
        .any(|id| input.channel_ids.contains(id))
    {
        return Err(anyhow!("Primary and fallback recipients must be different"));
    }
    if input
        .channel_ids
        .iter()
        .collect::<std::collections::HashSet<_>>()
        .len()
        != input.channel_ids.len()
        || input
            .fallback_channel_ids
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            != input.fallback_channel_ids.len()
    {
        return Err(anyhow!("Duplicate recipients are not allowed"));
    }
    if input.name.trim().is_empty() || input.name.len() > 100 {
        return Err(anyhow!("Route name is required (maximum 100 characters)"));
    }
    if input
        .required_tag
        .as_ref()
        .map(|tag| tag.trim().len() > 64)
        .unwrap_or(false)
    {
        return Err(anyhow!("Tag must be at most 64 characters"));
    }
    Ok(())
}
pub(crate) async fn routes(
    State(s): State<AppState>,
    h: HeaderMap,
) -> ApiResult<Vec<RouteResponse>> {
    let actor = auth::authenticated(&h, &s).await?;
    let mut tx = s.db.begin().await.map_err(db_error)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    let rows=sqlx::query_as::<_,Route>("SELECT id,name,slug,enabled,min_priority,required_tag,icon,message_template_id AS template_id,payload_rules,source_kind,recipient_rules,gitlab_config ? 'signing_token' AS gitlab_signing_configured,gitlab_config ? 'webhook_secret' AS gitlab_legacy_configured,rate_limit_per_minute,delivery_settings,created_at FROM routes WHERE ($1 OR owner_user_id=$2 OR relay_route_view(id,$2)) ORDER BY created_at DESC").bind(actor.role == "admin").bind(actor.id).fetch_all(&mut *tx).await.map_err(db_error)?;
    let mut out = Vec::new();
    for mut route in rows {
        let mut ids: Vec<(Uuid,)> =
            sqlx::query_as("SELECT channel_id FROM route_channels WHERE route_id=$1")
                .bind(route.id)
                .fetch_all(&mut *tx)
                .await
                .map_err(db_error)?;
        let mut fallback: Vec<(Uuid,)> = sqlx::query_as(
            "SELECT channel_id FROM route_fallback_channels WHERE route_id=$1 ORDER BY channel_id",
        )
        .bind(route.id)
        .fetch_all(&mut *tx)
        .await
        .map_err(db_error)?;
        if actor.role != "admin" {
            let visible:Vec<Uuid>=sqlx::query_scalar("SELECT id FROM channels WHERE relay_channel_access(id,$1,'view') OR relay_channel_access(id,$1,'edit') OR relay_channel_access(id,$1,'send')").bind(actor.id).fetch_all(&mut *tx).await.map_err(db_error)?;
            ids.retain(|x| visible.contains(&x.0));
            fallback.retain(|x| visible.contains(&x.0));
            if let Some(rules) = route.recipient_rules.as_object_mut() {
                rules.retain(|key, _| Uuid::parse_str(key).is_ok_and(|id| visible.contains(&id)));
            }
        }
        let can_manage: bool = sqlx::query_scalar(
            "SELECT $2 OR COALESCE(owner_user_id=$3,false) FROM routes WHERE id=$1",
        )
        .bind(route.id)
        .bind(actor.role == "admin")
        .bind(actor.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db_error)?;
        out.push(RouteResponse {
            can_manage,
            route,
            channels: ids.into_iter().map(|x| x.0).collect(),
            fallback_channel_ids: fallback.into_iter().map(|x| x.0).collect(),
        });
    }
    tx.commit().await.map_err(db_error)?;
    Ok(Json(out))
}
pub(crate) async fn create_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(input): Json<RouteInput>,
) -> ApiResult<Value> {
    let actor = auth::authenticated(&h, &s).await?;
    valid_route(&input).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    access::recipients(&s.db, &actor, &input.channel_ids).await?;
    access::recipients(&s.db, &actor, &input.fallback_channel_ids).await?;
    let id = Uuid::new_v4();
    let slug = input
        .slug
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| generated_slug(&input.name, id));
    if !slug_valid(&slug) {
        return Err(err(StatusCode::BAD_REQUEST, "Invalid route endpoint"));
    }
    let token = key();
    let mut tx = s.db.begin().await.map_err(db_error)?;
    let inserted=sqlx::query("INSERT INTO routes(id,name,slug,token_hash,enabled,min_priority,required_tag,icon,message_template_id,payload_rules,rate_limit_per_minute,owner_user_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
 .bind(id).bind(input.name.trim()).bind(&slug).bind(hash(&token)).bind(input.enabled.unwrap_or(true)).bind(input.min_priority.unwrap_or(1).clamp(1,5)).bind(input.required_tag.map(|t|t.trim().to_owned()).filter(|t|!t.is_empty())).bind(input.icon.as_deref().unwrap_or("git-branch")).bind(input.template_id).bind(json!(input.payload_rules)).bind(input.rate_limit_per_minute.unwrap_or(0)).bind(actor.id).execute(&mut *tx).await;
    if inserted.is_err() {
        return Err(err(
            StatusCode::CONFLICT,
            "Route slug already exists or invalid input",
        ));
    }
    sqlx::query("UPDATE routes SET delivery_settings=COALESCE($2,delivery_settings) WHERE id=$1")
        .bind(id)
        .bind(&input.delivery_settings)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    let github_config = if input.source_kind == "github" {
        secrets::seal_config(id, "github", &json!({"webhook_secret":token})).map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to protect GitHub webhook secret",
            )
        })?
    } else {
        json!({})
    };
    let gitlab_config = if input.source_kind == "gitlab" {
        let mut config = json!({"webhook_secret":token});
        if let Some(signing_token) = input
            .gitlab_signing_token
            .as_deref()
            .filter(|value| !value.is_empty())
        {
            config["signing_token"] = json!(signing_token);
        }
        secrets::seal_config(id, "gitlab", &config).map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to protect GitLab webhook secret",
            )
        })?
    } else {
        json!({})
    };
    sqlx::query("UPDATE routes SET source_kind=$2,recipient_rules=$3,github_config=$4,github_secrets_encrypted=$5,gitlab_config=$6,gitlab_secrets_encrypted=$7 WHERE id=$1")
        .bind(id).bind(&input.source_kind).bind(json!(input.recipient_rules)).bind(github_config).bind(secrets::enabled() && input.source_kind=="github").bind(gitlab_config).bind(secrets::enabled() && input.source_kind=="gitlab")
        .execute(&mut *tx).await.map_err(db_error)?;
    for cid in input.channel_ids {
        sqlx::query("INSERT INTO route_channels(route_id,channel_id) VALUES($1,$2)")
            .bind(id)
            .bind(cid)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
    }
    for cid in input.fallback_channel_ids {
        sqlx::query("INSERT INTO route_fallback_channels(route_id,channel_id) VALUES($1,$2)")
            .bind(id)
            .bind(cid)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
    }
    audit::record(&mut tx, &actor, "route.create", "route", id, None)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(
        json!({"id":id,"token":token,"slug":slug,"route_name":input.name,"endpoint":format!("/h/{slug}"),"github_endpoint":format!("/github/{slug}"),"gitlab_endpoint":format!("/gitlab/{slug}"),"source_kind":input.source_kind}),
    ))
}
pub(crate) async fn update_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
    Json(input): Json<RouteInput>,
) -> ApiResult<Value> {
    let actor = auth::authenticated(&h, &s).await?;
    access::route_recipients(&s.db, &actor, id).await?;
    let mut tx = s.db.begin().await.map_err(db_error)?;
    update_route_in(&actor, &mut tx, id, input).await?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"ok":true})))
}

pub(crate) async fn update_route_in(
    actor: &auth::Principal,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
    input: RouteInput,
) -> access::Check {
    valid_route(&input).map_err(|e| err(StatusCode::BAD_REQUEST, e))?;
    let old: Option<(String,)> = sqlx::query_as("SELECT slug FROM routes WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db_error)?;
    let old = old
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "Route not found"))?
        .0;
    access::route(&mut **tx, actor, id, true).await?;
    let old_recipients: Vec<Uuid> = sqlx::query_scalar("SELECT channel_id FROM route_channels WHERE route_id=$1 UNION SELECT channel_id FROM route_fallback_channels WHERE route_id=$1")
        .bind(id).fetch_all(&mut **tx).await.map_err(db_error)?;
    for cid in old_recipients
        .iter()
        .chain(&input.channel_ids)
        .chain(&input.fallback_channel_ids)
    {
        access::channel(&mut **tx, actor, *cid, "send").await?;
    }
    if input
        .slug
        .as_ref()
        .map(|slug| slug != &old)
        .unwrap_or(false)
    {
        return Err(err(
            StatusCode::BAD_REQUEST,
            "Existing webhook endpoints cannot be changed",
        ));
    }
    sqlx::query("UPDATE routes SET name=$2,enabled=$3,min_priority=$4,required_tag=$5,icon=COALESCE($6,icon),message_template_id=$7,payload_rules=$8,rate_limit_per_minute=COALESCE($9,rate_limit_per_minute),source_kind=$10,recipient_rules=$11 WHERE id=$1")
 .bind(id).bind(input.name.trim()).bind(input.enabled.unwrap_or(true)).bind(input.min_priority.unwrap_or(1).clamp(1,5)).bind(input.required_tag.map(|t|t.trim().to_owned()).filter(|t|!t.is_empty())).bind(input.icon.as_deref()).bind(input.template_id).bind(json!(input.payload_rules)).bind(input.rate_limit_per_minute).bind(&input.source_kind).bind(json!(input.recipient_rules)).execute(&mut **tx).await.map_err(db_error)?;
    if input.source_kind == "github" {
        let configured: bool =
            sqlx::query_scalar("SELECT github_config ? 'webhook_secret' FROM routes WHERE id=$1")
                .bind(id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db_error)?;
        if !configured {
            return Err(err(
                StatusCode::BAD_REQUEST,
                "Rotate the route key before enabling GitHub webhooks",
            ));
        }
    }
    if input.source_kind == "gitlab" {
        let (stored, encrypted): (Value, bool) =
            sqlx::query_as("SELECT gitlab_config,gitlab_secrets_encrypted FROM routes WHERE id=$1")
                .bind(id)
                .fetch_one(&mut **tx)
                .await
                .map_err(db_error)?;
        let mut config = secrets::open_config(id, "gitlab", &stored, encrypted).map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to read GitLab webhook secret",
            )
        })?;
        if let Some(signing_token) = input
            .gitlab_signing_token
            .as_deref()
            .filter(|value| !value.is_empty())
        {
            config["signing_token"] = json!(signing_token);
        } else if input.gitlab_clear_signing_token {
            config
                .as_object_mut()
                .expect("GitLab configuration is an object")
                .remove("signing_token");
        }
        if input
            .gitlab_signing_token
            .as_deref()
            .is_some_and(|value| !value.is_empty())
            || input.gitlab_clear_signing_token
        {
            let sealed = secrets::seal_config(id, "gitlab", &config).map_err(|_| {
                err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to protect GitLab signing token",
                )
            })?;
            sqlx::query(
                "UPDATE routes SET gitlab_config=$2,gitlab_secrets_encrypted=$3 WHERE id=$1",
            )
            .bind(id)
            .bind(sealed)
            .bind(secrets::enabled())
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
        }
        if config.get("webhook_secret").is_none() && config.get("signing_token").is_none() {
            return Err(err(StatusCode::BAD_REQUEST,"Rotate the route key or set a GitLab signing token before enabling GitLab webhooks"));
        }
    }
    sqlx::query("DELETE FROM route_channels WHERE route_id=$1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    sqlx::query("UPDATE routes SET delivery_settings=COALESCE($2,delivery_settings) WHERE id=$1")
        .bind(id)
        .bind(&input.delivery_settings)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    for cid in input.channel_ids {
        sqlx::query("INSERT INTO route_channels(route_id,channel_id) VALUES($1,$2)")
            .bind(id)
            .bind(cid)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
    }
    sqlx::query("DELETE FROM route_fallback_channels WHERE route_id=$1")
        .bind(id)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    for cid in input.fallback_channel_ids {
        sqlx::query("INSERT INTO route_fallback_channels(route_id,channel_id) VALUES($1,$2)")
            .bind(id)
            .bind(cid)
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
    }
    audit::record(tx, actor, "route.update", "route", id, None)
        .await
        .map_err(db_error)?;
    Ok(())
}

pub(crate) async fn delete_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<Value> {
    let actor = auth::authenticated(&h, &s).await?;
    access::route(&s.db, &actor, id, true).await?;
    let mut tx = s.db.begin().await.map_err(db_error)?;
    let deleted = sqlx::query("DELETE FROM routes WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    if deleted.rows_affected() > 0 {
        audit::record(&mut tx, &actor, "route.delete", "route", id, None)
            .await
            .map_err(db_error)?;
    }
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"ok":true})))
}
pub(crate) async fn rotate_route(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<Value> {
    let actor = auth::authenticated(&h, &s).await?;
    access::route_recipients(&s.db, &actor, id).await?;
    let mut tx = s.db.begin().await.map_err(db_error)?;
    let token = key();
    let github_config = secrets::seal_config(id, "github", &json!({"webhook_secret":token}))
        .map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to protect GitHub webhook secret",
            )
        })?;
    let (stored, encrypted): (Value, bool) =
        sqlx::query_as("SELECT gitlab_config,gitlab_secrets_encrypted FROM routes WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .map_err(db_error)?;
    let mut gitlab_config =
        secrets::open_config(id, "gitlab", &stored, encrypted).map_err(|_| {
            err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to read GitLab webhook secret",
            )
        })?;
    gitlab_config["webhook_secret"] = json!(token);
    let gitlab_config = secrets::seal_config(id, "gitlab", &gitlab_config).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to protect GitLab webhook secret",
        )
    })?;
    let result: Option<(String, String, String)> =
        sqlx::query_as("UPDATE routes SET token_hash=$2,github_config=$3,github_secrets_encrypted=$4,gitlab_config=$5,gitlab_secrets_encrypted=$6 WHERE id=$1 RETURNING slug,name,source_kind")
            .bind(id)
            .bind(hash(&token))
            .bind(github_config)
            .bind(secrets::enabled())
            .bind(gitlab_config)
            .bind(secrets::enabled())
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_error)?;
    let (slug, name, source_kind) =
        result.ok_or_else(|| err(StatusCode::NOT_FOUND, "Route not found"))?;
    audit::record(&mut tx, &actor, "route.rotate_key", "route", id, None)
        .await
        .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(
        json!({"token":token,"route_name":name,"endpoint":format!("/h/{slug}"),"github_endpoint":format!("/github/{slug}"),"gitlab_endpoint":format!("/gitlab/{slug}"),"source_kind":source_kind}),
    ))
}
