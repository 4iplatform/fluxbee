package node

import (
	"context"
	"database/sql"
	"path/filepath"
	"testing"
	"time"

	_ "modernc.org/sqlite"
)

// WF-TEST-5 (internal event queue migration item).
//
// Validates that upgrading a database from schema v1 (no `wf_internal_events`
// table) to the current `wfSchemaVersion` adds the queue table and its index
// without touching pre-existing rows, and that after the migration the
// internal-event CRUD path works against rows enqueued for instances created
// before the migration.
//
// Builds a v1 DB by hand (only the tables that existed in v1), seeds an
// instance row, then calls `ensureWFSchema` to drive the migration in
// production code.
func TestEnsureWFSchemaMigratesV1ToCurrentAddsInternalEventQueue(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "wf-legacy.db")
	db, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatalf("open legacy db: %v", err)
	}
	t.Cleanup(func() { _ = db.Close() })

	// --- Build the v1 schema manually (no wf_internal_events). ---
	v1Stmts := []string{
		`CREATE TABLE wf_definitions (
    workflow_type  TEXT PRIMARY KEY,
    definition_json TEXT NOT NULL,
    hash           TEXT NOT NULL,
    loaded_at_ms   INTEGER NOT NULL
);`,
		`CREATE TABLE wf_instances (
    instance_id       TEXT PRIMARY KEY,
    workflow_type     TEXT NOT NULL,
    status            TEXT NOT NULL DEFAULT 'running'
                      CHECK(status IN ('running','cancelling','completed','cancelled','failed')),
    current_state     TEXT NOT NULL,
    input_json        TEXT NOT NULL DEFAULT '{}',
    state_json        TEXT NOT NULL DEFAULT '{}',
    current_trace_id  TEXT NOT NULL DEFAULT '',
    created_at_ms     INTEGER NOT NULL,
    updated_at_ms     INTEGER NOT NULL,
    terminated_at_ms  INTEGER
);`,
		`CREATE TABLE wf_instance_log (
    log_id      INTEGER PRIMARY KEY AUTOINCREMENT,
    instance_id TEXT NOT NULL,
    logged_at_ms INTEGER NOT NULL,
    action_type  TEXT NOT NULL,
    summary      TEXT NOT NULL,
    ok           INTEGER NOT NULL DEFAULT 1,
    error_detail TEXT NOT NULL DEFAULT ''
);`,
		`CREATE TABLE wf_instance_timers (
    instance_id    TEXT NOT NULL,
    timer_key      TEXT NOT NULL,
    scheduled_at_ms INTEGER NOT NULL,
    fire_at_ms     INTEGER NOT NULL,
    PRIMARY KEY (instance_id, timer_key)
);`,
		`PRAGMA user_version=1;`,
	}
	for _, stmt := range v1Stmts {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatalf("v1 schema stmt failed: %v\n%s", err, stmt)
		}
	}

	// Seed a v1 instance row that must survive the migration.
	now := time.Now().UnixMilli()
	if _, err := db.Exec(`
INSERT INTO wf_instances
    (instance_id, workflow_type, status, current_state, input_json, state_json, current_trace_id, created_at_ms, updated_at_ms)
VALUES (?, ?, 'running', 'start', '{}', '{}', '', ?, ?);`,
		"legacy-instance-1", "wf.invoice", now, now); err != nil {
		t.Fatalf("seed legacy instance: %v", err)
	}

	// Sanity: the queue table must not exist yet in v1.
	if exists := tableExists(t, db, "wf_internal_events"); exists {
		t.Fatalf("v1 fixture leaked wf_internal_events — fixture is wrong")
	}

	// --- Drive the migration. ---
	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("ensureWFSchema: %v", err)
	}

	// Post-migration assertions.
	var version int
	if err := db.QueryRow(`PRAGMA user_version;`).Scan(&version); err != nil {
		t.Fatalf("read user_version: %v", err)
	}
	if version != wfSchemaVersion {
		t.Fatalf("expected user_version=%d after migration, got %d", wfSchemaVersion, version)
	}

	// Queue table and its index must now exist.
	if !tableExists(t, db, "wf_internal_events") {
		t.Fatalf("migration did not create wf_internal_events")
	}
	for _, table := range []string{"wf_internal_events", "wf_inbound_events"} {
		if !columnExists(t, db, table, "attempts") {
			t.Fatalf("%s counts its replays (attempts)", table)
		}
	}
	if !columnExists(t, db, "wf_instances", "thread_id") || !tableExists(t, db, "wf_kept_messages") {
		t.Fatal("an instance keeps its thread and its kept messages (v4)")
	}
	if !indexExists(t, db, "idx_wfie_instance") {
		t.Fatalf("migration did not create idx_wfie_instance")
	}

	// Pre-migration data must be intact.
	var preserved string
	if err := db.QueryRow(`SELECT workflow_type FROM wf_instances WHERE instance_id = ?`,
		"legacy-instance-1").Scan(&preserved); err != nil {
		t.Fatalf("read preserved legacy instance: %v", err)
	}
	if preserved != "wf.invoice" {
		t.Fatalf("expected legacy instance to survive migration, got workflow_type=%q", preserved)
	}

	// After migration, the queue CRUD must work for the pre-existing instance.
	store := &Store{db: db}
	ctx := context.Background()
	enqueueAt := time.Now().UnixMilli()
	events := []InternalEventRow{
		{
			InstanceID:  "legacy-instance-1",
			MsgType:     "internal",
			MsgName:     "post_migration",
			PayloadJSON: `{"reason":"check_migration_path"}`,
			TraceID:     "trace-post-migration",
			CreatedAtMS: enqueueAt,
		},
	}
	if err := store.EnqueueInternalEvents(ctx, events); err != nil {
		t.Fatalf("EnqueueInternalEvents on legacy instance failed: %v", err)
	}
	listed, err := store.ListInternalEvents(ctx, "legacy-instance-1")
	if err != nil {
		t.Fatalf("ListInternalEvents: %v", err)
	}
	if len(listed) != 1 {
		t.Fatalf("expected 1 queued event after migration, got %d (%+v)", len(listed), listed)
	}
	if listed[0].MsgName != "post_migration" {
		t.Fatalf("unexpected event content: %+v", listed[0])
	}

	// Idempotent re-migration is a no-op.
	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("idempotent re-migration failed: %v", err)
	}
	listed, err = store.ListInternalEvents(ctx, "legacy-instance-1")
	if err != nil {
		t.Fatalf("ListInternalEvents after re-migration: %v", err)
	}
	if len(listed) != 1 {
		t.Fatalf("re-migration must not drop queued events, got %d", len(listed))
	}
}

