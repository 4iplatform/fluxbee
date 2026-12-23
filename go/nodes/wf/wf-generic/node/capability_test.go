package node

import (
	"context"
	"encoding/json"
	"fmt"
	"path/filepath"
	"strings"
	"testing"

	sdk "github.com/4iplatform/json-router/fluxbee-go-sdk"
	wfcel "github.com/4iplatform/json-router/pkg/wfcel"
)

// A capability's door (wf-orchestration-v1 §5.6; docs/digital-executive-v1-stage-3.md §5, §6.1): the
// ED's conscious asks it with a CAPABILITY_REQUEST, which starts an instance once identity says the
// sender is a conscious the door serves; the instance answers it once with reply, and, after a reply
// pending, gives the result later with notify.

// doorWorkflowJSON is a door of one ED, ilk:ed1, whose conscious is AI.ed1@motherbee: invoice_state
// asks its agent and replies within the turn (a second reply is refused); reconcile replies pending
// and notifies when its timer fires.
const doorWorkflowJSON = `{
  "wf_schema_version": "1",
  "workflow_type": "door",
  "description": "invoices: the state of an invoice, by its number",
  "start_from": ["AI.ed1@motherbee"],
  "request_actions": [
    {"name": "invoice_state", "description": "The state of an invoice, by its number."},
    {"name": "reconcile"}
  ],
  "input_schema": {
    "type": "object",
    "required": ["action"],
    "properties": {"action": {"type": "string", "enum": ["invoice_state", "reconcile"]}, "number": {"type": "string"}}
  },
  "initial_state": "routing",
  "terminal_states": ["answered", "failed"],
  "states": [
    {
      "name": "routing",
      "entry_actions": [{"type": "emit_internal_event", "meta": {"msg": "ROUTE"}}],
      "transitions": [
        {"event_match": {"msg": "ROUTE"}, "guard": "input.action == 'invoice_state'", "target_state": "reading"},
        {"event_match": {"msg": "ROUTE"}, "guard": "input.action == 'reconcile'", "target_state": "waiting",
         "actions": [{"type": "reply", "status": "pending", "message": "under way"}, {"type": "schedule_timer", "timer_key": "check", "fire_in": "2m"}]}
      ]
    },
    {
      "name": "reading",
      "entry_actions": [
        {"type": "send_message", "target": "AI.billing.ed1@motherbee", "meta": {"msg": "READ"}, "payload": {"type": "text", "content": "read it"}, "vars": {"number": {"$ref": "input.number"}}}
      ],
      "transitions": [
        {"event_match": {"src": "AI.billing.ed1@motherbee"}, "guard": "event.payload.content == 'missing'", "target_state": "answered",
         "actions": [{"type": "reply", "status": "error", "error_code": "NOT_FOUND", "message": "no such invoice"}]},
        {"event_match": {"src": "AI.billing.ed1@motherbee"}, "guard": "true", "target_state": "answered",
         "actions": [
           {"type": "reply", "status": "done", "result": {"number": {"$ref": "input.number"}, "state": {"$ref": "event.payload.content"}}},
           {"type": "reply", "status": "done", "message": "a second answer"}
         ]}
      ]
    },
    {
      "name": "waiting",
      "transitions": [
        {"event_match": {"msg": "TIMER_FIRED"}, "guard": "event.timer_key == 'check'", "target_state": "answered",
         "actions": [{"type": "notify", "status": "done", "result": {"reconciled": true}, "message": "all paid"}]}
      ]
    },
    {"name": "answered"},
    {"name": "failed"}
  ]
}`

// doorForTheTenant is doorWorkflowJSON for all of its tenant's EDs: the consciouses marker.
func doorForTheTenant() string {
	return strings.Replace(doorWorkflowJSON, `"start_from": ["AI.ed1@motherbee"]`, `"start_from": [{"consciouses": "tenant"}]`, 1)
}

// fakeIdentity is a hive's identity as a door reads it: the ILK each node handles, and each ILK.
type fakeIdentity struct {
	nodes map[string]string
	ilks  map[string]ilkFacts
}

func (f fakeIdentity) ilkByNode(node string) (string, ilkFacts, bool, error) {
	ilk, ok := f.nodes[node]
	if !ok {
		return "", ilkFacts{}, false, nil
	}
	facts, ok := f.ilks[ilk]
	return ilk, facts, ok, nil
}

func (f fakeIdentity) ilk(ilk string) (ilkFacts, bool, error) {
	facts, ok := f.ilks[ilk]
	return facts, ok, nil
}

// testIdentity is a tenant, tnt:t1, with two EDs, ilk:ed1 and ilk:ed2, each with its conscious
// (AI.ed1 and AI.ed2), the agent AI.billing.ed1 of ilk:ed1, and an ED of another tenant, ilk:ed3,
// with its conscious AI.ed3. The door, testNodeName, works for doorFor: an ED, or nobody.
func testIdentity(doorFor string) fakeIdentity {
	id := fakeIdentity{
		nodes: map[string]string{
			"AI.ed1@motherbee":         "ilk:c1",
			"AI.ed2@motherbee":         "ilk:c2",
			"AI.ed3@motherbee":         "ilk:c3",
			"AI.billing.ed1@motherbee": "ilk:a1",
			testNodeName:               "ilk:door",
		},
		ilks: map[string]ilkFacts{
			"ilk:ed1":  {Type: "human", TenantID: "tnt:t1"},
			"ilk:ed2":  {Type: "human", TenantID: "tnt:t1"},
			"ilk:ed3":  {Type: "human", TenantID: "tnt:t2"},
			"ilk:c1":   {Type: "agent", TenantID: "tnt:t1", WorksFor: "ilk:ed1", WorkRole: workRoleConscious},
			"ilk:c2":   {Type: "agent", TenantID: "tnt:t1", WorksFor: "ilk:ed2", WorkRole: workRoleConscious},
			"ilk:c3":   {Type: "agent", TenantID: "tnt:t2", WorksFor: "ilk:ed3", WorkRole: workRoleConscious},
			"ilk:a1":   {Type: "agent", TenantID: "tnt:t1", WorksFor: "ilk:ed1", WorkRole: "agent"},
			"ilk:door": {Type: "system", TenantID: "tnt:t1", WorksFor: doorFor},
		},
	}
	return id
}

// newDoorRuntime is a runtime of definition, whose door works for doorFor in testIdentity.
func newDoorRuntime(t *testing.T, path, definition, doorFor string, timer TimerSender) (*NodeRuntime, *mockDispatcher) {
	t.Helper()
	rt, disp := newTestRuntime(t, path, definition, timer)
	rt.Identity = testIdentity(doorFor)
	return rt, disp
}

// personConversation is the conversation a request carries, from the conscious's turn.
const personConversation = `{"thread_id":"conv-person-1","person_ilk":"ilk:person","io_node":"IO.wapp.ed1@motherbee","ich":"ich:5d1f0c3e-2222-4c2b-9d3e-0123456789ab","channel":"whatsapp","takes_answer":true}`

// capabilityRequest is a CAPABILITY_REQUEST from sender for ed, as the router delivers it: a system
// message, on its own trace, with no thread.
func capabilityRequestFrom(sender, requestID, ed, input string) sdk.Message {
	name := MsgCapabilityRequest
	payload := fmt.Sprintf(`{"request_id":%q,"ed_ilk":%q,"input":%s,"conversation":%s}`, requestID, ed, input, personConversation)
	return from(sender, sdk.Message{
		Routing: sdk.Routing{Src: "conscious-uuid", TTL: 16, TraceID: "trace-" + requestID},
		Meta:    sdk.Meta{MsgType: sdk.SYSTEMKind, Msg: &name},
		Payload: json.RawMessage(payload),
	})
}

