//! Tenant AI limits (A-569). One owner, SY.storage on the motherbee, one writer
//! connection. A command, or a usage row and its debit, is one autocommit statement.
//! This preserves both the order of llm_usage.stored_at and the order of concurrent
//! credits and debits. Never put a BEGIN on the shared connection.
use super::*;
use fluxbee_sdk::socket::connection::MAX_FRAME_SIZE;
use fluxbee_sdk::usage_limit::{
    UsageAccessSnapshot, UsageLimitRequest, ACCESS_REFRESH_SECS, MSG_TNT_SET_AI_ACCESS,
    MSG_TNT_SET_AI_ACCESS_RESPONSE, MSG_USAGE_LIMIT, MSG_USAGE_LIMIT_RESPONSE,
};
use fluxbee_sdk::SystemRpcRequest;

/// The operation log serves both idempotency and late delivery. No balance row
/// means never limited. Removing a limit leaves its counter and operations intact.
/// The one revision orders permission changes globally, including removal of the
/// last limit. It survives restarts and is read with the whole set in one snapshot.
pub(super) const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS usage_limits (
    tenant_id TEXT PRIMARY KEY,
    limit_tokens BIGINT CHECK (limit_tokens >= 0),
    used_tokens BIGINT NOT NULL DEFAULT 0 CHECK (used_tokens >= 0)
);
CREATE TABLE IF NOT EXISTS usage_limit_operations (
    tenant_id TEXT NOT NULL,
    operation_id TEXT NOT NULL,
    op TEXT NOT NULL,
    amount BIGINT,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT date_trunc('milliseconds', statement_timestamp()),
    ordinal BIGSERIAL NOT NULL,
    PRIMARY KEY (tenant_id, operation_id)
);
CREATE INDEX IF NOT EXISTS idx_usage_limit_history
    ON usage_limit_operations (tenant_id, applied_at DESC, ordinal DESC);
CREATE TABLE IF NOT EXISTS usage_access_revision (
    singleton BOOLEAN PRIMARY KEY CHECK (singleton),
    revision BIGINT NOT NULL CHECK (revision >= 0)
);
INSERT INTO usage_access_revision (singleton, revision) VALUES (TRUE, 0) ON CONFLICT DO NOTHING;
"#;

/// Three access states in SQL: NULL (unlimited), false (credit), true (blocked).
/// A retry returns today's balance. It can never repeat a credit or resurrect
/// a limit after a removal. PostgreSQL GREATEST ignores a NULL limit, so a
/// credit adds to the remaining balance, including when a zero limit or an
/// overshoot left none. A credit that overflows BIGINT aborts the whole
/// statement, including the receipt. A read leaves no row in either table.
/// A new limit must fit in the permission frame before its receipt is accepted.
const COMMAND_SQL: &str = r#"
WITH previous AS (
    SELECT r.revision, l.limit_tokens, COALESCE(l.used_tokens, 0) AS used_tokens,
           o.op, o.amount
    FROM usage_access_revision r
    LEFT JOIN usage_limits l ON l.tenant_id = $1
    LEFT JOIN usage_limit_operations o ON o.tenant_id = $1 AND o.operation_id = $2
), receipt AS (
    INSERT INTO usage_limit_operations (tenant_id, operation_id, op, amount)
    SELECT $1, $2, $3::text, $4::bigint FROM previous
    WHERE $2 IS NOT NULL AND op IS NULL AND (
        limit_tokens IS NOT NULL OR $4 IS NULL OR
        (SELECT count(*) FROM usage_limits WHERE limit_tokens IS NOT NULL) < $5::bigint
    )
    RETURNING tenant_id
), applied AS (
    INSERT INTO usage_limits (tenant_id, limit_tokens)
    SELECT tenant_id, $4 FROM receipt
    ON CONFLICT (tenant_id) DO UPDATE SET limit_tokens =
        CASE WHEN $3 = 'reset_usage'
             THEN GREATEST(usage_limits.limit_tokens, usage_limits.used_tokens) + $4
             ELSE $4 END
    RETURNING limit_tokens, used_tokens
), bumped AS (
    UPDATE usage_access_revision SET revision = revision + 1
    WHERE EXISTS (
        SELECT 1 FROM previous p, applied a WHERE
            (p.used_tokens >= p.limit_tokens) IS DISTINCT FROM (a.used_tokens >= a.limit_tokens)
    )
    RETURNING revision
)
SELECT CASE WHEN EXISTS (SELECT 1 FROM applied)
            THEN (SELECT limit_tokens FROM applied) ELSE p.limit_tokens END AS limit_tokens,
       p.used_tokens, COALESCE((SELECT revision FROM bumped), p.revision) AS revision,
       EXISTS (SELECT 1 FROM bumped) AS changed,
       p.op IS NOT NULL AS replayed,
       p.op IS NOT NULL AND (p.op <> $3 OR p.amount IS DISTINCT FROM $4) AS conflict,
       $2 IS NOT NULL AND p.op IS NULL AND NOT EXISTS (SELECT 1 FROM receipt) AS full
