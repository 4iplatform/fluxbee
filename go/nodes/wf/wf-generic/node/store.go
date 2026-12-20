package node

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"io/fs"
	"log"
	"os"
	"path/filepath"
	"syscall"
	"time"

	wfcel "github.com/4iplatform/json-router/pkg/wfcel"
	_ "modernc.org/sqlite"
)

const (
	// wfSchemaVersion 10 (docs/ich-and-identifiers-v1.md §9, §11.3): the ICH an instance keeps is the
	// connection's, the channel of the IO node its person's message came by, under its own name
	// (ich, not person_ich); one kept before, which named an address, is dropped. Version 9
	// (FINDINGS A-454): a result a notify sent is kept until it arrives. Version 8
	// (wf-orchestration-v1 §5.6): an instance of a capability's door keeps the request that started
	// it, and whether it was answered. Version 7 (FINDINGS A-254): a timer of the index keeps why
	// SY.timer did not take the last request about it, how many times it was sent again since, and
	// when it goes again. Version 6 (Case 5, wf-orchestration-v1 §5.5.1): an instance keeps its
	// person's IO node, the node whose message started it (FINDINGS A-139). Version 5 (Case 4,
	// §5.4.10): an instance keeps its person, the src_ilk and ich of the message that started it, and
	// an instance's status is no longer cancelling, which nothing set (FINDINGS A-132). Version 4
	// (0.1.91): an instance keeps its thread, the conversation's (indexed), and the messages
	// keep_message kept (§5.2.1). Version 3 (0.1.90): a definition is kept by its hash for as long as
	// a running instance uses it, each instance records the hash it was born with, and an inbound
	// event is journaled until its transition commits (§5.1).
	wfSchemaVersion = 10
	maxLogEntries   = 100
)

// WFInstanceRow is the persistent representation of a workflow instance.
type WFInstanceRow struct {
	InstanceID string
	// ThreadID is the instance's thread: the thread_id of the message that started it (a message
	// without one starts no instance, FINDINGS A-135). Every message the instance sends carries it,
	// and a message on it reaches the instance.
	ThreadID     string
	WorkflowType string
	// DefinitionHash is the hash of the definition the instance was born with, and runs on until it
	// ends (a redeploy does not move it).
	DefinitionHash string
	Status         string // running, completed, cancelled, failed
	CurrentState   string
	InputJSON      string // JSON-encoded input map
	StateJSON      string // JSON-encoded state variable map
	CurrentTraceID string // kept empty: the inbound journal replays an event with its own trace_id
	CreatedAtMS    int64
	UpdatedAtMS    int64
	TerminatedAtMS sql.NullInt64
	// PersonILK is the instance's person and ICH the connection they wrote by: the src_ilk and ich of the message that
	// started it, empty when it had none, or once a message from the person's IO node carried another
	// person. A send_message to a node that is no IO node (an agent, a WF) carries them (the rest of
	// FINDINGS A-116), and what the WF sends the person's IO node names the person as its dst_ilk and
	// the person's channel as its ich (A-139). PersonIO is the person's IO node: the router-stamped
	// name of the node whose message started the instance, empty for an instance of before v6.
	PersonILK string
	ICH       string
	PersonIO  string
	// RequestJSON is the capability request that started an instance of a capability's door
	// (capabilityRequest, wf-orchestration-v1 §5.6), with whether it was answered; empty for any other
	// instance, and for one of before v8.
	RequestJSON string
}

// WFLogEntry is a single entry in the per-instance audit log.
type WFLogEntry struct {
	LogID       int64
	InstanceID  string
	LoggedAtMS  int64
	ActionType  string
	Summary     string
	OK          bool
	ErrorDetail string
}

// TimerRow tracks a timer that a WF instance expects to exist in SY.timer.
type TimerRow struct {
	InstanceID    string
	TimerKey      string
	ScheduledAtMS int64
	FireAtMS      int64
	// Refusal is why SY.timer did not take the last request about the timer, empty while nothing
	// says it did not (FINDINGS A-254): the router's UNREACHABLE or TTL_EXCEEDED, SY.timer's own
	// refusal, no answer in timerAnswerTimeout, or a send that failed. A refused timer is sent again
	// at ResendAtMS until SY.timer takes it; Resends counts the times it was.
	Refusal    string
	Resends    int
	ResendAtMS int64
}

// InternalEventRow is a queued synthetic event emitted by an instance and not yet consumed.
type InternalEventRow struct {
	EventID     int64
	InstanceID  string
	MsgType     string
	MsgName     string
	PayloadJSON string
	TraceID     string
	CreatedAtMS int64
	// Attempts counts the starts that ran it again (a leftover of a crash); live processing does not
	// count. At maxReplayAttempts its instance fails (causeReplayExhausted).
	Attempts int
}

// Inbound journal kinds: an event that creates an instance, or one an instance takes.
const (
	inboundCreate = "create"
	inboundEvent  = "event"
)

// InboundEventRow is an inbound event the engine took and has not finished: saved before it is
// processed and deleted in the commit of its transition, so a crash in between leaves it for
// recovery to process again (at least once, wf-orchestration-v1 §5.1).
type InboundEventRow struct {
	EventID      int64
	InstanceID   string // the instance it goes to, or the one it creates
	Kind         string // inboundCreate | inboundEvent
	MessageJSON  string // the message as received
	ReceivedAtMS int64
	// Attempts counts the starts that ran it again; live processing does not count. At
	// maxReplayAttempts it is not run again (causeReplayExhausted).
	Attempts int
}

// KeptMessageRow is a message keep_message kept, under its name, for its instance: whole, as
// received, until the instance ends.
type KeptMessageRow struct {
	InstanceID  string
	Name        string
	MessageJSON string // the message as received (sdk.MarshalMessage)
	KeptAtMS    int64
}

// SentResultRow is a result a notify sent its conscious, kept until it arrives (FINDINGS A-454): its
// instance may have ended since.
type SentResultRow struct {
	ResultID   int64
	InstanceID string
	// Conscious is the node it goes to, and TraceID the trace it goes on: what the word that it did
	// not arrive names.
	Conscious     string
	TraceID       string
	MessageJSON   string // the message as the notify made it (sdk.MarshalMessage)
	Sends         int
	FirstSentAtMS int64
	// Undelivered is why its last send did not arrive, empty while nothing says it did not. DueAtMS is
	// when it goes again or, with nothing that says so, when it is taken as arrived.
	Undelivered string
	DueAtMS     int64
}

type InstanceCommitMutation struct {
	ConsumedInternalEventID *int64
	ConsumedInboundEventID  *int64
	EnqueueInternalEvents   []InternalEventRow
	ClearInternalEvents     bool
	// KeepMessages are the messages the instance kept since its last commit, each replacing the one
	// kept under its name; DropKeptMessages, set when the instance ends, drops all of them.
	KeepMessages     []KeptMessageRow
	DropKeptMessages bool
}

// Store is the SQLite-backed persistence layer for a single WF node.
type Store struct {
	db *sql.DB
}

// OpenStore opens (or creates) the SQLite database at path and applies the schema.
func OpenStore(path string) (*Store, error) {
	if path != ":memory:" {
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			return nil, fmt.Errorf("create wf db dir for %q: %w", path, err)
		}
	}
	db, err := sql.Open("sqlite", storeDSN(path))
	if err != nil {
		return nil, fmt.Errorf("open wf db %q: %w", path, err)
	}
	if err := ensureWFSchema(db); err != nil {
		_ = db.Close()
		return nil, err
	}
	return &Store{db: db}, nil
}