// WF-TEST-6 (crash mid-consumption transition item).
//
// Validates the recovery contract from spec §11.4 / wf_v1_tasks WF-TEST-6:
// when the runtime begins a consumption transition (picks an internal event,
// computes new state and possibly enqueues new events) but crashes BEFORE
// `CommitInstanceMutation` runs, the on-disk state must still be the
// pre-transition state — instance row untouched, queued event still present,
// no spurious new events inserted. The transition can then be retried on
// restart.
//
// We simulate the crash by:
//  1. Persisting the store to a file path (not `:memory:`)
//  2. Picking the event with `GetNextInternalEvent` (no DB write)
//  3. Computing the next instance row + planned mutation in-memory
//  4. NOT calling `CommitInstanceMutation` — closing the store as if the
//     process died
//  5. Reopening the store and asserting the pre-commit invariants
//  6. Retrying the commit with the same mutation and verifying it succeeds
//     exactly once.
func TestCrashDuringConsumptionTransitionLeavesQueueAndInstanceInPreCommitState(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "wf-crash.db")

	store, err := OpenStore(dbPath)
	if err != nil {
		t.Fatalf("OpenStore: %v", err)
	}
	ctx := context.Background()

	inst := WFInstanceRow{
		InstanceID:     "wfi:crash",
		WorkflowType:   "invoice",
		Status:         "running",
		CurrentState:   "collecting_data",
		InputJSON:      `{}`,
		StateJSON:      `{"step":1}`,
		CurrentTraceID: "",
		CreatedAtMS:    1_000,
		UpdatedAtMS:    1_000,
	}
	if err := store.CreateInstance(ctx, inst); err != nil {
		t.Fatalf("CreateInstance: %v", err)
	}
	if err := store.EnqueueInternalEvents(ctx, []InternalEventRow{{
		InstanceID:  inst.InstanceID,
		MsgType:     "internal",
		MsgName:     "EV1",
		PayloadJSON: `{"value":"trigger"}`,
		TraceID:     "trace-ev1",
		CreatedAtMS: 1_500,
	}}); err != nil {
		t.Fatalf("EnqueueInternalEvents: %v", err)
	}

	// Begin a consumption transition: pick the event but do NOT commit yet.
	picked, ok, err := store.GetNextInternalEvent(ctx, inst.InstanceID)
	if err != nil {
		t.Fatalf("GetNextInternalEvent: %v", err)
	}
	if !ok {
		t.Fatalf("expected a queued event to be available")
	}
	if picked.MsgName != "EV1" {
		t.Fatalf("expected EV1, got %+v", picked)
	}

	// In-memory representation of the new instance + planned mutation
	// (state changes the runtime would compute but hasn't committed).
	plannedInst := inst
	plannedInst.CurrentState = "validated"
	plannedInst.StateJSON = `{"step":2}`
	plannedInst.CurrentTraceID = picked.TraceID
	plannedInst.UpdatedAtMS = 2_000
	plannedMutation := InstanceCommitMutation{
		ConsumedInternalEventID: &picked.EventID,
		EnqueueInternalEvents: []InternalEventRow{{
			InstanceID:  inst.InstanceID,
			MsgType:     "internal",
			MsgName:     "EV2",
			PayloadJSON: `{"value":"derived_from_ev1"}`,
			TraceID:     "trace-ev2",
			CreatedAtMS: 2_000,
		}},
	}

	// --- "Crash" before commit. ---
	if err := store.Close(); err != nil {
		t.Fatalf("close store (simulated crash): %v", err)
	}

	// --- Reopen the store after restart. ---
	store, err = OpenStore(dbPath)
	if err != nil {
		t.Fatalf("reopen store after crash: %v", err)
	}
	t.Cleanup(func() { _ = store.Close() })

	// Invariant 1: the instance row must be in its pre-commit state.
	gotInst, err := store.GetInstance(ctx, inst.InstanceID)
	if err != nil {
		t.Fatalf("GetInstance after restart: %v", err)
	}
	if gotInst.CurrentState != "collecting_data" {
		t.Fatalf("expected pre-commit state collecting_data, got %q", gotInst.CurrentState)
	}
	if gotInst.StateJSON != `{"step":1}` {
		t.Fatalf("expected pre-commit state_json, got %q", gotInst.StateJSON)
	}
	if gotInst.CurrentTraceID != "" {
		t.Fatalf("expected empty current_trace_id pre-commit, got %q", gotInst.CurrentTraceID)
	}
	if gotInst.UpdatedAtMS != 1_000 {
		t.Fatalf("expected pre-commit updated_at_ms=1000, got %d", gotInst.UpdatedAtMS)
	}

	// Invariant 2: the queued event must still be present (NOT consumed),
	// and no spurious EV2 must have been inserted.
	pending, err := store.ListInternalEvents(ctx, inst.InstanceID)
	if err != nil {
		t.Fatalf("ListInternalEvents after restart: %v", err)
	}
	if len(pending) != 1 {
		t.Fatalf("expected exactly 1 queued event (EV1) after crash, got %d: %+v", len(pending), pending)
	}
	if pending[0].MsgName != "EV1" {
		t.Fatalf("expected EV1 to remain queued, got %+v", pending[0])
	}
	if pending[0].EventID != picked.EventID {
		t.Fatalf("expected EV1 event_id to be stable across restart; got %d, want %d", pending[0].EventID, picked.EventID)
	}

	// Invariant 3: GetNextInternalEvent on restart returns the same EV1, so
	// the transition is retriable from the same starting point.
	repicked, ok, err := store.GetNextInternalEvent(ctx, inst.InstanceID)
	if err != nil {
		t.Fatalf("GetNextInternalEvent post-restart: %v", err)
	}
	if !ok || repicked.EventID != picked.EventID {
		t.Fatalf("expected EV1 to be re-picked on restart, got ok=%v event=%+v", ok, repicked)
	}

	// Retry the commit with the same mutation — recovery completes the
	// transition exactly once.
	if err := store.CommitInstanceMutation(ctx, plannedInst, plannedMutation); err != nil {
		t.Fatalf("CommitInstanceMutation on retry: %v", err)
	}

	finalInst, err := store.GetInstance(ctx, inst.InstanceID)
	if err != nil {
		t.Fatalf("GetInstance after retry commit: %v", err)
	}
	if finalInst.CurrentState != "validated" {
		t.Fatalf("expected post-commit state validated, got %q", finalInst.CurrentState)
	}
	if finalInst.CurrentTraceID != picked.TraceID {
		t.Fatalf("expected committed trace_id=%q, got %q", picked.TraceID, finalInst.CurrentTraceID)
	}
	finalPending, err := store.ListInternalEvents(ctx, inst.InstanceID)
	if err != nil {
		t.Fatalf("ListInternalEvents post-commit: %v", err)
	}
	if len(finalPending) != 1 || finalPending[0].MsgName != "EV2" {
		t.Fatalf("expected exactly EV2 queued after commit, got %+v", finalPending)
	}
}

