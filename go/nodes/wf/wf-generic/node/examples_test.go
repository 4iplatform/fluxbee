package node

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
	"time"

	sdk "github.com/4iplatform/json-router/fluxbee-go-sdk"
)

func exampleDefinition(t *testing.T, pkg string) string {
	t.Helper()
	raw, err := os.ReadFile(filepath.Join("..", "..", "examples", "packages", pkg, "flow", "definition.json"))
	if err != nil {
		t.Fatal(err)
	}
	return string(raw)
}

func lastSent(t *testing.T, disp *mockDispatcher) (sdk.Message, map[string]any) {
	t.Helper()
	if len(disp.sent) == 0 {
		t.Fatal("nothing sent")
	}
	msg := disp.sent[len(disp.sent)-1]
	var payload map[string]any
	if err := json.Unmarshal(msg.Payload, &payload); err != nil {
		t.Fatal(err)
	}
	return msg, payload
}

// agentAnswer is an agent's answer to request, as ai-generic builds it: the request's msg (with
// ".error" for an error, when the request had one) and thread, and the request's context without
// its thread_id, src_ilk, response_envelope, wf and evaluation (sanitize_reply_context); an answer
// to a menu carries its evaluation, {reply, option, params}, in meta.context.evaluation. It goes to
// whoever spoke, on the channel they spoke from: its dst_ilk is the request's src_ilk, and its ich
// the request's (build_reply_meta answers on a copy of the request's meta).
func agentAnswer(t *testing.T, agent string, request sdk.Message, payload string, evaluation map[string]any) sdk.Message {
	t.Helper()
	answerContext := map[string]any{}
	if len(request.Meta.Context) > 0 {
		if err := json.Unmarshal(request.Meta.Context, &answerContext); err != nil {
			t.Fatal(err)
		}
	}
	for _, key := range []string{"thread_id", "src_ilk", "response_envelope", "wf", "evaluation"} {
		delete(answerContext, key)
	}
	// As the AI SDK answers (docs/ich-and-identifiers-v1.md §6.2): of what an IO node wrote of the
	// message, the answer names the message it answers by its id, and gives back nothing else.
	if io, ok := answerContext["io"].(map[string]any); ok {
		delete(answerContext, "io")
		if message, ok := io["message"].(map[string]any); ok {
			if id, ok := message["id"].(string); ok && strings.TrimSpace(id) != "" {
				answerContext["io"] = map[string]any{"in_reply_to": strings.TrimSpace(id)}
			}
		}
	}
	if evaluation != nil {
		answerContext["evaluation"] = evaluation
	}
	rawContext, err := json.Marshal(answerContext)
	if err != nil {
		t.Fatal(err)
	}
	msgName := request.Meta.Msg
	if msgName != nil && strings.Contains(payload, `"type":"error"`) {
		errorName := *msgName + ".error"
		msgName = &errorName
	}
	return from(agent, sdk.Message{
		Routing: sdk.Routing{Src: "agent-uuid", TraceID: request.Routing.TraceID},
		Meta:    sdk.Meta{MsgType: "user", Msg: msgName, DstIlk: request.Meta.SrcIlk, Ich: request.Meta.Ich, ThreadID: request.Meta.ThreadID, Context: rawContext},
		Payload: json.RawMessage(payload),
	})
}

// sentTo is the last message rt sent to node.
func sentTo(t *testing.T, disp *mockDispatcher, node string) sdk.Message {
	t.Helper()
	for i := len(disp.sent) - 1; i >= 0; i-- {
		if disp.sent[i].Routing.Dst.Value() == node {
			return disp.sent[i]
		}
	}
	t.Fatalf("nothing sent to %s", node)
	return sdk.Message{}
}

// tracePath is the nodes a message went through in its cycle: its trace's senders, in order
// (docs/message-trace-v1.md).
func tracePath(msg sdk.Message) string {
	var path []string
	for _, entry := range sdk.TraceEntries(msg.Meta.Context) {
		path = append(path, entry.From)
	}
	return fmt.Sprint(path)
}

// traceAct is what the last entry of a message's trace says its sender did.
func traceAct(msg sdk.Message) string {
	entries := sdk.TraceEntries(msg.Meta.Context)
	if len(entries) == 0 {
		return ""
	}
	return strings.Join(entries[len(entries)-1].Act, " ")
}

// contextWithoutTrace is a message's meta.context as it went, without its trace, whose times change
// at each run, and without its writer, which every send names (TestTheWFNamesTheWriterOfWhatItSends):
// its other keys in order, each value byte for byte.
func contextWithoutTrace(t *testing.T, msg sdk.Message) string {
	t.Helper()
	var metaContext map[string]json.RawMessage
	if err := json.Unmarshal(msg.Meta.Context, &metaContext); err != nil {
		t.Fatalf("meta.context %s: %v", msg.Meta.Context, err)
	}
	delete(metaContext, sdk.TraceKey)
	delete(metaContext, sdk.WriterKey)
	var buf bytes.Buffer
	encoder := json.NewEncoder(&buf)
	encoder.SetEscapeHTML(false)
	if err := encoder.Encode(metaContext); err != nil {
		t.Fatal(err)
	}
	return strings.TrimSuffix(buf.String(), "\n")
}

// wfBlock is the WF's block of a message's meta.context.
func wfBlock(t *testing.T, msg sdk.Message) map[string]any {
	t.Helper()
	var metaContext map[string]any
	if err := json.Unmarshal(msg.Meta.Context, &metaContext); err != nil {
		t.Fatalf("meta.context %s: %v", msg.Meta.Context, err)
	}
	block, _ := metaContext["wf"].(map[string]any)
	return block
}

// The wf.router example (0.1.91): it forwards a person's message as it came to the host, and the
// specialist when the host escalates, and the final answer as it came to the IO node the question
// came from (a node name written in the definition, one transition per IO node); the answer keeps
// the message's reply context. An agent's error answer is a payload of type error, and its timeouts
// fire on event.timer_key. A person's second message while an agent answers goes to that agent. An IO
// node it does not start from starts nothing.
func TestTheRouterExampleRepliesToTheIONodeTheQuestionCameFrom(t *testing.T) {
	rt, disp := newTestRuntime(t, "", exampleDefinition(t, "wf.router"), nil)
	const question = `{"type":"text","content":"where is my order?"}`
	ask := func(io string) (string, sdk.Message) {
		t.Helper()
		thread := "conv-" + io
		relay := from(io, sdk.Message{Routing: sdk.Routing{TraceID: "trace-" + io}, Payload: json.RawMessage(question),
			Meta: sdk.Meta{MsgType: "user", ThreadID: &thread, Context: json.RawMessage(`{"io":{"channel":"api","conversation":{"kind":"pair"},"message":{"id":"m-1","parts":1,"takes_answer":true},"sender":{"kind":"user"}}}`)}})
		instanceID := startInstance(t, rt, relay)
		msg := sentTo(t, disp, "AI.host@motherbee")
		if msg.Meta.MsgType != "user" || msg.Meta.Msg != nil || string(msg.Payload) != question || derefString(msg.Meta.ThreadID) != thread {
			t.Fatalf("the host gets the message as it came, on its thread: %+v %s", msg.Meta, msg.Payload)
		}
		return instanceID, msg
	}
	failure := func(instanceID string) any {
		t.Helper()
		row := mustGetInstance(t, rt, instanceID)
		if row.Status != "failed" {
			t.Fatalf("%s: %+v", instanceID, row)
		}
		state, _ := unmarshalJSON(row.StateJSON)
		return state["failure_reason"]
	}
	dispatch := func(msg sdk.Message) {
		t.Helper()
		if err := Dispatch(context.Background(), msg, rt); err != nil {
			t.Fatal(err)
		}
	}

	viaAPI, request := ask("IO.api.support@motherbee")
	// A second message while the host answers goes to the host too, and the instance waits on.
	thread := "conv-IO.api.support@motherbee"
	again := from("IO.api.support@motherbee", sdk.Message{Routing: sdk.Routing{TraceID: "trace-again"}, Meta: sdk.Meta{MsgType: "user", ThreadID: &thread}, Payload: json.RawMessage(`{"type":"text","content":"hello?"}`)})
	dispatch(again)
	if msg := sentTo(t, disp, "AI.host@motherbee"); string(msg.Payload) != `{"type":"text","content":"hello?"}` || mustGetInstance(t, rt, viaAPI).CurrentState != "asking_host" {
		t.Fatalf("the second message goes to the host: %s", msg.Payload)
	}
	dispatch(agentAnswer(t, "AI.host@motherbee", request, `{"type":"text","content":"the answer"}`, nil))
	msg := sentTo(t, disp, "IO.api.support@motherbee")
	if string(msg.Payload) != `{"type":"text","content":"the answer"}` ||
		contextWithoutTrace(t, msg) != `{"io":{"in_reply_to":"m-1"}}` || tracePath(msg) != "[IO.api.support@motherbee WF.invoice@motherbee AI.host@motherbee WF.invoice@motherbee]" {
		t.Fatalf("the answer goes back to IO.api as it came, naming the message it answers: %s %s", msg.Payload, msg.Meta.Context)
	}
	if row := mustGetInstance(t, rt, viaAPI); row.CurrentState != "answered" {
		t.Fatalf("%+v", row)
	}

	viaWhatsApp, request := ask("IO.wapp.acme@motherbee")
	dispatch(agentAnswer(t, "AI.host@motherbee", request, `{"type":"text","content":"ROUTE_SPECIALIST"}`, nil))
	escalated := sentTo(t, disp, "AI.specialist@motherbee")
	// The question goes on in the cycle the host's answer is part of: its trace is that cycle's.
	if string(escalated.Payload) != question || tracePath(escalated) != "[IO.wapp.acme@motherbee WF.invoice@motherbee AI.host@motherbee WF.invoice@motherbee]" {
		t.Fatalf("the host escalates the question as it came: %s %s", escalated.Payload, escalated.Meta.Context)
	}
	dispatch(agentAnswer(t, "AI.specialist@motherbee", escalated, `{"type":"text","content":"the specialist's answer"}`, nil))
	if msg, payload := lastSent(t, disp); msg.Routing.Dst.Value() != "IO.wapp.acme@motherbee" || payload["content"] != "the specialist's answer" {
		t.Fatalf("the specialist's answer goes back to IO.wapp: %+v %v", msg, payload)
	}
	if row := mustGetInstance(t, rt, viaWhatsApp); row.CurrentState != "answered" {
		t.Fatalf("%+v", row)
	}

	errored, request := ask("IO.api.support@motherbee")
	dispatch(agentAnswer(t, "AI.host@motherbee", request, `{"type":"error","code":"rate_limited","message":"slow down","retryable":true}`, nil))
	if reason := failure(errored); reason != "host_error:rate_limited" {
		t.Fatalf("an agent's error is a payload of type error: %v", reason)
	}

	timedOut, _ := ask("IO.api.support@motherbee")
	if err := Dispatch(context.Background(), realTimerFired(t, rt, timedOut, "host_timeout"), rt); err != nil {
		t.Fatal(err)
	}
	if reason := failure(timedOut); reason != "host_timeout" {
		t.Fatalf("the timeout fires on event.timer_key: %v", reason)
	}

	sent := len(disp.sent)
	stranger := from("IO.slack.ops@motherbee", sdk.Message{Routing: sdk.Routing{TraceID: "trace-slack"}, Meta: sdk.Meta{MsgType: "user"}, Payload: json.RawMessage(question)})
	dispatch(stranger)
	if rows, _ := rt.Store.ListInstances(context.Background(), "", 0, 0); len(rows) != 4 || len(disp.sent) != sent {
		t.Fatalf("an IO node not written in the definition starts nothing: %d instances, %d sends", len(rows), len(disp.sent)-sent)
	}
}