FROM previous p
"#;

/// 40 ASCII bytes for a canonical tenant name, two quotes, colon, false, comma.
/// Reserve room for the snapshot header, message envelope and router additions.
const ACCESS_PAYLOAD_BYTES: usize = MAX_FRAME_SIZE - 2048;
const MAX_LIMITED: i64 = ((ACCESS_PAYLOAD_BYTES - 128) / 49) as i64;

type Refusal = (&'static str, String);

fn unavailable(error: impl std::fmt::Display) -> Refusal {
    tracing::warn!(%error, "sy.storage could not answer a usage limit request");
    ("USAGE_UNAVAILABLE", "usage limits unavailable".to_string())
}

async fn command(
    db: &(impl GenericClient + Sync),
    request: &UsageLimitRequest,
) -> Result<(Value, bool), Refusal> {
    let row = db
        .query_one(
            COMMAND_SQL,
            &[
                &request.tenant_id,
                &request.operation_id,
                &request.op,
                &request.limit_tokens.or(request.tokens),
                &MAX_LIMITED,
            ],
        )
        .await
        .map_err(|err| {
            if err.code() == Some(&SqlState::NUMERIC_VALUE_OUT_OF_RANGE) {
                ("INVALID_REQUEST", "token limit is too large".into())
            } else {
                unavailable(err)
            }
        })?;
    if row.get::<_, bool>("conflict") {
        return Err((
            "OPERATION_CONFLICT",
            "operation_id was used with a different request".into(),
        ));
    }
    if row.get::<_, bool>("full") {
        return Err((
            "USAGE_UNAVAILABLE",
            "the permission snapshot has no room for another tenant".into(),
        ));
    }
    let limit: Option<i64> = row.get("limit_tokens");
    let used: i64 = row.get("used_tokens");
    Ok((
        json!({
            "status": "ok",
            "tenant_id": request.tenant_id,
            "limit_tokens": limit,
            "used_tokens": used,
            "available_tokens": limit.map(|n| (n - used).max(0)),
            "blocked": limit.is_some_and(|n| used >= n),
            "revision": row.get::<_, i64>("revision"),
            "replayed": row.get::<_, bool>("replayed")
        }),
        row.get("changed"),
    ))
}

fn parse_request(msg: &Message) -> Result<UsageLimitRequest, Refusal> {
    if !is_system_kind(&msg.meta.msg_type)
        || msg.meta.msg.as_deref() != Some(MSG_USAGE_LIMIT)
        || msg.routing.src_l2_name.as_deref() != Some("SY.admin@motherbee")
        || !matches!(msg.routing.dst, Destination::Unicast(_))
        || msg.meta.via_tap
    {
        return Err((
            "FORBIDDEN",
            "only SY.admin@motherbee may manage usage limits".into(),
        ));
    }
    let mut params = msg.payload.clone();
    let fields = params
        .as_object_mut()
        .ok_or(("INVALID_REQUEST", "expected a request object".into()))?;
    let op = fields.remove("op").unwrap_or_default();
    let tenant = fields.remove("tenant_id").unwrap_or_default();
    UsageLimitRequest::parse(
        op.as_str().unwrap_or_default(),
        tenant.as_str().unwrap_or_default(),
        &params,
    )
    .map_err(|reason| ("INVALID_REQUEST", reason))
}

/// A purged tenant can still occupy a slot in the permission snapshot.
/// Only an explicit removal of an existing limit (or its retry) can release
/// that slot. A missing Identity entry alone never changes any balance.
async fn can_release_absent_tenant(
    db: &(impl GenericClient + Sync),
    request: &UsageLimitRequest,
) -> Result<bool, Refusal> {
    if request.op != "remove_usage_limit" {
        return Ok(false);
    }
    db.query_one(
        "SELECT EXISTS (SELECT 1 FROM usage_limits
                        WHERE tenant_id = $1 AND limit_tokens IS NOT NULL)
             OR EXISTS (SELECT 1 FROM usage_limit_operations
                        WHERE tenant_id = $1 AND operation_id = $2)",
        &[&request.tenant_id, &request.operation_id],
    )
    .await
    .map(|row| row.get(0))
    .map_err(unavailable)
}

