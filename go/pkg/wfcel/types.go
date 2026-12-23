package wfcel

import (
	"bytes"
	"encoding/json"
	"fmt"
	"time"

	"github.com/google/cel-go/cel"
	jsonschema "github.com/santhosh-tekuri/jsonschema/v6"
)

const (
	WorkflowSchemaVersion = "1"
	GuardEvalTimeout      = 10 * time.Millisecond
	MinTimerDuration      = 60 * time.Second
	// MaxTimerDelay is the furthest ahead a timer fires: SY.timer's ceiling, past which it refuses a
	// schedule every time (TIMER_ABOVE_MAXIMUM). A fire_in of 400d loaded, and its timer never fired
	// (FINDINGS A-254).
	MaxTimerDelay = 366 * 24 * time.Hour
)

type ClockFunc func() time.Time

type WorkflowDefinition struct {
	WFSchemaVersion string `json:"wf_schema_version"`
	WorkflowType    string `json:"workflow_type"`
	Description     string `json:"description"`
	// StartFrom says who starts an instance (wf-orchestration-v1 §5.2.1, §5.6): the nodes whose
	// messages start one, and, for a capability's door, the consciouses whose CAPABILITY_REQUEST does.
	// A message from any other node starts none. Each entry is a node name with its hive, never a SY.*
	// or RT.* node, or the consciouses marker (StartFromEntry).
	StartFrom StartFrom `json:"start_from"`
	// RequestActions describe what a capability's door does (wf-orchestration-v1 §5.6): the requests
	// its input takes, by name, each with what it does, which WF_HELP answers to the conscious as the
	// door's actions. Only a door (TakesRequests) has them.
	RequestActions []RequestAction   `json:"request_actions,omitempty"`
	InputSchema    map[string]any    `json:"input_schema"`
	InitialState   string            `json:"initial_state"`
	TerminalStates []string          `json:"terminal_states"`
	States         []StateDefinition `json:"states"`
	// Catch is the definition's catch (wf-orchestration-v1 §5.3.2): transitions the engine tries, in
	// order, when no transition of the current state takes an event, in any state. A catch transition
	// has a state transition's shape, but its event_match may be empty, which matches every event, and
	// it sets no timers. When the catch takes nothing either, the event is logged, as without one.
	Catch []TransitionDefinition `json:"catch,omitempty"`
	// IdleTimeout is how long an instance stays open with no event taken and no timer pending
	// (FINDINGS A-154): then the WF closes it, as a cancel does. A duration in fire_in's format, from
	// MinIdleTimeout to MaxIdleTimeout; DefaultIdleTimeout when the definition leaves it out.
	IdleTimeout    string `json:"idle_timeout,omitempty"`
	inputValidator *jsonschema.Schema
}

// StartFrom is a definition's start_from: its entries, in the order written.
type StartFrom []StartFromEntry

// StartFromEntry is an entry of start_from, written as a JSON string or as an object:
//   - a node name with its hive ("IO.api.sales@worker1"): Node. Its messages start an instance, but
//     an agent's (AI.*): an agent only answers, so it starts one only with a capability request, as
//     one ED's conscious (wf-orchestration-v1 §5.6);
//   - the consciouses marker, {"consciouses": "tenant"}: Consciouses. The consciouses of the EDs of
//     the WF's tenant start an instance with a capability request, each one checked in identity by
//     the engine, so no list of names is rewritten as EDs come and go.
type StartFromEntry struct {
	Node        string `json:"-"`
	Consciouses string `json:"consciouses,omitempty"`
}

// ConsciousesOfTenant is the consciouses marker's value: the consciouses of the EDs of the WF's
// tenant.
const ConsciousesOfTenant = "tenant"

// UnmarshalJSON reads an entry as written: a JSON string is a node name, an object the consciouses
// marker. fieldErrors names a malformed entry by its path before the decoder gets here.
func (e *StartFromEntry) UnmarshalJSON(data []byte) error {
	data = bytes.TrimSpace(data)
	if len(data) > 0 && data[0] == '"' {
		return json.Unmarshal(data, &e.Node)
	}
	var marker struct {
		Consciouses *string `json:"consciouses"`
	}
	dec := json.NewDecoder(bytes.NewReader(data))
	dec.DisallowUnknownFields()
	if err := dec.Decode(&marker); err != nil || marker.Consciouses == nil {
		return fmt.Errorf("start_from: %s", startFromEntryShape)
	}
	e.Consciouses = *marker.Consciouses
	return nil
}

// MarshalJSON writes an entry as it is written in a definition.
func (e StartFromEntry) MarshalJSON() ([]byte, error) {
	if e.Consciouses != "" {
		return json.Marshal(map[string]string{"consciouses": e.Consciouses})
	}
	return json.Marshal(e.Node)
}