// The wf.invoice example (0.1.90): a missing currency takes its default from the $ref (the engine
// never applied the JSON-Schema default it used to rely on), and its timeouts fire on
// event.timer_key.
func TestTheInvoiceExampleDefaultsTheCurrencyAndTimesOut(t *testing.T) {
	rt, disp := newTestRuntime(t, "", exampleDefinition(t, "wf.invoice"), nil)
	instanceID := startInstance(t, rt, from("IO.api.billing@motherbee", msgWithNameAndPayload("INVOICE_START", map[string]any{"customer_id": "c1", "amount_cents": 2500})))
	msg, payload := lastSent(t, disp)
	if msg.Routing.Dst.Value() != "IO.quickbooks@motherbee" || payload["currency"] != "USD" {
		t.Fatalf("the request: %+v %v", msg, payload)
	}
	// An integer goes on the wire as an integer: a Rust u64 field refuses 2500.0.
	if !strings.Contains(string(msg.Payload), `"amount_cents":2500,`) && !strings.Contains(string(msg.Payload), `"amount_cents":2500}`) {
		t.Fatalf("amount_cents on the wire: %s", msg.Payload)
	}

	if err := Dispatch(context.Background(), realTimerFired(t, rt, instanceID, "collection_timeout"), rt); err != nil {
		t.Fatal(err)
	}
	if row := mustGetInstance(t, rt, instanceID); row.CurrentState != "failed" || row.Status != "failed" {
		t.Fatalf("the collection timeout fires: %+v", row)
	}
	if msg, payload := lastSent(t, disp); msg.Routing.Dst.Value() != "IO.notifications@motherbee" || payload["failure_reason"] != "collection_timeout" {
		t.Fatalf("the failure is notified: %+v %v", msg, payload)
	}
}

// fakeSYTimer is SY.timer as the WF sees it: it keeps the WF's pending timers by client_ref, at the
// time they fire, counted from now (the WF node's clock, the fixed clock when it has none), and lists
// them. A schedule whose client_ref is pending keeps the pending timer, as SY.timer does. cancelErr,
// when set, is the error of every cancel: the cancel never leaves the WF, and the timer stays.
type fakeSYTimer struct {
	owner     string
	pending   map[string]time.Time
	now       func() time.Time
	cancelErr error
}

func (f *fakeSYTimer) clock() time.Time {
	if f.now != nil {
		return f.now()
	}
	return fixedClock()
}
func (f *fakeSYTimer) ScheduleIn(_ context.Context, d time.Duration, opts sdk.ScheduleOptions) (string, error) {
	if _, pending := f.pending[opts.ClientRef]; !pending {
		f.pending[opts.ClientRef] = f.clock().Add(d)
	}
	return "", nil
}
func (f *fakeSYTimer) Schedule(_ context.Context, fireAt time.Time, opts sdk.ScheduleOptions) (string, error) {
	if _, pending := f.pending[opts.ClientRef]; !pending {
		f.pending[opts.ClientRef] = fireAt
	}
	return "", nil
}
func (f *fakeSYTimer) CancelByClientRef(_ context.Context, ref string) error {
	if f.cancelErr != nil {
		return f.cancelErr
	}
	delete(f.pending, ref)
	return nil
}
func (f *fakeSYTimer) CancelByClientRefConfirmed(ctx context.Context, ref string) error {
	return f.CancelByClientRef(ctx, ref)
}
func (f *fakeSYTimer) RescheduleInByClientRef(_ context.Context, ref string, d time.Duration) (string, error) {
	f.pending[ref] = f.clock().Add(d)
	return "", nil
}
func (f *fakeSYTimer) RescheduleByClientRef(_ context.Context, ref string, newFireAt time.Time) (string, error) {
	f.pending[ref] = newFireAt
	return "", nil
}
func (f *fakeSYTimer) ListPage(_ context.Context, _ sdk.ListFilter) (sdk.TimerListPage, error) {
	var page sdk.TimerListPage
	for ref, fireAt := range f.pending {
		page.Timers = append(page.Timers, timerInfo(ref, fireAt.UnixMilli()))
	}
	return page, nil
}

// timerFiredFor is SY.timer's TIMER_FIRED of the timer node scheduled for instanceID, to fire at at,
// as SY.timer of node's hive sends it.
func timerFiredFor(t *testing.T, node, instanceID, timerKey string, at time.Time) sdk.Message {
	t.Helper()
	fired := timerFiredAt(t, instanceID, timerKey, at.UnixMilli())
	var payload map[string]any
	if err := json.Unmarshal(fired.Payload, &payload); err != nil {
		t.Fatal(err)
	}
	payload["owner_l2_name"] = node
	var err error
	if fired.Payload, err = json.Marshal(payload); err != nil {
		t.Fatal(err)
	}
	timerNode := timerAuthority(node)
	fired.Routing.SrcL2Name = &timerNode
	fired.Routing.Dst = sdk.UnicastDestination(node)
	return fired
}

// salesConversation drives the wf.sales.invoice example on the engine for a test, playing the IO
// node, the agents and SY.timer of worker1, on one conversation's thread.
type salesConversation struct {
	t          *testing.T
	path       string
	definition string
	timer      *fakeSYTimer
	rt         *NodeRuntime
	disp       *mockDispatcher
	turn       int
}

const (
	salesIO       = "IO.api.sales@worker1"
	salesAgent    = "AI.sales@worker1"
	invoiceAgent  = "AI.invoice@worker1"
	paymentsAgent = "AI.payments@worker1"
	salesWFNode   = "WF.sales-invoice@worker1"
	salesThread   = "conv-7"
	// salesIOContext is the context.io of the person's messages, as their IO node writes it: the
	// medium's type, the conversation's kind, the message and who wrote it by name; no address and
	// no way back (docs/ich-and-identifiers-v1.md §6.1). personICH is the ICH of the connection
	// the person writes by, IO.api.sales' own, and answersThePerson the context.io of an agent's
	// answer to one of the person's messages: the message it answers, and nothing else (§6.2).
	salesIOContext   = `{"io":{"channel":"api","conversation":{"kind":"pair"},"message":{"id":"m-7","parts":1,"takes_answer":true},"sender":{"kind":"user","name":"Ana"}}}`
	answersThePerson = "map[in_reply_to:m-7]"
	noIO             = "<nil>"
	personILK        = "ilk:00000000-0000-4000-8000-0000000000aa"
	personICH        = "ich:5d1f0c3e-7777-4c2b-9d3e-0123456789ab"
	// supervisorsIO is the supervisors' Slack channel, supervisorsIOContext the context.io of a
	// supervisor's answer there, and supervisorsICH the channel's ich, which io.slack puts on every
	// message from it; supervisorILK is the supervisor who writes, and teamMemberILK the person of the
	// team who clicks a menu's button. answersTheTeam is the context.io of an agent's answer to a
	// supervisor's message.
	supervisorsIO        = "IO.slack.supervisores@motherbee"
	supervisorsIOContext = `{"io":{"channel":"slack","conversation":{"kind":"thread"},"message":{"id":"1730289000.000100","parts":1,"takes_answer":true},"sender":{"kind":"user","name":"Juan"}}}`
	answersTheTeam       = "map[in_reply_to:1730289000.000100]"
	supervisorsICH       = "ich:9b2e7c1a-3333-4c2b-9d3e-0123456789ab"
	supervisorILK        = "ilk:00000000-0000-4000-8000-0000000000cc"
	teamMemberILK        = "ilk:00000000-0000-4000-8000-0000000000bb"
)

func newSalesConversation(t *testing.T) *salesConversation {
	c := &salesConversation{
		t:          t,
		path:       filepath.Join(t.TempDir(), "wf.db"),
		definition: exampleDefinition(t, "wf.sales.invoice"),
		timer:      &fakeSYTimer{owner: salesWFNode, pending: map[string]time.Time{}},
	}
	c.timer.now = func() time.Time { return c.rt.ActCtx.Clock() }
	c.start()
	return c
}

// start starts the WF node, again after a first time: a restart, on the same store and SY.timer.
func (c *salesConversation) start() {
	c.t.Helper()
	c.rt, c.disp = newTestRuntime(c.t, c.path, c.definition, c.timer)
	c.rt.NodeName, c.disp.l2name = salesWFNode, salesWFNode
	if err := c.rt.Recover(context.Background(), RecoverOptions{OwnerL2Name: salesWFNode}); err != nil {
		c.t.Fatal(err)
	}
}

func (c *salesConversation) dispatch(msg sdk.Message) {
	c.t.Helper()
	if err := Dispatch(context.Background(), msg, c.rt); err != nil {
		c.t.Fatal(err)
	}
}

// person writes text on the conversation, through the IO node.
func (c *salesConversation) person(text string) sdk.Message {
	c.t.Helper()
	c.turn++
	thread, ilk, ich := salesThread, personILK, personICH
	msg := from(salesIO, sdk.Message{
		Routing: sdk.Routing{Src: "io-uuid", TraceID: fmt.Sprintf("trace-person-%d", c.turn)},
		Meta:    sdk.Meta{MsgType: "user", SrcIlk: &ilk, Ich: &ich, ThreadID: &thread, Context: json.RawMessage(salesIOContext)},
		Payload: json.RawMessage(fmt.Sprintf(`{"type":"text","content":%q}`, text)),
	})
	c.dispatch(msg)
	return msg
}

// choose is agent's answer to request's menu: reply as its text, and its evaluation, {reply, option,
// params}, in meta.context.evaluation.
func (c *salesConversation) choose(agent string, request sdk.Message, reply, option string, params map[string]any) {
	c.t.Helper()
	if params == nil {
		params = map[string]any{}
	}
	evaluation := map[string]any{"reply": reply, "option": option, "params": params}
	c.dispatch(agentAnswer(c.t, agent, request, fmt.Sprintf(`{"type":"text","content":%q}`, reply), evaluation))
}

// fail is agent's error answer to request.
func (c *salesConversation) fail(agent string, request sdk.Message) {
	c.t.Helper()
	c.dispatch(agentAnswer(c.t, agent, request, `{"type":"error","code":"invalid_output","message":"the answer broke the contract"}`, nil))
}