// storeDSN is how the store at path is opened. A pragma belongs to one connection and database/sql
// opens several: in the DSN, modernc.org/sqlite applies them to each connection it opens. Set once
// with db.Exec they reached one connection only, and the others failed at once with SQLITE_BUSY
// instead of waiting (as in sy-timer). synchronous stays SQLite's default, FULL, as in sy-timer: a
// commit is on disk when it returns, so at least once holds across a host crash too.
func storeDSN(path string) string {
	return path + "?_pragma=busy_timeout(5000)&_pragma=journal_mode(WAL)"
}

// Close closes the underlying database.
func (s *Store) Close() error {
	return s.db.Close()
}

// errNotAFile marks a store's file that is something other than a regular file, a directory or a
// socket, say: the path's fault, whatever the system says.
var errNotAFile = errors.New("not a regular file")

// dbPathProblem says what stops the instance store at path, the configured db_path, whatever a
// database there holds (FINDINGS A-217): the first failure of making its directory, of writing the
// file and the journal SQLite keeps next to it (journal_mode WAL: <db>-wal and <db>-shm) when they
// exist, and of creating a file there; nil when none fails, and a store that still fails fails for
// its database (a corrupt file) or its recovery. pathFault says whether a failure is the path's,
// for a corrected db_path to fix, or the disk's. Call it with no store open on path: closing a
// descriptor of a file drops every lock this process holds on it, SQLite's included.
func dbPathProblem(path string) error {
	if path == ":memory:" {
		return nil
	}
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return fmt.Errorf("its directory cannot be made: %w", err)
	}
	for _, file := range []string{path, path + "-wal", path + "-shm"} {
		if err := writableFile(file); err != nil {
			return err
		}
	}
	probe, err := os.CreateTemp(dir, ".wf-db-path-*")
	if err != nil {
		return fmt.Errorf("its directory cannot be written: %w", err)
	}
	_ = probe.Close()
	_ = os.Remove(probe.Name())
	return nil
}

// writableFile is nil when file does not exist, or is a regular file the node can open to write;
// otherwise why not. A journal file another user left (root, say) makes SQLite open the store
// read-only.
func writableFile(file string) error {
	info, err := os.Stat(file)
	switch {
	case errors.Is(err, fs.ErrNotExist):
		return nil
	case err != nil:
		return err
	case info.IsDir():
		return fmt.Errorf("%s is a directory: %w", file, errNotAFile)
	case !info.Mode().IsRegular():
		return fmt.Errorf("%s: %w", file, errNotAFile)
	}
	opened, err := os.OpenFile(file, os.O_RDWR, 0)
	if err != nil {
		return fmt.Errorf("a file of the store cannot be written: %w", err)
	}
	return opened.Close()
}

// pathFault reports whether err, what dbPathProblem found, is the path's fault, which a corrected
// db_path fixes: a name the system will not follow, create or write (permission, a file where a
// directory should be, a name too long, a loop of links), or something there that is no regular
// file. A read-only file system is the disk's, as the system's other failures (no space left, an
// I/O error): the kernel remounts one read-only after I/O errors.
func pathFault(err error) bool {
	for _, cause := range []error{errNotAFile, fs.ErrPermission, syscall.ENOTDIR, syscall.EISDIR, syscall.ENAMETOOLONG, syscall.ELOOP} {
		if errors.Is(err, cause) {
			return true
		}
	}
	return false
}

// wfSchemaStatements create every table and index at its current shape.
var wfSchemaStatements = []string{
	`CREATE TABLE IF NOT EXISTS wf_definitions (
    hash            TEXT PRIMARY KEY,
    workflow_type   TEXT NOT NULL,
    definition_json TEXT NOT NULL,
    loaded_at_ms    INTEGER NOT NULL
);`,
	`CREATE TABLE IF NOT EXISTS wf_instances (
    instance_id       TEXT PRIMARY KEY,
    workflow_type     TEXT NOT NULL,
    status            TEXT NOT NULL DEFAULT 'running'
                      CHECK(status IN ('running','completed','cancelled','failed')),
    current_state     TEXT NOT NULL,
    input_json        TEXT NOT NULL DEFAULT '{}',
    state_json        TEXT NOT NULL DEFAULT '{}',
    current_trace_id  TEXT NOT NULL DEFAULT '',
    created_at_ms     INTEGER NOT NULL,
    updated_at_ms     INTEGER NOT NULL,
    terminated_at_ms  INTEGER,
    definition_hash   TEXT NOT NULL DEFAULT '',
    thread_id         TEXT NOT NULL DEFAULT '',
    person_ilk        TEXT NOT NULL DEFAULT '',
    ich               TEXT NOT NULL DEFAULT '',
    person_io         TEXT NOT NULL DEFAULT '',
    request_json      TEXT NOT NULL DEFAULT ''
);`,
	`CREATE INDEX IF NOT EXISTS idx_wfi_status ON wf_instances(status);`,
	`CREATE INDEX IF NOT EXISTS idx_wfi_created ON wf_instances(created_at_ms);`,
	`CREATE INDEX IF NOT EXISTS idx_wfi_definition ON wf_instances(definition_hash);`,
	`CREATE INDEX IF NOT EXISTS idx_wfi_thread ON wf_instances(thread_id);`,
	`CREATE TABLE IF NOT EXISTS wf_instance_log (
    log_id      INTEGER PRIMARY KEY AUTOINCREMENT,
    instance_id TEXT NOT NULL,
    logged_at_ms INTEGER NOT NULL,
    action_type  TEXT NOT NULL,
    summary      TEXT NOT NULL,
    ok           INTEGER NOT NULL DEFAULT 1,
    error_detail TEXT NOT NULL DEFAULT ''
);`,
	`CREATE INDEX IF NOT EXISTS idx_wfl_instance ON wf_instance_log(instance_id, log_id DESC);`,
	`CREATE TABLE IF NOT EXISTS wf_instance_timers (
    instance_id    TEXT NOT NULL,
    timer_key      TEXT NOT NULL,
    scheduled_at_ms INTEGER NOT NULL,
    fire_at_ms     INTEGER NOT NULL,
    refusal        TEXT NOT NULL DEFAULT '',
    resends        INTEGER NOT NULL DEFAULT 0,
    resend_at_ms   INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (instance_id, timer_key)
);`,
	`CREATE INDEX IF NOT EXISTS idx_wft_resend ON wf_instance_timers(resend_at_ms) WHERE refusal != '';`,
	`CREATE TABLE IF NOT EXISTS wf_internal_events (
    event_id       INTEGER PRIMARY KEY AUTOINCREMENT,
    instance_id    TEXT NOT NULL,
    msg_type       TEXT NOT NULL,
    msg_name       TEXT NOT NULL,
    payload_json   TEXT NOT NULL,
    trace_id       TEXT NOT NULL,
    created_at_ms  INTEGER NOT NULL,
    attempts       INTEGER NOT NULL DEFAULT 0
);`,
	`CREATE INDEX IF NOT EXISTS idx_wfie_instance ON wf_internal_events(instance_id, event_id ASC);`,
	`CREATE TABLE IF NOT EXISTS wf_inbound_events (
    event_id        INTEGER PRIMARY KEY AUTOINCREMENT,
    instance_id     TEXT NOT NULL,
    kind            TEXT NOT NULL CHECK(kind IN ('create','event')),
    message_json    TEXT NOT NULL,
    received_at_ms  INTEGER NOT NULL,
    attempts        INTEGER NOT NULL DEFAULT 0
);`,
	`CREATE TABLE IF NOT EXISTS wf_kept_messages (
    instance_id   TEXT NOT NULL,
    name          TEXT NOT NULL,
    message_json  TEXT NOT NULL,
    kept_at_ms    INTEGER NOT NULL,
    PRIMARY KEY (instance_id, name)
);`,
	`CREATE TABLE IF NOT EXISTS wf_sent_results (
    result_id        INTEGER PRIMARY KEY AUTOINCREMENT,
    instance_id      TEXT NOT NULL,
    conscious        TEXT NOT NULL,
    trace_id         TEXT NOT NULL,
    message_json     TEXT NOT NULL,
    sends            INTEGER NOT NULL,
    first_sent_at_ms INTEGER NOT NULL,
    undelivered      TEXT NOT NULL,
    due_at_ms        INTEGER NOT NULL
);`,
}

