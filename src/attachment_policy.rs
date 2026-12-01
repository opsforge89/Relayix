//! Administrator-managed upload admission and completed-file retention.
use crate::*;

#[derive(Serialize, Deserialize, sqlx::FromRow)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    enabled: bool,
    retain_history: bool,
}

pub async fn get(State(s): State<AppState>, h: HeaderMap) -> ApiResult<Value> {
    auth::require_admin(&h, &s).await?;
    let (enabled, retain_history, bytes_used, limit_bytes): (bool, bool, i64, i64) =
        sqlx::query_as("SELECT enabled,retain_history,bytes_used,limit_bytes FROM attachment_storage WHERE singleton")
            .fetch_one(&s.db).await.map_err(db_error)?;
    Ok(Json(
        json!({"enabled":enabled,"retain_history":retain_history,"bytes_used":bytes_used,"limit_bytes":limit_bytes}),
    ))
}

pub async fn put(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(policy): Json<Policy>,
) -> ApiResult<Value> {
    let actor = auth::require_admin(&h, &s).await?;
    let mut tx = s.db.begin().await.map_err(db_error)?;
    sqlx::query("UPDATE attachment_storage SET enabled=$1,retain_history=$2 WHERE singleton")
        .bind(policy.enabled)
        .bind(policy.retain_history)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
    audit::record(
        &mut tx,
        &actor,
        "attachments.settings",
        "system",
        Uuid::nil(),
        None,
    )
    .await
    .map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(json!({"ok":true})))
}

pub async fn admission(db: &PgPool) -> access::Check {
    let enabled: bool =
        sqlx::query_scalar("SELECT enabled FROM attachment_storage WHERE singleton")
            .fetch_one(db)
            .await
            .map_err(db_error)?;
    if !enabled {
        return Err(err(
            StatusCode::FORBIDDEN,
            "File attachments are disabled by the administrator",
        ));
    }
    Ok(())
}

pub async fn cleanup(db: &PgPool) -> Result<()> {
    let mut tx = db.begin().await?;
    // Ingestion already serializes budget accounting on this singleton row.
    let retain: bool = sqlx::query_scalar(
        "SELECT retain_history FROM attachment_storage WHERE singleton FOR UPDATE",
    )
    .fetch_one(&mut *tx)
    .await?;
    if retain {
        return Ok(());
    }
    let leaders: Vec<Uuid> = sqlx::query_scalar("SELECT DISTINCT COALESCE(g.leader_event_id,e.id) FROM event_attachments a JOIN events e ON e.id=a.event_id LEFT JOIN event_groups g ON g.id=e.group_id WHERE a.purged_at IS NULL AND NOT EXISTS(SELECT 1 FROM deliveries d WHERE d.event_id=COALESCE(g.leader_event_id,e.id) AND d.status IN ('queued','processing')) ORDER BY 1 LIMIT 100")
        .fetch_all(&mut *tx).await?;
    for leader in leaders {
        let acquired: bool =
            sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1,0))")
                .bind(format!("attachments:{leader}"))
                .fetch_one(&mut *tx)
                .await?;
        if !acquired {
            continue;
        }
        // A concurrent event deletion may hold file rows while awaiting the budget lock.
        // Skip those rows to preserve the same lock order without blocking that deletion.
        sqlx::query("WITH removable AS (SELECT a.id FROM event_attachments a JOIN events e ON a.event_id=e.id LEFT JOIN event_groups g ON g.id=e.group_id WHERE COALESCE(g.leader_event_id,e.id)=$1 AND a.purged_at IS NULL AND NOT EXISTS(SELECT 1 FROM deliveries d JOIN events member ON member.id=d.event_id WHERE (member.id=$1 OR member.group_id=(SELECT group_id FROM events WHERE id=$1)) AND d.status IN ('queued','processing')) FOR UPDATE OF a SKIP LOCKED) UPDATE event_attachments a SET data=''::bytea,purged_at=NOW() FROM removable r WHERE a.id=r.id")
            .bind(leader).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