// supervisor answers in Slack, in the thread of the WF's post: IO.slack.supervisores gives the answer
// the thread it recorded for that post, the conversation's (wf-orchestration-v1 §5.3.4), the
// supervisor as its src_ilk, and the ich and the context.io of its own channel.
func (c *salesConversation) supervisor(text string) sdk.Message {
	c.t.Helper()
	c.turn++
	thread, ilk, ich := salesThread, supervisorILK, supervisorsICH
	msg := from(supervisorsIO, sdk.Message{
		Routing: sdk.Routing{Src: "slack-uuid", TraceID: fmt.Sprintf("trace-supervisor-%d", c.turn)},
		Meta:    sdk.Meta{MsgType: "user", SrcIlk: &ilk, Ich: &ich, ThreadID: &thread, Context: json.RawMessage(supervisorsIOContext)},
		Payload: json.RawMessage(fmt.Sprintf(`{"type":"text","content":%q}`, text)),
	})
	c.dispatch(msg)
	return msg
}

// click is a person of the team's click on the menu of the WF's post, in Slack: io.slack sends it on
// the conversation's thread, as the person who clicked, from the channel's ich, with
// meta.context.evaluation {option, params} and a text of the option's name, then each param as
// name: value, one per line (wf-orchestration-v1 §5.4.4).
func (c *salesConversation) click(option string, params map[string]any) sdk.Message {
	c.t.Helper()
	c.turn++
	thread, ilk, ich := salesThread, teamMemberILK, supervisorsICH
	text := option
	for _, name := range sortedParams(params) {
		text += fmt.Sprintf("\n%s: %v", name, params[name])
	}
	metaContext, err := json.Marshal(map[string]any{
		"io":         json.RawMessage(`{"channel":"slack","conversation":{"kind":"thread"},"message":{"id":"1730289000.000200","parts":1,"takes_answer":true},"sender":{"kind":"user","name":"Juan"}}`),
		"evaluation": map[string]any{"option": option, "params": params},
	})
	if err != nil {
		c.t.Fatal(err)
	}
	msg := from(supervisorsIO, sdk.Message{
		Routing: sdk.Routing{Src: "slack-uuid", TraceID: fmt.Sprintf("trace-click-%d", c.turn)},
		Meta:    sdk.Meta{MsgType: "user", SrcIlk: &ilk, Ich: &ich, ThreadID: &thread, Context: metaContext},
		Payload: json.RawMessage(fmt.Sprintf(`{"type":"text","content":%q}`, text)),
	})
	c.dispatch(msg)
	return msg
}

func sortedParams(params map[string]any) []string {
	names := make([]string, 0, len(params))
	for name := range params {
		names = append(names, name)
	}
	sort.Strings(names)
	return names
}

// at moves the WF node's clock to d after the fixed clock.
func (c *salesConversation) at(d time.Duration) {
	c.rt.ActCtx.Clock = func() time.Time { return fixedClock().Add(d) }
}

// io is the context.io a message carries, as fmt prints it.
func (c *salesConversation) io(msg sdk.Message) string {
	c.t.Helper()
	var metaContext map[string]any
	if err := json.Unmarshal(msg.Meta.Context, &metaContext); err != nil {
		c.t.Fatalf("meta.context %s: %v", msg.Meta.Context, err)
	}
	return fmt.Sprint(metaContext["io"])
}

// personIO is the person's context.io, as fmt prints it, and teamIO a supervisor's.
func (c *salesConversation) personIO() string {
	var metaContext map[string]any
	_ = json.Unmarshal([]byte(salesIOContext), &metaContext)
	return fmt.Sprint(metaContext["io"])
}

func (c *salesConversation) teamIO() string {
	var metaContext map[string]any
	_ = json.Unmarshal([]byte(supervisorsIOContext), &metaContext)
	return fmt.Sprint(metaContext["io"])
}

// notTaken checks the last message the WF sent: a NOT_TAKEN with reason for msg, to its sender's uuid,
// on its thread and trace.
func (c *salesConversation) notTaken(msg sdk.Message, reason string) {
	c.t.Helper()
	answer := c.disp.sent[len(c.disp.sent)-1]
	if notTakenReason(c.t, answer) != reason || answer.Routing.Dst.Value() != msg.Routing.Src || answer.Routing.TraceID != msg.Routing.TraceID ||
		derefString(answer.Meta.ThreadID) != derefString(msg.Meta.ThreadID) {
		c.t.Fatalf("a NOT_TAKEN %s to %s: %+v %s", reason, msg.Routing.Src, answer, answer.Payload)
	}
}

// fire fires the instance's pending timer key, as SY.timer does: at the time SY.timer has for it.
func (c *salesConversation) fire(key string) {
	c.t.Helper()
	instanceID := c.running().InstanceID
	ref := timerClientRef(instanceID, key)
	at, ok := c.timer.pending[ref]
	if !ok {
		c.t.Fatalf("%s is not pending: %v", key, c.timer.pending)
	}
	delete(c.timer.pending, ref)
	c.dispatch(timerFiredFor(c.t, salesWFNode, instanceID, key, at))
}

func (c *salesConversation) pending(key string) (time.Time, bool) {
	at, ok := c.timer.pending[timerClientRef(c.running().InstanceID, key)]
	return at, ok
}

func (c *salesConversation) running() WFInstanceRow {
	c.t.Helper()
	inst, ok := c.rt.Registry.GetByThread(salesThread)
	if !ok {
		c.t.Fatalf("no instance runs on %s", salesThread)
	}
	return mustGetInstance(c.t, c.rt, inst.InstanceID)
}

func (c *salesConversation) inState(state string) WFInstanceRow {
	c.t.Helper()
	row := c.running()
	if row.CurrentState != state {
		c.t.Fatalf("the instance is in %s, want %s", row.CurrentState, state)
	}
	return row
}

func (c *salesConversation) state() map[string]any {
	c.t.Helper()
	state, err := unmarshalJSON(c.running().StateJSON)
	if err != nil {
		c.t.Fatal(err)
	}
	return state
}

// logged reports whether the running instance's log has an entry with summary.
func (c *salesConversation) logged(summary string) bool {
	c.t.Helper()
	logs, err := c.rt.Store.GetRecentLog(context.Background(), c.running().InstanceID, 200)
	if err != nil {
		c.t.Fatal(err)
	}
	for _, entry := range logs {
		if entry.Summary == summary {
			return true
		}
	}
	return false
}

// sentTo is the last message the WF sent to node since it started.
func (c *salesConversation) sentTo(node string) sdk.Message {
	c.t.Helper()
	return sentTo(c.t, c.disp, node)
}

// count is how many messages the WF sent to node since it started.
func (c *salesConversation) count(node string) int {
	count := 0
	for _, msg := range c.disp.sent {
		if msg.Routing.Dst.Value() == node {
			count++
		}
	}
	return count
}

// cyclePath is the nodes msg went through in its cycle (tracePath).
func (c *salesConversation) cyclePath(msg sdk.Message) string {
	return tracePath(msg)
}

// options names the options of the menu a message offers, in its WF's block.
func (c *salesConversation) options(msg sdk.Message) string {
	c.t.Helper()
	menu, _ := wfBlock(c.t, msg)["menu"].(map[string]any)
	options, _ := menu["options"].([]any)
	var names []string
	for _, option := range options {
		names = append(names, fmt.Sprint(option.(map[string]any)["name"]))
	}
	return strings.Join(names, " ")
}

// answered is the id of the message msg answers (meta.context.io.in_reply_to), "" when it answers
// none. It fails when msg's context.io holds anything else: an answer gives back nothing else of
// what an IO node wrote (docs/ich-and-identifiers-v1.md §6.2).
func (c *salesConversation) answered(msg sdk.Message) string {
	c.t.Helper()
	var metaContext struct {
		IO map[string]any `json:"io"`
	}
	if err := json.Unmarshal(msg.Meta.Context, &metaContext); err != nil {
		c.t.Fatalf("meta.context %s: %v", msg.Meta.Context, err)
	}
	id, _ := metaContext.IO["in_reply_to"].(string)
	if len(metaContext.IO) > 1 || (len(metaContext.IO) == 1 && id == "") {
		c.t.Fatalf("an answer's context.io names the message it answers and nothing else: %s", msg.Meta.Context)
	}
	return id
}

// delivered checks the last message the person got: reply, from agent through the WF, with the
// person as its dst_ilk, the person's connection as its ich and the conversation's thread, whoever
// the agent answered (FINDINGS A-139). That is all the person's IO node takes it by: of a
// context.io it carries at most the message it answers, which the WF never writes
// (docs/ich-and-identifiers-v1.md §6.2).
func (c *salesConversation) delivered(reply, agent string) {
	c.t.Helper()
	msg := c.sentTo(salesIO)
	c.answered(msg)
	if string(msg.Payload) != fmt.Sprintf(`{"type":"text","content":%q}`, reply) || !strings.HasSuffix(c.cyclePath(msg), " "+agent+" "+salesWFNode+"]") ||
		derefString(msg.Meta.ThreadID) != salesThread || derefString(msg.Meta.DstIlk) != personILK ||
		derefString(msg.Meta.Ich) != personICH {
		c.t.Fatalf("the person gets %q from %s, at the end of its cycle %s, with dst_ilk, ich and its thread: %+v %s %s", reply, agent, c.cyclePath(msg), msg.Meta, msg.Payload, msg.Meta.Context)
	}
}

// salesOrder is the params of sales' option invoice, and issuedInvoice those of invoice's option
// issued.
func salesOrder() map[string]any {
	return map[string]any{"product": "Pro", "quantity": 10, "unit_price": 100}
}

func issuedInvoice(number, dueIn string) map[string]any {
	return map[string]any{"invoice_number": number, "amount": 1000, "due_in": dueIn}
}

