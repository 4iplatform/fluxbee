# Tenant AI credit (A-569)

Design and implementation on `coa/a-569`. The release and live checks are pending.
This replaces the calendar-based proposal in the original A-569 note. See also
[the Cloud contract](io-cloud-api.md#55-model-usage) and [usage records](reference/storage.md#63-llm_usage-llm-usage-0179).

## 1. One balance per tenant

Cloud decides when to grant credit, how many tokens to grant and whether to stop service.
It owns payments, prices, provider multipliers, trials, subscriptions, gifts and reminders.
Fluxbee has **no billing calendar**. It never renews, expires or clears the balance on a timer.
A missed payment or the end of a trial requires an explicit instruction from Cloud.

Storage keeps two nonnegative integers, the cumulative spend and an optional maximum.
A tenant with no maximum has unrestricted access. A limited tenant can start a model call
while `used_tokens < limit_tokens`. Report `max(0, limit_tokens - used_tokens)` as available.
Retain any overrun in the actual spend. A top-up grants its full amount even after an overrun.

| Command | Effect |
|---|---|
| `get_usage_limit` | Read the current figures and decision. Creates nothing. |
| `reset_usage` | **Add** the positive grant to available credit. Set the maximum to the greater of current maximum and cumulative spend, plus the grant. If unlimited, use spend plus the grant. |
| `set_usage_limit` | Replace the absolute maximum, keeping all spend. Zero blocks immediately at Storage. |
| `remove_usage_limit` | Return to unlimited use and keep the recorded spend. |

Cloud calls `reset_usage` to add credit. The running spend stays intact.
For example, granting 100, using 90 and granting 30 gives a maximum of 130, used 90,
available 40. Replaying that last grant leaves 40. If 45 tokens are then recorded, the
tenant is blocked at 135 used. A further grant of 20 gives a maximum of 155 and 20 available. If Cloud wants
a temporary stop while preserving the old ceiling, it must keep that ceiling for restoration.
After setting zero, the next load grants its full amount above recorded spend.

## 2. Who writes what

```text
Cloud  -> SY.cloud -> SY.admin@motherbee <- authorized operator
                           |
                           | USAGE_LIMIT
                           v
AI SDK -> storage.usage -> SY.storage@motherbee -> fluxbee_storage
                           |
                           | TNT_SET_AI_ACCESS
                           v
                      SY.identity@motherbee -> local identity SHM
                           |
                           | existing identity synchronization
                           v
                      SY.identity@worker -> local identity SHM
                                               |
                                               v
                                    AI SDK before each HTTP attempt
```

Cloud uses the existing relay with a single canonical non-root `tenant_id` on the envelope.
Admin independently checks the caller and parameters. The same four actions are available
to the operator on the motherbee. The executor and other mesh callers cannot write balances.
Storage accepts only a direct system request from the router-stamped `SY.admin@motherbee`.
Only Storage accesses the credit tables. The router continues to carry messages and has no
billing rules. Identity only distributes access decisions.

| Operator endpoint | Input |
|---|---|
| `GET /hives/motherbee/usage-limit?tenant_id=...` | One tenant |
| `POST /hives/motherbee/usage-limit/reset` | `tenant_id`, `operation_id`, `tokens` |
| `POST /hives/motherbee/usage-limit/set` | `tenant_id`, `operation_id`, `limit_tokens` |
| `POST /hives/motherbee/usage-limit/remove` | `tenant_id`, `operation_id` |

All writes require a caller-assigned `operation_id` unique within the tenant. Use a stable
identifier for the business operation and a separate transport request id. A retry with
the same operation and amount reads the current state with `replayed: true`. Reusing a key
with different input yields `OPERATION_CONFLICT`. Cloud and the operator should use distinct
prefixes. Send dependent changes in order and resolve an ambiguous write by replaying
its original id before issuing another. A new id means a new instruction.

## 3. Accounting in PostgreSQL

`SY.storage` adds three tables at startup. `usage_limits` holds the absolute maximum and
charged spend, `usage_limit_operations` stores the receipts and their order, and
`usage_access_revision` orders changes of access across all tenants. A write and its receipt
commit together. The result is Storage's committed decision. Replica application is asynchronous.

The existing `llm_usage` remains the detailed history, with its two deduplication keys
(`record_id` and provider response id). Its insert and debit are one statement on the
same writer connection. Only a newly inserted row can debit. This preserves the order of
the `stored_at` cursor for `get_usage`. The amount is the sum of uncached input, cache read,
cache write and output. Reasoning is already part of output. Rows without counts remain
visible as such. They cannot contribute a known amount.

Use the tenant attributed by Storage. Keep the records for all SY nodes, including
Cognition and Frontdesk, for cost analysis. The platform absorbs their costs.
Only verified non-system calls debit the balance. Storage matches both the tenant and
the ILK of the producer. If a name was reused, the old record cannot debit the new owner.
Mismatches and unresolved identity lookups remain in history as unverified. Cognition and
Frontdesk still obey the access decision of the tenant they are serving. Archi and the admin's own
platform work run under their explicit root account.

The initial rollout never charges old history. A call counts if a limit was in force
at the record's `ts` (provider response time). For delayed delivery Storage uses the last
applicable command, ordered by timestamp and operation ordinal. Time here orders events,
just as in `get_usage`. It cannot by itself change access. A late billable record still
adds to spend after a removal. Usage while unlimited stays in the detailed history only.

## 4. Publishing access

Storage reads a complete set of limited tenant ids and their blocked flags together with
a global revision and issuance time. It publishes at startup, on changes of decision and
every 10 seconds to repair missed updates. Multiple changes can share one publication.
A new maximum which leaves the same access state needs no immediate publication.
The snapshot must fit a single router frame. Storage reserves room for the envelope and
refuses a new limited tenant before recording a write that would exceed the bound.
The default identity capacity of 1,024 tenants fits. Deleting a tenant keeps its limit
for restoration. An explicit `remove_usage_limit` can release an existing slot even after
a purge. A retry of that removal remains valid. A missing tenant cannot receive new credit.

The primary accepts only Storage's own system message. The decision lives in memory,
separate from tenant status and editable settings. Identity is the sole writer of each
hive's identity region. It distributes the initial set with the full copy and subsequent
complete snapshots on the same ordered stream as identity changes. Older revisions and
conflicting copies are refused. Each reader sees a consistent set of flags and issuance
time under the identity seqlock. Neither a local heartbeat nor reconnection renews a grant.

The SHM keeps its existing layout. Tenant flags distinguish known, limited and blocked.
The six reserved bytes in the identity header carry the original issuance time as
little-endian epoch milliseconds. With no usable snapshot, a stale one (30 seconds),
or a local clock more than two seconds behind the timestamp, the SDK reports
`usage_unavailable`. This also covers formerly unlimited tenants since an isolated
worker could have missed their first limit. These intervals protect the local copy.
**No clock changes a credit amount.**

## 5. Before a call

Both OpenAI and Anthropic clients check access before creating a call guard, for each
attempt including retries, schema changes and tool turns. One local seqlock read checks
the node or subject of the work and the permission of the same tenant. Missing identity
cannot turn a caller into a root account. An exhausted tenant gets `usage_limit_reached`.
No provider request or abandoned usage record is generated on either refusal.

A direct chat receives a neutral fixed reply. Programs reading a response contract get
an error with a code, a safe reply and `retryable: false`. A tool may already have run.
The router's existing turn copy stays in place and no backlog is replayed on a load.
No node is suspended, no credential changes and no unrelated tenant loses access.

### What the balance can guarantee

The original SDK records usage asynchronously. Calls in flight and new attempts during
ingestion or replication lag can cross a limit. A worker can still have a fresh permission
while a usage record is queued, lost or waiting for identity verification. A-469 describes
one such loss. The freshness bound limits the lifetime of a stale decision, not the number
of tokens in those calls. This design provides no hard maximum on overrun. For that, the
caller would need confirmed admission and a durable accounting acknowledgement. Monitor
`usagelost`, SDK dropped records, the Storage inbox and publication failures before rollout.

## 6. Checks before activation

1. On the branch, run the repository CI, including the PostgreSQL ledger test. Verify
   deduplication, concurrent credits, debits, overflow, deferred delivery, zero and removal.
2. Release the shared SDK with its callers and core together. Verify both hives and the
   runtime versions before enabling limits. An older SDK cannot enforce a decision.
3. On a designated test tenant, verify initial unlimited status and the unaffected control
   tenant. Load, retry the same id, debit across two hives and compare the detailed rows
   with the charged balance. Verify system calls stay in history without reducing credit.
4. Exhaust the test balance. Verify no new requests after each SDK observes the block,
   including tools and cognition. Reload the same tenant and confirm recovery without
   restarting a process. Verify no credential or node state changes.
5. Check lost replies, a repeat after another command, Storage and Identity restarts,
   delayed records and a disconnected worker. Observe refusal on stale state and recovery
   from a complete snapshot. Measure propagation delay and overrun on simultaneous calls.
6. Keep production activation separate from CI. Record the actual checks, release and
   deployment in the project logbook when integrated.

## 7. Database recovery

Keep `llm_usage`, the balance tables, the operation receipts and sequence, and the
access revision together in backups. Reconcile any missing records and grants with
Cloud before resuming calls after a restore. Use the original operation ids. An older
Storage binary can write usage without debiting credit, so reconcile that interval too.

Identity rejects a lower revision. If the database was rewound, keep AI calls paused
and restart the primary and replica Identity services through the usual release procedure
after reconciling the database. Confirm a fresh matching snapshot on every hive before
resuming. Waiting for a clock tick cannot repair a revision mismatch.