func ensureWFSchema(db *sql.DB) error {
	var userVersion int
	if err := db.QueryRow(`PRAGMA user_version;`).Scan(&userVersion); err != nil {
		return err
	}
	if userVersion >= wfSchemaVersion {
		return nil
	}
	tx, err := db.Begin()
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback() }()
	if userVersion >= 1 && userVersion < 3 {
		if err := migrateToDefinitionsByHash(tx); err != nil {
			return fmt.Errorf("migrate wf schema to v3: %w", err)
		}
	}
	if userVersion >= 1 && userVersion < 4 {
		if err := migrateToThreads(tx); err != nil {
			return fmt.Errorf("migrate wf schema to v4: %w", err)
		}
	}
	if userVersion >= 1 && userVersion < 5 {
		if err := migrateToPersons(tx); err != nil {
			return fmt.Errorf("migrate wf schema to v5: %w", err)
		}
	}
	if userVersion >= 1 && userVersion < 6 {
		if err := migrateToPersonIO(tx); err != nil {
			return fmt.Errorf("migrate wf schema to v6: %w", err)
		}
	}
	if userVersion >= 1 && userVersion < 7 {
		if err := migrateToTimerRefusals(tx); err != nil {
			return fmt.Errorf("migrate wf schema to v7: %w", err)
		}
	}
	if userVersion >= 1 && userVersion < 8 {
		if err := migrateToRequests(tx); err != nil {
			return fmt.Errorf("migrate wf schema to v8: %w", err)
		}
	}
	if userVersion >= 1 && userVersion < 10 {
		if err := migrateToConnectionICH(tx); err != nil {
			return fmt.Errorf("migrate wf schema to v10: %w", err)
		}
	}
	for _, stmt := range wfSchemaStatements {
		if _, err := tx.Exec(stmt); err != nil {
			return fmt.Errorf("create wf schema: %w", err)
		}
	}
	if _, err := tx.Exec(fmt.Sprintf(`PRAGMA user_version=%d;`, wfSchemaVersion)); err != nil {
		return err
	}
	return tx.Commit()
}

// migrateToDefinitionsByHash takes a v1 or v2 store to v3: its one definition per workflow type is
// kept by its hash, and each running instance records the hash of that definition, the one it ran on
// (the engine before v3 moved every running instance onto the definition it stored last); the
// internal-event queue counts its replays (attempts).
func migrateToDefinitionsByHash(tx *sql.Tx) error {
	stmts := []string{
		`ALTER TABLE wf_definitions RENAME TO wf_definitions_by_type;`,
		`CREATE TABLE wf_definitions (
    hash            TEXT PRIMARY KEY,
    workflow_type   TEXT NOT NULL,
    definition_json TEXT NOT NULL,
    loaded_at_ms    INTEGER NOT NULL
);`,
		`INSERT OR IGNORE INTO wf_definitions (hash, workflow_type, definition_json, loaded_at_ms)
SELECT hash, workflow_type, definition_json, loaded_at_ms FROM wf_definitions_by_type;`,
		`ALTER TABLE wf_instances ADD COLUMN definition_hash TEXT NOT NULL DEFAULT '';`,
		`UPDATE wf_instances SET definition_hash = COALESCE(
    (SELECT d.hash FROM wf_definitions_by_type d WHERE d.workflow_type = wf_instances.workflow_type), '')
WHERE status = 'running';`,
		`DROP TABLE wf_definitions_by_type;`,
	}
	for _, stmt := range stmts {
		if _, err := tx.Exec(stmt); err != nil {
			return err
		}
	}
	// A v2 store has the internal-event queue (v1 has not: it is created at its v3 shape).
	var queues int
	if err := tx.QueryRow(`SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'wf_internal_events';`).Scan(&queues); err != nil {
		return err
	}
	if queues > 0 {
		if _, err := tx.Exec(`ALTER TABLE wf_internal_events ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;`); err != nil {
			return err
		}
	}
	return nil
}

// migrateToThreads takes a v3 store (or a v1 or v2 one, once at v3) to v4: each instance keeps its
// thread, and an instance of before takes its own id, the thread its sends carried. The kept
// messages' table and the thread's index are created at their v4 shape.
func migrateToThreads(tx *sql.Tx) error {
	stmts := []string{
		`ALTER TABLE wf_instances ADD COLUMN thread_id TEXT NOT NULL DEFAULT '';`,
		`UPDATE wf_instances SET thread_id = instance_id;`,
	}
	for _, stmt := range stmts {
		if _, err := tx.Exec(stmt); err != nil {
			return err
		}
	}
	return nil
}

// migrateToPersonIO takes a v5 store (or an older one, once at v5) to v6: each instance keeps its
// person's IO node, the node whose message started it, empty for an instance of before, which then
// names its person to no IO node.
func migrateToPersonIO(tx *sql.Tx) error {
	_, err := tx.Exec(`ALTER TABLE wf_instances ADD COLUMN person_io TEXT NOT NULL DEFAULT '';`)
	return err
}

// migrateToTimerRefusals takes a v6 store (or an older one, once at v6) to v7 (FINDINGS A-254): each
// timer of the index keeps why SY.timer did not take the last request about it, none for a timer of
// before; the start's reconcile with SY.timer settles those. A store without the index has it created
// at its v7 shape.
func migrateToTimerRefusals(tx *sql.Tx) error {
	var tables int
	if err := tx.QueryRow(`SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'wf_instance_timers';`).Scan(&tables); err != nil {
		return err
	}
	if tables == 0 {
		return nil
	}
	for _, stmt := range []string{
		`ALTER TABLE wf_instance_timers ADD COLUMN refusal TEXT NOT NULL DEFAULT '';`,
		`ALTER TABLE wf_instance_timers ADD COLUMN resends INTEGER NOT NULL DEFAULT 0;`,
		`ALTER TABLE wf_instance_timers ADD COLUMN resend_at_ms INTEGER NOT NULL DEFAULT 0;`,
	} {
		if _, err := tx.Exec(stmt); err != nil {
			return err
		}
	}
	return nil
}

// migrateToConnectionICH takes a v9 store (or an older one, once at v9) to v10
// (docs/ich-and-identifiers-v1.md §9, §11.3): the ICH an instance keeps takes its name, ich, for it
// is the connection's, not the person's. One kept before is dropped and not carried over: it named
// an address (email://ana@acme.example), which is no ICH, and the person's IO node takes no message
// by it. Such an instance goes on with no ICH, and what it sends the person's IO node is refused
// there, as a message for no conversation of that node. A store without the instances' table has it
// created at its v10 shape.
func migrateToConnectionICH(tx *sql.Tx) error {
	var tables int
	if err := tx.QueryRow(`SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'wf_instances';`).Scan(&tables); err != nil {
		return err
	}
	if tables == 0 {
		return nil
	}
	if _, err := tx.Exec(`ALTER TABLE wf_instances RENAME COLUMN person_ich TO ich;`); err != nil {
		return err
	}
	dropped, err := tx.Exec(`UPDATE wf_instances SET ich = '' WHERE ich <> '' AND ich NOT LIKE 'ich:%';`)
	if err != nil {
		return err
	}
	if count, _ := dropped.RowsAffected(); count > 0 {
		log.Printf("wf store: %d instance(s) kept an ICH of the shape before, an address: dropped (schema v10)", count)
	}
	return nil
}