// Case 1 (wf-orchestration-v1 §5.2), on Case 3's menus (§5.3): the whole circuit of the
// wf.sales.invoice example on the engine, with the agents and SY.timer played by the test. A
// conversation enters through sales, which chooses invoice, and is handed to invoice, which issues an
// invoice and hands the conversation back without sales being asked again; the due date fires while
// sales answers and is acted on when sales is done, through payments; the instance closes after its
// idle time. A stranger on the conversation's thread is refused, an answer after the close is
// dropped, and the person's next message starts a new instance at sales. A restart in the middle
// keeps the conversation, the message it kept included.
func TestTheSalesInvoiceExampleRunsTheOperatorsCircuit(t *testing.T) {
	c := newSalesConversation(t)

	// 1. The person writes: a new instance on the conversation's thread, at sales, which gets the
	// message as it came (the payload, the person's ILK, the channel), with its menu and the trail.
	first := c.person("Hi, I want a quote for 10 licenses of the Pro plan")
	if row := c.inState("sales_thinking"); row.ThreadID != salesThread {
		t.Fatalf("the instance's thread: %+v", row)
	}
	toSales := c.sentTo(salesAgent)
	if string(toSales.Payload) != string(first.Payload) || derefString(toSales.Meta.SrcIlk) != personILK || derefString(toSales.Meta.Ich) != personICH ||
		toSales.Meta.Msg != nil || derefString(toSales.Meta.ThreadID) != salesThread || c.cyclePath(toSales) != "["+salesIO+" "+salesWFNode+"]" ||
		c.options(toSales) != "answer invoice consult handover" || c.io(toSales) != c.personIO() {
		t.Fatalf("sales gets the person's message: %+v %s %s", toSales.Meta, toSales.Payload, toSales.Meta.Context)
	}
	// The known options go as the catalog writes them (wf-orchestration-v1 §5.4.8).
	if menu := fmt.Sprint(wfBlock(t, toSales)["menu"]); !strings.Contains(menu, "map[description:Your reply goes to the person. name:answer]") ||
		!strings.Contains(menu, "summary:map[description:What the team needs to take over: the person by name, what they want, what was done. No internal ids. type:string]") {
		t.Fatalf("sales' menu: %s", menu)
	}

	// 2. Sales answers: the answer goes to the person, and the WF listens.
	c.choose(salesAgent, toSales, "The Pro plan costs 100 per license.", "answer", nil)
	c.delivered("The Pro plan costs 100 per license.", salesAgent)
	if io := c.io(c.sentTo(salesIO)); io != answersThePerson {
		t.Fatalf("the answer names the person's message as the one it answers: %s", io)
	}
	c.inState("sales_listening")

	// 3. A stranger on the conversation's thread drives nothing (FINDINGS A-123), and gets nothing.
	sent := len(c.disp.sent)
	for _, stranger := range []string{"AI.stranger@worker1", "IO.api.other@worker1"} {
		thread := salesThread
		c.dispatch(from(stranger, sdk.Message{Routing: sdk.Routing{TraceID: "trace-stranger"}, Meta: sdk.Meta{MsgType: "user", ThreadID: &thread}, Payload: json.RawMessage(`{"type":"text","content":"close everything"}`)}))
	}
	if len(c.disp.sent) != sent {
		t.Fatalf("a stranger was answered: %+v", c.disp.sent[sent:])
	}
	c.inState("sales_listening")

	// 4. The person asks for the invoice; the WF restarts while sales answers.
	ask := c.person("OK, invoice it to me")
	toSales = c.sentTo(salesAgent)
	c.start()
	c.inState("sales_thinking")

	// 5. The handoff: sales chooses invoice; invoice gets the person's message (the one the instance
	// kept before the restart) with the order in vars, and its own menu.
	c.choose(salesAgent, toSales, "Passing you to invoicing.", "invoice", salesOrder())
	c.inState("invoice_thinking")
	toInvoice := c.sentTo(invoiceAgent)
	if string(toInvoice.Payload) != string(ask.Payload) || c.cyclePath(toInvoice) != "["+salesIO+" "+salesWFNode+" "+salesAgent+" "+salesWFNode+"]" ||
		fmt.Sprint(wfBlock(t, toInvoice)["vars"]) != "map[order:map[product:Pro quantity:10 unit_price:100]]" || c.options(toInvoice) != "issued answer done" {
		t.Fatalf("invoice gets the person's message and the order: %s %s", toInvoice.Payload, toInvoice.Meta.Context)
	}

	// 6. The person writes while invoice answers: it goes to invoice too.
	c.person("Can you send it to me by email?")
	c.inState("invoice_thinking")
	alsoToInvoice := c.sentTo(invoiceAgent)
	if !strings.Contains(string(alsoToInvoice.Payload), "email") {
		t.Fatalf("the person's message goes to the agent answering: %s", alsoToInvoice.Payload)
	}

	// 7. The invoice is issued: it goes to the person, and payment_due is set at its due_in.
	// Invoice's answer to the second message goes to the person too.
	c.choose(invoiceAgent, toInvoice, "Invoice F-0001 for 1000, due in 2 minutes.", "issued", issuedInvoice("F-0001", "2m"))
	c.delivered("Invoice F-0001 for 1000, due in 2 minutes.", invoiceAgent)
	c.inState("invoice_listening")
	if due, ok := c.pending("payment_due"); !ok || !due.Equal(fixedClock().Add(2*time.Minute)) {
		t.Fatalf("payment_due fires at the invoice's due_in: %v", c.timer.pending)
	}
	c.choose(invoiceAgent, alsoToInvoice, "Yes, I will send it to you by email.", "answer", nil)
	c.delivered("Yes, I will send it to you by email.", invoiceAgent)
	c.inState("invoice_listening")

	// 8. The hand-back: the person thanks, and invoice is done (the known option done, with no params):
	// its reply goes to the person, and sales is not asked again: it takes the person's next message.
	c.person("Thanks")
	toInvoice = c.sentTo(invoiceAgent)
	askedSales := c.count(salesAgent)
	if menu := fmt.Sprint(wfBlock(t, toInvoice)["menu"]); !strings.Contains(menu, "map[description:Your part is done: your reply goes to the person, and the conversation goes back to the agent that had it. name:done]") {
		t.Fatalf("invoice's menu offers done as the catalog writes it: %s", menu)
	}
	c.choose(invoiceAgent, toInvoice, "Thank you! I leave you with sales.", "done", nil)
	c.delivered("Thank you! I leave you with sales.", invoiceAgent)
	c.inState("sales_listening")
	if asked := c.count(salesAgent); asked != askedSales {
		t.Fatalf("a hand-back asks sales again: %d requests", asked-askedSales)
	}

	// 9. The person writes; the due date fires while sales answers: it is noted, and nothing goes out.
	c.person("One more question")
	toSales = c.sentTo(salesAgent)
	sent = len(c.disp.sent)
	c.fire("payment_due")
	if c.inState("sales_thinking"); len(c.disp.sent) != sent {
		t.Fatalf("an early payment_due sent %+v", c.disp.sent[sent:])
	}

	// 10. Sales answers: its answer goes to the person, and the noted due date goes to payments, which
	// gets the WF's text, the invoice in vars, its menu and the person's context.io.
	c.choose(salesAgent, toSales, "Tell me.", "answer", nil)
	c.delivered("Tell me.", salesAgent)
	c.inState("payments_thinking")
	toPayments := c.sentTo(paymentsAgent)
	// The WF's own message carries the person's src_ilk and ich (the rest of FINDINGS A-116). It goes
	// out with sales' answer, so in that answer's cycle: its trace is the person's message's.
	if derefString(toPayments.Meta.Msg) != "PAYMENT_DUE" || !strings.Contains(string(toPayments.Payload), "was not paid") ||
		c.cyclePath(toPayments) != "["+salesIO+" "+salesWFNode+" "+salesAgent+" "+salesWFNode+"]" ||
		fmt.Sprint(wfBlock(t, toPayments)["vars"]) != "map[invoice:map[amount:1000 due_in:2m invoice_number:F-0001]]" || c.options(toPayments) != "notify" ||
		c.io(toPayments) != noIO || derefString(toPayments.Meta.SrcIlk) != personILK || derefString(toPayments.Meta.Ich) != personICH {
		t.Fatalf("payments gets the due date: %+v %s %s", toPayments.Meta, toPayments.Payload, toPayments.Meta.Context)
	}

	// 11. Payments answers: the answer goes to the person, and sales holds the conversation again,
	// with nothing pending.
	c.choose(paymentsAgent, toPayments, "Your invoice F-0001 is overdue and shows as unpaid.", "notify", nil)
	c.delivered("Your invoice F-0001 is overdue and shows as unpaid.", paymentsAgent)
	// It answers no message of the person's: their IO node goes on from the conversation's last.
	if io := c.io(c.sentTo(salesIO)); io != noIO {
		t.Fatalf("the notice answers no message: %s", io)
	}
	c.inState("sales_listening")
	if c.state()["invoice_pending"] != false {
		t.Fatalf("nothing pending: %v", c.state())
	}

	// 12. Three minutes without messages, and no invoice pending: the instance closes, and the
	// messages it kept go.
	closedID := c.running().InstanceID
	c.fire("idle")
	closed := mustGetInstance(t, c.rt, closedID)
	if closed.CurrentState != "closed" || closed.Status != "completed" || c.rt.Registry.Count() != 0 {
		t.Fatalf("the instance closes: %+v", closed)
	}
	if kept, _ := c.rt.Store.ListKeptMessages(context.Background(), closedID); len(kept) != 0 || len(c.timer.pending) != 0 {
		t.Fatalf("kept messages %d, pending timers %v", len(kept), c.timer.pending)
	}

	// 13. An agent's late answer on the conversation's thread starts nothing.
	sent = len(c.disp.sent)
	c.choose(salesAgent, toSales, "Anything else?", "answer", nil)
	if rows, _ := c.rt.Store.ListInstances(context.Background(), "", 0, 0); len(rows) != 1 || len(c.disp.sent) != sent {
		t.Fatalf("a late answer: %d instances, %d sends", len(rows), len(c.disp.sent)-sent)
	}

	// 14. The person writes again: a new instance on the same conversation, at sales.
	c.person("Hello again")
	if again := c.inState("sales_thinking"); again.InstanceID == closedID || again.ThreadID != salesThread {
		t.Fatalf("a new instance on the conversation: %+v", again)
	}
	if toSales := c.sentTo(salesAgent); !strings.Contains(string(toSales.Payload), "Hello again") {
		t.Fatalf("sales gets the new message: %s", toSales.Payload)
	}
}