func tableExists(t *testing.T, db *sql.DB, name string) bool {
	t.Helper()
	var found string
	err := db.QueryRow(`SELECT name FROM sqlite_master WHERE type='table' AND name = ?;`, name).Scan(&found)
	if err == sql.ErrNoRows {
		return false
	}
	if err != nil {
		t.Fatalf("inspect sqlite_master for table %q: %v", name, err)
	}
	return found == name
}

func columnExists(t *testing.T, db *sql.DB, table, column string) bool {
	t.Helper()
	var found int
	if err := db.QueryRow(`SELECT count(*) FROM pragma_table_info(?) WHERE name = ?;`, table, column).Scan(&found); err != nil {
		t.Fatalf("inspect the columns of %s: %v", table, err)
	}
	return found == 1
}

func indexExists(t *testing.T, db *sql.DB, name string) bool {
	t.Helper()
	var found string
	err := db.QueryRow(`SELECT name FROM sqlite_master WHERE type='index' AND name = ?;`, name).Scan(&found)
	if err == sql.ErrNoRows {
		return false
	}
	if err != nil {
		t.Fatalf("inspect sqlite_master for index %q: %v", name, err)
	}
	return found == name
}

// 0.1.90 (schema v3): a v2 store's definitions, one per workflow type, are kept by their hash, and
// each running instance records the hash of the definition it ran on (the one the engine stored
// last, onto which it moved every instance at each start); the inbound journal is added.
func TestEnsureWFSchemaMigratesV2ToDefinitionsByHash(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "wf-v2.db")
	db, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	v2Stmts := []string{
		`CREATE TABLE wf_definitions (workflow_type TEXT PRIMARY KEY, definition_json TEXT NOT NULL, hash TEXT NOT NULL, loaded_at_ms INTEGER NOT NULL);`,
		`CREATE TABLE wf_instances (
    instance_id TEXT PRIMARY KEY, workflow_type TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'running' CHECK(status IN ('running','cancelling','completed','cancelled','failed')),
    current_state TEXT NOT NULL, input_json TEXT NOT NULL DEFAULT '{}', state_json TEXT NOT NULL DEFAULT '{}',
    current_trace_id TEXT NOT NULL DEFAULT '', created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL,
    terminated_at_ms INTEGER);`,
		`CREATE TABLE wf_instance_log (log_id INTEGER PRIMARY KEY AUTOINCREMENT, instance_id TEXT NOT NULL, logged_at_ms INTEGER NOT NULL, action_type TEXT NOT NULL, summary TEXT NOT NULL, ok INTEGER NOT NULL DEFAULT 1, error_detail TEXT NOT NULL DEFAULT '');`,
		`CREATE TABLE wf_instance_timers (instance_id TEXT NOT NULL, timer_key TEXT NOT NULL, scheduled_at_ms INTEGER NOT NULL, fire_at_ms INTEGER NOT NULL, PRIMARY KEY (instance_id, timer_key));`,
		`CREATE TABLE wf_internal_events (event_id INTEGER PRIMARY KEY AUTOINCREMENT, instance_id TEXT NOT NULL, msg_type TEXT NOT NULL, msg_name TEXT NOT NULL, payload_json TEXT NOT NULL, trace_id TEXT NOT NULL, created_at_ms INTEGER NOT NULL);`,
		`INSERT INTO wf_definitions VALUES ('invoice', '{"workflow_type":"invoice"}', 'hash-invoice', 5);`,
		`INSERT INTO wf_instances (instance_id, workflow_type, status, current_state, created_at_ms, updated_at_ms)
VALUES ('wfi:running', 'invoice', 'running', 's', 1, 1), ('wfi:done', 'invoice', 'completed', 'd', 1, 1), ('wfi:orphan', 'gone', 'running', 's', 1, 1);`,
		`INSERT INTO wf_internal_events (instance_id, msg_type, msg_name, payload_json, trace_id, created_at_ms)
VALUES ('wfi:running', 'user', 'NEXT', '{}', 'trace-left', 1);`,
		`PRAGMA user_version=2;`,
	}
	for _, stmt := range v2Stmts {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatalf("v2 fixture: %v\n%s", err, stmt)
		}
	}

	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("ensureWFSchema: %v", err)
	}
	store := &Store{db: db}
	ctx := context.Background()
	if def, ok, err := store.GetDefinition(ctx, "hash-invoice"); err != nil || !ok || def.WorkflowType != "invoice" || def.LoadedAtMS != 5 {
		t.Fatalf("the definition is kept by its hash: %+v %v %v", def, ok, err)
	}
	for id, hash := range map[string]string{"wfi:running": "hash-invoice", "wfi:done": "", "wfi:orphan": ""} {
		row, err := store.GetInstance(ctx, id)
		if err != nil || row.DefinitionHash != hash || row.ThreadID != id {
			t.Fatalf("%s: definition_hash %q (want %q), thread %q (%v)", id, row.DefinitionHash, hash, row.ThreadID, err)
		}
	}
	if !tableExists(t, db, "wf_inbound_events") || tableExists(t, db, "wf_definitions_by_type") || !indexExists(t, db, "idx_wfi_definition") ||
		!tableExists(t, db, "wf_kept_messages") || !indexExists(t, db, "idx_wfi_thread") {
		t.Fatal("v3 and v4 tables")
	}
	// The queue a v2 store left keeps its event, which has run at no start yet.
	if events, err := store.ListAllInternalEvents(ctx); err != nil || len(events) != 1 || events[0].MsgName != "NEXT" || events[0].Attempts != 0 {
		t.Fatalf("the internal event left queued: %+v %v", events, err)
	}
	var version int
	if err := db.QueryRow(`PRAGMA user_version;`).Scan(&version); err != nil || version != wfSchemaVersion {
		t.Fatalf("user_version = %d, %v", version, err)
	}
	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("a second run is a no-op: %v", err)
	}
}