// requestAnswer is msg's payload when msg is the response to the request requestID: a
// CAPABILITY_REQUEST_RESPONSE, a system message to its sender, on its trace.
func requestAnswer(t *testing.T, msg sdk.Message, requestID string) map[string]any {
	t.Helper()
	if msg.Meta.MsgType != sdk.SYSTEMKind || derefString(msg.Meta.Msg) != MsgCapabilityRequestResponse ||
		msg.Routing.Dst.Value() != "conscious-uuid" || msg.Routing.TraceID != "trace-"+requestID {
		t.Fatalf("a %s to the request's sender on its trace: %+v %+v", MsgCapabilityRequestResponse, msg.Routing, msg.Meta)
	}
	var payload map[string]any
	if err := json.Unmarshal(msg.Payload, &payload); err != nil {
		t.Fatal(err)
	}
	if payload["request_id"] != requestID {
		t.Fatalf("the answer names its request: %v", payload)
	}
	return payload
}

// dispatchOK dispatches msg on rt.
func dispatchOK(t *testing.T, rt *NodeRuntime, msg sdk.Message) {
	t.Helper()
	if err := Dispatch(context.Background(), msg, rt); err != nil {
		t.Fatalf("Dispatch %s: %v", rawMsgName(msg), err)
	}
}