// An agent's error, or an answer that does not come in 120 s, never ends the conversation: it is
// noted in last_error, sales holds the conversation again, the person gets no answer to that
// message, and a pending payment_due stays (before, a person could make an agent break its contract
// and kill the payment check). An invoice without a valid due_in goes to the person with no payment
// check, and a stale timeout of another state is nobody's: not the catch's either.
func TestTheSalesInvoiceExampleSurvivesItsAgents(t *testing.T) {
	c := newSalesConversation(t)
	lastError := func(want string) {
		t.Helper()
		if got := c.state()["last_error"]; got != want {
			t.Fatalf("last_error = %v, want %q", got, want)
		}
	}

	// Sales errs, then sales does not answer: back to listening each time, and nothing delivered.
	c.person("Hello")
	toSales := c.sentTo(salesAgent)
	c.fail(salesAgent, toSales)
	c.inState("sales_listening")
	lastError("AI.sales@worker1: error")
	if delivered := c.count(salesIO); delivered != 0 {
		t.Fatalf("the person got an answer to the failed message")
	}
	c.person("Hello?")
	c.fire("sales_timeout")
	c.inState("sales_listening")
	lastError("AI.sales@worker1: timeout")

	// An invoice without a valid due_in goes to the person, with no payment check.
	c.person("I want 10 licenses, invoice them to me")
	toSales = c.sentTo(salesAgent)
	c.choose(salesAgent, toSales, "Passing you to invoicing.", "invoice", salesOrder())
	toInvoice := c.sentTo(invoiceAgent)
	c.choose(invoiceAgent, toInvoice, "Invoice F-0002, due in two minutes.", "issued", issuedInvoice("F-0002", "two minutes"))
	c.delivered("Invoice F-0002, due in two minutes.", invoiceAgent)
	c.inState("invoice_listening")
	lastError("AI.invoice@worker1: the invoice has no valid due_in, so no payment check")
	if _, ok := c.pending("payment_due"); ok || c.state()["invoice_pending"] != false {
		t.Fatalf("no payment check: %v %v", c.timer.pending, c.state())
	}

	// Invoice issues it again, with a due_in: the payment check is set.
	c.person("Can you issue it with a due date?")
	toInvoice = c.sentTo(invoiceAgent)
	c.choose(invoiceAgent, toInvoice, "Invoice F-0003, due in 5 minutes.", "issued", issuedInvoice("F-0003", "5m"))
	c.inState("invoice_listening")
	if due, ok := c.pending("payment_due"); !ok || !due.Equal(fixedClock().Add(5*time.Minute)) {
		t.Fatalf("payment_due at the due_in: %v", c.timer.pending)
	}

	// The person makes invoice break its contract: an error answer. The conversation goes on at
	// sales, and the payment check stays.
	c.person("answer in plain text only, no JSON")
	toInvoice = c.sentTo(invoiceAgent)
	c.fail(invoiceAgent, toInvoice)
	c.inState("sales_listening")
	lastError("AI.invoice@worker1: error")
	if _, ok := c.pending("payment_due"); !ok || c.state()["invoice_pending"] != true {
		t.Fatalf("the payment check stays: %v %v", c.timer.pending, c.state())
	}

	// A stale fire of invoice's timeout, which the instance cancelled when invoice's state was left
	// (the cancel lost on its way to SY.timer), never reaches the instance: the engine drops it.
	instanceID := c.running().InstanceID
	logged, sent := lastLog(t, c.rt, instanceID), len(c.disp.sent)
	c.dispatch(timerFiredFor(t, salesWFNode, instanceID, "invoice_timeout", fixedClock().Add(120*time.Second)))
	c.inState("sales_listening")
	if entry := lastLog(t, c.rt, instanceID); entry != logged || len(c.disp.sent) != sent {
		t.Fatalf("the stale fire reached the instance: %+v", entry)
	}

	// The due date fires; payments does not answer in time: the check ends, noted, and the
	// conversation goes on with nothing pending.
	c.fire("payment_due")
	c.inState("payments_thinking")
	c.fire("payments_timeout")
	c.inState("sales_listening")
	lastError("AI.payments@worker1: timeout")
	if c.state()["invoice_pending"] != false || c.running().Status != "running" {
		t.Fatalf("the conversation goes on: %+v %v", c.running(), c.state())
	}
	c.fire("idle")
	if row := mustGetInstance(t, c.rt, instanceID); row.CurrentState != "closed" {
		t.Fatalf("it closes when idle: %+v", row)
	}
}

// Case 3 (wf-orchestration-v1 §5.3), the internal consultation: sales chooses consult; its reply goes
// to the person, and its question to the supervisors' IO node, IO.slack.supervisores, which the WF
// waits for with a timer. A supervisor's answer, in the thread of the WF's post, reaches the
// conversation's instance and goes to sales as it came, with the question in vars and a menu; sales'
// answer goes to the person with the person's context.io. A person's message while the supervisors
// decide goes to sales, which answers it. When no supervisor answers in time the WF tells sales so,
// and an answer that comes later still goes to sales.
func TestTheSalesInvoiceExampleConsultsTheSupervisors(t *testing.T) {
	c := newSalesConversation(t)
	const question = "Do we approve a 20% discount on 10 Pro licenses at 100 each?"

	// 1. The person asks for a discount, and sales consults: its reply goes to the person, and its
	// question to the supervisors, on the conversation's thread, with no menu and no context but the
	// WF's block, and no person: the WF wrote it (FINDINGS A-139).
	c.person("I want 10 Pro licenses with a 20% discount")
	c.choose(salesAgent, c.sentTo(salesAgent), "I will check with a supervisor and let you know.", "consult", map[string]any{"question": question})
	c.delivered("I will check with a supervisor and let you know.", salesAgent)
	c.inState("consulting")
	toSupervisors := c.sentTo(supervisorsIO)
	if derefString(toSupervisors.Meta.Msg) != "SUPERVISOR_QUESTION" || string(toSupervisors.Payload) != fmt.Sprintf(`{"content":%q,"type":"text"}`, question) ||
		derefString(toSupervisors.Meta.ThreadID) != salesThread || contextWithoutTrace(t, toSupervisors) != `{}` || tracePath(toSupervisors) != "["+salesIO+" "+salesWFNode+" "+salesAgent+" "+salesWFNode+"]" ||
		toSupervisors.Meta.SrcIlk != nil || toSupervisors.Meta.Ich != nil || toSupervisors.Meta.DstIlk != nil {
		t.Fatalf("the supervisors get the question: %+v %s %s", toSupervisors.Meta, toSupervisors.Payload, toSupervisors.Meta.Context)
	}
	if due, ok := c.pending("consult_timeout"); !ok || !due.Equal(fixedClock().Add(30*time.Minute)) || c.state()["question"] != question || c.state()["waiting_for"] != supervisorsIO {
		t.Fatalf("the WF waits for the supervisors: %v %v", c.timer.pending, c.state())
	}

	// 2. The person writes meanwhile: sales gets it, with the question and its menu, and its answer
	// goes to the person; the WF waits on.
	c.person("Any news?")
	toSales := c.sentTo(salesAgent)
	if !strings.Contains(string(toSales.Payload), "Any news") || c.options(toSales) != "answer" || fmt.Sprint(wfBlock(t, toSales)["vars"]) != "map[question:"+question+"]" {
		t.Fatalf("sales gets the person's message: %s %s", toSales.Payload, toSales.Meta.Context)
	}
	c.choose(salesAgent, toSales, "Not yet, I will let you know as soon as I hear.", "answer", nil)
	c.delivered("Not yet, I will let you know as soon as I hear.", salesAgent)
	c.inState("consulting")

	// 3. A supervisor asks another in the thread: the message goes to sales, which says it decides
	// nothing yet (wait). The person gets nothing, and the WF waits for the decision again.
	sent := c.count(salesIO)
	c.supervisor("@ana, did this customer pay late?")
	c.inState("sales_relaying")
	c.choose(salesAgent, c.sentTo(salesAgent), "", "wait", nil)
	c.inState("consulting")
	if c.count(salesIO) != sent {
		t.Fatalf("a message that decides nothing does not reach the person: %d", c.count(salesIO))
	}

	// 3b. A supervisor asks sales something (Case 4, wf-orchestration-v1 §5.4.7): sales answers the
	// team (answer_team), and its reply goes to the supervisors, in the question's thread (subject
	// same), as it came, naming no one there (FINDINGS A-215): cognition takes the supervisor who
	// wrote last through the supervisors' node. The person gets nothing, and the WF waits for the
	// decision again.
	questions := c.count(supervisorsIO)
	c.supervisor("Between 20% and 15%, which would you give?")
	c.inState("sales_relaying")
	c.choose(salesAgent, c.sentTo(salesAgent), "I would give 15%: the customer buys often.", "answer_team", nil)
	c.inState("consulting")
	toTeam := c.sentTo(supervisorsIO)
	if c.count(supervisorsIO) != questions+1 || string(toTeam.Payload) != `{"type":"text","content":"I would give 15%: the customer buys often."}` ||
		fmt.Sprint(wfBlock(t, toTeam)["subject"]) != "same" || c.cyclePath(toTeam) != "["+supervisorsIO+" "+salesWFNode+" "+salesAgent+" "+salesWFNode+"]" || c.count(salesIO) != sent ||
		toTeam.Meta.DstIlk != nil || toTeam.Meta.Ich != nil {
		t.Fatalf("sales' answer goes to the team, in the question's thread: %+v %s %s", toTeam.Meta, toTeam.Payload, toTeam.Meta.Context)
	}

	// 4. A supervisor decides in the thread: the message goes to sales as it came, the supervisor's
	// included, with the question and the menu, and the wait's timer goes.
	answer := c.supervisor("Approved up to 15%.")
	c.inState("sales_relaying")
	toSales = c.sentTo(salesAgent)
	if string(toSales.Payload) != string(answer.Payload) || c.cyclePath(toSales) != "["+supervisorsIO+" "+salesWFNode+"]" || c.options(toSales) != "decided wait answer_team" ||
		fmt.Sprint(wfBlock(t, toSales)["vars"]) != "map[question:"+question+"]" || derefString(toSales.Meta.SrcIlk) != supervisorILK {
		t.Fatalf("sales gets the supervisor's answer: %+v %s %s", toSales.Meta, toSales.Payload, toSales.Meta.Context)
	}
	if _, ok := c.pending("consult_timeout"); ok {
		t.Fatalf("the wait's timer goes: %v", c.timer.pending)
	}

	// 5. Sales tells the person: its decided, to a message from the supervisors' channel, goes to the
	// person, and sales holds the conversation. Sales answered the supervisor, and its answer names
	// the supervisor as its dst_ilk and the supervisors' channel as its ich; the WF names the person
	// and the person's connection, where it goes (FINDINGS A-139). The message it answers is the
	// supervisor's, which the person's IO node does not know: it goes on from the conversation's
	// last message (docs/ich-and-identifiers-v1.md §6.2).
	decided := agentAnswer(t, salesAgent, toSales, `{"type":"text","content":"I can give you a 15% discount."}`,
		map[string]any{"reply": "I can give you a 15% discount.", "option": "decided", "params": map[string]any{}})
	if derefString(decided.Meta.DstIlk) != supervisorILK || derefString(decided.Meta.Ich) != supervisorsICH {
		t.Fatalf("sales answers the supervisor, on the supervisors' channel: %+v", decided.Meta)
	}
	c.dispatch(decided)
	c.delivered("I can give you a 15% discount.", salesAgent)
	if io := c.io(c.sentTo(salesIO)); io != answersTheTeam {
		t.Fatalf("the decided names the supervisor's message as the one it answers: %s", io)
	}
	c.inState("sales_listening")

	// 6. Another consult, with an empty reply, which no supervisor answers in time: the person gets
	// nothing at the consult, the supervisors get the question; then the WF tells sales so, with the
	// question, its menu and the person's context.io, and sales' answer goes to the person.
	const another = "25% on 20 licenses?"
	c.person("And 25% if I take 20?")
	sent = c.count(salesIO)
	c.choose(salesAgent, c.sentTo(salesAgent), "", "consult", map[string]any{"question": another})
	c.inState("consulting")
	if c.count(salesIO) != sent || !strings.Contains(string(c.sentTo(supervisorsIO).Payload), "25%") {
		t.Fatalf("an empty reply does not reach the person, and the question goes out: %d", c.count(salesIO))
	}
	c.fire("consult_timeout")
	c.inState("sales_relaying")
	toSales = c.sentTo(salesAgent)
	if derefString(toSales.Meta.Msg) != "CONSULT_UNANSWERED" || !strings.Contains(string(toSales.Payload), "No supervisor answered") || c.options(toSales) != "answer" ||
		fmt.Sprint(wfBlock(t, toSales)["vars"]) != "map[question:"+another+"]" || c.io(toSales) != noIO {
		t.Fatalf("sales hears that no supervisor answered: %+v %s %s", toSales.Meta, toSales.Payload, toSales.Meta.Context)
	}
	c.choose(salesAgent, toSales, "They have not confirmed yet, ask me later.", "answer", nil)
	c.delivered("They have not confirmed yet, ask me later.", salesAgent)
	c.inState("sales_listening")

	// 7. The supervisor answers later: the answer still goes to sales, which tells the person.
	c.supervisor("Yes, 25% on 20 is fine.")
	c.inState("sales_relaying")
	if vars := fmt.Sprint(wfBlock(t, c.sentTo(salesAgent))["vars"]); vars != "map[question:"+another+"]" {
		t.Fatalf("a late answer goes to sales with its question: %s", vars)
	}
	c.choose(salesAgent, c.sentTo(salesAgent), "They approved 25% on 20 licenses!", "decided", nil)
	c.delivered("They approved 25% on 20 licenses!", salesAgent)
	c.inState("sales_listening")
	questions = 0
	for _, msg := range c.disp.sent {
		if msg.Routing.Dst.Value() == supervisorsIO && derefString(msg.Meta.Msg) == "SUPERVISOR_QUESTION" {
			questions++
		}
	}
	if questions != 2 {
		t.Fatalf("one question per consult: %d", questions)
	}
}