// 0.1.91 (schema v4, wf-orchestration-v1 §5.2.1, item 11): each instance of a v3 store keeps its
// thread, its own id, which is what its sends carried, indexed; the messages an instance keeps get
// their table. What the v3 store held stays as it was.
func TestEnsureWFSchemaMigratesV3ToThreads(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "wf-v3.db")
	db, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	v3Stmts := []string{
		`CREATE TABLE wf_definitions (hash TEXT PRIMARY KEY, workflow_type TEXT NOT NULL, definition_json TEXT NOT NULL, loaded_at_ms INTEGER NOT NULL);`,
		`CREATE TABLE wf_instances (
    instance_id TEXT PRIMARY KEY, workflow_type TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'running' CHECK(status IN ('running','cancelling','completed','cancelled','failed')),
    current_state TEXT NOT NULL, input_json TEXT NOT NULL DEFAULT '{}', state_json TEXT NOT NULL DEFAULT '{}',
    current_trace_id TEXT NOT NULL DEFAULT '', created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL,
    terminated_at_ms INTEGER, definition_hash TEXT NOT NULL DEFAULT '');`,
		`CREATE INDEX idx_wfi_status ON wf_instances(status);`,
		`CREATE INDEX idx_wfi_created ON wf_instances(created_at_ms);`,
		`CREATE INDEX idx_wfi_definition ON wf_instances(definition_hash);`,
		`CREATE TABLE wf_instance_log (log_id INTEGER PRIMARY KEY AUTOINCREMENT, instance_id TEXT NOT NULL, logged_at_ms INTEGER NOT NULL, action_type TEXT NOT NULL, summary TEXT NOT NULL, ok INTEGER NOT NULL DEFAULT 1, error_detail TEXT NOT NULL DEFAULT '');`,
		`CREATE TABLE wf_instance_timers (instance_id TEXT NOT NULL, timer_key TEXT NOT NULL, scheduled_at_ms INTEGER NOT NULL, fire_at_ms INTEGER NOT NULL, PRIMARY KEY (instance_id, timer_key));`,
		`CREATE TABLE wf_internal_events (event_id INTEGER PRIMARY KEY AUTOINCREMENT, instance_id TEXT NOT NULL, msg_type TEXT NOT NULL, msg_name TEXT NOT NULL, payload_json TEXT NOT NULL, trace_id TEXT NOT NULL, created_at_ms INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0);`,
		`CREATE TABLE wf_inbound_events (event_id INTEGER PRIMARY KEY AUTOINCREMENT, instance_id TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('create','event')), message_json TEXT NOT NULL, received_at_ms INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0);`,
		`INSERT INTO wf_definitions VALUES ('hash-asking', 'asking', '{}', 5);`,
		`INSERT INTO wf_instances (instance_id, workflow_type, status, current_state, state_json, created_at_ms, updated_at_ms, definition_hash)
VALUES ('wfi:running', 'asking', 'running', 'asking', '{"n":1}', 1, 1, 'hash-asking'), ('wfi:done', 'asking', 'completed', 'answered', '{}', 1, 2, 'hash-asking');`,
		`INSERT INTO wf_inbound_events (instance_id, kind, message_json, received_at_ms) VALUES ('wfi:running', 'event', '{}', 3);`,
		`PRAGMA user_version=3;`,
	}
	for _, stmt := range v3Stmts {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatalf("v3 fixture: %v\n%s", err, stmt)
		}
	}

	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("ensureWFSchema: %v", err)
	}
	store := &Store{db: db}
	ctx := context.Background()
	for _, id := range []string{"wfi:running", "wfi:done"} {
		row, err := store.GetInstance(ctx, id)
		if err != nil || row.ThreadID != id || row.DefinitionHash != "hash-asking" {
			t.Fatalf("%s takes its own id as its thread: %+v %v", id, row, err)
		}
	}
	if row, _ := store.GetInstance(ctx, "wfi:running"); row.StateJSON != `{"n":1}` || row.Status != "running" {
		t.Fatalf("the instance stays as it was: %+v", row)
	}
	if events, err := store.ListInboundEvents(ctx); err != nil || len(events) != 1 {
		t.Fatalf("the journal stays: %+v %v", events, err)
	}
	if !indexExists(t, db, "idx_wfi_thread") || !tableExists(t, db, "wf_kept_messages") {
		t.Fatal("v4 tables")
	}
	var version int
	if err := db.QueryRow(`PRAGMA user_version;`).Scan(&version); err != nil || version != wfSchemaVersion {
		t.Fatalf("user_version = %d, %v", version, err)
	}

	// The migrated store keeps an instance's messages, and drops them when it ends.
	running, _ := store.GetInstance(ctx, "wfi:running")
	keep := InstanceCommitMutation{KeepMessages: []KeptMessageRow{{InstanceID: "wfi:running", Name: "customer", MessageJSON: `{"payload":{"x":1}}`, KeptAtMS: 4}}}
	if err := store.CommitInstanceMutation(ctx, running, keep); err != nil {
		t.Fatal(err)
	}
	if kept, err := store.ListKeptMessages(ctx, "wfi:running"); err != nil || len(kept) != 1 || kept[0].Name != "customer" {
		t.Fatalf("kept: %+v %v", kept, err)
	}
	running.Status, running.TerminatedAtMS = "completed", newNullInt64(5)
	if err := store.CommitInstanceMutation(ctx, running, InstanceCommitMutation{DropKeptMessages: true}); err != nil {
		t.Fatal(err)
	}
	if kept, _ := store.ListKeptMessages(ctx, "wfi:running"); len(kept) != 0 {
		t.Fatalf("dropped when it ends: %+v", kept)
	}
	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("a second run is a no-op: %v", err)
	}
}