// migrateToRequests takes a v7 store (or an older one, once at v7) to v8 (wf-orchestration-v1 §5.6):
// an instance of a capability's door keeps the request that started it, none for an instance of
// before. A store without the instances' table has it created at its v8 shape.
func migrateToRequests(tx *sql.Tx) error {
	var tables int
	if err := tx.QueryRow(`SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'wf_instances';`).Scan(&tables); err != nil {
		return err
	}
	if tables == 0 {
		return nil
	}
	_, err := tx.Exec(`ALTER TABLE wf_instances ADD COLUMN request_json TEXT NOT NULL DEFAULT '';`)
	return err
}

// migrateToPersons takes a v4 store (or an older one, once at v4) to v5. Each instance keeps its
// person, the src_ilk and ich of the message that started it, empty for an instance of before. The
// status loses cancelling, which nothing set (FINDINGS A-132): an instance a store of an older engine
// left there ends cancelled, and the node's log says how many. Its journaled events are dropped at the
// start, as any instance's that does not run, and the GC takes the rest with it. SQLite changes a
// CHECK only by building the table again; its indexes are created again with the schema.
func migrateToPersons(tx *sql.Tx) error {
	ended, err := tx.Exec(`
UPDATE wf_instances SET status = 'cancelled', current_trace_id = '', terminated_at_ms = COALESCE(terminated_at_ms, updated_at_ms)
WHERE status = 'cancelling';`)
	if err != nil {
		return err
	}
	if count, _ := ended.RowsAffected(); count > 0 {
		log.Printf("wf store: %d instance(s) left cancelling by an older engine ended cancelled (schema v5)", count)
	}
	stmts := []string{
		`CREATE TABLE wf_instances_v5 (
    instance_id       TEXT PRIMARY KEY,
    workflow_type     TEXT NOT NULL,
    status            TEXT NOT NULL DEFAULT 'running'
                      CHECK(status IN ('running','completed','cancelled','failed')),
    current_state     TEXT NOT NULL,
    input_json        TEXT NOT NULL DEFAULT '{}',
    state_json        TEXT NOT NULL DEFAULT '{}',
    current_trace_id  TEXT NOT NULL DEFAULT '',
    created_at_ms     INTEGER NOT NULL,
    updated_at_ms     INTEGER NOT NULL,
    terminated_at_ms  INTEGER,
    definition_hash   TEXT NOT NULL DEFAULT '',
    thread_id         TEXT NOT NULL DEFAULT '',
    person_ilk        TEXT NOT NULL DEFAULT '',
    person_ich        TEXT NOT NULL DEFAULT ''
);`,
		`INSERT INTO wf_instances_v5 (instance_id, workflow_type, status, current_state, input_json, state_json,
    current_trace_id, created_at_ms, updated_at_ms, terminated_at_ms, definition_hash, thread_id)
SELECT instance_id, workflow_type, status, current_state, input_json, state_json,
    current_trace_id, created_at_ms, updated_at_ms, terminated_at_ms, definition_hash, thread_id
FROM wf_instances;`,
		`DROP TABLE wf_instances;`,
		`ALTER TABLE wf_instances_v5 RENAME TO wf_instances;`,
	}
	for _, stmt := range stmts {
		if _, err := tx.Exec(stmt); err != nil {
			return err
		}
	}
	return nil
}

// --- Definitions ---

// DefinitionRow is a definition kept by its hash.
type DefinitionRow struct {
	Hash           string
	WorkflowType   string
	DefinitionJSON string
	LoadedAtMS     int64
}

// PutDefinition keeps a definition by its hash; loading the same one again refreshes loaded_at_ms.
func (s *Store) PutDefinition(ctx context.Context, row DefinitionRow) error {
	_, err := s.db.ExecContext(ctx, `
INSERT INTO wf_definitions (hash, workflow_type, definition_json, loaded_at_ms)
VALUES (?, ?, ?, ?)
ON CONFLICT(hash) DO UPDATE SET loaded_at_ms = excluded.loaded_at_ms;`,
		row.Hash, row.WorkflowType, row.DefinitionJSON, row.LoadedAtMS)
	return err
}

// GetDefinition returns the definition kept under hash, if any.
func (s *Store) GetDefinition(ctx context.Context, hash string) (DefinitionRow, bool, error) {
	var r DefinitionRow
	err := s.db.QueryRowContext(ctx, `
SELECT hash, workflow_type, definition_json, loaded_at_ms FROM wf_definitions WHERE hash = ?;`, hash).Scan(
		&r.Hash, &r.WorkflowType, &r.DefinitionJSON, &r.LoadedAtMS)
	if errors.Is(err, sql.ErrNoRows) {
		return r, false, nil
	}
	return r, err == nil, err
}

// PruneDefinitions drops every kept definition but current and those a running instance still uses.
// It returns how many it dropped.
func (s *Store) PruneDefinitions(ctx context.Context, current string) (int64, error) {
	result, err := s.db.ExecContext(ctx, `
DELETE FROM wf_definitions
WHERE hash != ? AND hash NOT IN (
    SELECT definition_hash FROM wf_instances WHERE status = 'running'
);`, current)
	if err != nil {
		return 0, err
	}
	return result.RowsAffected()
}

// --- Instances ---

// errInstanceNotFound is GetInstance's error for an instance the store does not have.
var errInstanceNotFound = errors.New("not found")

const instanceColumns = `instance_id, thread_id, workflow_type, definition_hash, status, current_state, input_json,
       state_json, current_trace_id, created_at_ms, updated_at_ms, terminated_at_ms, person_ilk, ich, person_io,
       request_json`

// CreateInstance inserts a new workflow instance row.
func (s *Store) CreateInstance(ctx context.Context, inst WFInstanceRow) error {
	_, err := s.db.ExecContext(ctx, `
INSERT INTO wf_instances (`+instanceColumns+`)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?);`, instanceValues(inst)...)
	return err
}

func instanceValues(inst WFInstanceRow) []any {
	return []any{
		inst.InstanceID, inst.ThreadID, inst.WorkflowType, inst.DefinitionHash, inst.Status, inst.CurrentState,
		inst.InputJSON, inst.StateJSON, inst.CurrentTraceID,
		inst.CreatedAtMS, inst.UpdatedAtMS, inst.TerminatedAtMS, inst.PersonILK, inst.ICH, inst.PersonIO,
		inst.RequestJSON,
	}
}

// GetInstance retrieves a single instance by ID.
func (s *Store) GetInstance(ctx context.Context, instanceID string) (WFInstanceRow, error) {
	rows, err := s.db.QueryContext(ctx, `SELECT `+instanceColumns+` FROM wf_instances WHERE instance_id = ?;`, instanceID)
	if err != nil {
		return WFInstanceRow{}, err
	}
	defer rows.Close()
	found, err := scanInstances(rows)
	if err != nil {
		return WFInstanceRow{}, err
	}
	if len(found) == 0 {
		return WFInstanceRow{}, fmt.Errorf("instance %q %w", instanceID, errInstanceNotFound)
	}
	return found[0], nil
}