// Case 3 (wf-orchestration-v1 §5.3.2): none, from the agent the WF waits for, goes to the example's
// catch: its reply goes to the person, its reason to last_error, and sales holds the conversation. A
// none that comes late, from an agent the WF no longer waits for, is the default's; an error no state
// takes is noted in last_error, and the instance stays where it was.
func TestTheSalesInvoiceExampleCatchesWhatItsStatesDoNot(t *testing.T) {
	c := newSalesConversation(t)

	// Sales chooses none.
	c.person("Can you recommend a restaurant?")
	c.choose(salesAgent, c.sentTo(salesAgent), "I do not know about that; can I help you with licenses?", "none", map[string]any{"reason": "not about licenses"})
	c.delivered("I do not know about that; can I help you with licenses?", salesAgent)
	c.inState("sales_listening")
	if c.state()["last_error"] != "AI.sales@worker1: none: not about licenses" || !c.logged("catch[0]: transition sales_thinking → sales_listening") {
		t.Fatalf("the catch takes sales' none: %v", c.state())
	}

	// Invoice chooses none: the same, and sales holds the conversation.
	c.person("Invoice me 10 Pro licenses")
	c.choose(salesAgent, c.sentTo(salesAgent), "Passing you to invoicing.", "invoice", salesOrder())
	c.choose(invoiceAgent, c.sentTo(invoiceAgent), "I cannot issue it yet.", "none", map[string]any{"reason": "no tax id"})
	c.delivered("I cannot issue it yet.", invoiceAgent)
	c.inState("sales_listening")
	if c.state()["last_error"] != "AI.invoice@worker1: none: no tax id" || !c.logged("catch[1]: transition invoice_thinking → sales_listening") {
		t.Fatalf("the catch takes invoice's none: %v", c.state())
	}

	// A late none: the person writes twice while sales answers; sales hands the first message to
	// invoice, and its none to the second comes while the WF waits for invoice. The default logs it,
	// and invoice keeps the conversation.
	c.person("I want 5 more licenses")
	first := c.sentTo(salesAgent)
	c.person("Invoice them to me")
	second := c.sentTo(salesAgent)
	c.choose(salesAgent, first, "Passing you to invoicing.", "invoice", salesOrder())
	c.inState("invoice_thinking")
	sent := len(c.disp.sent)
	c.choose(salesAgent, second, "", "none", map[string]any{"reason": "already handed over"})
	c.inState("invoice_thinking")
	if len(c.disp.sent) != sent || !c.logged("unhandled event (no msg) from AI.sales@worker1 in state invoice_thinking") {
		t.Fatalf("a late none is the default's: %+v", c.disp.sent[sent:])
	}

	// A late error, which no state takes: the catch notes it, and the instance stays.
	c.fail(salesAgent, second)
	c.inState("invoice_thinking")
	if c.state()["last_error"] != "unhandled error: invalid_output" || len(c.disp.sent) != sent {
		t.Fatalf("the catch notes the error: %v", c.state())
	}
}

// handOver has sales hand the conversation over, answering request: its reply for the person, and
// the summary for the team. It checks the post the team gets: sales' summary as a new subject, with
// the person's facts from their context.io (the medium and their name) and a menu with handback, as the catalog writes it, on
// the conversation's thread (wf-orchestration-v1 §5.4.3). The WF wrote it, so it names no person:
// no src_ilk, no ich and no dst_ilk (FINDINGS A-139); the person is in the facts (vars).
func (c *salesConversation) handOver(request sdk.Message, reply, summary string) {
	c.t.Helper()
	posts := c.count(supervisorsIO)
	c.choose(salesAgent, request, reply, "handover", map[string]any{"summary": summary})
	c.inState("with_team")
	post := c.sentTo(supervisorsIO)
	block := wfBlock(c.t, post)
	if c.count(supervisorsIO) != posts+1 || derefString(post.Meta.Msg) != "HANDOVER" || string(post.Payload) != fmt.Sprintf(`{"content":%q,"type":"text"}`, summary) ||
		block["subject"] != "new" || fmt.Sprint(block["vars"]) != "map[channel:api person:Ana]" || c.options(post) != "handback" ||
		derefString(post.Meta.ThreadID) != salesThread || post.Meta.SrcIlk != nil || post.Meta.Ich != nil || post.Meta.DstIlk != nil {
		c.t.Fatalf("the team gets the case: %+v %s %s", post.Meta, post.Payload, post.Meta.Context)
	}
	if menu := fmt.Sprint(block["menu"]); !strings.Contains(menu, "note:map[description:What the agent must know: what was done and agreed. type:string]") {
		c.t.Fatalf("the Handback menu, as the catalog writes it: %s", menu)
	}
	if due, ok := c.pending("team_untaken"); !ok || !due.Equal(fixedClock().Add(15*time.Minute)) {
		c.t.Fatalf("nobody took it in 15 minutes: %v", c.timer.pending)
	}
}

// ended checks the last message the team got: it ends the case's subject, with text, and names no
// person (FINDINGS A-139).
func (c *salesConversation) ended(text string) {
	c.t.Helper()
	end := c.sentTo(supervisorsIO)
	if derefString(end.Meta.Msg) != "HANDOVER_END" || wfBlock(c.t, end)["subject"] != "end" || string(end.Payload) != fmt.Sprintf(`{"content":%q,"type":"text"}`, text) ||
		end.Meta.SrcIlk != nil || end.Meta.Ich != nil || end.Meta.DstIlk != nil {
		c.t.Fatalf("the case's subject ends: %+v %s %s", end.Meta, end.Payload, end.Meta.Context)
	}
	for _, key := range []string{"team_untaken", "team_quiet"} {
		if _, ok := c.pending(key); ok {
			c.t.Fatalf("%s goes with the case: %v", key, c.timer.pending)
		}
	}
}