// Case 5 (schema v6, wf-orchestration-v1 §5.5.1): each instance of a v5 store keeps the IO node its
// person wrote from, empty for an instance of before, and what the v5 store held stays as it was.
func TestEnsureWFSchemaMigratesV5ToPersonIO(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "wf-v5.db")
	db, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	for _, stmt := range []string{
		`CREATE TABLE wf_instances (
    instance_id TEXT PRIMARY KEY, workflow_type TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'running' CHECK(status IN ('running','completed','cancelled','failed')),
    current_state TEXT NOT NULL, input_json TEXT NOT NULL DEFAULT '{}', state_json TEXT NOT NULL DEFAULT '{}',
    current_trace_id TEXT NOT NULL DEFAULT '', created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL,
    terminated_at_ms INTEGER, definition_hash TEXT NOT NULL DEFAULT '', thread_id TEXT NOT NULL DEFAULT '',
    person_ilk TEXT NOT NULL DEFAULT '', person_ich TEXT NOT NULL DEFAULT '');`,
		`INSERT INTO wf_instances (instance_id, workflow_type, status, current_state, created_at_ms, updated_at_ms, definition_hash, thread_id, person_ilk, person_ich)
VALUES ('wfi:running', 'asking', 'running', 'asking', 1, 2, 'hash-asking', 'conv-1', 'ilk:person', 'ich:api:1'),
       ('wfi:by-address', 'asking', 'running', 'asking', 1, 2, 'hash-asking', 'conv-2', 'ilk:ana', 'email://ana@acme.example');`,
		`PRAGMA user_version=5;`,
	} {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatalf("v5 fixture: %v\n%s", err, stmt)
		}
	}

	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("ensureWFSchema: %v", err)
	}
	store := &Store{db: db}
	ctx := context.Background()
	row, err := store.GetInstance(ctx, "wfi:running")
	if err != nil || row.Status != "running" || row.ThreadID != "conv-1" || row.PersonILK != "ilk:person" || row.ICH != "ich:api:1" || row.PersonIO != "" {
		t.Fatalf("a v5 instance keeps its person, with no IO node: %+v %v", row, err)
	}
	// Schema v10 (docs/ich-and-identifiers-v1.md §9, §11.3): the ICH kept is the connection's, under
	// its own name; one of the shape before, an address, is dropped and not carried over.
	if byAddress, err := store.GetInstance(ctx, "wfi:by-address"); err != nil || byAddress.PersonILK != "ilk:ana" || byAddress.ICH != "" {
		t.Fatalf("an ICH that named an address is dropped: %+v %v", byAddress, err)
	}
	row.PersonIO = "IO.api.sales@motherbee"
	if err := store.CommitInstanceMutation(ctx, row, InstanceCommitMutation{}); err != nil {
		t.Fatal(err)
	}
	if again, err := store.GetInstance(ctx, "wfi:running"); err != nil || again.PersonIO != "IO.api.sales@motherbee" {
		t.Fatalf("the migrated store keeps an instance's person's IO node: %+v %v", again, err)
	}
	var version int
	if err := db.QueryRow(`PRAGMA user_version;`).Scan(&version); err != nil || version != wfSchemaVersion {
		t.Fatalf("user_version = %d, %v", version, err)
	}
	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("a second run is a no-op: %v", err)
	}
}