// CommitInstanceMutation atomically writes the instance row (an instance's first commit creates it,
// so a creation is one commit: its row, its internal events and its inbound event) with the
// consumption of the event its transition took, the internal-event queue changes and the messages
// it kept.
func (s *Store) CommitInstanceMutation(ctx context.Context, inst WFInstanceRow, mutation InstanceCommitMutation) error {
	if mutation.ClearInternalEvents && len(mutation.EnqueueInternalEvents) > 0 {
		return fmt.Errorf("cannot enqueue internal events while clear_internal_events is set")
	}

	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback() }()

	if _, err := tx.ExecContext(ctx, `
INSERT INTO wf_instances (`+instanceColumns+`)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT(instance_id) DO UPDATE SET
    status           = excluded.status,
    current_state    = excluded.current_state,
    state_json       = excluded.state_json,
    current_trace_id = excluded.current_trace_id,
    updated_at_ms    = excluded.updated_at_ms,
    terminated_at_ms = excluded.terminated_at_ms,
    person_ilk       = excluded.person_ilk,
    ich              = excluded.ich,
    person_io        = excluded.person_io,
    request_json     = excluded.request_json;`, instanceValues(inst)...); err != nil {
		return err
	}

	if mutation.ClearInternalEvents {
		if _, err := tx.ExecContext(ctx, `
DELETE FROM wf_internal_events WHERE instance_id = ?;`, inst.InstanceID); err != nil {
			return err
		}
	} else if mutation.ConsumedInternalEventID != nil {
		if _, err := tx.ExecContext(ctx, `
DELETE FROM wf_internal_events WHERE instance_id = ? AND event_id = ?;`,
			inst.InstanceID, *mutation.ConsumedInternalEventID); err != nil {
			return err
		}
	}
	if mutation.ConsumedInboundEventID != nil {
		// Every row of the instance up to the consumed one goes: a row an earlier failed commit left
		// came before this state, which already moved on, and must not run again at the next start.
		if _, err := tx.ExecContext(ctx, `
DELETE FROM wf_inbound_events WHERE instance_id = ? AND event_id <= ?;`,
			inst.InstanceID, *mutation.ConsumedInboundEventID); err != nil {
			return err
		}
	}

	for _, ev := range mutation.EnqueueInternalEvents {
		if _, err := tx.ExecContext(ctx, `
INSERT INTO wf_internal_events (instance_id, msg_type, msg_name, payload_json, trace_id, created_at_ms)
VALUES (?, ?, ?, ?, ?, ?);`,
			ev.InstanceID, ev.MsgType, ev.MsgName, ev.PayloadJSON, ev.TraceID, ev.CreatedAtMS); err != nil {
			return err
		}
	}

	if mutation.DropKeptMessages {
		if _, err := tx.ExecContext(ctx, `DELETE FROM wf_kept_messages WHERE instance_id = ?;`, inst.InstanceID); err != nil {
			return err
		}
	} else {
		for _, kept := range mutation.KeepMessages {
			if _, err := tx.ExecContext(ctx, `
INSERT INTO wf_kept_messages (instance_id, name, message_json, kept_at_ms)
VALUES (?, ?, ?, ?)
ON CONFLICT(instance_id, name) DO UPDATE SET
    message_json = excluded.message_json,
    kept_at_ms   = excluded.kept_at_ms;`,
				kept.InstanceID, kept.Name, kept.MessageJSON, kept.KeptAtMS); err != nil {
				return err
			}
		}
	}

	if err := tx.Commit(); err != nil {
		return err
	}
	return nil
}