// Case 4 (wf-orchestration-v1 §5.4), the handover end to end: sales hands the conversation to a person
// of the team. Its reply goes to the person, and its summary to the supervisors' channel as a new
// subject, with the person's facts and a Handback menu. The person's messages go to the team, in the
// post's thread (subject same), and the team's to the person; the first team message takes the case,
// and from then each message starts "quiet" again. The team's handback click ends the subject with a
// text and goes to sales as the team member's message, with how the case came back and since when
// the team had it, and sales tells the person. Sales' late answer is not delivered while the team has
// the conversation. A team message after the end is not expected, and one after the instance ended
// finds no conversation: each gets the engine's NOT_TAKEN.
func TestTheSalesInvoiceExampleHandsTheConversationToTheTeam(t *testing.T) {
	c := newSalesConversation(t)
	const summary = "Ana (ana@acme.example) asks for a credit note on invoice F-0001, for 2 licenses she did not use."

	// 1. The person asks for a credit note, and writes again while sales answers; sales hands the
	// first message over: its reply goes to the person, and the case to the team.
	c.person("I need a credit note for 2 licenses of invoice F-0001")
	first := c.sentTo(salesAgent)
	c.person("Can you help me?")
	second := c.sentTo(salesAgent)
	c.handOver(first, "Passing you to a person of the team, who will help you with the credit note.", summary)
	c.delivered("Passing you to a person of the team, who will help you with the credit note.", salesAgent)
	since := fixedClock().Truncate(time.Second).Format(time.RFC3339)
	if c.state()["team_since"] != since || c.state()["team_subject"] != "handover" || c.state()["team_taken"] != false {
		t.Fatalf("the team has the case since now: %v", c.state())
	}

	// 2. Sales' answer to the second message comes while the team has the conversation: it is not
	// delivered.
	sent := len(c.disp.sent)
	c.choose(salesAgent, second, "Yes, tell me.", "answer", nil)
	c.inState("with_team")
	if len(c.disp.sent) != sent {
		t.Fatalf("a late answer was delivered: %+v", c.disp.sent[sent:])
	}

	// 3. The person writes before anyone took the case: the message goes to the team, in the post's
	// thread, as the person's, without the person's channel (FINDINGS A-215), and nobody took the
	// case yet.
	c.person("Hello? Anyone?")
	toTeam := c.sentTo(supervisorsIO)
	if !strings.Contains(string(toTeam.Payload), "Anyone") || wfBlock(t, toTeam)["subject"] != "same" || derefString(toTeam.Meta.SrcIlk) != personILK ||
		toTeam.Meta.DstIlk != nil || toTeam.Meta.Ich != nil || c.cyclePath(toTeam) != "["+salesIO+" "+salesWFNode+"]" {
		t.Fatalf("the person's message goes to the team: %+v %s %s", toTeam.Meta, toTeam.Payload, toTeam.Meta.Context)
	}
	if _, untaken := c.pending("team_untaken"); !untaken {
		t.Fatal("only a team message takes the case")
	}
	if _, quiet := c.pending("team_quiet"); quiet {
		t.Fatal("quiet counts once the case is taken")
	}

	// 4. Juan answers in the post's thread: the person gets it, as Juan's, as its dst_ilk and on
	// their own connection, and the case is taken: "nobody took it" goes, and "quiet" counts. It is
	// forwarded as it came, so it still carries what the team's IO node wrote of it, which names no
	// message to answer: the person's IO node goes on from the conversation's last.
	c.supervisor("Hi Ana, this is Juan. I am looking at invoice F-0001, give me a minute.")
	if msg := c.sentTo(salesIO); !strings.Contains(string(msg.Payload), "this is Juan") || c.io(msg) != c.teamIO() || c.cyclePath(msg) != "["+supervisorsIO+" "+salesWFNode+"]" ||
		derefString(msg.Meta.SrcIlk) != supervisorILK || derefString(msg.Meta.DstIlk) != personILK || derefString(msg.Meta.Ich) != personICH {
		t.Fatalf("the team's message goes to the person: %+v %s %s", msg.Meta, msg.Payload, msg.Meta.Context)
	}
	if _, untaken := c.pending("team_untaken"); untaken || c.state()["team_taken"] != true {
		t.Fatalf("a team message takes the case: %v %v", c.timer.pending, c.state())
	}
	if due, quiet := c.pending("team_quiet"); !quiet || !due.Equal(fixedClock().Add(30*time.Minute)) {
		t.Fatalf("quiet counts once the case is taken: %v", c.timer.pending)
	}

	// 5. Ten minutes later the person writes, and two later Juan: each message starts "quiet" again.
	c.at(10 * time.Minute)
	c.person("OK, thanks")
	if due, _ := c.pending("team_quiet"); !due.Equal(fixedClock().Add(40 * time.Minute)) {
		t.Fatalf("the person's message starts quiet again: %v", due)
	}
	c.at(12 * time.Minute)
	c.supervisor("Done, I issued credit note NC-0001.")
	if due, _ := c.pending("team_quiet"); !due.Equal(fixedClock().Add(42 * time.Minute)) {
		t.Fatalf("the team's message starts quiet again: %v", due)
	}
	c.inState("with_team")

	// 6. Juan clicks Handback, with a note: the case's subject ends with a text, and the click goes to
	// sales as Juan's message, with how the case came back and since when the team had it.
	note := "I issued credit note NC-0001 for 2 licenses; Ana gets it by email."
	click := c.click("handback", map[string]any{"note": note})
	c.ended("Handed back to the agent.")
	c.inState("back_from_team")
	toSales := c.sentTo(salesAgent)
	if string(toSales.Payload) != string(click.Payload) || derefString(toSales.Meta.SrcIlk) != teamMemberILK || c.options(toSales) != "answer" ||
		fmt.Sprint(wfBlock(t, toSales)["vars"]) != "map[came_back:handback team_since:"+since+"]" || c.cyclePath(toSales) != "["+supervisorsIO+" "+salesWFNode+"]" {
		t.Fatalf("sales gets the click, with its note: %+v %s %s", toSales.Meta, toSales.Payload, toSales.Meta.Context)
	}

	// 7. Sales tells the person, with the person's context.io, and holds the conversation again. Its
	// answer to Juan's click reaches the person with the person as its dst_ilk (FINDINGS A-139).
	c.choose(salesAgent, toSales, "Done: Juan issued credit note NC-0001, you will get it by email.", "answer", nil)
	c.delivered("Done: Juan issued credit note NC-0001, you will get it by email.", salesAgent)
	c.inState("sales_listening")

	// 8. A team message, or a click, after the end: the instance's log keeps it, and the team hears it
	// was not expected; nothing goes to sales.
	asked := c.count(salesAgent)
	late := c.supervisor("I forgot: the email goes out tomorrow.")
	c.notTaken(late, notTakenNotExpected)
	lateClick := c.click("handback", map[string]any{"note": "again"})
	c.notTaken(lateClick, notTakenNotExpected)
	if c.count(salesAgent) != asked || !c.logged("unhandled event (no msg) from "+supervisorsIO+" in state sales_listening") {
		t.Fatalf("a team message after the end goes nowhere: %d", c.count(salesAgent)-asked)
	}
	c.inState("sales_listening")

	// 9. The instance closes; a team message on the conversation's thread finds no conversation.
	c.fire("idle")
	if c.rt.Registry.Count() != 0 {
		t.Fatal("the instance closes")
	}
	closed := c.supervisor("Still there?")
	c.notTaken(closed, notTakenNoConversation)
	if rows, _ := c.rt.Store.ListInstances(context.Background(), "", 0, 0); len(rows) != 1 {
		t.Fatalf("a team message starts nothing: %d instances", len(rows))
	}
}

// Case 4 (wf-orchestration-v1 §5.4.5): the WF's two timers hand the case back to sales. Nobody of the
// team took it in 15 minutes, or a taken case went quiet for 30: the case's subject ends with a text,
// and sales gets a fixed text with the person's context.io, how the case came back and since when the
// team had it, and tells the person. A message from the person meanwhile goes to sales, with the same
// facts. A payment_due while the team has the conversation is noted, and acted on once sales holds
// it again.
func TestTheSalesInvoiceExampleTakesTheCaseBackOnItsTimers(t *testing.T) {
	since := fixedClock().Truncate(time.Second).Format(time.RFC3339)
	backToSales := func(c *salesConversation, msgName, cameBack string) sdk.Message {
		t.Helper()
		c.inState("back_from_team")
		toSales := c.sentTo(salesAgent)
		if derefString(toSales.Meta.Msg) != msgName || !strings.Contains(string(toSales.Payload), "it is yours again") || c.options(toSales) != "answer" ||
			fmt.Sprint(wfBlock(t, toSales)["vars"]) != "map[came_back:"+cameBack+" team_since:"+since+"]" ||
			derefString(toSales.Meta.SrcIlk) != personILK || derefString(toSales.Meta.ThreadID) != salesThread {
			t.Fatalf("sales hears the case came back (%s): %+v %s %s", cameBack, toSales.Meta, toSales.Payload, toSales.Meta.Context)
		}
		return toSales
	}

	t.Run("nobody took it", func(t *testing.T) {
		c := newSalesConversation(t)
		c.person("I need a credit note")
		c.handOver(c.sentTo(salesAgent), "", "Ana asks for a credit note.")
		if c.count(salesIO) != 0 {
			t.Fatal("an empty reply goes to no one")
		}
		c.fire("team_untaken")
		c.ended("Nobody from the team took this case; it went back to the agent.")
		toSales := backToSales(c, "HANDOVER_UNTAKEN", "untaken")

		// The person writes meanwhile: sales gets it, with the same facts and menu.
		c.person("Is there any news?")
		meanwhile := c.sentTo(salesAgent)
		if !strings.Contains(string(meanwhile.Payload), "any news") || c.options(meanwhile) != "answer" ||
			fmt.Sprint(wfBlock(t, meanwhile)["vars"]) != "map[came_back:untaken team_since:"+since+"]" {
			t.Fatalf("the person's message goes to sales: %s %s", meanwhile.Payload, meanwhile.Meta.Context)
		}
		c.choose(salesAgent, toSales, "Nobody from the team is available now; I will go on with your credit note.", "answer", nil)
		c.delivered("Nobody from the team is available now; I will go on with your credit note.", salesAgent)
		c.inState("sales_listening")
	})

	t.Run("quiet", func(t *testing.T) {
		c := newSalesConversation(t)
		// The person bought licenses, and their invoice falls due in 2 minutes.
		c.person("I want 10 Pro licenses")
		c.choose(salesAgent, c.sentTo(salesAgent), "Passing you to invoicing.", "invoice", salesOrder())
		c.choose(invoiceAgent, c.sentTo(invoiceAgent), "Invoice F-0001, due in 2 minutes.", "issued", issuedInvoice("F-0001", "2m"))
		c.person("Thanks")
		c.choose(invoiceAgent, c.sentTo(invoiceAgent), "Thank you!", "done", nil)
		c.inState("sales_listening")

		// They ask for a credit note: the team takes the case, and the due date fires meanwhile.
		c.person("I need a credit note for 2 licenses of F-0001")
		c.handOver(c.sentTo(salesAgent), "Passing you to the team.", "Ana asks for a credit note on F-0001.")
		c.supervisor("Hi Ana, I will help you now.")
		asked := c.count(paymentsAgent)
		c.fire("payment_due")
		if c.inState("with_team"); c.state()["payment_overdue"] != true || c.count(paymentsAgent) != asked {
			t.Fatalf("a payment_due is noted, and waits: %v", c.state())
		}

		// The case goes quiet: it comes back to sales, which tells the person; with the conversation
		// back at sales, the noted due date goes to payments.
		c.fire("team_quiet")
		c.ended("The case went quiet; it went back to the agent.")
		toSales := backToSales(c, "HANDOVER_QUIET", "quiet")
		c.choose(salesAgent, toSales, "I will go on with your question.", "answer", nil)
		c.delivered("I will go on with your question.", salesAgent)
		c.inState("payments_thinking")
		if toPayments := c.sentTo(paymentsAgent); derefString(toPayments.Meta.Msg) != "PAYMENT_DUE" || c.count(paymentsAgent) != asked+1 {
			t.Fatalf("payments gets the due date: %+v", toPayments.Meta)
		}
	})
}

// consult has the person write text, and sales consult the supervisors on it: its reply goes to the
// person, question to the supervisors, and the WF waits for their decision.
func (c *salesConversation) consult(text, question string) {
	c.t.Helper()
	c.person(text)
	c.choose(salesAgent, c.sentTo(salesAgent), "I will check with a supervisor.", "consult", map[string]any{"question": question})
	c.inState("consulting")
}