// FINDINGS A-254 (schema v7): each timer of a v6 index keeps why SY.timer did not take it, none for
// a timer of before, which the start's reconcile settles; its times stay as they were, and the
// migrated index marks a refused timer and finds it due.
func TestEnsureWFSchemaMigratesV6ToTimerRefusals(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "wf-v6.db")
	db, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	for _, stmt := range []string{
		`CREATE TABLE wf_instance_timers (instance_id TEXT NOT NULL, timer_key TEXT NOT NULL, scheduled_at_ms INTEGER NOT NULL, fire_at_ms INTEGER NOT NULL, PRIMARY KEY (instance_id, timer_key));`,
		`INSERT INTO wf_instance_timers VALUES ('wfi:running', 'timeout', 10, 600000);`,
		`PRAGMA user_version=6;`,
	} {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatalf("v6 fixture: %v\n%s", err, stmt)
		}
	}

	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("ensureWFSchema: %v", err)
	}
	store := &Store{db: db}
	ctx := context.Background()
	row, ok, err := store.GetTimerForInstance(ctx, "wfi:running", "timeout")
	if err != nil || !ok || row.ScheduledAtMS != 10 || row.FireAtMS != 600000 || row.Refusal != "" || row.Resends != 0 || row.ResendAtMS != 0 {
		t.Fatalf("a v6 timer keeps its times, with no refusal: %+v %v %v", row, ok, err)
	}
	if !indexExists(t, db, "idx_wft_resend") {
		t.Fatal("the refused timers' index is created")
	}
	if err := store.RefuseTimer(ctx, "wfi:running", "timeout", "TIMER_SCHEDULE: the router answered UNREACHABLE reason=NODE_NOT_FOUND", 5000); err != nil {
		t.Fatal(err)
	}
	if due, err := store.RefusedTimersDue(ctx, 5000, 10); err != nil || len(due) != 1 || due[0].Refusal == "" || due[0].ResendAtMS != 5000 {
		t.Fatalf("the migrated index keeps a refusal: %+v %v", due, err)
	}
	var version int
	if err := db.QueryRow(`PRAGMA user_version;`).Scan(&version); err != nil || version != wfSchemaVersion {
		t.Fatalf("user_version = %d, %v", version, err)
	}
	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("a second run is a no-op: %v", err)
	}
}