// The ED's conscious starts an instance with its request: its input the request's, its thread its
// own id (one instance per request), the request kept with it. The door asks its agent on that
// thread, naming no person, and replies, once, to the conscious, as the response to its request,
// whatever the trace of the event the reply runs on: a second reply is refused and logged, and the
// instance goes on.
func TestADoorTakesARequestFromItsConscious(t *testing.T) {
	rt, disp := newDoorRuntime(t, "", doorWorkflowJSON, "ilk:ed1", nil)
	instanceID := startInstance(t, rt, capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", `{"action":"invoice_state","number":"A-1032"}`))
	row := mustGetInstance(t, rt, instanceID)
	if row.ThreadID != instanceID || row.InputJSON != `{"action":"invoice_state","number":"A-1032"}` || row.CurrentState != "reading" ||
		row.PersonILK != "" || row.PersonIO != "" {
		t.Fatalf("the instance: %+v", row)
	}
	var kept capabilityRequest
	if err := json.Unmarshal([]byte(row.RequestJSON), &kept); err != nil || kept.RequestID != "r-1" || kept.EDILK != "ilk:ed1" ||
		kept.Sender != "AI.ed1@motherbee" || kept.SenderUUID != "conscious-uuid" || kept.TraceID != "trace-r-1" ||
		string(kept.Conversation) != personConversation || kept.Replied != "" {
		t.Fatalf("the instance keeps the request: %s %v", row.RequestJSON, err)
	}
	asked := sentTo(t, disp, "AI.billing.ed1@motherbee")
	if derefString(asked.Meta.ThreadID) != instanceID || asked.Meta.SrcIlk != nil || asked.Routing.TraceID != "trace-r-1" || len(disp.sent) != 1 {
		t.Fatalf("the agent is asked on the instance's thread: %+v %+v", asked.Routing, asked.Meta)
	}

	answer := agentAnswer(t, "AI.billing.ed1@motherbee", asked, `{"type":"text","content":"paid"}`, nil)
	answer.Routing.TraceID = "trace-agent"
	dispatchOK(t, rt, answer)
	if len(disp.sent) != 2 {
		t.Fatalf("one reply goes: sent %d", len(disp.sent)-1)
	}
	reply := requestAnswer(t, disp.sent[1], "r-1")
	if reply["status"] != "done" || fmt.Sprint(reply["result"]) != "map[number:A-1032 state:paid]" || len(reply) != 3 {
		t.Fatalf("the reply: %v", reply)
	}
	row = mustGetInstance(t, rt, instanceID)
	if row.Status != "completed" || row.CurrentState != "answered" || !strings.Contains(row.RequestJSON, `"replied":"done"`) {
		t.Fatalf("the instance goes on, its request answered: %+v", row)
	}
	logs, _ := rt.Store.GetRecentLog(context.Background(), instanceID, 10)
	refused := false
	for _, entry := range logs {
		if entry.ActionType == "reply" && !entry.OK && strings.Contains(entry.ErrorDetail, "reply refused: request r-1 was answered already (done)") {
			refused = true
		}
	}
	if !refused {
		t.Fatalf("the second reply is refused, and the log says so: %+v", logs)
	}

	// An error answer goes the same way.
	instanceID = startInstance(t, rt, capabilityRequestFrom("AI.ed1@motherbee", "r-2", "ilk:ed1", `{"action":"invoice_state","number":"A-9"}`))
	dispatchOK(t, rt, agentAnswer(t, "AI.billing.ed1@motherbee", sentTo(t, disp, "AI.billing.ed1@motherbee"), `{"type":"text","content":"missing"}`, nil))
	if reply := requestAnswer(t, disp.sent[len(disp.sent)-1], "r-2"); reply["status"] != "error" || reply["error_code"] != "NOT_FOUND" || reply["message"] != "no such invoice" {
		t.Fatalf("an error reply: %v", reply)
	}
	if row := mustGetInstance(t, rt, instanceID); row.Status != "completed" {
		t.Fatalf("the instance: %+v", row)
	}
}

// A request from anyone but a conscious the door serves starts nothing, and is answered, status
// error, on its trace: UNAUTHORIZED for a sender start_from does not take or identity does not
// confirm, INVALID_REQUEST for a payload that is no request, INVALID_INPUT for an input the
// input_schema refuses. A message of the conscious that is no request starts nothing either, and
// gets no answer.
func TestADoorRefusesWhatIsNoRequestOfItsConscious(t *testing.T) {
	type refusal struct {
		name    string
		doorFor string
		msg     sdk.Message
		code    string
		message string
	}
	invoice := `{"action":"invoice_state","number":"A-1"}`
	noRequestID := capabilityRequestFrom("AI.ed1@motherbee", "", "ilk:ed1", invoice)
	notAnObject := capabilityRequestFrom("AI.ed1@motherbee", "r-x", "ilk:ed1", invoice)
	notAnObject.Payload = json.RawMessage(`["r-x"]`)
	for _, c := range []refusal{
		{"an IO node", "ilk:ed1", capabilityRequestFrom("IO.api@motherbee", "r-1", "ilk:ed1", invoice), "UNAUTHORIZED", "takes capability requests only from the consciouses its start_from takes, not from \"IO.api@motherbee\""},
		{"a conscious start_from does not name", "ilk:ed1", capabilityRequestFrom("AI.ed2@motherbee", "r-1", "ilk:ed2", invoice), "UNAUTHORIZED", "not from \"AI.ed2@motherbee\""},
		{"another ED's request", "ilk:ed1", capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed2", invoice), "UNAUTHORIZED", "AI.ed1@motherbee is the conscious of ilk:ed1, not of ilk:ed2"},
		{"a door of another ED", "ilk:ed2", capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", invoice), "UNAUTHORIZED", "this capability is ilk:ed2's, not ilk:ed1's"},
		{"no request_id", "ilk:ed1", noRequestID, "INVALID_REQUEST", "request_id is required"},
		{"no request", "ilk:ed1", notAnObject, "INVALID_REQUEST", "the payload is no CAPABILITY_REQUEST"},
		{"an input the schema refuses", "ilk:ed1", capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", `{"action":"refund"}`), "INVALID_INPUT", "action"},
		{"an input that is no object", "ilk:ed1", capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", `"A-1"`), "INVALID_INPUT", "input is not a JSON object"},
	} {
		t.Run(c.name, func(t *testing.T) {
			rt, disp := newDoorRuntime(t, "", doorWorkflowJSON, c.doorFor, nil)
			dispatchOK(t, rt, c.msg)
			if rt.Registry.Count() != 0 || len(disp.sent) != 1 {
				t.Fatalf("no instance, one answer: %d instances, %d sent", rt.Registry.Count(), len(disp.sent))
			}
			answer := disp.sent[0]
			var payload map[string]any
			_ = json.Unmarshal(answer.Payload, &payload)
			if derefString(answer.Meta.Msg) != MsgCapabilityRequestResponse || answer.Routing.TraceID != c.msg.Routing.TraceID ||
				answer.Routing.Dst.Value() != "conscious-uuid" || payload["status"] != "error" || payload["error_code"] != c.code ||
				!strings.Contains(fmt.Sprint(payload["message"]), c.message) {
				t.Fatalf("the answer: %+v %v", answer.Routing, payload)
			}
		})
	}

	// Identity decides who a conscious is: a node start_from names whose ILK is none, or is no
	// conscious, is refused.
	for name, node := range map[string]string{"no ILK": "", "no conscious": "ilk:a1"} {
		rt, disp := newDoorRuntime(t, "", doorWorkflowJSON, "ilk:ed1", nil)
		id := rt.Identity.(fakeIdentity)
		if node == "" {
			delete(id.nodes, "AI.ed1@motherbee")
		} else {
			id.nodes["AI.ed1@motherbee"] = node
		}
		dispatchOK(t, rt, capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", invoice))
		want := map[string]string{"no ILK": "AI.ed1@motherbee has no ILK in identity", "no conscious": "AI.ed1@motherbee is no ED's conscious in identity"}[name]
		if reply := requestAnswer(t, disp.sent[0], "r-1"); rt.Registry.Count() != 0 || reply["error_code"] != "UNAUTHORIZED" || reply["message"] != want {
			t.Fatalf("%s: %v", name, reply)
		}
	}

	// The conscious's own user message, an answer above all, starts nothing and drives nothing.
	rt, disp := newDoorRuntime(t, "", doorWorkflowJSON, "ilk:ed1", nil)
	instanceID := startInstance(t, rt, capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", invoice))
	sent := len(disp.sent)
	for _, thread := range []string{"conv-person-1", instanceID} {
		dispatchOK(t, rt, onThread(thread, from("AI.ed1@motherbee", msgWithName("READ"))))
	}
	if rt.Registry.Count() != 1 || len(disp.sent) != sent || mustGetInstance(t, rt, instanceID).CurrentState != "reading" {
		t.Fatalf("the conscious's message is dropped: %d instances, sent %d", rt.Registry.Count(), len(disp.sent)-sent)
	}
}

// From a conscious a door takes requests from, only a CAPABILITY_REQUEST starts or drives an
// instance: any other message of it (its answer to a notify its SDK did not take as a result, sent
// back to the door) is dropped, never answered, whatever thread it comes on, even when the
// definition names the conscious elsewhere, as an event_match.src. Under the consciouses marker a
// conscious is who identity says is one; the capability's own agents go on as any agent.
func TestAConsciousDrivesNothingButWithARequest(t *testing.T) {
	answerOn := func(thread, sender string) sdk.Message {
		return onThread(thread, from(sender, sdk.Message{
			Routing: sdk.Routing{Src: "conscious-uuid", TraceID: "trace-answer"},
			Meta:    sdk.Meta{MsgType: "user"},
			Payload: json.RawMessage(`{"type":"text","content":"Thanks, I will tell the person."}`),
		}))
	}
	invoice := `{"action":"invoice_state","number":"A-1"}`

	// A door of one ED whose reading state also matches its conscious by src.
	named := strings.Replace(doorWorkflowJSON, `{"event_match": {"src": "AI.billing.ed1@motherbee"}, "guard": "event.payload.content == 'missing'"`,
		`{"event_match": {"src": "AI.ed1@motherbee"}, "guard": "true", "target_state": "answered", "actions": []},
        {"event_match": {"src": "AI.billing.ed1@motherbee"}, "guard": "event.payload.content == 'missing'"`, 1)
	if named == doorWorkflowJSON {
		t.Fatal("the fixture did not change")
	}
	for name, c := range map[string]struct {
		definition, doorFor, conscious, ed string
	}{
		"a door of one ED":            {named, "ilk:ed1", "AI.ed1@motherbee", "ilk:ed1"},
		"a door for the tenant's EDs": {doorForTheTenant(), "", "AI.ed2@motherbee", "ilk:ed2"},
	} {
		t.Run(name, func(t *testing.T) {
			rt, disp := newDoorRuntime(t, "", c.definition, c.doorFor, nil)
			instanceID := startInstance(t, rt, capabilityRequestFrom(c.conscious, "r-1", c.ed, invoice))
			sent := len(disp.sent)
			for _, thread := range []string{instanceID, "conv-person-1", "conv-other"} {
				dispatchOK(t, rt, answerOn(thread, c.conscious))
			}
			// Another tenant's conscious, under the marker, is dropped as well.
			dispatchOK(t, rt, answerOn(instanceID, "AI.ed3@motherbee"))
			if rt.Registry.Count() != 1 || len(disp.sent) != sent || mustGetInstance(t, rt, instanceID).CurrentState != "reading" {
				t.Fatalf("the conscious's messages start nothing, drive nothing and get no answer: %d instances, sent %d, %+v",
					rt.Registry.Count(), len(disp.sent)-sent, mustGetInstance(t, rt, instanceID))
			}
			// The capability's own agent drives the instance as before.
			dispatchOK(t, rt, agentAnswer(t, "AI.billing.ed1@motherbee", sentTo(t, disp, "AI.billing.ed1@motherbee"), `{"type":"text","content":"paid"}`, nil))
			if reply := requestAnswer(t, disp.sent[len(disp.sent)-1], "r-1"); reply["status"] != "done" {
				t.Fatalf("the agent's answer is replied: %v", reply)
			}
		})
	}
}

// A door for all of its tenant's EDs takes the request of any ED of its tenant's conscious, checked
// in identity, and no other: an ED of another tenant's, an agent that is no conscious. It never sends
// a message to the conscious that asked, which the language cannot see: only reply and notify reach
// it.
func TestADoorForItsTenantsEDs(t *testing.T) {
	rt, disp := newDoorRuntime(t, "", doorForTheTenant(), "", nil)
	invoice := `{"action":"invoice_state","number":"A-1"}`
	for _, conscious := range []string{"AI.ed1@motherbee", "AI.ed2@motherbee"} {
		ed := "ilk:" + strings.TrimSuffix(strings.TrimPrefix(conscious, "AI."), "@motherbee")
		startInstance(t, rt, capabilityRequestFrom(conscious, "r-"+ed, ed, invoice))
	}
	if rt.Registry.Count() != 2 {
		t.Fatalf("both EDs of the tenant: %d", rt.Registry.Count())
	}
	for _, c := range []struct {
		request sdk.Message
		want    string
	}{
		{capabilityRequestFrom("AI.ed3@motherbee", "r-3", "ilk:ed3", invoice), "ilk:ed3 is not of this capability's tenant (tnt:t1)"},
		{capabilityRequestFrom("AI.billing.ed1@motherbee", "r-4", "ilk:ed1", invoice), "AI.billing.ed1@motherbee is no ED's conscious in identity"},
	} {
		request, want := c.request, c.want
		sent := len(disp.sent)
		dispatchOK(t, rt, request)
		if len(disp.sent) != sent+1 || rt.Registry.Count() != 2 {
			t.Fatalf("%s: refused, with no instance", want)
		}
		_, payload := lastSent(t, disp)
		if payload["error_code"] != "UNAUTHORIZED" || payload["message"] != want {
			t.Fatalf("the refusal: %v", payload)
		}
	}
	// An ED that is no person is refused too.
	id := rt.Identity.(fakeIdentity)
	id.ilks["ilk:ed2"] = ilkFacts{Type: "agent", TenantID: "tnt:t1"}
	dispatchOK(t, rt, capabilityRequestFrom("AI.ed2@motherbee", "r-5", "ilk:ed2", invoice))
	if _, payload := lastSent(t, disp); payload["message"] != "ilk:ed2 is no person" {
		t.Fatalf("an ED that is no person: %v", payload)
	}

	// A send to the conscious that asked fails the action, whatever start_from names.
	toTheConscious := strings.Replace(doorForTheTenant(), `"target": "AI.billing.ed1@motherbee"`, `"target": "AI.ed1@motherbee"`, 1)
	rt, disp = newDoorRuntime(t, "", toTheConscious, "", nil)
	dispatchOK(t, rt, capabilityRequestFrom("AI.ed1@motherbee", "r-6", "ilk:ed1", invoice))
	instances, _ := rt.Store.ListInstances(context.Background(), "failed", 1, 0)
	if len(instances) != 1 || len(disp.sent) != 0 ||
		!strings.Contains(lastLog(t, rt, instances[0].InstanceID).ErrorDetail, "send_message: AI.ed1@motherbee is the conscious whose request started the instance: only reply and notify reach it") {
		t.Fatalf("the send is refused, and the instance fails: %+v, sent %d", instances, len(disp.sent))
	}
}

// A request that takes long (docs/digital-executive-v1-stage-3.md §6.1): the door replies pending at
// once, its timer wakes the instance, across a restart, and notify gives the conscious the result: a
// user message to it alone, on the person's conversation, its meta.context.capability_result naming
// the request, the door, the result and the conversation as the request carried it, and a text that
// renders it for the model.
func TestAReplyPendingThenATimerThenANotify(t *testing.T) {
	path := filepath.Join(t.TempDir(), "wf.db")
	rt, disp := newDoorRuntime(t, path, doorWorkflowJSON, "ilk:ed1", nil)
	instanceID := startInstance(t, rt, capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", `{"action":"reconcile"}`))
	if len(disp.sent) != 1 {
		t.Fatalf("the pending reply goes at once: sent %d", len(disp.sent))
	}
	if reply := requestAnswer(t, disp.sent[0], "r-1"); reply["status"] != "pending" || reply["message"] != "under way" || len(reply) != 3 {
		t.Fatalf("the pending reply: %v", reply)
	}

	rt, disp = newDoorRuntime(t, path, doorWorkflowJSON, "ilk:ed1", &mockTimerLister{})
	if err := rt.Recover(context.Background(), recoverOpts); err != nil {
		t.Fatal(err)
	}
	dispatchOK(t, rt, realTimerFired(t, rt, instanceID, "check"))
	if len(disp.sent) != 1 {
		t.Fatalf("one notify: sent %d", len(disp.sent))
	}
	notice := disp.sent[0]
	if notice.Meta.MsgType != "user" || notice.Routing.Dst.Value() != "AI.ed1@motherbee" || derefString(notice.Meta.ThreadID) != "conv-person-1" ||
		notice.Meta.Msg != nil || notice.Meta.SrcIlk != nil || notice.Meta.DstIlk != nil {
		t.Fatalf("a user message to the conscious, on the person's thread: %+v %+v", notice.Routing, notice.Meta)
	}
	const result = `{"capability_result":{"capability":"WF.invoice@motherbee","conversation":` + personConversation +
		`,"message":"all paid","request_id":"r-1","result":{"reconciled":true},"status":"done"}}`
	if got := contextWithoutTrace(t, notice); got != result {
		t.Fatalf("its context:\n%s\nwant\n%s", got, result)
	}
	if writer, ok := sdk.WriterOf(notice.Meta.Context); !ok || writer.Name != testNodeName {
		t.Fatalf("the WF wrote it: %+v", writer)
	}
	var text map[string]string
	if err := json.Unmarshal(notice.Payload, &text); err != nil || text["type"] != "text" ||
		text["content"] != "The capability WF.invoice@motherbee completed your request r-1. all paid\nResult: {\"reconciled\":true}" {
		t.Fatalf("its text: %s %v", notice.Payload, err)
	}
	if row := mustGetInstance(t, rt, instanceID); row.Status != "completed" {
		t.Fatalf("the instance: %+v", row)
	}
}

// reply and notify answer only a request: an instance a request did not start has none, and a notify
// comes after a reply pending, never before one, nor after a reply done.
func TestReplyAndNotifyNeedTheirRequest(t *testing.T) {
	disp := &mockDispatcher{l2name: testNodeName}
	actx := makeActx(t, disp, &mockTimerSender{})
	def, err := LoadDefinitionBytes([]byte(doorWorkflowJSON), "", fixedClock)
	if err != nil {
		t.Fatal(err)
	}
	notify := ActionDefinition{Type: "notify", Status: "done"}
	reply := ActionDefinition{Type: "reply", Status: "done"}
	inst := NewInstance(def, "wfi:1", "wfi:1", def.WorkflowType, map[string]any{}, fixedClock)
	for _, action := range []ActionDefinition{reply, notify} {
		if err := executeAction(context.Background(), "a", action, inst, msgWithName("X"), actx, nil); err == nil ||
			!strings.Contains(err.Error(), action.Type+": the instance was not started by a capability request") {
			t.Fatalf("%s without a request: %v", action.Type, err)
		}
	}
	inst.request = &capabilityRequest{RequestID: "r-1", Sender: "AI.ed1@motherbee", SenderUUID: "conscious-uuid", TraceID: "trace-r-1", Conversation: json.RawMessage(personConversation)}
	for _, replied := range []string{"", "done"} {
		inst.request.Replied = replied
		if err := executeAction(context.Background(), "a", notify, inst, msgWithName("X"), actx, nil); err == nil ||
			!strings.Contains(err.Error(), "notify: a notify gives the result after a reply pending, and request r-1 was "+repliedWords(replied)) {
			t.Fatalf("a notify after %q: %v", replied, err)
		}
	}
	inst.request.Replied, inst.request.Conversation = wfcel.AnswerPending, json.RawMessage(`{"person_ilk":"ilk:person"}`)
	if err := executeAction(context.Background(), "a", notify, inst, msgWithName("X"), actx, nil); err == nil ||
		!strings.Contains(err.Error(), "request r-1 carried no conversation.thread_id") {
		t.Fatalf("a notify with no thread to go on: %v", err)
	}
	if len(disp.sent) != 0 {
		t.Fatalf("nothing went: %d", len(disp.sent))
	}
}

// agentFile is the ref of name, a file an agent made, as its answer's text/v1 attachments carry it
// (crates/fluxbee_sdk/src/blob/mod.rs, BlobRef), its keys in the order the engine writes them.
func agentFile(name string) string {
	return fmt.Sprintf(`{"type":"blob_ref","blob_name":"%s_0123456789abcdef.pdf","size":2048,"mime":"application/pdf","filename_original":%q,"spool_day":"2026-12-13"}`,
		strings.TrimSuffix(name, ".pdf"), name)
}

// A reply's files (docs/digital-executive-v1-layer-3.md §14, step 4): the blob refs its $ref gives,
// the files of the agent's answer, go in the answer as files, beside its status and result, each
// written back as a blob ref and nothing more; an answer with no files has none. A ref that is no
// blob ref fails the reply, and the instance: nothing goes.
func TestAReplyCarriesItsFiles(t *testing.T) {
	const done = `{"type": "reply", "status": "done", "result": {"number": {"$ref": "input.number"}, "state": {"$ref": "event.payload.content"}}}`
	definition := strings.Replace(doorWorkflowJSON, done, strings.TrimSuffix(done, "}")+`, "files": {"$ref": "event.payload.attachments"}}`, 1)
	if definition == doorWorkflowJSON {
		t.Fatal("the fixture did not change")
	}
	rt, disp := newDoorRuntime(t, "", definition, "ilk:ed1", nil)
	answerWith := func(requestID, attachments string) string {
		startInstance(t, rt, capabilityRequestFrom("AI.ed1@motherbee", requestID, "ilk:ed1", `{"action":"invoice_state","number":"A-1032"}`))
		sent := len(disp.sent)
		asked := sentTo(t, disp, "AI.billing.ed1@motherbee")
		dispatchOK(t, rt, agentAnswer(t, "AI.billing.ed1@motherbee", asked, `{"type":"text","content":"paid","attachments":`+attachments+`}`, nil))
		if len(disp.sent) == sent {
			return ""
		}
		requestAnswer(t, disp.sent[len(disp.sent)-1], requestID)
		return string(disp.sent[len(disp.sent)-1].Payload)
	}

	withMore := strings.Replace(agentFile("informe.pdf"), `{"type"`, `{"note":"no ref's","type"`, 1)
	want := `{"files":[` + agentFile("informe.pdf") + `,` + agentFile("anexo.pdf") + `],"request_id":"r-1","result":{"number":"A-1032","state":"paid"},"status":"done"}`
	if got := answerWith("r-1", `[`+withMore+`,`+agentFile("anexo.pdf")+`]`); got != want {
		t.Fatalf("the reply carries the agent's files:\n%s\nwant\n%s", got, want)
	}
	if got := answerWith("r-2", `[]`); got != `{"request_id":"r-2","result":{"number":"A-1032","state":"paid"},"status":"done"}` {
		t.Fatalf("an answer with no files has none: %s", got)
	}
	if got := answerWith("r-3", `[`+strings.Replace(agentFile("informe.pdf"), `"application/pdf"`, `""`, 1)+`]`); got != "" {
		t.Fatalf("a ref that is no blob ref answers nothing: %s", got)
	}
	failed, _ := rt.Store.ListInstances(context.Background(), "failed", 1, 0)
	if len(failed) != 1 || !strings.Contains(lastLog(t, rt, failed[0].InstanceID).ErrorDetail, "reply: files[0]: is no blob ref: it has no mime") {
		t.Fatalf("the reply fails, and the instance: %+v", failed)
	}
}

// A notify's files go as the attachments of its text/v1 payload, which names them, and nowhere else:
// the conscious waits for them as for the files of any message it gets.
func TestANotifyCarriesItsFilesAsAttachments(t *testing.T) {
	disp := &mockDispatcher{l2name: testNodeName}
	actx := makeActx(t, disp, &mockTimerSender{})
	def, err := LoadDefinitionBytes([]byte(doorWorkflowJSON), "", fixedClock)
	if err != nil {
		t.Fatal(err)
	}
	inst := NewInstance(def, "wfi:1", "wfi:1", def.WorkflowType, map[string]any{}, fixedClock)
	inst.request = &capabilityRequest{RequestID: "r-1", Sender: "AI.ed1@motherbee", SenderUUID: "conscious-uuid", TraceID: "trace-r-1",
		Conversation: json.RawMessage(personConversation), Replied: wfcel.AnswerPending}
	event := msgWithName("ANSWER")
	event.Payload = json.RawMessage(`{"type":"text","content":"done","attachments":[` + agentFile("informe.pdf") + `,` + agentFile("anexo.pdf") + `]}`)
	notify := ActionDefinition{Type: "notify", Status: "done", Message: "the report", Files: map[string]any{"$ref": "event.payload.attachments"}}
	if err := executeAction(context.Background(), "a", notify, inst, event, actx, nil); err != nil || len(disp.sent) != 1 {
		t.Fatalf("one notify: %v, sent %d", err, len(disp.sent))
	}
	want := `{"attachments":[` + agentFile("informe.pdf") + `,` + agentFile("anexo.pdf") + `],` +
		`"content":"The capability WF.invoice@motherbee completed your request r-1. the report\nFiles: informe.pdf, anexo.pdf","type":"text"}`
	if got := string(disp.sent[0].Payload); got != want {
		t.Fatalf("its payload:\n%s\nwant\n%s", got, want)
	}
	if strings.Contains(string(disp.sent[0].Meta.Context), "blob_ref") {
		t.Fatalf("its files go as its attachments alone: %s", disp.sent[0].Meta.Context)
	}
}

// What a reply's or a notify's files give must be a list of at most eight blob refs, each of the shape
// a message's attachment has (the Rust SDK's BlobRef::validate): anything else fails the action, and
// nothing goes. The errors never name a blob (FINDINGS A-106).
func TestFilesThatAreNoBlobRefsFailTheAnswer(t *testing.T) {
	disp := &mockDispatcher{l2name: testNodeName}
	actx := makeActx(t, disp, &mockTimerSender{})
	def, err := LoadDefinitionBytes([]byte(doorWorkflowJSON), "", fixedClock)
	if err != nil {
		t.Fatal(err)
	}
	inst := NewInstance(def, "wfi:1", "wfi:1", def.WorkflowType, map[string]any{}, fixedClock)
	inst.request = &capabilityRequest{RequestID: "r-1", Sender: "AI.ed1@motherbee", SenderUUID: "conscious-uuid", TraceID: "trace-r-1",
		Conversation: json.RawMessage(personConversation)}
	file := agentFile("informe.pdf")
	ref := func(from, to string) string { return "[" + strings.Replace(file, from, to, 1) + "]" }
	for attachments, want := range map[string]string{
		`"informe.pdf"`: "files resolved to string, not a list of blob refs",
		`null`:          "files resolved to <nil>, not a list of blob refs",
		"[" + strings.TrimSuffix(strings.Repeat(file+",", wfcel.MaxAnswerFiles+1), ",") + "]": "files resolved to 9 blob refs: a reply or a notify carries 8 at most",
		"[" + file + `, "anexo.pdf"]`:                 "files[1]: is a string, not a blob ref",
		ref(`"blob_ref"`, `"blob"`):                   `files[0]: is no blob ref: its type is not "blob_ref"`,
		ref(`"informe_`, `"../informe_`):              "files[0]: is no blob ref: its blob_name is no blob's name, <name>_<hash16>.<ext>",
		ref(`"informe_`, `"in..forme_`):               "files[0]: is no blob ref: its blob_name is no blob's name",
		ref(`_0123456789abcdef.pdf`, `.pdf`):          "files[0]: is no blob ref: its blob_name is no blob's name",
		ref(`2048`, `-1`):                             "files[0]: is no blob ref: json: cannot unmarshal number -1",
		ref(`2048`, `2048.5`):                         "files[0]: is no blob ref: json: cannot unmarshal number 2048.5",
		ref(`"application/pdf"`, `" "`):               "files[0]: is no blob ref: it has no mime",
		ref(`"filename_original":"informe.pdf",`, ``): "files[0]: is no blob ref: it has no filename_original",
		ref(`2026-12-13`, `13/12/2026`):               "files[0]: is no blob ref: its spool_day is not YYYY-MM-DD",
	} {
		event := msgWithName("ANSWER")
		event.Payload = json.RawMessage(`{"type":"text","content":"x","attachments":` + attachments + `}`)
		for _, action := range []ActionDefinition{
			{Type: "reply", Status: "done", Files: map[string]any{"$ref": "event.payload.attachments"}},
			{Type: "notify", Status: "done", Files: map[string]any{"$ref": "event.payload.attachments"}},
		} {
			inst.request.Replied = ""
			if action.Type == "notify" {
				inst.request.Replied = wfcel.AnswerPending
			}
			err := executeAction(context.Background(), "a", action, inst, event, actx, nil)
			if err == nil || !strings.Contains(err.Error(), action.Type+": "+want) || strings.Contains(err.Error(), "informe_") {
				t.Fatalf("%s with %s: %v", action.Type, attachments, err)
			}
		}
	}
	if len(disp.sent) != 0 {
		t.Fatalf("nothing went: %d", len(disp.sent))
	}
}

// A $ref with a default gives it when its path holds no files, the agent's answer having no
// attachments or null ones: the reply or the notify goes with none, and nothing fails
// (docs/digital-executive-v1-layer-3.md §14, step 4).
func TestFilesWithADefaultCarryNoneWhenTheAnswerHasNone(t *testing.T) {
	disp := &mockDispatcher{l2name: testNodeName}
	actx := makeActx(t, disp, &mockTimerSender{})
	def, err := LoadDefinitionBytes([]byte(doorWorkflowJSON), "", fixedClock)
	if err != nil {
		t.Fatal(err)
	}
	inst := NewInstance(def, "wfi:1", "wfi:1", def.WorkflowType, map[string]any{}, fixedClock)
	inst.request = &capabilityRequest{RequestID: "r-1", Sender: "AI.ed1@motherbee", SenderUUID: "conscious-uuid", TraceID: "trace-r-1",
		Conversation: json.RawMessage(personConversation)}
	files := map[string]any{"$ref": "event.payload.attachments", "default": []any{}}
	for _, payload := range []string{`{"type":"text","content":"x"}`, `{"type":"text","content":"x","attachments":null}`} {
		event := msgWithName("ANSWER")
		event.Payload = json.RawMessage(payload)
		for _, action := range []ActionDefinition{
			{Type: "reply", Status: "done", Files: files},
			{Type: "notify", Status: "done", Files: files},
		} {
			inst.request.Replied = ""
			if action.Type == "notify" {
				inst.request.Replied = wfcel.AnswerPending
			}
			sent := len(disp.sent)
			if err := executeAction(context.Background(), "a", action, inst, event, actx, nil); err != nil || len(disp.sent) != sent+1 {
				t.Fatalf("%s with %s: %v, sent %d", action.Type, payload, err, len(disp.sent)-sent)
			}
			if got := string(disp.sent[sent].Payload); strings.Contains(got, `"files"`) || strings.Contains(got, `"attachments"`) || strings.Contains(got, "Files:") {
				t.Fatalf("%s with %s carries no files: %s", action.Type, payload, got)
			}
		}
	}
}

// WF_HELP is the capability's interface: a door answers it to the consciouses its start_from takes,
// checked in identity as a request is, with its request actions; any other agent is refused, and so
// is every other control verb.
func TestWFHelpToAConscious(t *testing.T) {
	help := func(rt *NodeRuntime, disp *mockDispatcher, sender, verb string) map[string]any {
		t.Helper()
		name := verb
		dispatchOK(t, rt, from(sender, sdk.Message{Routing: sdk.Routing{Src: "conscious-uuid", TraceID: "trace-help"}, Meta: sdk.Meta{MsgType: sdk.SYSTEMKind, Msg: &name}, Payload: json.RawMessage(`{}`)}))
		_, payload := lastSent(t, disp)
		return payload
	}
	rt, disp := newDoorRuntime(t, "", doorWorkflowJSON, "ilk:ed1", nil)
	answer := help(rt, disp, "AI.ed1@motherbee", MsgWFHelp)
	actions, _ := json.Marshal(answer["actions"])
	if answer["ok"] != true || answer["description"] != "invoices: the state of an invoice, by its number" ||
		string(actions) != `[{"description":"The state of an invoice, by its number.","name":"invoice_state"},{"name":"reconcile"}]` || answer["input_schema"] == nil {
		t.Fatalf("its help, with its actions: %v", answer)
	}
	for sender, verb := range map[string]string{"AI.ed2@motherbee": MsgWFHelp, "AI.billing.ed1@motherbee": MsgWFHelp, "AI.ed1@motherbee": MsgWFListInstances} {
		if refused := help(rt, disp, sender, verb); refused["ok"] != false || refused["error"] != "UNAUTHORIZED" {
			t.Fatalf("%s %s: %v", sender, verb, refused)
		}
	}
	if refused := help(rt, disp, "AI.ed2@motherbee", MsgWFHelp); !strings.Contains(fmt.Sprint(refused["detail"]), "the consciouses a capability's start_from takes") {
		t.Fatalf("the refusal says who is answered: %v", refused)
	}

	rt, disp = newDoorRuntime(t, "", doorForTheTenant(), "", nil)
	if answer := help(rt, disp, "AI.ed2@motherbee", MsgWFHelp); answer["ok"] != true {
		t.Fatalf("a door for the tenant's EDs answers an ED of its tenant's conscious: %v", answer)
	}
	if refused := help(rt, disp, "AI.ed3@motherbee", MsgWFHelp); refused["error"] != "UNAUTHORIZED" {
		t.Fatalf("and refuses another tenant's: %v", refused)
	}
}

// A request journaled before a crash starts its instance at the next start, with its own id as its
// thread and the request kept, once the current definition admits it again; one identity no longer
// confirms is dropped, and answered.
func TestARequestJournaledBeforeACrashIsTakenAgain(t *testing.T) {
	path := filepath.Join(t.TempDir(), "wf.db")
	rt, _ := newDoorRuntime(t, path, doorWorkflowJSON, "ilk:ed1", nil)
	invoice := `{"action":"invoice_state","number":"A-1"}`
	for id, request := range map[string]sdk.Message{
		"wfi:taken":   capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", invoice),
		"wfi:refused": capabilityRequestFrom("AI.ed1@motherbee", "r-2", "ilk:ed2", invoice),
	} {
		if _, err := rt.journal(context.Background(), id, inboundCreate, request, ""); err != nil {
			t.Fatal(err)
		}
	}
	rt, disp := newDoorRuntime(t, path, doorWorkflowJSON, "ilk:ed1", &mockTimerLister{})
	if err := rt.Recover(context.Background(), recoverOpts); err != nil {
		t.Fatal(err)
	}
	row := mustGetInstance(t, rt, "wfi:taken")
	if row.ThreadID != "wfi:taken" || row.CurrentState != "reading" || !strings.Contains(row.RequestJSON, `"request_id":"r-1"`) {
		t.Fatalf("the request's instance: %+v", row)
	}
	if asked := sentTo(t, disp, "AI.billing.ed1@motherbee"); derefString(asked.Meta.ThreadID) != "wfi:taken" {
		t.Fatalf("its agent is asked on its thread: %+v", asked.Meta)
	}
	if _, err := rt.Store.GetInstance(context.Background(), "wfi:refused"); err == nil {
		t.Fatal("the refused request starts no instance")
	}
	refused := false
	for _, msg := range disp.sent {
		if derefString(msg.Meta.Msg) == MsgCapabilityRequestResponse {
			refused = requestAnswer(t, msg, "r-2")["error_code"] == "UNAUTHORIZED"
		}
	}
	if journaled, _ := rt.Store.ListInboundEvents(context.Background()); !refused || len(journaled) != 0 {
		t.Fatalf("the refused one is answered and dropped: %v %+v", refused, journaled)
	}
}

// The shipped example door (go/nodes/wf/examples/packages/wf.capability.billing) on the engine: an
// invoice's state, answered within the turn from the agent's evaluation, and a reconciliation,
// answered pending and given by notify when the agent answers.
func TestTheExampleDoor(t *testing.T) {
	definition := exampleDefinition(t, "wf.capability.billing")
	rt, disp := newTestRuntime(t, "", definition, nil)
	id := testIdentity("ilk:ed1")
	id.nodes["AI.ed4qm7k2xa@worker1"] = "ilk:c1"
	rt.Identity = id
	const agent = "AI.billing.ed4qm7k2xa@worker1"

	startInstance(t, rt, capabilityRequestFrom("AI.ed4qm7k2xa@worker1", "r-1", "ilk:ed1", `{"action":"invoice_state","number":"A-1032"}`))
	asked := sentTo(t, disp, agent)
	dispatchOK(t, rt, agentAnswer(t, agent, asked, `{"type":"text","content":"It is paid."}`,
		map[string]any{"reply": "It is paid.", "option": "found", "params": map[string]any{"state": "paid", "since": "2026-11-12"}}))
	if reply := requestAnswer(t, disp.sent[len(disp.sent)-1], "r-1"); reply["status"] != "done" ||
		fmt.Sprint(reply["result"]) != "map[number:A-1032 since:2026-11-12 state:paid]" {
		t.Fatalf("the invoice's state: %v", reply)
	}

	startInstance(t, rt, capabilityRequestFrom("AI.ed4qm7k2xa@worker1", "r-2", "ilk:ed1", `{"action":"reconcile","customer_id":"c-7"}`))
	pending := disp.sent[len(disp.sent)-2]
	if reply := requestAnswer(t, pending, "r-2"); reply["status"] != "pending" {
		t.Fatalf("the reconciliation is under way: %v", reply)
	}
	dispatchOK(t, rt, agentAnswer(t, agent, sentTo(t, disp, agent), `{"type":"text","content":"Reconciled."}`,
		map[string]any{"reply": "Reconciled.", "option": "reconciled", "params": map[string]any{"open_invoices": 1, "summary": "One invoice is unpaid."}}))
	notice := disp.sent[len(disp.sent)-1]
	if notice.Routing.Dst.Value() != "AI.ed4qm7k2xa@worker1" || derefString(notice.Meta.ThreadID) != "conv-person-1" ||
		!strings.Contains(string(notice.Meta.Context), `"result":{"customer_id":"c-7","open_invoices":1,"summary":"One invoice is unpaid."},"status":"done"`) {
		t.Fatalf("the reconciliation's result: %+v %s", notice.Routing, notice.Meta.Context)
	}

	// A request without its action's field is refused within the turn.
	dispatchOK(t, rt, capabilityRequestFrom("AI.ed4qm7k2xa@worker1", "r-3", "ilk:ed1", `{"action":"reconcile"}`))
	if reply := requestAnswer(t, disp.sent[len(disp.sent)-1], "r-3"); reply["error_code"] != "MISSING_FIELD" {
		t.Fatalf("a request without its field: %v", reply)
	}
}

// registeredDoor is doorWorkflowJSON whose invoice_state is for a registered person only.
func registeredDoor() string {
	return strings.Replace(doorWorkflowJSON, `{"name": "invoice_state", "description": "The state of an invoice, by its number."}`,
		`{"name": "invoice_state", "description": "The state of an invoice, by its number.", "requires_registration": true}`, 1)
}

// requestWithConversation is a CAPABILITY_REQUEST as capabilityRequestFrom makes it, with
// conversation in place of personConversation.
func requestWithConversation(requestID, input, conversation string) sdk.Message {
	msg := capabilityRequestFrom("AI.ed1@motherbee", requestID, "ilk:ed1", input)
	msg.Payload = json.RawMessage(strings.Replace(string(msg.Payload), personConversation, conversation, 1))
	return msg
}

// An action that is for a registered person only (docs/registration-by-capability-v1.md §5.4, §6)
// goes on for a conversation whose person is registered, partial or complete. For one who is not,
// temporary or already being registered, the door starts nothing: it tells the frontdesk, with a
// registration_request that names no destination and goes by the person's ILK, and then answers
// REGISTRATION_REQUIRED. An action that does not ask it goes on for anyone.
func TestADoorHoldsAnActionToARegisteredPerson(t *testing.T) {
	invoice := `{"action":"invoice_state","number":"A-1"}`
	for _, status := range []string{sdk.RegistrationComplete, sdk.RegistrationPartial} {
		rt, disp := newDoorRuntime(t, "", registeredDoor(), "ilk:ed1", nil)
		rt.Identity.(fakeIdentity).ilks["ilk:person"] = ilkFacts{Type: "human", TenantID: "tnt:t1", RegistrationStatus: status}
		startInstance(t, rt, capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", invoice))
		if sentTo(t, disp, "AI.billing.ed1@motherbee"); len(disp.sent) != 1 {
			t.Fatalf("%s: the request goes on, and nothing else is sent: %d sent", status, len(disp.sent))
		}
	}

	for _, status := range []string{sdk.RegistrationTemporary, sdk.RegistrationRegistering, ""} {
		rt, disp := newDoorRuntime(t, "", registeredDoor(), "ilk:ed1", nil)
		rt.Identity.(fakeIdentity).ilks["ilk:person"] = ilkFacts{Type: "human", TenantID: "tnt:t1", RegistrationStatus: status}
		request := capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", invoice)
		dispatchOK(t, rt, request)
		if rt.Registry.Count() != 0 || len(disp.sent) != 2 {
			t.Fatalf("%q: no instance, the frontdesk told and the request answered: %d instances, %d sent", status, rt.Registry.Count(), len(disp.sent))
		}
		told := disp.sent[0]
		var payload struct {
			RequestID    string          `json:"request_id"`
			EDILK        string          `json:"ed_ilk"`
			EDNode       string          `json:"ed_node"`
			Action       string          `json:"action"`
			Conversation json.RawMessage `json:"conversation"`
		}
		if err := json.Unmarshal(told.Payload, &payload); err != nil {
			t.Fatal(err)
		}
		if !told.Routing.Dst.IsResolve() || told.Meta.MsgType != "user" || derefString(told.Meta.Msg) != "registration_request" ||
			derefString(told.Meta.SrcIlk) != "ilk:person" || told.Meta.ThreadID != nil ||
			told.Routing.TraceID == "" || told.Routing.TraceID == request.Routing.TraceID {
			t.Fatalf("%q: a registration_request with no destination, by the person's ILK, on a trace of its own, in no thread: %+v %+v", status, told.Routing, told.Meta)
		}
		if payload.RequestID != "r-1" || payload.EDILK != "ilk:ed1" || payload.EDNode != "AI.ed1@motherbee" ||
			payload.Action != "invoice_state" || string(payload.Conversation) != personConversation {
			t.Fatalf("%q: it names the request, its ED, the conscious that asked, the action and the conversation as received: %s", status, told.Payload)
		}
		answer := requestAnswer(t, disp.sent[1], "r-1")
		if answer["status"] != "error" || answer["error_code"] != "REGISTRATION_REQUIRED" ||
			!strings.Contains(fmt.Sprint(answer["message"]), `action "invoice_state" is for a registered person`) {
			t.Fatalf("%q: the answer: %v", status, answer)
		}
	}

	// The name the medium shows for the person, which the conscious's runtime sends beside the
	// conversation, goes to the frontdesk in the conversation, and is kept nowhere: a request that
	// goes on keeps its conversation as received.
	named := func(requestID string) sdk.Message {
		msg := capabilityRequestFrom("AI.ed1@motherbee", requestID, "ilk:ed1", invoice)
		msg.Payload = json.RawMessage(strings.Replace(string(msg.Payload), `"conversation":`, `"sender_name":" Bruno Diaz ","conversation":`, 1))
		return msg
	}
	rt, disp := newDoorRuntime(t, "", registeredDoor(), "ilk:ed1", nil)
	rt.Identity.(fakeIdentity).ilks["ilk:person"] = ilkFacts{Type: "human", TenantID: "tnt:t1"}
	dispatchOK(t, rt, named("r-n1"))
	var told struct {
		Conversation map[string]any `json:"conversation"`
	}
	if err := json.Unmarshal(disp.sent[0].Payload, &told); err != nil {
		t.Fatal(err)
	}
	var received map[string]any
	_ = json.Unmarshal([]byte(personConversation), &received)
	received["sender_name"] = "Bruno Diaz"
	if fmt.Sprint(told.Conversation) != fmt.Sprint(received) {
		t.Fatalf("the frontdesk reads the name in the conversation: %v", told.Conversation)
	}
	rt.Identity.(fakeIdentity).ilks["ilk:person"] = ilkFacts{Type: "human", TenantID: "tnt:t1", RegistrationStatus: sdk.RegistrationComplete}
	instanceID := startInstance(t, rt, named("r-n2"))
	if row := mustGetInstance(t, rt, instanceID); strings.Contains(row.RequestJSON, "Bruno") || !strings.Contains(row.RequestJSON, personConversation) {
		t.Fatalf("an instance keeps no name with its request: %s", row.RequestJSON)
	}

	// The other action asks nobody registered.
	rt, disp = newDoorRuntime(t, "", registeredDoor(), "ilk:ed1", nil)
	rt.Identity.(fakeIdentity).ilks["ilk:person"] = ilkFacts{Type: "human", TenantID: "tnt:t1", RegistrationStatus: sdk.RegistrationTemporary}
	startInstance(t, rt, capabilityRequestFrom("AI.ed1@motherbee", "r-2", "ilk:ed1", `{"action":"reconcile"}`))
	if answer := requestAnswer(t, disp.sent[len(disp.sent)-1], "r-2"); answer["status"] != "pending" || len(disp.sent) != 1 {
		t.Fatalf("an action that does not ask it goes on: %v, %d sent", answer, len(disp.sent))
	}

	// The frontdesk is told before the conscious is answered: when that cannot be sent, the request
	// is not answered REGISTRATION_REQUIRED, which would hold the ED's answer for nobody.
	rt, disp = newDoorRuntime(t, "", registeredDoor(), "ilk:ed1", nil)
	rt.Identity.(fakeIdentity).ilks["ilk:person"] = ilkFacts{Type: "human", TenantID: "tnt:t1"}
	disp.sendErr = fmt.Errorf("sender queue full")
	if err := Dispatch(context.Background(), capabilityRequestFrom("AI.ed1@motherbee", "r-3", "ilk:ed1", invoice), rt); err == nil ||
		!strings.Contains(err.Error(), "registration_request") || rt.Registry.Count() != 0 {
		t.Fatalf("a registration_request that cannot be sent fails the request: %v", err)
	}
}

// A request the frontdesk could ask nobody for is PERSON_REQUIRED, and nothing is told to the
// frontdesk (docs/registration-by-capability-v1.md §6, details 4 and 7): no person in its
// conversation, one identity does not hold, a Digital Executive, an agent, or a person not
// registered in a conversation that takes no answer. A registered person passes in such a
// conversation: nobody has to be asked.
func TestADoorAsksARegisteredPersonOnlyWhereOneCanBeAsked(t *testing.T) {
	invoice := `{"action":"invoice_state","number":"A-1"}`
	noAnswer := strings.Replace(personConversation, `"takes_answer":true`, `"takes_answer":false`, 1)
	for _, c := range []struct {
		name         string
		conversation string
		person       *ilkFacts
		message      string
	}{
		{"no person", strings.Replace(personConversation, `"person_ilk":"ilk:person",`, ``, 1), nil, "this conversation names no person"},
		{"a person identity does not hold", personConversation, nil, "identity does not hold this conversation's person"},
		{"a Digital Executive", personConversation, &ilkFacts{Type: "human", Virtual: true, RegistrationStatus: sdk.RegistrationComplete}, "not a person"},
		{"an agent", personConversation, &ilkFacts{Type: "agent", RegistrationStatus: sdk.RegistrationComplete}, "not a person"},
		{"not registered, in a conversation that takes no answer", noAnswer, &ilkFacts{Type: "human"}, "cannot be asked to register here"},
		{"not registered, in a conversation through no IO node", strings.Replace(personConversation, `IO.wapp.ed1@motherbee`, `AI.ed2@motherbee`, 1), &ilkFacts{Type: "human"}, "cannot be asked to register here"},
	} {
		t.Run(c.name, func(t *testing.T) {
			rt, disp := newDoorRuntime(t, "", registeredDoor(), "ilk:ed1", nil)
			if c.person != nil {
				rt.Identity.(fakeIdentity).ilks["ilk:person"] = *c.person
			}
			dispatchOK(t, rt, requestWithConversation("r-1", invoice, c.conversation))
			if rt.Registry.Count() != 0 || len(disp.sent) != 1 {
				t.Fatalf("no instance, one answer and nothing to the frontdesk: %d instances, %d sent", rt.Registry.Count(), len(disp.sent))
			}
			if answer := requestAnswer(t, disp.sent[0], "r-1"); answer["error_code"] != "PERSON_REQUIRED" || !strings.Contains(fmt.Sprint(answer["message"]), c.message) {
				t.Fatalf("the answer: %v", answer)
			}
		})
	}

	rt, disp := newDoorRuntime(t, "", registeredDoor(), "ilk:ed1", nil)
	rt.Identity.(fakeIdentity).ilks["ilk:person"] = ilkFacts{Type: "human", RegistrationStatus: sdk.RegistrationComplete}
	startInstance(t, rt, requestWithConversation("r-2", invoice, noAnswer))
	if len(disp.sent) != 1 {
		t.Fatalf("a registered person passes where nobody can be asked: %d sent", len(disp.sent))
	}
}

// A request says which action it asks by its input's "action". On a door with an action for a
// registered person only, an input that names none of its actions is refused: left out, the name
// would pass the check. A door none of whose actions asks it takes such an input as before.
func TestADoorWithARegisteredActionNeedsItsRequestsToNameTheirAction(t *testing.T) {
	anyInput := func(definition string) string {
		start := strings.Index(definition, `"input_schema": {`)
		end := strings.Index(definition, `"initial_state"`)
		return definition[:start] + `"input_schema": {"type": "object"},` + "\n  " + definition[end:]
	}
	for _, input := range []string{`{}`, `{"action":"refund"}`, `{"action":7}`} {
		rt, disp := newDoorRuntime(t, "", anyInput(registeredDoor()), "ilk:ed1", nil)
		rt.Identity.(fakeIdentity).ilks["ilk:person"] = ilkFacts{Type: "human", RegistrationStatus: sdk.RegistrationComplete}
		dispatchOK(t, rt, capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", input))
		if rt.Registry.Count() != 0 || len(disp.sent) != 1 {
			t.Fatalf("%s: no instance, one answer: %d instances, %d sent", input, rt.Registry.Count(), len(disp.sent))
		}
		if answer := requestAnswer(t, disp.sent[0], "r-1"); answer["error_code"] != "INVALID_INPUT" ||
			!strings.Contains(fmt.Sprint(answer["message"]), "input.action names none of this capability's actions (invoice_state, reconcile)") {
			t.Fatalf("%s: the answer: %v", input, answer)
		}
	}
	rt, _ := newDoorRuntime(t, "", anyInput(doorWorkflowJSON), "ilk:ed1", nil)
	if refusal := rt.checkRegistration(rt.Def, &capabilityRequest{RequestID: "r-2", Conversation: json.RawMessage(personConversation)}, map[string]any{}); refusal != nil {
		t.Fatalf("a door none of whose actions asks a registered person checks nothing: %+v", refusal)
	}
}

// WF_HELP says which actions are for a registered person only, so the conscious reads it before it
// asks.
func TestWFHelpSaysWhichActionsAskARegisteredPerson(t *testing.T) {
	rt, disp := newDoorRuntime(t, "", registeredDoor(), "ilk:ed1", nil)
	name := MsgWFHelp
	dispatchOK(t, rt, from("AI.ed1@motherbee", sdk.Message{Routing: sdk.Routing{Src: "conscious-uuid", TraceID: "trace-help"}, Meta: sdk.Meta{MsgType: sdk.SYSTEMKind, Msg: &name}, Payload: json.RawMessage(`{}`)}))
	_, answer := lastSent(t, disp)
	actions, _ := json.Marshal(answer["actions"])
	if string(actions) != `[{"description":"The state of an invoice, by its number.","name":"invoice_state","requires_registration":true},{"name":"reconcile"}]` {
		t.Fatalf("its actions: %s", actions)
	}
}