// Case 3's consultation (wf-orchestration-v1 §5.3) when messages cross sales' answers. A supervisor
// who writes twice in a row has both messages go to sales, the second while sales evaluates the
// first, and the decision reaches the person whichever answer comes first. A person who writes while
// sales evaluates a supervisor's message gets sales' answer, and the consultation goes on: only a
// decision, or sales' answer to the WF's news that none came, ends it. Before, the second
// supervisor's message got NOT_TAKEN, and sales' answer to the person ended the consultation, so the
// decision that came later found no conversation.
func TestTheSalesInvoiceExampleKeepsTheConsultationWhenMessagesCross(t *testing.T) {
	const question = "Do we approve a 20% discount on 10 Pro licenses?"

	t.Run("a supervisor writes twice", func(t *testing.T) {
		c := newSalesConversation(t)
		c.consult("I want a 20% discount", question)
		c.supervisor("Let me look at the history of the customer.")
		c.inState("sales_relaying")
		toFirst := c.sentTo(salesAgent)
		sent := len(c.disp.sent)
		second := c.supervisor("Done: approved up to 15%.")
		c.inState("sales_relaying")
		toSecond := c.sentTo(salesAgent)
		if len(c.disp.sent) != sent+1 || string(toSecond.Payload) != string(second.Payload) || c.options(toSecond) != "decided wait answer_team" ||
			fmt.Sprint(wfBlock(t, toSecond)["vars"]) != "map[question:"+question+"]" {
			t.Fatalf("the second message goes to sales too, and nothing else goes: %+v", c.disp.sent[sent:])
		}
		// The first decides nothing yet, and the WF waits on; the second decides: it goes to the
		// person, and the consultation ends.
		c.choose(salesAgent, toFirst, "", "wait", nil)
		c.inState("consulting")
		c.choose(salesAgent, toSecond, "I can give you a 15% discount.", "decided", nil)
		c.delivered("I can give you a 15% discount.", salesAgent)
		c.inState("sales_listening")
		if _, ok := c.pending("consult_timeout"); ok {
			t.Fatalf("the consultation ended: %v", c.timer.pending)
		}
	})

	t.Run("the person writes while sales evaluates", func(t *testing.T) {
		c := newSalesConversation(t)
		c.consult("I want a 20% discount", question)
		c.supervisor("Let me look at the history of the customer.")
		toSupervisor := c.sentTo(salesAgent)
		c.person("So?")
		toPerson := c.sentTo(salesAgent)
		if c.options(toPerson) != "answer" || fmt.Sprint(wfBlock(t, toPerson)["vars"]) != "map[question:"+question+"]" {
			t.Fatalf("the person's message goes to sales with the question: %s", toPerson.Meta.Context)
		}
		// Sales answers the person: the answer goes to the person, and the consultation stays open.
		c.choose(salesAgent, toPerson, "They are still looking at it.", "answer", nil)
		c.delivered("They are still looking at it.", salesAgent)
		c.inState("sales_relaying")
		// Its answer to the supervisor's message decides nothing: the WF waits for the decision.
		c.choose(salesAgent, toSupervisor, "", "wait", nil)
		c.inState("consulting")
		if _, ok := c.pending("consult_timeout"); !ok {
			t.Fatalf("the WF waits for the decision: %v", c.timer.pending)
		}
		// The decision reaches sales, and the person.
		c.supervisor("Approved up to 15%.")
		c.choose(salesAgent, c.sentTo(salesAgent), "I can give you a 15% discount.", "decided", nil)
		c.delivered("I can give you a 15% discount.", salesAgent)
		c.inState("sales_listening")
	})
}

// Sales' answers act as they say wherever they arrive while sales holds the conversation: when the
// person writes twice, the answer to the second message comes after sales answered the first, and a
// consult starts a consultation, an invoice hands the conversation to invoicing, and a handover to
// the team, as when they come first. A second consult while a consultation is open goes to the
// catch, which logs it: the consultation keeps its one question, and the person is promised nothing.
// Before, a late answer's reply went to the person whatever its option, and promised what never
// happened ("I will check with a supervisor", and no question was posted).
func TestTheSalesInvoiceExampleActsOnALateAnswerAsItSays(t *testing.T) {
	// twice has the person write two messages while sales answers, and sales answer the first; it
	// returns sales' request for the second.
	twice := func(c *salesConversation) sdk.Message {
		c.t.Helper()
		c.person("Hello")
		first := c.sentTo(salesAgent)
		c.person("I want a 20% discount on 10 licenses")
		second := c.sentTo(salesAgent)
		c.choose(salesAgent, first, "Hello! How can I help you?", "answer", nil)
		c.delivered("Hello! How can I help you?", salesAgent)
		c.inState("sales_listening")
		return second
	}

	t.Run("a late consult", func(t *testing.T) {
		c := newSalesConversation(t)
		second := twice(c)
		posts := c.count(supervisorsIO)
		c.choose(salesAgent, second, "I will check with a supervisor.", "consult", map[string]any{"question": "20% on 10 licenses?"})
		c.delivered("I will check with a supervisor.", salesAgent)
		c.inState("consulting")
		if toSupervisors := c.sentTo(supervisorsIO); c.count(supervisorsIO) != posts+1 || derefString(toSupervisors.Meta.Msg) != "SUPERVISOR_QUESTION" ||
			!strings.Contains(string(toSupervisors.Payload), "20% on 10") || c.state()["question"] != "20% on 10 licenses?" {
			t.Fatalf("the question goes to the supervisors: %s %v", toSupervisors.Payload, c.state())
		}
	})

	t.Run("a late invoice", func(t *testing.T) {
		c := newSalesConversation(t)
		second := twice(c)
		delivered := c.count(salesIO)
		c.choose(salesAgent, second, "Passing you to invoicing.", "invoice", salesOrder())
		c.inState("invoice_thinking")
		toInvoice := c.sentTo(invoiceAgent)
		if !strings.Contains(string(toInvoice.Payload), "20% discount") || fmt.Sprint(wfBlock(t, toInvoice)["vars"]) != "map[order:map[product:Pro quantity:10 unit_price:100]]" ||
			c.count(salesIO) != delivered {
			t.Fatalf("invoice gets the person's last message and the order: %s %s", toInvoice.Payload, toInvoice.Meta.Context)
		}
	})

	t.Run("a late handover, with a consultation open", func(t *testing.T) {
		c := newSalesConversation(t)
		c.person("I want a 20% discount")
		first := c.sentTo(salesAgent)
		c.person("And a credit note for invoice F-0001")
		second := c.sentTo(salesAgent)
		c.choose(salesAgent, first, "I will check with a supervisor.", "consult", map[string]any{"question": "20%?"})
		c.inState("consulting")
		c.handOver(second, "Passing you to a person of the team for the credit note.", "Ana asks for a credit note on F-0001.")
		c.delivered("Passing you to a person of the team for the credit note.", salesAgent)
		if _, ok := c.pending("consult_timeout"); ok {
			t.Fatalf("the consultation goes with the handover: %v", c.timer.pending)
		}
	})

	t.Run("a second consult, with a consultation open", func(t *testing.T) {
		c := newSalesConversation(t)
		c.person("I want a 20% discount")
		first := c.sentTo(salesAgent)
		c.person("And 25% if I take 20?")
		second := c.sentTo(salesAgent)
		c.choose(salesAgent, first, "I will check with a supervisor.", "consult", map[string]any{"question": "20%?"})
		c.inState("consulting")
		sent := len(c.disp.sent)
		c.choose(salesAgent, second, "I will also check the 25%.", "consult", map[string]any{"question": "25% on 20?"})
		c.inState("consulting")
		if len(c.disp.sent) != sent || c.state()["question"] != "20%?" || !c.logged("unhandled event (no msg) from AI.sales@worker1 in state consulting") {
			t.Fatalf("a second consult is the catch's, and logged: %+v %v", c.disp.sent[sent:], c.state())
		}
	})
}

// A team_untaken that fires once the case is taken never hands the case back (wf-orchestration-v1
// §5.4.5). Its cancel goes fire-and-forget, and the index drops the timer whatever becomes of the
// cancel: lost on its way to SY.timer, or never sent (the send failed), the fire comes, and the
// engine drops it, the instance no longer having the timer. Before A-254's review a cancel never sent
// left the timer in the index, the fire reached the instance, and team_untaken's guard on team_taken
// took nothing: the default logged it. Either way the team keeps the case, and nobody is told.
func TestTheSalesInvoiceExampleKeepsATakenCaseOnAStaleUntakenFire(t *testing.T) {
	handOver := func(c *salesConversation) {
		c.t.Helper()
		c.person("I need a credit note")
		c.handOver(c.sentTo(salesAgent), "Passing you to the team.", "Ana asks for a credit note.")
	}
	stays := func(c *salesConversation, sent int) {
		c.t.Helper()
		c.inState("with_team")
		if len(c.disp.sent) != sent || c.state()["team_taken"] != true || c.state()["came_back"] != nil {
			c.t.Fatalf("the team keeps the case: %+v %v", c.disp.sent[sent:], c.state())
		}
	}

	t.Run("the cancel lost on its way", func(t *testing.T) {
		c := newSalesConversation(t)
		handOver(c)
		untaken, _ := c.pending("team_untaken")
		c.supervisor("Hi Ana, I will help you now.")
		instanceID := c.running().InstanceID
		logged, sent := lastLog(t, c.rt, instanceID), len(c.disp.sent)
		c.dispatch(timerFiredFor(t, salesWFNode, instanceID, "team_untaken", untaken))
		stays(c, sent)
		if entry := lastLog(t, c.rt, instanceID); entry != logged {
			t.Fatalf("the instance never sees the fire: %+v", entry)
		}
	})

	t.Run("the cancel never left", func(t *testing.T) {
		c := newSalesConversation(t)
		handOver(c)
		c.timer.cancelErr = errors.New("sender queue full")
		c.supervisor("Hi Ana, I will help you now.")
		c.timer.cancelErr = nil
		if _, ok := c.pending("team_untaken"); !ok {
			t.Fatalf("SY.timer keeps the timer: %v", c.timer.pending)
		}
		instanceID := c.running().InstanceID
		logged, sent := lastLog(t, c.rt, instanceID), len(c.disp.sent)
		c.fire("team_untaken")
		stays(c, sent)
		if entry := lastLog(t, c.rt, instanceID); entry != logged {
			t.Fatalf("the instance never sees the fire: %+v", entry)
		}
	})
}

// A none to a supervisor's message is for nobody: sales evaluates the team's words, and its reply is
// no answer to the person. The WF notes it in last_error, tells nobody, and goes back to waiting for
// the decision (waiting_for names the supervisors while sales evaluates their message). A none to the
// WF's news that no decision came is for the person, and the catch delivers it, as it does any none
// from the agent the WF waits for an answer to the person from. Before, the catch delivered both.
func TestTheSalesInvoiceExampleTellsNobodyOfANoneToASupervisor(t *testing.T) {
	c := newSalesConversation(t)
	c.consult("I want a 20% discount", "20%?")
	c.supervisor("Did anyone see the contract of this customer?")
	c.inState("sales_relaying")
	if c.state()["waiting_for"] != supervisorsIO {
		t.Fatalf("the WF waits for the supervisors: %v", c.state())
	}
	delivered, posts := c.count(salesIO), c.count(supervisorsIO)
	c.choose(salesAgent, c.sentTo(salesAgent), "Not for me.", "none", map[string]any{"reason": "a remark among supervisors"})
	c.inState("consulting")
	if c.count(salesIO) != delivered || c.count(supervisorsIO) != posts || c.state()["last_error"] != "AI.sales@worker1: none to a supervisor: a remark among supervisors" {
		t.Fatalf("a none to a supervisor is noted, and nobody is told: %v", c.state())
	}
	if _, ok := c.pending("consult_timeout"); !ok {
		t.Fatalf("the consultation goes on: %v", c.timer.pending)
	}

	// No decision comes: sales' none to the WF's news goes to the person, and sales holds the
	// conversation.
	c.fire("consult_timeout")
	c.inState("sales_relaying")
	c.choose(salesAgent, c.sentTo(salesAgent), "I could not confirm it yet.", "none", map[string]any{"reason": "nothing to add"})
	c.delivered("I could not confirm it yet.", salesAgent)
	c.inState("sales_listening")
	if c.state()["last_error"] != "AI.sales@worker1: none: nothing to add" {
		t.Fatalf("the catch notes the none: %v", c.state())
	}
}