async fn run(storage: Option<&Storage>, msg: &Message) -> Result<Value, Refusal> {
    let request = parse_request(msg)?;
    let storage = storage.ok_or_else(|| unavailable("no database"))?;
    if fluxbee_sdk::identity::tenant_status_in_hive_id(PRIMARY_HIVE_ID, &request.tenant_id)
        .map_err(unavailable)?
        .is_none()
        && !can_release_absent_tenant(&storage.client, &request).await?
    {
        return Err(("TENANT_NOT_FOUND", "tenant not found".into()));
    }
    let (balance, changed) = command(&storage.client, &request).await?;
    if changed {
        storage.access_changed.notify_one();
    }
    Ok(balance)
}

pub(super) async fn answer(
    storage: Option<Arc<Storage>>,
    dispatcher: Arc<RouterDispatcher>,
    msg: Message,
) {
    let result = run(storage.as_deref(), &msg).await.unwrap_or_else(
        |(code, reason)| json!({"status":"error", "error_code": code, "message": reason}),
    );
    let sender = dispatcher.sender_snapshot();
    let reply = build_system_reply(&sender, &msg, MSG_USAGE_LIMIT_RESPONSE, result);
    if let Err(err) = sender.send(reply).await {
        tracing::warn!(error = %err, "sy.storage could not answer a USAGE_LIMIT");
    }
}

/// The history lookup uses the same timestamp as get_usage, including a late
/// record from a limited stretch that arrives after removal. No receipt yet, or
/// a removal in force at ts, means that call is free. A system call is always
/// recorded, never charged to the tenant's credit. Only the INSERT's own
/// RETURNING row can move a balance. This covers both deduplication keys.
const CALL_SQL: &str = r#"
WITH inserted AS (
    INSERT INTO llm_usage (
        record_id, provider_response_id, ts, hive, node_name, node_ilk, tenant_id, tenant_source,
        claimed_tenant_id, verified, counterpart_ilk, provider, model, served_model, service_tier,
        kind, outcome, uncached_input, cache_read, cache_write, output, reasoning, raw_usage,
        trace_id, thread_id, work
    )
    VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26)
    ON CONFLICT DO NOTHING
    RETURNING tenant_id, ts
), debit AS (
    SELECT l.tenant_id, l.used_tokens, $27::bigint AS amount
    FROM inserted i JOIN usage_limits l USING (tenant_id)
    WHERE $27 > 0 AND (
        SELECT op FROM usage_limit_operations
        WHERE tenant_id = i.tenant_id AND applied_at <= i.ts
        ORDER BY applied_at DESC, ordinal DESC LIMIT 1
    ) <> 'remove_usage_limit'
), charged AS (
    UPDATE usage_limits l SET used_tokens = l.used_tokens + d.amount
    FROM debit d WHERE l.tenant_id = d.tenant_id
    RETURNING d.used_tokens AS old_used, l.used_tokens, l.limit_tokens
), bumped AS (
    UPDATE usage_access_revision SET revision = revision + 1
    WHERE EXISTS (
        SELECT 1 FROM charged WHERE old_used < limit_tokens AND used_tokens >= limit_tokens
    )
    RETURNING revision
)
SELECT EXISTS (SELECT 1 FROM inserted), EXISTS (SELECT 1 FROM bumped)
"#;

pub(super) struct CallResult {
    pub inserted: bool,
    pub access_changed: bool,
}

/// Reasoning is part of output already. Never let an unsigned total wrap or
/// turn into a negative debit when bound to a BIGINT.
pub(super) fn tokens(record: &UsageRecord) -> Option<i64> {
    [
        record.uncached_input,
        record.cache_read,
        record.cache_write,
        record.output,
    ]
    .into_iter()
    .flatten()
    .try_fold(0_i64, |total, count| {
        total.checked_add(i64::try_from(count).ok()?)
    })
}