// startFromEntryShape says what a start_from entry is.
const startFromEntryShape = `an entry is a node name with its hive ("IO.api.sales@worker1") or {"consciouses": "tenant"}`

// RequestAction is one request a capability's door takes: its name, the value its input names it by
// (an input such as {"action": "invoice_state", "number": "A-1032"}), and, optionally, what it does.
type RequestAction struct {
	Name        string `json:"name"`
	Description string `json:"description,omitempty"`
	// RequiresRegistration says the action is for a registered person only
	// (docs/registration-by-capability-v1.md §5.4): the door refuses it, before any state runs, for
	// a conversation whose person is not registered yet, and has the frontdesk register them.
	RequiresRegistration bool `json:"requires_registration,omitempty"`
}

// RequestActionOf is the request action input names, by its "action", among those def declares;
// false when input names none of them.
func (def *WorkflowDefinition) RequestActionOf(input map[string]any) (RequestAction, bool) {
	name, _ := input["action"].(string)
	for _, action := range def.RequestActions {
		if action.Name == name {
			return action, true
		}
	}
	return RequestAction{}, false
}

// AsksRegistration reports whether one of def's request actions is for a registered person only.
func (def *WorkflowDefinition) AsksRegistration() bool {
	for _, action := range def.RequestActions {
		if action.RequiresRegistration {
			return true
		}
	}
	return false
}

// The statuses of a reply (wf-orchestration-v1 §5.6): done, with its result; pending, the result
// comes later by notify; error, with its error_code. A notify is done or error.
const (
	AnswerDone    = "done"
	AnswerPending = "pending"
	AnswerError   = "error"
)

// MaxAnswerFiles is the most files a reply or a notify carries: a message's, the AI SDK's
// MESSAGE_FILES_MAX (docs/digital-executive-v1-layer-3.md §14, step 4).
const MaxAnswerFiles = 8

type StateDefinition struct {
	Name         string                 `json:"name"`
	Description  string                 `json:"description"`
	EntryActions []ActionDefinition     `json:"entry_actions"`
	ExitActions  []ActionDefinition     `json:"exit_actions"`
	Transitions  []TransitionDefinition `json:"transitions"`
}

type TransitionDefinition struct {
	EventMatch EventMatch `json:"event_match"`
	Guard      string     `json:"guard"`
	// TargetState is the state the transition goes to. Without one the transition is internal: it
	// runs its actions and stays in its state, with no exit or entry actions.
	TargetState string             `json:"target_state,omitempty"`
	Actions     []ActionDefinition `json:"actions"`
	Program     cel.Program        `json:"-"`
}

// EventMatch names the event a transition takes: by its meta.msg, by its sender (src, the name the
// router stamps), or by both, and then both must match. A person's message and an agent's answer
// to it have no msg, so they are matched by their sender. It has no type: every message a WF takes
// is a user message, but a TIMER_FIRED, which its msg names (event_match.type left the definition
// language in 0.1.90, and a definition that still has it is refused).
type EventMatch struct {
	Msg string `json:"msg,omitempty"`
	Src string `json:"src,omitempty"`
}

// ActionMeta is an action's meta. It has no type: every message a WF makes is a user message
// (meta.type left the definition language in 0.1.90, and a definition that still has it is refused).
type ActionMeta struct {
	// Msg names the message a send_message or an emit_internal_event makes; a forward keeps the
	// message's own.
	Msg string `json:"msg,omitempty"`
	// Context is an object written on the outbound message's meta.context, resolved with the same
	// $ref rules as payload: a send_message's whole context, the keys a forward writes over the
	// message's own (an IO node's context.io, say). It never writes wf, the engine's own block
	// (ContextWF), nor response_envelope: a WF asks an agent with the action's menu. Nil = no context
	// is set.
	Context any `json:"context,omitempty"`
}

// ContextWF is the key of the WF's block in the meta.context of a message a WF sends, when its action
// has vars, a menu or a subject: {"vars": {what the action's vars writes}, "menu": the action's
// menu, as loaded, "subject": the action's subject}.
const ContextWF = "wf"

// contextWriter is the key of who wrote a message's text in its meta.context (the SDK's WriterKey,
// docs/cognition-hands-v1.md §4), which the engine writes on what a WF sends.
const contextWriter = "writer"

// The subjects a send_message or a forward to an IO node marks its message with
// (wf-orchestration-v1 §5.4.2): new opens a subject; same continues the subject of the WF's last
// message on the conversation to that node; end ends it. The IO node places the message by it, since
// it owns the places, and an agent has none.
const (
	SubjectNew  = "new"
	SubjectSame = "same"
	SubjectEnd  = "end"
)