// A capability's door (schema v8, wf-orchestration-v1 §5.6): each instance of a v7 store keeps the
// request that started it, none for an instance of before, and what the v7 store held stays as it
// was.
func TestEnsureWFSchemaMigratesV7ToRequests(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "wf-v7.db")
	db, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	for _, stmt := range []string{
		`CREATE TABLE wf_instances (
    instance_id TEXT PRIMARY KEY, workflow_type TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'running' CHECK(status IN ('running','completed','cancelled','failed')),
    current_state TEXT NOT NULL, input_json TEXT NOT NULL DEFAULT '{}', state_json TEXT NOT NULL DEFAULT '{}',
    current_trace_id TEXT NOT NULL DEFAULT '', created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL,
    terminated_at_ms INTEGER, definition_hash TEXT NOT NULL DEFAULT '', thread_id TEXT NOT NULL DEFAULT '',
    person_ilk TEXT NOT NULL DEFAULT '', person_ich TEXT NOT NULL DEFAULT '', person_io TEXT NOT NULL DEFAULT '');`,
		`INSERT INTO wf_instances (instance_id, workflow_type, status, current_state, created_at_ms, updated_at_ms, definition_hash, thread_id, person_io)
VALUES ('wfi:running', 'asking', 'running', 'asking', 1, 2, 'hash-asking', 'conv-1', 'IO.api.sales@motherbee');`,
		`PRAGMA user_version=7;`,
	} {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatalf("v7 fixture: %v\n%s", err, stmt)
		}
	}

	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("ensureWFSchema: %v", err)
	}
	store := &Store{db: db}
	ctx := context.Background()
	row, err := store.GetInstance(ctx, "wfi:running")
	if err != nil || row.Status != "running" || row.ThreadID != "conv-1" || row.PersonIO != "IO.api.sales@motherbee" || row.RequestJSON != "" {
		t.Fatalf("a v7 instance stays as it was, with no request: %+v %v", row, err)
	}
	row.RequestJSON = `{"request_id":"r-1","replied":"pending"}`
	if err := store.CommitInstanceMutation(ctx, row, InstanceCommitMutation{}); err != nil {
		t.Fatal(err)
	}
	if again, err := store.GetInstance(ctx, "wfi:running"); err != nil || again.RequestJSON != row.RequestJSON {
		t.Fatalf("the migrated store keeps an instance's request: %+v %v", again, err)
	}
	if err := store.KeepResult(ctx, SentResultRow{InstanceID: "wfi:running", DueAtMS: 7}); err != nil {
		t.Fatalf("it keeps a result sent, too (v9): %v", err)
	}
	var version int
	if err := db.QueryRow(`PRAGMA user_version;`).Scan(&version); err != nil || version != wfSchemaVersion || wfSchemaVersion != 10 {
		t.Fatalf("user_version = %d, %v", version, err)
	}
	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("a second run is a no-op: %v", err)
	}
}