pub(super) async fn record_call(
    db: &(impl GenericClient + Sync),
    record: &UsageRecord,
    charge: &UsageCharge,
) -> Result<CallResult, StorageError> {
    // On the inbox's last attempt the report may retain an unverified
    // claim. Keep it in llm_usage, but never spend another tenant's credit
    // on the strength of a producer's claim alone.
    let amount =
        if charge.verified && usage_producer(&record.node_name) == Some(UsageProducer::Node) {
            tokens(record).ok_or("token count too large")?
        } else {
            0
        };
    let ts: std::time::SystemTime = chrono::DateTime::parse_from_rfc3339(&record.ts)?.into();
    let work = record
        .work
        .as_ref()
        .filter(|work| !work.is_empty())
        .map(json_value)
        .transpose()?;
    let result = db
        .query_one(
            CALL_SQL,
            &[
                &record.record_id,
                &record.provider_response_id,
                &ts,
                &record.hive,
                &record.node_name,
                &record.node_ilk,
                &charge.tenant_id,
                &record.tenant_source.as_str(),
                &record.tenant_id,
                &charge.verified,
                &record.counterpart_ilk,
                &record.provider,
                &record.model,
                &record.served_model,
                &record.service_tier,
                &record.kind.as_str(),
                &record.outcome.as_str(),
                &opt_i64(record.uncached_input),
                &opt_i64(record.cache_read),
                &opt_i64(record.cache_write),
                &opt_i64(record.output),
                &opt_i64(record.reasoning),
                &record.raw_usage,
                &record.trace_id,
                &record.thread_id,
                &work,
                &amount,
            ],
        )
        .await?;
    Ok(CallResult {
        inserted: result.get(0),
        access_changed: result.get(1),
    })
}

/// A single statement, so even a snapshot taken during a top-up has the
/// revision of the permissions it carries. An empty set still has a revision.
async fn snapshot(db: &(impl GenericClient + Sync)) -> Result<UsageAccessSnapshot, StorageError> {
    let rows = db
        .query(
            "SELECT r.revision, l.tenant_id, l.used_tokens >= l.limit_tokens,
                (extract(epoch FROM statement_timestamp()) * 1000)::bigint
         FROM usage_access_revision r LEFT JOIN usage_limits l ON l.limit_tokens IS NOT NULL",
            &[],
        )
        .await?;
    let head = rows.first().ok_or("missing usage access revision")?;
    let mut result = UsageAccessSnapshot {
        revision: u64::try_from(head.get::<_, i64>(0))?,
        issued_at_ms: u64::try_from(head.get::<_, i64>(3))?,
        limited: BTreeMap::new(),
    };
    for row in rows {
        if let Some(id) = row.get::<_, Option<String>>(1) {
            result.limited.insert(id, row.get(2));
        }
    }
    result.validate()?;
    Ok(result)
}

async fn push_access(storage: &Storage, dispatcher: &RouterDispatcher) -> Result<(), StorageError> {
    let state = snapshot(&storage.client).await?;
    let payload = serde_json::to_value(&state)?;
    if serde_json::to_vec(&payload)?.len() > ACCESS_PAYLOAD_BYTES {
        return Err("usage access snapshot exceeds the frame limit".into());
    }
    let target = "SY.identity@motherbee";
    let reply = dispatcher
        .send_system_rpc(SystemRpcRequest {
            target,
            request_msg: MSG_TNT_SET_AI_ACCESS,
            response_msg: MSG_TNT_SET_AI_ACCESS_RESPONSE,
            payload,
            timeout: Duration::from_secs(3),
        })
        .await?;
    if reply.routing.src_l2_name.as_deref() != Some(target)
        || reply.meta.via_tap
        || reply.payload["status"] != "ok"
        || reply.payload["revision"].as_u64() != Some(state.revision)
    {
        return Err("SY.identity did not confirm the usage access snapshot".into());
    }
    Ok(())
}