// Menu is what a WF offers to choose from, on a send_message or a forward to an agent (AI.*) or to an
// IO node (IO.*) (wf-orchestration-v1 §5.3.1, §5.4.4): help, a fixed text that gives the choice its
// context, and the options. An agent answers {reply, option, params}: reply is the text for the
// person, option the name of one of the options or none (which the agent adds to every menu, with the
// param reason), and params that option's. An IO node shows the menu to people, and a person's choice
// comes back in the same shape. The answer's meta.context.evaluation holds it, where a guard reads it.
type Menu struct {
	Help    string       `json:"help,omitempty"`
	Options []MenuOption `json:"options"`
}

// MenuOption is one option of a menu: its name, what it means, and the params the agent fills when
// it chooses it.
type MenuOption struct {
	Name        string               `json:"name"`
	Description string               `json:"description"`
	Params      map[string]MenuParam `json:"params,omitempty"`
}

// MenuParam is a param of a menu option: its type (string, boolean, integer or number), what it
// holds, and, for a string, the values it may take.
type MenuParam struct {
	Type        string   `json:"type"`
	Description string   `json:"description,omitempty"`
	Enum        []string `json:"enum,omitempty"`
}

// The option an agent adds to every menu, and its param: none of the options fits, and why. A
// definition never names an option so.
const (
	NoneOption  = "none"
	ReasonParam = "reason"
)

// KnownOptions is the catalog of the options Fluxbee knows (wf-orchestration-v1 §5.4.8), in the order
// Archi's handbook lists them, declared once as the agent tools are. A definition writes a known
// option by its name alone ({"name": "consult"}), and the load writes its description and params in;
// a known name is never written with them, so it is never redefined, as none is not. What an option
// does stays each definition's: the catalog fixes the words, not the flow. A definition's own options
// ("invoice") are written whole. The handbook's table is rendered from this declaration, and a test
// keeps the two equal.
//
// The catalog only grows, at its end: every stored definition names its known options and reads
// their params, so a name, a param's name or a param's type never changes, and none goes (a test
// pins them). A meaning that changes takes a new name.
var KnownOptions = []MenuOption{
	{Name: "answer", Description: "Your reply goes to the person."},
	{
		Name:        "consult",
		Description: "A supervisor must approve something before you answer. Your reply tells the person you will check.",
		Params:      map[string]MenuParam{"question": {Type: "string", Description: "What you ask the supervisor, with the data to decide."}},
	},
	{Name: "decided", Description: "The message decides the question: your reply tells the person the decision."},
	{Name: "wait", Description: "The message decides nothing yet, such as a remark among supervisors: your reply is empty."},
	{Name: "answer_team", Description: "The message asks you something: your reply goes to the team, not to the person."},
	{
		Name:        "handover",
		Description: "A person of the team must take the conversation. Your reply tells the person; the summary goes to the team.",
		Params:      map[string]MenuParam{"summary": {Type: "string", Description: "What the team needs to take over: the person by name, what they want, what was done. No internal ids."}},
	},
	{
		Name:        "handback",
		Description: "Hand the conversation back to the agent.",
		Params:      map[string]MenuParam{"note": {Type: "string", Description: "What the agent must know: what was done and agreed."}},
	},
	{Name: "done", Description: "Your part is done: your reply goes to the person, and the conversation goes back to the agent that had it."},
}

// knownOption is the known option named name, a copy the caller may change, and whether there is
// one.
func knownOption(name string) (MenuOption, bool) {
	for _, known := range KnownOptions {
		if known.Name != name {
			continue
		}
		option := MenuOption{Name: known.Name, Description: known.Description}
		if known.Params != nil {
			option.Params = make(map[string]MenuParam, len(known.Params))
			for param, spec := range known.Params {
				spec.Enum = append([]string(nil), spec.Enum...)
				option.Params[param] = spec
			}
		}
		return option, true
	}
	return MenuOption{}, false
}

// MsgAgentCallCap is the msg of the internal event the engine queues for an instance whose send to an
// agent the cap on agent calls did not make (wf-orchestration-v1 §5.3.6). Like any internal event, it
// has no sender.
const MsgAgentCallCap = "AGENT_CALL_CAP"