// Case 4 (schema v5, wf-orchestration-v1 §5.4.10): each instance of a v4 store keeps its person,
// empty for an instance of before, and the status loses cancelling (FINDINGS A-132): an instance an
// older engine left cancelling ends cancelled. The table is built again, with its indexes, and what
// the v4 store held stays as it was.
func TestEnsureWFSchemaMigratesV4ToPersons(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "wf-v4.db")
	db, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	v4Stmts := []string{
		`CREATE TABLE wf_definitions (hash TEXT PRIMARY KEY, workflow_type TEXT NOT NULL, definition_json TEXT NOT NULL, loaded_at_ms INTEGER NOT NULL);`,
		`CREATE TABLE wf_instances (
    instance_id TEXT PRIMARY KEY, workflow_type TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'running' CHECK(status IN ('running','cancelling','completed','cancelled','failed')),
    current_state TEXT NOT NULL, input_json TEXT NOT NULL DEFAULT '{}', state_json TEXT NOT NULL DEFAULT '{}',
    current_trace_id TEXT NOT NULL DEFAULT '', created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL,
    terminated_at_ms INTEGER, definition_hash TEXT NOT NULL DEFAULT '', thread_id TEXT NOT NULL DEFAULT '');`,
		`CREATE INDEX idx_wfi_status ON wf_instances(status);`,
		`CREATE INDEX idx_wfi_created ON wf_instances(created_at_ms);`,
		`CREATE INDEX idx_wfi_definition ON wf_instances(definition_hash);`,
		`CREATE INDEX idx_wfi_thread ON wf_instances(thread_id);`,
		`CREATE TABLE wf_instance_log (log_id INTEGER PRIMARY KEY AUTOINCREMENT, instance_id TEXT NOT NULL, logged_at_ms INTEGER NOT NULL, action_type TEXT NOT NULL, summary TEXT NOT NULL, ok INTEGER NOT NULL DEFAULT 1, error_detail TEXT NOT NULL DEFAULT '');`,
		`CREATE TABLE wf_instance_timers (instance_id TEXT NOT NULL, timer_key TEXT NOT NULL, scheduled_at_ms INTEGER NOT NULL, fire_at_ms INTEGER NOT NULL, PRIMARY KEY (instance_id, timer_key));`,
		`CREATE TABLE wf_internal_events (event_id INTEGER PRIMARY KEY AUTOINCREMENT, instance_id TEXT NOT NULL, msg_type TEXT NOT NULL, msg_name TEXT NOT NULL, payload_json TEXT NOT NULL, trace_id TEXT NOT NULL, created_at_ms INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0);`,
		`CREATE TABLE wf_inbound_events (event_id INTEGER PRIMARY KEY AUTOINCREMENT, instance_id TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('create','event')), message_json TEXT NOT NULL, received_at_ms INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0);`,
		`CREATE TABLE wf_kept_messages (instance_id TEXT NOT NULL, name TEXT NOT NULL, message_json TEXT NOT NULL, kept_at_ms INTEGER NOT NULL, PRIMARY KEY (instance_id, name));`,
		`INSERT INTO wf_definitions VALUES ('hash-asking', 'asking', '{}', 5);`,
		`INSERT INTO wf_instances (instance_id, workflow_type, status, current_state, state_json, current_trace_id, created_at_ms, updated_at_ms, terminated_at_ms, definition_hash, thread_id)
VALUES ('wfi:running', 'asking', 'running', 'asking', '{"n":1}', '', 1, 2, NULL, 'hash-asking', 'conv-1'),
       ('wfi:cancelling', 'asking', 'cancelling', 'asking', '{}', 'trace-left', 1, 3, NULL, 'hash-asking', 'conv-2'),
       ('wfi:done', 'asking', 'completed', 'answered', '{}', '', 1, 4, 4, 'hash-asking', 'conv-3');`,
		`INSERT INTO wf_kept_messages VALUES ('wfi:running', 'customer', '{"payload":{"x":1}}', 2);`,
		`PRAGMA user_version=4;`,
	}
	for _, stmt := range v4Stmts {
		if _, err := db.Exec(stmt); err != nil {
			t.Fatalf("v4 fixture: %v\n%s", err, stmt)
		}
	}

	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("ensureWFSchema: %v", err)
	}
	store := &Store{db: db}
	ctx := context.Background()
	running, err := store.GetInstance(ctx, "wfi:running")
	if err != nil || running.Status != "running" || running.StateJSON != `{"n":1}` || running.ThreadID != "conv-1" || running.DefinitionHash != "hash-asking" ||
		running.UpdatedAtMS != 2 || running.TerminatedAtMS.Valid || running.PersonILK != "" || running.ICH != "" || running.PersonIO != "" {
		t.Fatalf("a running instance stays as it was, with no person: %+v %v", running, err)
	}
	if ended, err := store.GetInstance(ctx, "wfi:cancelling"); err != nil || ended.Status != "cancelled" || ended.TerminatedAtMS.Int64 != 3 || ended.CurrentTraceID != "" {
		t.Fatalf("an instance left cancelling ends cancelled: %+v %v", ended, err)
	}
	if done, err := store.GetInstance(ctx, "wfi:done"); err != nil || done.Status != "completed" || done.TerminatedAtMS.Int64 != 4 {
		t.Fatalf("an ended instance stays as it was: %+v %v", done, err)
	}
	if loaded, _ := store.LoadRunningInstances(ctx); len(loaded) != 1 || loaded[0].InstanceID != "wfi:running" {
		t.Fatalf("only the running instance runs: %+v", loaded)
	}
	if kept, _ := store.ListKeptMessages(ctx, "wfi:running"); len(kept) != 1 {
		t.Fatalf("the kept messages stay: %+v", kept)
	}
	for _, index := range []string{"idx_wfi_status", "idx_wfi_created", "idx_wfi_definition", "idx_wfi_thread"} {
		if !indexExists(t, db, index) {
			t.Fatalf("%s is created again", index)
		}
	}
	if tableExists(t, db, "wf_instances_v5") {
		t.Fatal("the rebuilt table takes the old one's name")
	}
	if _, err := db.Exec(`UPDATE wf_instances SET status = 'cancelling' WHERE instance_id = 'wfi:running';`); err == nil {
		t.Fatal("the store refuses a cancelling instance")
	}
	var version int
	if err := db.QueryRow(`PRAGMA user_version;`).Scan(&version); err != nil || version != wfSchemaVersion {
		t.Fatalf("user_version = %d, %v", version, err)
	}

	// The migrated store keeps a new instance's person.
	person := WFInstanceRow{InstanceID: "wfi:new", ThreadID: "conv-4", WorkflowType: "asking", Status: "running", CurrentState: "asking",
		InputJSON: `{}`, StateJSON: `{}`, CreatedAtMS: 5, UpdatedAtMS: 5, PersonILK: "ilk:person", ICH: "ich:api:4", PersonIO: "IO.api.sales@motherbee"}
	if err := store.CommitInstanceMutation(ctx, person, InstanceCommitMutation{}); err != nil {
		t.Fatal(err)
	}
	if row, err := store.GetInstance(ctx, "wfi:new"); err != nil || row.PersonILK != "ilk:person" || row.ICH != "ich:api:4" || row.PersonIO != "IO.api.sales@motherbee" {
		t.Fatalf("a new instance's person: %+v %v", row, err)
	}
	if err := ensureWFSchema(db); err != nil {
		t.Fatalf("a second run is a no-op: %v", err)
	}
}