/// One in-flight publication. Notify coalesces a burst of changes into the
/// newest snapshot. A lost notice, a restart on either side or a missed
/// reply heals on the next refresh. Never renew a snapshot on a failed read.
pub(super) async fn publish_access(storage: Arc<Storage>, dispatcher: Arc<RouterDispatcher>) {
    let mut ticker = time::interval(Duration::from_secs(ACCESS_REFRESH_SECS));
    ticker.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ticker.tick() => {},
            _ = storage.access_changed.notified() => {},
        }
        if let Err(err) = push_access(&storage, &dispatcher).await {
            tracing::warn!(error = %err, "sy.storage could not publish usage access");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TENANT: &str = "tnt:22222222-2222-4222-8222-222222222222";
    const OTHER: &str = "tnt:33333333-3333-4333-8333-333333333333";

    fn request(op: &str, fields: Value) -> UsageLimitRequest {
        UsageLimitRequest::parse(op, TENANT, &fields).expect("valid request")
    }

    #[test]
    fn the_router_stamps_the_admin_and_a_tap_is_never_a_command() {
        let req = request("reset_usage", json!({"operation_id":"op1", "tokens":5}));
        let mut msg = fluxbee_sdk::protocol::build_system_message(
            "SY.admin@motherbee",
            Destination::Unicast("SY.storage@motherbee".into()),
            16,
            "trace",
            MSG_USAGE_LIMIT,
            json!(req),
        );
        for bad in [
            None,
            Some("SY.admin@worker1"),
            Some("AI.sales@motherbee"),
            Some("SY.admin@motherbee "),
        ] {
            msg.routing.src_l2_name = bad.map(str::to_string);
            assert_eq!(parse_request(&msg).unwrap_err().0, "FORBIDDEN");
        }
        msg.routing.src_l2_name = Some("SY.admin@motherbee".into());
        assert_eq!(parse_request(&msg).unwrap(), req);
        msg.meta.via_tap = true;
        assert_eq!(parse_request(&msg).unwrap_err().0, "FORBIDDEN");
        msg.meta.via_tap = false;
        msg.payload["limit_tokens"] = Value::Null;
        assert_eq!(parse_request(&msg).unwrap_err().0, "INVALID_REQUEST");
        msg.payload = json!({"op":"get_usage_limit","tenant_id":DEFAULT_ROOT_TENANT_ID});
        assert_eq!(parse_request(&msg).unwrap_err().0, "INVALID_REQUEST");
    }

    #[test]
    fn one_snapshot_fits_the_link_with_every_tenant_limited() {
        let state = UsageAccessSnapshot {
            revision: i64::MAX as u64,
            issued_at_ms: (1 << 48) - 1,
            limited: (1..=MAX_LIMITED)
                .map(|i| (format!("tnt:22222222-2222-4222-8222-{i:012}"), false))
                .collect(),
        };
        state.validate().unwrap();
        assert!(serde_json::to_vec(&state).unwrap().len() <= ACCESS_PAYLOAD_BYTES);
    }

    fn call(id: &str, node: &str, source: TenantSource, ts: &str) -> UsageRecord {
        let mut record = crate::tests::usage_record(node, TENANT, source);
        record.ts = ts.to_owned();
        record.record_id = id.into();
        record.provider_response_id = Some(format!("provider-{id}"));
        record.uncached_input = Some(5);
        record.cache_read = Some(2);
        record.cache_write = Some(1);
        record.output = Some(2);
        record.reasoning = Some(1);
        record
    }

    #[test]
    fn reasoning_is_in_output_already_and_counts_never_wrap() {
        let mut record = call(
            "one",
            "AI.sales@worker1",
            TenantSource::Node,
            "2000-01-01T00:00:00Z",
        );
        assert_eq!(tokens(&record), Some(10));
        record.uncached_input = Some(i64::MAX as u64);
        assert_eq!(tokens(&record), None);
        assert_eq!(
            check_usage_record(&record.node_name, &json!(record)),
            Err("malformed")
        );
        record.uncached_input = Some(u64::MAX);
        assert_eq!(tokens(&record), None);
    }

    async fn balance(client: &Client) -> Value {
        let (answer, changed) = command(client, &request("get_usage_limit", json!({})))
            .await
            .unwrap();
        assert!(!changed);
        answer
    }

    /// The CI step starts Postgres. Only session-local temporary tables are
    /// created here. The production queries run in autocommit, including two
    /// simultaneous credits and a deliberately failed, overflowing one.
    #[tokio::test]
    #[ignore = "requires the CI PostgreSQL service"]
    async fn ledger_on_postgres() -> Result<(), StorageError> {
        let url = std::env::var("FLUXBEE_STORAGE_TEST_PG")?;
        let (db, connection) = tokio_postgres::connect(&url, NoTls).await?;
        let driver = tokio::spawn(connection);
        db.batch_execute("SET search_path TO pg_temp").await?;
        for schema in [USAGE_SCHEMA_SQL, SCHEMA_SQL, SCHEMA_SQL] {
            db.batch_execute(&schema.replace("CREATE TABLE", "CREATE TEMP TABLE"))
                .await?;
        }
        // The test has no permanent tables on its search path. Check that
        // all four relations resolve to this connection's temporary schema.
        let tables: i64 = db
            .query_one(
                "SELECT count(*) FROM pg_class WHERE relnamespace = pg_my_temp_schema()
             AND relpersistence = 't' AND relname IN
                ('llm_usage', 'usage_limits', 'usage_limit_operations', 'usage_access_revision')",
                &[],
            )
            .await?
            .get(0);
        assert_eq!(tables, 4);
        let charge = UsageCharge {
            tenant_id: TENANT.into(),
            verified: true,
        };
        let remove = request("remove_usage_limit", json!({"operation_id":"remove"}));
        assert!(!can_release_absent_tenant(&db, &remove).await.unwrap());
        let empty = balance(&db).await;
        assert!(empty["limit_tokens"].is_null());
        assert!(empty["available_tokens"].is_null());
        assert_eq!(empty["blocked"], false);
        assert_eq!(empty["revision"], 0);
        assert!(snapshot(&db).await?.limited.is_empty());

        let set = request(
            "set_usage_limit",
            json!({"operation_id":"set", "limit_tokens":10}),
        );
        let (opened, changed) = command(&db, &set).await.unwrap();
        assert!(changed);
        assert_eq!(opened["revision"], 1);
        assert_eq!(opened["available_tokens"], 10);
        // Fixed instants keep the history tests independent of the speed of the run.
        db.batch_execute("UPDATE usage_limit_operations SET applied_at = '2000-01-01T00:00:00Z'")
            .await?;
        let at = "2000-01-01T00:00:00Z";
        let node = "AI.sales@worker1";
        let before = call(
            "before",
            node,
            TenantSource::Node,
            "1999-12-31T23:59:59.999Z",
        );
        assert!(record_call(&db, &before, &charge).await?.inserted);
        for (producer, source) in [
            ("SY.cognition@worker1", TenantSource::Agent),
            ("SY.cognition@motherbee", TenantSource::Writer),
            ("SY.frontdesk.gov@motherbee", TenantSource::Case),
        ] {
            let infra = call(producer, producer, source, at);
            let outcome = record_call(&db, &infra, &charge).await?;
            assert!(outcome.inserted && !outcome.access_changed);
        }
        let claim = call("claim", node, TenantSource::Node, at);
        let unverified = decide_usage_tenant(&claim, true, |_| Ok(None))?;
        assert!(!unverified.verified);
        let outcome = record_call(&db, &claim, &unverified).await?;
        assert!(outcome.inserted && !outcome.access_changed);
        let saved = db
            .query_one(
                "SELECT tenant_id, verified FROM llm_usage WHERE record_id = 'claim'",
                &[],
            )
            .await?;
        assert_eq!(saved.get::<_, String>(0), TENANT);
        assert!(!saved.get::<_, bool>(1));
        assert_eq!(balance(&db).await["used_tokens"], 0);
        let mut paid = call("charged", node, TenantSource::Node, at);
        let outcome = record_call(&db, &paid, &charge).await?;
        assert!(outcome.inserted && outcome.access_changed);
        let state = snapshot(&db).await?;
        assert_eq!(state.revision, 2);
        assert_eq!(state.limited.get(TENANT), Some(&true));
        assert!(!record_call(&db, &paid, &charge).await?.inserted);
        paid.provider_response_id = None;
        assert!(!record_call(&db, &paid, &charge).await?.inserted);
        paid.provider_response_id = Some("provider-charged".into());
        paid.record_id = "again".into();
        assert!(!record_call(&db, &paid, &charge).await?.inserted);
        let blocked = balance(&db).await;
        assert_eq!(blocked["used_tokens"], 10);
        assert_eq!(blocked["available_tokens"], 0);
        assert_eq!(blocked["blocked"], true);
        let count: i64 = db
            .query_one("SELECT count(*) FROM llm_usage", &[])
            .await?
            .get(0);
        assert_eq!(count, 6);

        let credit = request("reset_usage", json!({"operation_id":"add", "tokens":10}));
        let (a, b) = tokio::join!(command(&db, &credit), command(&db, &credit));
        let (a, first_changed) = a.unwrap();
        let (b, second_changed) = b.unwrap();
        assert_ne!(a["replayed"], b["replayed"]);
        assert_ne!(first_changed, second_changed);
        assert_eq!(balance(&db).await["limit_tokens"], 20);
        let conflict = request("reset_usage", json!({"operation_id":"add", "tokens":11}));
        assert_eq!(
            command(&db, &conflict).await.unwrap_err().0,
            "OPERATION_CONFLICT"
        );
        let conflict = request(
            "set_usage_limit",
            json!({"operation_id":"add", "limit_tokens":10}),
        );
        assert_eq!(
            command(&db, &conflict).await.unwrap_err().0,
            "OPERATION_CONFLICT"
        );

        let mut foreign = credit.clone();
        foreign.tenant_id = OTHER.into();
        assert_eq!(command(&db, &foreign).await.unwrap().0["limit_tokens"], 10);
        let more = request("reset_usage", json!({"operation_id":"more", "tokens":3}));
        let extra = request("reset_usage", json!({"operation_id":"extra", "tokens":4}));
        let (a, b) = tokio::join!(command(&db, &more), command(&db, &extra));
        assert!(!a.unwrap().1 && !b.unwrap().1);
        assert_eq!(balance(&db).await["limit_tokens"], 27);
        let huge = request(
            "reset_usage",
            json!({"operation_id":"overflow", "tokens":i64::MAX}),
        );
        assert_eq!(command(&db, &huge).await.unwrap_err().0, "INVALID_REQUEST");
        assert_eq!(balance(&db).await["limit_tokens"], 27);
        let zero = request(
            "set_usage_limit",
            json!({"operation_id":"overflow", "limit_tokens":0}),
        );
        let (stopped, changed) = command(&db, &zero).await.unwrap();
        assert!(changed);
        assert_eq!(stopped["blocked"], true);
        assert_eq!(stopped["used_tokens"], 10);
        let restore = request("reset_usage", json!({"operation_id":"restore", "tokens":2}));
        let (restored, changed) = command(&db, &restore).await.unwrap();
        assert!(changed);
        assert_eq!(restored["used_tokens"], 10);
        assert_eq!(restored["limit_tokens"], 12);
        assert_eq!(restored["available_tokens"], 2);
        assert!(can_release_absent_tenant(&db, &remove).await.unwrap());
        assert!(!can_release_absent_tenant(&db, &restore).await.unwrap());
        let (unlimited, changed) = command(&db, &remove).await.unwrap();
        assert!(changed && unlimited["limit_tokens"].is_null());
        assert!(can_release_absent_tenant(&db, &remove).await.unwrap());
        assert_eq!(command(&db, &remove).await.unwrap().0["replayed"], true);
        let another = request("remove_usage_limit", json!({"operation_id":"another"}));
        assert!(!can_release_absent_tenant(&db, &another).await.unwrap());
        assert_eq!(unlimited["used_tokens"], 10);
        assert!(!snapshot(&db).await?.limited.contains_key(TENANT));
        assert!(command(&db, &set).await.unwrap().0["limit_tokens"].is_null());
        // A delayed call from the limited stretch still counts, one made
        // while unlimited never does, even if it arrives after another top-up.
        let late = call("late", node, TenantSource::Node, at);
        assert!(record_call(&db, &late, &charge).await?.inserted);
        assert_eq!(balance(&db).await["used_tokens"], 20);
        db.batch_execute("UPDATE usage_limit_operations SET applied_at = '2001-01-01T00:00:00Z' WHERE operation_id <> 'set'").await?;
        let again = request("reset_usage", json!({"operation_id":"again", "tokens":9}));
        assert_eq!(command(&db, &again).await.unwrap().0["limit_tokens"], 29);
        let free = call("free", node, TenantSource::Node, "2001-01-01T00:00:00Z");
        assert!(record_call(&db, &free, &charge).await?.inserted);
        assert_eq!(balance(&db).await["available_tokens"], 9);
        let state = snapshot(&db).await?;
        assert_eq!(state.limited.get(TENANT), Some(&false));
        assert_eq!(state.limited.get(OTHER), Some(&false));
        drop(db);
        driver.await??;
        Ok(())
    }
}