type ActionDefinition struct {
	Type string `json:"type"`
	// Target is the destination of a send_message or a forward: a node name written in the
	// definition (e.g. "AI.specialist@motherbee"), never a SY.* or RT.* node. A WF that chooses
	// among destinations does it with guards, one transition per destination (target_ref, a
	// destination taken from data, left the definition language in 0.1.90, and a definition that
	// still has it is refused). Every message an instance sends carries the instance's thread
	// (thread_id_ref left the language in 0.1.91).
	Target string      `json:"target,omitempty"`
	Meta   *ActionMeta `json:"meta,omitempty"`
	// Message is the kept message a forward sends (keep_message's name); without it, a forward
	// sends the event's message. A reply's or a notify's message is its text (Status).
	Message string `json:"message,omitempty"`
	// Vars is an object, $ref-resolved, that a send_message or a forward writes in the WF's block
	// (meta.context.wf.vars): the deterministic context the WF gives the receiver.
	Vars any `json:"vars,omitempty"`
	// Menu is what a send_message or a forward to an agent (AI.*) or an IO node (IO.*) offers to
	// choose from, written in the WF's block (meta.context.wf.menu) as it loaded: literal, with no
	// $ref, and each known option written in by the catalog (KnownOptions).
	Menu *Menu `json:"menu,omitempty"`
	// Subject is the mark a send_message or a forward to an IO node (IO.*) gives its message, written
	// in the WF's block (meta.context.wf.subject): SubjectNew, SubjectSame or SubjectEnd, literal.
	// The IO node places the message by it.
	Subject  string `json:"subject,omitempty"`
	Payload  any    `json:"payload,omitempty"`
	TimerKey string `json:"timer_key,omitempty"`
	// FireIn (a duration) and FireAt (an RFC3339 UTC time) are a literal string or a $ref, resolved
	// when the action runs: a time can come from state or from an agent's answer.
	FireIn         any    `json:"fire_in,omitempty"`
	FireAt         any    `json:"fire_at,omitempty"`
	MissedPolicy   string `json:"missed_policy,omitempty"`
	MissedWithinMS *int64 `json:"missed_within_ms,omitempty"`
	// Name is the variable a set_variable sets, or the name a keep_message keeps its message under.
	Name  string `json:"name,omitempty"`
	Value any    `json:"value,omitempty"`
	// Status, Result, ErrorCode and Message are what a reply or a notify answers the capability
	// request that started the instance (wf-orchestration-v1 §5.6): its status (AnswerDone,
	// AnswerPending for a reply only, AnswerError), literal; its result, any value, $ref-resolved as a
	// payload; with status error its error_code, a literal code; and its message, a literal text. A
	// forward's message is instead the name of the kept message it sends.
	Status    string `json:"status,omitempty"`
	Result    any    `json:"result,omitempty"`
	ErrorCode string `json:"error_code,omitempty"`
	// Files are the files a reply or a notify carries (docs/digital-executive-v1-layer-3.md §14,
	// step 4): a $ref, or a list of $refs and blob refs, resolved as Result is, which gives a list of
	// at most MaxAnswerFiles blob refs when the action runs. A WF reads no blob: its files are those of
	// the messages it gets, an agent's made files above all ({"$ref": "event.payload.attachments"}).
	Files any `json:"files,omitempty"`
	// OnError is the failure policy for this action (gap-2): "continue" logs the error and proceeds
	// (legacy behavior), "fail" halts the transition and routes the instance to a loud terminal
	// failure. Empty = the per-type default (EffectiveOnError): "fail" for the actions that drive the
	// instance's state, "continue" for the timer actions.
	OnError string `json:"on_error,omitempty"`
}

// Action failure policies (gap-2).
const (
	OnErrorContinue = "continue"
	OnErrorFail     = "fail"
)

// EffectiveOnError returns the failure policy actually in force for an action: the explicit OnError
// if set, else the per-type default (the actions that drive the instance's state fail loudly; the
// timer actions continue).
func (a ActionDefinition) EffectiveOnError() string {
	switch a.OnError {
	case OnErrorContinue, OnErrorFail:
		return a.OnError
	}
	switch a.Type {
	// State-driving actions default to fail-loud: a lost message, an unset variable, a dropped
	// internal event (which was meant to trigger the next transition) or a message not kept (which a
	// later forward sends) all leave the instance inconsistent — exactly what gap-2 eliminates.
	// Timer ops stay best-effort by default. A reply or a notify that does not go leaves the
	// conscious without its answer: it fails loudly too.
	case "send_message", "forward", "keep_message", "set_variable", "emit_internal_event", "reply", "notify":
		return OnErrorFail
	default:
		return OnErrorContinue
	}
}

type ValidationError struct {
	Path    string
	Message string
}

func (e ValidationError) Error() string {
	if e.Path == "" {
		return e.Message
	}
	return e.Path + ": " + e.Message
}

type ValidationErrors []ValidationError

func (errs ValidationErrors) Error() string {
	if len(errs) == 0 {
		return ""
	}
	out := errs[0].Error()
	for i := 1; i < len(errs); i++ {
		out += "; " + errs[i].Error()
	}
	return out
}