// ListKeptMessages returns the messages an instance kept, by name.
func (s *Store) ListKeptMessages(ctx context.Context, instanceID string) ([]KeptMessageRow, error) {
	rows, err := s.db.QueryContext(ctx, `
SELECT instance_id, name, message_json, kept_at_ms
FROM wf_kept_messages WHERE instance_id = ? ORDER BY name;`, instanceID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []KeptMessageRow
	for rows.Next() {
		var r KeptMessageRow
		if err := rows.Scan(&r.InstanceID, &r.Name, &r.MessageJSON, &r.KeptAtMS); err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// FailInstance ends an instance as failed with no transition: what the engine does when it cannot
// run one (its definition is gone, or the transition and the failure handling both panicked). Its
// pending internal and inbound events and its kept messages go with it; its timers are the
// caller's.
func (s *Store) FailInstance(ctx context.Context, instanceID string, nowMS int64) error {
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback() }()
	stmts := []struct {
		query string
		args  []any
	}{
		{`UPDATE wf_instances SET status = 'failed', current_trace_id = '', updated_at_ms = ?, terminated_at_ms = ?
WHERE instance_id = ?;`, []any{nowMS, nowMS, instanceID}},
		{`DELETE FROM wf_internal_events WHERE instance_id = ?;`, []any{instanceID}},
		{`DELETE FROM wf_inbound_events WHERE instance_id = ?;`, []any{instanceID}},
		{`DELETE FROM wf_kept_messages WHERE instance_id = ?;`, []any{instanceID}},
	}
	for _, stmt := range stmts {
		if _, err := tx.ExecContext(ctx, stmt.query, stmt.args...); err != nil {
			return err
		}
	}
	return tx.Commit()
}

// LoadRunningInstances returns all running instances, in the order they started.
func (s *Store) LoadRunningInstances(ctx context.Context) ([]WFInstanceRow, error) {
	rows, err := s.db.QueryContext(ctx, `
SELECT `+instanceColumns+`
FROM wf_instances WHERE status = 'running'
ORDER BY created_at_ms, instance_id;`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	return scanInstances(rows)
}

// instanceFilter is the WHERE clause of WF_LIST_INSTANCES' filters, with its arguments: a status
// ("" for any) and a creation time the instances come after (0 for any).
func instanceFilter(statusFilter string, createdAfterMS int64) (string, []any) {
	where := ` WHERE 1=1`
	args := []any{}
	if statusFilter != "" {
		where += ` AND status = ?`
		args = append(args, statusFilter)
	}
	if createdAfterMS > 0 {
		where += ` AND created_at_ms > ?`
		args = append(args, createdAfterMS)
	}
	return where, args
}

// ListInstances returns instances with optional filtering.
func (s *Store) ListInstances(ctx context.Context, statusFilter string, limit int, createdAfterMS int64) ([]WFInstanceRow, error) {
	where, args := instanceFilter(statusFilter, createdAfterMS)
	query := `
SELECT ` + instanceColumns + `
FROM wf_instances` + where + ` ORDER BY created_at_ms DESC`
	if limit > 0 {
		query += ` LIMIT ?`
		args = append(args, limit)
	}
	rows, err := s.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	return scanInstances(rows)
}

// CountInstances is how many instances ListInstances' filters match, with no limit: a COUNT(*),
// which hands back no row (FINDINGS A-284).
func (s *Store) CountInstances(ctx context.Context, statusFilter string, createdAfterMS int64) (int, error) {
	where, args := instanceFilter(statusFilter, createdAfterMS)
	var count int
	if err := s.db.QueryRowContext(ctx, `SELECT COUNT(*) FROM wf_instances`+where+`;`, args...).Scan(&count); err != nil {
		return 0, err
	}
	return count, nil
}

func scanInstances(rows *sql.Rows) ([]WFInstanceRow, error) {
	var out []WFInstanceRow
	for rows.Next() {
		var r WFInstanceRow
		if err := rows.Scan(
			&r.InstanceID, &r.ThreadID, &r.WorkflowType, &r.DefinitionHash, &r.Status, &r.CurrentState,
			&r.InputJSON, &r.StateJSON, &r.CurrentTraceID,
			&r.CreatedAtMS, &r.UpdatedAtMS, &r.TerminatedAtMS, &r.PersonILK, &r.ICH, &r.PersonIO,
			&r.RequestJSON,
		); err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// --- Inbound journal ---

// JournalInbound saves an inbound event before the engine processes it, and returns its id. For a
// TIMER_FIRED, firedTimerKey names the fired timer: its index row goes in the same commit, so once
// the fire is taken a restart cannot fire it again (recovery sees no timer to recover).
func (s *Store) JournalInbound(ctx context.Context, row InboundEventRow, firedTimerKey string) (int64, error) {
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return 0, err
	}
	defer func() { _ = tx.Rollback() }()
	result, err := tx.ExecContext(ctx, `
INSERT INTO wf_inbound_events (instance_id, kind, message_json, received_at_ms)
VALUES (?, ?, ?, ?);`, row.InstanceID, row.Kind, row.MessageJSON, row.ReceivedAtMS)
	if err != nil {
		return 0, err
	}
	id, err := result.LastInsertId()
	if err != nil {
		return 0, err
	}
	if firedTimerKey != "" {
		if _, err := tx.ExecContext(ctx, `
DELETE FROM wf_instance_timers WHERE instance_id = ? AND timer_key = ?;`, row.InstanceID, firedTimerKey); err != nil {
			return 0, err
		}
	}
	return id, tx.Commit()
}

// ListInboundEvents returns the inbound events not finished, oldest first.
func (s *Store) ListInboundEvents(ctx context.Context) ([]InboundEventRow, error) {
	rows, err := s.db.QueryContext(ctx, `
SELECT event_id, instance_id, kind, message_json, received_at_ms, attempts
FROM wf_inbound_events ORDER BY event_id ASC;`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []InboundEventRow
	for rows.Next() {
		var r InboundEventRow
		if err := rows.Scan(&r.EventID, &r.InstanceID, &r.Kind, &r.MessageJSON, &r.ReceivedAtMS, &r.Attempts); err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// CountInboundAttempt records, in its own commit, that a start runs the journaled event again.
func (s *Store) CountInboundAttempt(ctx context.Context, eventID int64) error {
	_, err := s.db.ExecContext(ctx, `UPDATE wf_inbound_events SET attempts = attempts + 1 WHERE event_id = ?;`, eventID)
	return err
}

// CountInternalAttempt records, in its own commit, that a start runs the queued internal event again.
func (s *Store) CountInternalAttempt(ctx context.Context, eventID int64) error {
	_, err := s.db.ExecContext(ctx, `UPDATE wf_internal_events SET attempts = attempts + 1 WHERE event_id = ?;`, eventID)
	return err
}

// RetargetInboundEvent makes the journaled event eventID an event of the running instance
// instanceID: recovery's replay of a creation whose thread that instance holds. The instance's
// commit then consumes it.
func (s *Store) RetargetInboundEvent(ctx context.Context, eventID int64, instanceID string) error {
	_, err := s.db.ExecContext(ctx, `UPDATE wf_inbound_events SET instance_id = ?, kind = 'event' WHERE event_id = ?;`, instanceID, eventID)
	return err
}

// DeleteInboundEvent drops an inbound event that no transition takes (one recovery cannot deliver).
func (s *Store) DeleteInboundEvent(ctx context.Context, eventID int64) error {
	_, err := s.db.ExecContext(ctx, `DELETE FROM wf_inbound_events WHERE event_id = ?;`, eventID)
	return err
}

// --- Instance Log ---

// AppendLog inserts a log entry and enforces the 100-entry cap (FIFO).
// Must be called under the per-instance mutex.
func (s *Store) AppendLog(ctx context.Context, entry WFLogEntry) error {
	okInt := 0
	if entry.OK {
		okInt = 1
	}
	if _, err := s.db.ExecContext(ctx, `
INSERT INTO wf_instance_log (instance_id, logged_at_ms, action_type, summary, ok, error_detail)
VALUES (?, ?, ?, ?, ?, ?);`,
		entry.InstanceID, entry.LoggedAtMS, entry.ActionType, entry.Summary, okInt, entry.ErrorDetail); err != nil {
		return err
	}
	// Trim oldest entries if cap exceeded
	_, err := s.db.ExecContext(ctx, `
DELETE FROM wf_instance_log
WHERE instance_id = ? AND log_id NOT IN (
    SELECT log_id FROM wf_instance_log
    WHERE instance_id = ?
    ORDER BY log_id DESC
    LIMIT ?
);`, entry.InstanceID, entry.InstanceID, maxLogEntries)
	return err
}

// GetRecentLog returns the most recent log entries for an instance, newest first.
func (s *Store) GetRecentLog(ctx context.Context, instanceID string, limit int) ([]WFLogEntry, error) {
	if limit <= 0 {
		limit = maxLogEntries
	}
	rows, err := s.db.QueryContext(ctx, `
SELECT log_id, instance_id, logged_at_ms, action_type, summary, ok, error_detail
FROM wf_instance_log
WHERE instance_id = ?
ORDER BY log_id DESC
LIMIT ?;`, instanceID, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []WFLogEntry
	for rows.Next() {
		var e WFLogEntry
		var okInt int
		if err := rows.Scan(&e.LogID, &e.InstanceID, &e.LoggedAtMS, &e.ActionType, &e.Summary, &okInt, &e.ErrorDetail); err != nil {
			return nil, err
		}
		e.OK = okInt != 0
		out = append(out, e)
	}
	return out, rows.Err()
}

// --- Internal Event Queue ---

// EnqueueInternalEvents appends durable internal events for an instance in FIFO order.
func (s *Store) EnqueueInternalEvents(ctx context.Context, events []InternalEventRow) error {
	if len(events) == 0 {
		return nil
	}
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback() }()
	for _, ev := range events {
		if _, err := tx.ExecContext(ctx, `
INSERT INTO wf_internal_events (instance_id, msg_type, msg_name, payload_json, trace_id, created_at_ms)
VALUES (?, ?, ?, ?, ?, ?);`,
			ev.InstanceID, ev.MsgType, ev.MsgName, ev.PayloadJSON, ev.TraceID, ev.CreatedAtMS); err != nil {
			return err
		}
	}
	return tx.Commit()
}

// GetNextInternalEvent returns the oldest pending internal event for an instance.
func (s *Store) GetNextInternalEvent(ctx context.Context, instanceID string) (InternalEventRow, bool, error) {
	rows, err := s.queryInternalEvents(ctx, `
SELECT event_id, instance_id, msg_type, msg_name, payload_json, trace_id, created_at_ms, attempts
FROM wf_internal_events
WHERE instance_id = ?
ORDER BY event_id ASC
LIMIT 1;`, instanceID)
	if err != nil {
		return InternalEventRow{}, false, err
	}
	if len(rows) == 0 {
		return InternalEventRow{}, false, nil
	}
	return rows[0], true, nil
}

// ListInternalEvents returns all pending internal events for an instance in FIFO order.
func (s *Store) ListInternalEvents(ctx context.Context, instanceID string) ([]InternalEventRow, error) {
	return s.queryInternalEvents(ctx, `
SELECT event_id, instance_id, msg_type, msg_name, payload_json, trace_id, created_at_ms, attempts
FROM wf_internal_events
WHERE instance_id = ?
ORDER BY event_id ASC;`, instanceID)
}

// ListAllInternalEvents returns all pending internal events across instances.
func (s *Store) ListAllInternalEvents(ctx context.Context) ([]InternalEventRow, error) {
	return s.queryInternalEvents(ctx, `
SELECT event_id, instance_id, msg_type, msg_name, payload_json, trace_id, created_at_ms, attempts
FROM wf_internal_events
ORDER BY instance_id ASC, event_id ASC;`)
}

// DeleteInternalEvent removes a queued internal event by id.
func (s *Store) DeleteInternalEvent(ctx context.Context, instanceID string, eventID int64) error {
	_, err := s.db.ExecContext(ctx, `
DELETE FROM wf_internal_events WHERE instance_id = ? AND event_id = ?;`,
		instanceID, eventID)
	return err
}

func (s *Store) queryInternalEvents(ctx context.Context, query string, args ...any) ([]InternalEventRow, error) {
	rows, err := s.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []InternalEventRow
	for rows.Next() {
		var r InternalEventRow
		if err := rows.Scan(
			&r.EventID,
			&r.InstanceID,
			&r.MsgType,
			&r.MsgName,
			&r.PayloadJSON,
			&r.TraceID,
			&r.CreatedAtMS,
			&r.Attempts,
		); err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// --- Timer Index ---

// RegisterTimer records a timer that this WF instance schedules with SY.timer, at fireAtMS: a new
// request about it, whose own answer decides, so it carries no refusal (FINDINGS A-254).
func (s *Store) RegisterTimer(ctx context.Context, instanceID, timerKey string, scheduledAtMS, fireAtMS int64) error {
	_, err := s.db.ExecContext(ctx, `
INSERT INTO wf_instance_timers (instance_id, timer_key, scheduled_at_ms, fire_at_ms)
VALUES (?, ?, ?, ?)
ON CONFLICT(instance_id, timer_key) DO UPDATE SET
    scheduled_at_ms = excluded.scheduled_at_ms,
    fire_at_ms      = excluded.fire_at_ms,
    refusal         = '',
    resends         = 0,
    resend_at_ms    = 0;`,
		instanceID, timerKey, scheduledAtMS, fireAtMS)
	return err
}

// MoveTimer records the new time of a timer its instance moves (reschedule_timer). Its refusal
// stays: a timer SY.timer has not taken goes again at its new time (FINDINGS A-254).
func (s *Store) MoveTimer(ctx context.Context, instanceID, timerKey string, scheduledAtMS, fireAtMS int64) error {
	_, err := s.db.ExecContext(ctx, `
UPDATE wf_instance_timers SET scheduled_at_ms = ?, fire_at_ms = ?
WHERE instance_id = ? AND timer_key = ?;`, scheduledAtMS, fireAtMS, instanceID, timerKey)
	return err
}

// The writes to one row of the timer index that a reconcile also makes in one commit
// (WriteTimerIndex): RefuseTimer's, TimerTaken's and DeleteTimer's.
const (
	refuseTimerSQL = `
UPDATE wf_instance_timers SET refusal = ?, resend_at_ms = ?
WHERE instance_id = ? AND timer_key = ?;`
	timerTakenSQL = `
UPDATE wf_instance_timers SET refusal = '', resends = 0, resend_at_ms = 0
WHERE instance_id = ? AND timer_key = ?;`
	deleteTimerSQL = `
DELETE FROM wf_instance_timers WHERE instance_id = ? AND timer_key = ?;`
)

// RefuseTimer records why SY.timer did not take the last request about a timer of the index, and
// when the timer goes again (FINDINGS A-254). A timer no longer in the index is left alone.
func (s *Store) RefuseTimer(ctx context.Context, instanceID, timerKey, refusal string, resendAtMS int64) error {
	_, err := s.db.ExecContext(ctx, refuseTimerSQL, refusal, resendAtMS, instanceID, timerKey)
	return err
}

// timerIndexWrite is a write to one row of the timer index, as WriteTimerIndex commits it with
// others: a refusal (refuse, with refusal and resendAtMS, RefuseTimer's), a refusal cleared (taken,
// TimerTaken's) or the row dropped (drop, DeleteTimer's).
type timerIndexWrite struct {
	op                   timerIndexOp
	instanceID, timerKey string
	refusal              string
	resendAtMS           int64
}

type timerIndexOp int

const (
	timerIndexRefuse timerIndexOp = iota
	timerIndexTaken
	timerIndexDrop
)

// WriteTimerIndex makes writes, in their order, in one transaction: all of them or none (FINDINGS
// A-333). Each write on its own is a commit of its own, which waits for the disk (synchronous FULL):
// a reconcile that marked 2,000 timers SY.timer did not have, one commit each, took 16.7 s on a
// hive.
func (s *Store) WriteTimerIndex(ctx context.Context, writes []timerIndexWrite) error {
	if len(writes) == 0 {
		return nil
	}
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback() }()
	for _, write := range writes {
		switch write.op {
		case timerIndexRefuse:
			_, err = tx.ExecContext(ctx, refuseTimerSQL, write.refusal, write.resendAtMS, write.instanceID, write.timerKey)
		case timerIndexTaken:
			_, err = tx.ExecContext(ctx, timerTakenSQL, write.instanceID, write.timerKey)
		case timerIndexDrop:
			_, err = tx.ExecContext(ctx, deleteTimerSQL, write.instanceID, write.timerKey)
		default:
			err = fmt.Errorf("no such write to the timer index: %d", write.op)
		}
		if err != nil {
			return fmt.Errorf("timer %s/%s: %w", write.instanceID, write.timerKey, err)
		}
	}
	return tx.Commit()
}

// TimerSentAgain records that a refused timer was sent again, its resends-th time, and when it goes
// again unless SY.timer takes it first. Its refusal stays until then.
func (s *Store) TimerSentAgain(ctx context.Context, instanceID, timerKey string, resends int, resendAtMS int64) error {
	_, err := s.db.ExecContext(ctx, `
UPDATE wf_instance_timers SET resends = ?, resend_at_ms = ?
WHERE instance_id = ? AND timer_key = ?;`, resends, resendAtMS, instanceID, timerKey)
	return err
}

// TimerTaken clears the refusal of a timer SY.timer took.
func (s *Store) TimerTaken(ctx context.Context, instanceID, timerKey string) error {
	_, err := s.db.ExecContext(ctx, timerTakenSQL, instanceID, timerKey)
	return err
}

// RefusedTimersDue returns the refused timers due to go again at nowMS, the earliest first, limit at
// most.
func (s *Store) RefusedTimersDue(ctx context.Context, nowMS int64, limit int) ([]TimerRow, error) {
	return s.queryTimers(ctx, `
SELECT `+timerColumns+` FROM wf_instance_timers
WHERE refusal != '' AND resend_at_ms <= ?
ORDER BY resend_at_ms, instance_id, timer_key
LIMIT ?;`, nowMS, limit)
}

// RefusedTimers returns how many timers of the index are refused, and the one that goes again first.
func (s *Store) RefusedTimers(ctx context.Context) (int, TimerRow, error) {
	var count int
	if err := s.db.QueryRowContext(ctx, `SELECT count(*) FROM wf_instance_timers WHERE refusal != '';`).Scan(&count); err != nil {
		return 0, TimerRow{}, err
	}
	if count == 0 {
		return 0, TimerRow{}, nil
	}
	first, err := s.queryTimers(ctx, `
SELECT `+timerColumns+` FROM wf_instance_timers WHERE refusal != ''
ORDER BY resend_at_ms, instance_id, timer_key LIMIT 1;`)
	if err != nil || len(first) == 0 {
		return count, TimerRow{}, err
	}
	return count, first[0], nil
}

// DeleteTimer removes a timer entry from the local index.
func (s *Store) DeleteTimer(ctx context.Context, instanceID, timerKey string) error {
	_, err := s.db.ExecContext(ctx, deleteTimerSQL, instanceID, timerKey)
	return err
}

// ListTimersForInstance returns all timer entries for a given instance (used at termination).
func (s *Store) ListTimersForInstance(ctx context.Context, instanceID string) ([]TimerRow, error) {
	return s.queryTimers(ctx, `
SELECT `+timerColumns+`
FROM wf_instance_timers WHERE instance_id = ?;`, instanceID)
}

// GetTimerForInstance returns the timer row for a specific instance/timer_key.
func (s *Store) GetTimerForInstance(ctx context.Context, instanceID, timerKey string) (TimerRow, bool, error) {
	rows, err := s.queryTimers(ctx, `
SELECT `+timerColumns+`
FROM wf_instance_timers
WHERE instance_id = ? AND timer_key = ?;`, instanceID, timerKey)
	if err != nil {
		return TimerRow{}, false, err
	}
	if len(rows) == 0 {
		return TimerRow{}, false, nil
	}
	return rows[0], true, nil
}

// ListAllExpectedTimers returns all timer entries across all instances, in the order they fire (used
// at boot recovery, which fires the missed ones in that order).
func (s *Store) ListAllExpectedTimers(ctx context.Context) ([]TimerRow, error) {
	return s.queryTimers(ctx, `
SELECT `+timerColumns+` FROM wf_instance_timers
ORDER BY fire_at_ms, instance_id, timer_key;`)
}

const timerColumns = `instance_id, timer_key, scheduled_at_ms, fire_at_ms, refusal, resends, resend_at_ms`

func (s *Store) queryTimers(ctx context.Context, query string, args ...any) ([]TimerRow, error) {
	rows, err := s.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []TimerRow
	for rows.Next() {
		var r TimerRow
		if err := rows.Scan(&r.InstanceID, &r.TimerKey, &r.ScheduledAtMS, &r.FireAtMS, &r.Refusal, &r.Resends, &r.ResendAtMS); err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// --- Sent results ---

// KeepResult keeps a result a notify sent (FINDINGS A-454).
func (s *Store) KeepResult(ctx context.Context, row SentResultRow) error {
	_, err := s.db.ExecContext(ctx, `
INSERT INTO wf_sent_results (instance_id, conscious, trace_id, message_json, sends, first_sent_at_ms, undelivered, due_at_ms)
VALUES (?, ?, ?, ?, ?, ?, ?, ?);`,
		row.InstanceID, row.Conscious, row.TraceID, row.MessageJSON, row.Sends, row.FirstSentAtMS, row.Undelivered, row.DueAtMS)
	return err
}

// PutResult writes how a kept result goes: its sends, why the last one did not arrive, and when it is
// due.
func (s *Store) PutResult(ctx context.Context, row SentResultRow) error {
	_, err := s.db.ExecContext(ctx, `
UPDATE wf_sent_results SET sends = ?, undelivered = ?, due_at_ms = ? WHERE result_id = ?;`,
		row.Sends, row.Undelivered, row.DueAtMS, row.ResultID)
	return err
}

// DropResult drops a kept result: it arrived, or it is lost.
func (s *Store) DropResult(ctx context.Context, resultID int64) error {
	_, err := s.db.ExecContext(ctx, `DELETE FROM wf_sent_results WHERE result_id = ?;`, resultID)
	return err
}

// ResultSentTo returns the oldest result sent to conscious on traceID that nothing says did not
// arrive, if any.
func (s *Store) ResultSentTo(ctx context.Context, conscious, traceID string) (SentResultRow, bool, error) {
	found, err := s.queryResults(ctx, `WHERE conscious = ? AND trace_id = ? AND undelivered = '' ORDER BY result_id LIMIT 1;`, conscious, traceID)
	if err != nil || len(found) == 0 {
		return SentResultRow{}, false, err
	}
	return found[0], true, nil
}

// ResultsDue returns up to limit kept results due at nowMS, the earliest first.
func (s *Store) ResultsDue(ctx context.Context, nowMS int64, limit int) ([]SentResultRow, error) {
	return s.queryResults(ctx, `WHERE due_at_ms <= ? ORDER BY due_at_ms, result_id LIMIT ?;`, nowMS, limit)
}

// NextResultDue returns when the earliest kept result is due, 0 when the store keeps none.
func (s *Store) NextResultDue(ctx context.Context) (int64, error) {
	var dueAtMS int64
	err := s.db.QueryRowContext(ctx, `SELECT COALESCE(MIN(due_at_ms), 0) FROM wf_sent_results;`).Scan(&dueAtMS)
	return dueAtMS, err
}

func (s *Store) queryResults(ctx context.Context, which string, args ...any) ([]SentResultRow, error) {
	rows, err := s.db.QueryContext(ctx, `
SELECT result_id, instance_id, conscious, trace_id, message_json, sends, first_sent_at_ms, undelivered, due_at_ms
FROM wf_sent_results `+which, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []SentResultRow
	for rows.Next() {
		var r SentResultRow
		if err := rows.Scan(&r.ResultID, &r.InstanceID, &r.Conscious, &r.TraceID, &r.MessageJSON, &r.Sends, &r.FirstSentAtMS, &r.Undelivered, &r.DueAtMS); err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// --- GC ---

// DeleteTerminatedBefore deletes instances (and their logs and timers) terminated before cutoffMS.
// Returns the number of instances deleted.
func (s *Store) DeleteTerminatedBefore(ctx context.Context, cutoffMS int64) (int, error) {
	rows, err := s.db.QueryContext(ctx, `
SELECT instance_id FROM wf_instances
WHERE terminated_at_ms IS NOT NULL AND terminated_at_ms < ?;`, cutoffMS)
	if err != nil {
		return 0, err
	}
	var ids []string
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			rows.Close()
			return 0, err
		}
		ids = append(ids, id)
	}
	rows.Close()
	if err := rows.Err(); err != nil {
		return 0, err
	}
	for _, id := range ids {
		if _, err := s.db.ExecContext(ctx, `DELETE FROM wf_instance_log WHERE instance_id = ?;`, id); err != nil {
			return 0, err
		}
		if _, err := s.db.ExecContext(ctx, `DELETE FROM wf_instance_timers WHERE instance_id = ?;`, id); err != nil {
			return 0, err
		}
		if _, err := s.db.ExecContext(ctx, `DELETE FROM wf_internal_events WHERE instance_id = ?;`, id); err != nil {
			return 0, err
		}
		if _, err := s.db.ExecContext(ctx, `DELETE FROM wf_inbound_events WHERE instance_id = ?;`, id); err != nil {
			return 0, err
		}
		if _, err := s.db.ExecContext(ctx, `DELETE FROM wf_kept_messages WHERE instance_id = ?;`, id); err != nil {
			return 0, err
		}
		if _, err := s.db.ExecContext(ctx, `DELETE FROM wf_instances WHERE instance_id = ?;`, id); err != nil {
			return 0, err
		}
	}
	return len(ids), nil
}

// --- Helpers ---

// newNullInt64 creates a valid sql.NullInt64.
func newNullInt64(v int64) sql.NullInt64 {
	return sql.NullInt64{Int64: v, Valid: true}
}

// marshalJSON writes a value the instance holds (its input, its state, a payload) as JSON that
// unmarshalJSON reads back with the same types (wfcel.EncodeJSON: a double keeps its decimal point).
func marshalJSON(v any) (string, error) {
	if v == nil {
		return "{}", nil
	}
	b, err := wfcel.EncodeJSON(v)
	if err != nil {
		return "", err
	}
	return string(b), nil
}

// unmarshalJSON reads a stored map back as the engine holds every value, live and after a restart
// (wfcel.DecodeJSON): an integer is an int64 and any other number a float64. Before 0.1.90 a value
// was a float64 live and an int64 restored, so a guard could work after a restart and fail before it
// (FINDINGS A-118): cel-go compares and equates an int with a double, but fails arithmetic that
// mixes them and `%` on a double.
func unmarshalJSON(s string) (map[string]any, error) {
	if s == "" || s == "{}" {
		return map[string]any{}, nil
	}
	return wfcel.DecodeJSONObject([]byte(s))
}

// nowMS returns the current time in Unix milliseconds using the given clock.
func nowMS(clock ClockFunc) int64 {
	if clock == nil {
		return time.Now().UnixMilli()
	}
	return clock().UnixMilli()
}
