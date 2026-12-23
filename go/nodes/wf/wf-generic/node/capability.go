package node

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"log"
	"regexp"
	"strings"
	"unicode/utf8"

	sdk "github.com/4iplatform/json-router/fluxbee-go-sdk"
	wfcel "github.com/4iplatform/json-router/pkg/wfcel"
	"github.com/google/uuid"
)

// A capability's door (wf-orchestration-v1 §5.6, docs/digital-executive-v1-stage-3.md §5 and §6.1):
// a WF whose start_from names the ED's conscious, or the consciouses of its tenant's EDs. The
// conscious asks it with a CAPABILITY_REQUEST, a system message it waits on by its trace (the Rust
// SDK's send_system_rpc); the door starts an instance for each request, which answers it once with
// reply (CAPABILITY_REQUEST_RESPONSE, on the request's trace), and, when the reply said pending, gives
// the result later with notify, a user message to the conscious on the person's conversation.
const (
	MsgCapabilityRequest         = "CAPABILITY_REQUEST"
	MsgCapabilityRequestResponse = "CAPABILITY_REQUEST_RESPONSE"

	// contextCapabilityResult is the key of a notify's result in its message's meta.context.
	contextCapabilityResult = "capability_result"

	// The codes the door answers a request it starts no instance for with, status error: a payload
	// that is no request, an input its input_schema refuses, and a sender that is no conscious it
	// takes requests from (errCodeUnauthorized). An engine that cannot serve answers why, as its
	// control verbs do (node_not_configured, store_unavailable).
	errCodeInvalidRequest = "INVALID_REQUEST"
	errCodeInvalidInput   = "INVALID_INPUT"

	// The codes of an action that is for a registered person only (requires_registration,
	// docs/registration-by-capability-v1.md §5.4, §6): the conversation's person is not registered
	// yet, and the frontdesk was told to register them (errCodeRegistrationRequired); or the request
	// has no person the frontdesk could ask, none at all, one that is no person, or one in a
	// conversation that takes no answer (errCodePersonRequired), and nothing is told to anyone.
	errCodeRegistrationRequired = "REGISTRATION_REQUIRED"
	errCodePersonRequired       = "PERSON_REQUIRED"

	// msgRegistrationRequest is the meta.msg of what the door tells the frontdesk on
	// errCodeRegistrationRequired: a user message with no destination, which the router takes to the
	// frontdesk by the system policy's rule for a person who is not registered.
	msgRegistrationRequest = "registration_request"

	// maxResultText is how much of a result a notify's text shows, the rest cut with a mark: the
	// whole result is in its meta.context.capability_result.
	maxResultText = 8 * 1024
)

// capabilityRequest is the request that started a door's instance, which the store keeps with it
// (request_json): what its reply answers, and what its notify names.
type capabilityRequest struct {
	RequestID string `json:"request_id"`
	// EDILK is the ED the request is for, its conscious's speaks_as, checked in identity.
	EDILK string `json:"ed_ilk"`
	// Sender is the conscious that asked, by its router-stamped name: a notify goes to it, and only
	// to it. SenderUUID and TraceID are where the reply goes, as the response to the request, which
	// the conscious waits on by its trace.
	Sender     string `json:"sender"`
	SenderUUID string `json:"sender_uuid"`
	TraceID    string `json:"trace_id"`
	// Conversation is the person's conversation as the request carried it ({thread_id, person_ilk,
	// io_node, ich, channel, takes_answer}), which a notify gives back as received: the
	// engine reads its thread_id alone and never changes it.
	Conversation json.RawMessage `json:"conversation,omitempty"`
	// SenderName is the name the medium shows for the conversation's person, which the conscious's
	// runtime read of its turn's message and sent beside the conversation: never an address, and
	// never kept with the instance. A registration_request alone carries it, in its conversation,
	// for the frontdesk to offer the person (docs/registration-by-capability-v1.md §6, detail 8).
	SenderName string `json:"-"`
	// Replied is the status of the reply that answered the request, "" before one did: a request is
	// answered once, and a notify comes after a reply pending.
	Replied string `json:"replied,omitempty"`
}

// capabilityRequestPayload is a CAPABILITY_REQUEST's payload.
type capabilityRequestPayload struct {
	RequestID    string          `json:"request_id"`
	EDILK        string          `json:"ed_ilk"`
	Input        json.RawMessage `json:"input"`
	Conversation json.RawMessage `json:"conversation"`
	SenderName   string          `json:"sender_name"`
}

// isCapabilityRequest reports whether msg is a CAPABILITY_REQUEST.
func isCapabilityRequest(msg sdk.Message) bool {
	return sdk.IsSystemKind(msg.Meta.MsgType) && rawMsgName(msg) == MsgCapabilityRequest
}

// requestRefusal is why the door starts no instance for a request: the code and the message its
// answer carries.
type requestRefusal struct {
	code, message string
}

// takeCapabilityRequest takes a CAPABILITY_REQUEST (Dispatch): it starts an instance of the current
// definition, as a start_from message does, once admitRequest admits it; otherwise it answers it,
// status error, with why. While the engine waits for its store, a request it would admit is answered
// store_unavailable; without a config in use, node_not_configured.
func (rt *NodeRuntime) takeCapabilityRequest(ctx context.Context, msg sdk.Message) error {
	def := rt.Def
	if def == nil && rt.storeDown != nil {
		def = rt.storeDown.def
	}
	if def == nil {
		return rt.refuseRequest(msg, requestRefusal{errCodeNodeNotConfigured, rt.Plane.notConfiguredReason()})
	}
	req, input, refusal := rt.admitRequest(def, msg)
	if refusal != nil {
		return rt.refuseRequest(msg, *refusal)
	}
	if refusal := rt.checkRegistration(def, req, input); refusal != nil {
		if refusal.code == errCodeRegistrationRequired {
			// The frontdesk is told first: a request refused for a registration nobody asked for
			// would leave its person unanswered, the ED's answer of that turn being held.
			if err := rt.askRegistration(ctx, msg, req, refusal.action); err != nil {
				return err
			}
		}
		return rt.refuseRequest(msg, refusal.requestRefusal)
	}
	if rt.Def == nil {
		return rt.refuseRequest(msg, requestRefusal{errCodeStoreUnavailable, rt.storeDown.cause.Message})
	}
	instanceID := newInstanceID()
	inboundID, err := rt.journal(ctx, instanceID, inboundCreate, msg, "")
	if err != nil {
		return err
	}
	return rt.runCreation(ctx, msg, instanceID, input, inboundID, req)
}

// admitRequest is the request msg makes for an instance of def, and its input, or why it makes none
// (docs/digital-executive-v1-stage-3.md §5; the stage's wire contract §4):
//   - its payload is a request: a request_id and an ed_ilk (INVALID_REQUEST otherwise);
//   - its sender is a conscious def takes requests from (TakesRequestsFrom), and identity says it is
//     ed_ilk's conscious, for an ED this door serves (checkConscious; UNAUTHORIZED otherwise);
//   - its input is a JSON object, or none, that def's input_schema accepts (INVALID_INPUT otherwise).
func (rt *NodeRuntime) admitRequest(def *WorkflowDefinition, msg sdk.Message) (*capabilityRequest, map[string]any, *requestRefusal) {
	var payload capabilityRequestPayload
	if err := json.Unmarshal(msg.Payload, &payload); err != nil {
		return nil, nil, &requestRefusal{errCodeInvalidRequest, fmt.Sprintf("the payload is no %s: %v", MsgCapabilityRequest, err)}
	}
	payload.RequestID, payload.EDILK = strings.TrimSpace(payload.RequestID), strings.TrimSpace(payload.EDILK)
	switch {
	case payload.RequestID == "":
		return nil, nil, &requestRefusal{errCodeInvalidRequest, "request_id is required"}
	case payload.EDILK == "":
		return nil, nil, &requestRefusal{errCodeInvalidRequest, "ed_ilk is required"}
	}
	conversation := bytes.TrimSpace(payload.Conversation)
	if len(conversation) > 0 && !bytes.Equal(conversation, []byte("null")) {
		if _, err := wfcel.DecodeJSONObject(conversation); err != nil {
			return nil, nil, &requestRefusal{errCodeInvalidRequest, "conversation is not a JSON object"}
		}
	} else {
		conversation = nil
	}
	sender := msg.SourceL2Name()
	if !def.TakesRequestsFrom(sender) {
		return nil, nil, &requestRefusal{errCodeUnauthorized, fmt.Sprintf("%s takes capability requests only from the consciouses its start_from takes, not from %q", rt.NodeName, sender)}
	}
	if _, err := rt.checkConscious(sender, payload.EDILK); err != nil {
		return nil, nil, &requestRefusal{errCodeUnauthorized, err.Error()}
	}
	input := map[string]any{}
	if raw := bytes.TrimSpace(payload.Input); len(raw) > 0 && !bytes.Equal(raw, []byte("null")) {
		decoded, err := wfcel.DecodeJSONObject(raw)
		if err != nil {
			return nil, nil, &requestRefusal{errCodeInvalidInput, "input is not a JSON object"}
		}
		input = decoded
	}
	if err := validateInputPayload(def, input); err != nil {
		return nil, nil, &requestRefusal{errCodeInvalidInput, err.Error()}
	}
	return &capabilityRequest{
		RequestID:    payload.RequestID,
		EDILK:        payload.EDILK,
		Sender:       sender,
		SenderUUID:   msg.Routing.Src,
		TraceID:      msg.Routing.TraceID,
		Conversation: json.RawMessage(conversation),
		SenderName:   strings.TrimSpace(payload.SenderName),
	}, input, nil
}

// checkRegistration is why the door starts no instance for a request admitRequest admitted,
// when its action is for a registered person only (docs/registration-by-capability-v1.md §5.4, §6);
// nil for a request that goes on. A door none of whose actions asks it checks nothing.
//   - A request says which action it asks by its input's "action": on a door with an action that
//     asks a registered person, an input that names none of its actions is refused
//     (INVALID_INPUT), since leaving the name out would pass the check.
//   - The person held to it is the conversation's, written by the conscious's runtime: none, one
//     identity does not hold, an agent or a Digital Executive is PERSON_REQUIRED.
//   - A person whose status is partial or complete is registered: the request goes on.
//   - Any other is not: in a conversation where they can be asked (it takes an answer, through an
//     IO node, in a thread), REGISTRATION_REQUIRED, and the frontdesk is told; in any other,
//     PERSON_REQUIRED.
func (rt *NodeRuntime) checkRegistration(def *WorkflowDefinition, req *capabilityRequest, input map[string]any) *registrationRefusal {
	if !def.AsksRegistration() {
		return nil
	}
	action, named := def.RequestActionOf(input)
	if !named {
		names := make([]string, 0, len(def.RequestActions))
		for _, declared := range def.RequestActions {
			names = append(names, declared.Name)
		}
		return refuseFor("", errCodeInvalidInput, fmt.Sprintf(
			"input.action names none of this capability's actions (%s): one of them is for a registered person only, so a request says which action it asks",
			strings.Join(names, ", ")))
	}
	if !action.RequiresRegistration {
		return nil
	}
	var conversation struct {
		ThreadID    string `json:"thread_id"`
		PersonILK   string `json:"person_ilk"`
		IONode      string `json:"io_node"`
		TakesAnswer bool   `json:"takes_answer"`
	}
	if req.Conversation != nil {
		_ = json.Unmarshal(req.Conversation, &conversation)
	}
	person := strings.TrimSpace(conversation.PersonILK)
	if person == "" {
		return refuseFor(action.Name, errCodePersonRequired, fmt.Sprintf(
			"action %q is for a registered person, and this conversation names no person: ask it in the conversation of the person it is for",
			action.Name))
	}
	facts, found, err := rt.identity().ilk(person)
	switch {
	case err != nil:
		return refuseFor(action.Name, errCodeUnauthorized, fmt.Sprintf("identity could not be read for the conversation's person: %v", err))
	case !found:
		return refuseFor(action.Name, errCodePersonRequired, fmt.Sprintf(
			"action %q is for a registered person, and identity does not hold this conversation's person: ask it in the conversation of the person it is for",
			action.Name))
	case facts.Type != "human" || facts.Virtual:
		return refuseFor(action.Name, errCodePersonRequired, fmt.Sprintf(
			"action %q is for a registered person, and this conversation is with a Digital Executive or an agent, not a person: ask it in the conversation of the person it is for",
			action.Name))
	}
	switch facts.RegistrationStatus {
	case sdk.RegistrationComplete, sdk.RegistrationPartial:
		return nil
	}
	io := strings.TrimSpace(conversation.IONode)
	askable := conversation.TakesAnswer && strings.TrimSpace(conversation.ThreadID) != "" && wfcel.IsIO(io) && strings.Contains(io, "@")
	if !askable {
		return refuseFor(action.Name, errCodePersonRequired, fmt.Sprintf(
			"action %q is for a registered person; this conversation's person is not registered and cannot be asked to register here (the conversation takes no answer, or names no IO node and thread to ask them through): ask it when they write to you",
			action.Name))
	}
	return refuseFor(action.Name, errCodeRegistrationRequired, fmt.Sprintf(
		"action %q is for a registered person, and this conversation's person is not registered yet. The frontdesk asks them to register now, in this conversation: your answer of this turn is not sent. You are told how it ended in this conversation; then ask this action again",
		action.Name))
}

// registrationRefusal is a requestRefusal of an action that is for a registered person only, with
// that action's name ("" when the input named none).
type registrationRefusal struct {
	requestRefusal
	action string
}

func refuseFor(action, code, message string) *registrationRefusal {
	return &registrationRefusal{requestRefusal{code, message}, action}
}

// askRegistration tells the frontdesk that req, the request msg carried, was refused because its
// conversation's person is not registered (docs/registration-by-capability-v1.md §2 step 3, §6): a
// registration_request, a user message with no destination that goes by the person's ILK, which the
// router takes to the frontdesk by the system policy's rule for a person not registered. Its
// payload is the request's id, its ED, the conscious that asked (the result goes to it), the action
// and the conversation as received, with the name the medium shows for its person when the request
// brought one (sender_name); no other datum of the person. It names no thread: it is no turn of the
// person's conversation. The frontdesk tells the conscious how the registration ended.
func (rt *NodeRuntime) askRegistration(ctx context.Context, msg sdk.Message, req *capabilityRequest, action string) error {
	if rt.ActCtx.Dispatcher == nil {
		return fmt.Errorf("%s: no dispatcher configured", msgRegistrationRequest)
	}
	var conversation struct {
		PersonILK string `json:"person_ilk"`
	}
	_ = json.Unmarshal(req.Conversation, &conversation)
	person := strings.TrimSpace(conversation.PersonILK)
	var asked any = req.Conversation
	if req.SenderName != "" {
		named, err := wfcel.DecodeJSONObject(req.Conversation)
		if err != nil {
			return fmt.Errorf("%s: the request's conversation: %w", msgRegistrationRequest, err)
		}
		named["sender_name"] = req.SenderName
		asked = named
	}
	payload, err := wfcel.EncodeJSON(map[string]any{
		"request_id":   req.RequestID,
		"ed_ilk":       req.EDILK,
		"ed_node":      req.Sender,
		"action":       action,
		"conversation": asked,
	})
	if err != nil {
		return fmt.Errorf("%s: marshal payload: %w", msgRegistrationRequest, err)
	}
	metaContext := map[string]any{sdk.WriterKey: rt.ActCtx.writer()}
	if trace := sdk.TraceOf(msg.Meta.Context); trace != nil {
		metaContext[sdk.TraceKey] = trace
	}
	contextRaw, err := wfcel.EncodeJSON(metaContext)
	if err != nil {
		return fmt.Errorf("%s: marshal meta.context: %w", msgRegistrationRequest, err)
	}
	name := msgRegistrationRequest
	request := sdk.Message{
		Routing: sdk.Routing{
			Src:     rt.ActCtx.Dispatcher.NodeUUID(),
			Dst:     sdk.ResolveDestination(),
			TTL:     16,
			TraceID: uuid.NewString(),
		},
		Meta: sdk.Meta{
			MsgType: wfMsgType,
			Msg:     &name,
			SrcIlk:  &person,
			Context: contextRaw,
		},
		Payload: payload,
	}
	if err := sendWithRetry(ctx, rt.ActCtx, msgRegistrationRequest, request, sdk.TraceNote{Act: []string{msgRegistrationRequest}}); err != nil {
		return err
	}
	log.Printf("wf: %s sent for request_id=%q action=%q person=%s ed=%s conscious=%q (trace_id=%s, the request's %s)",
		msgRegistrationRequest, req.RequestID, action, person, req.EDILK, req.Sender, request.Routing.TraceID, msg.Routing.TraceID)
	return nil
}

// checkConscious checks in identity that sender, the router-stamped name of a request's sender, is
// the conscious of an ED this door serves, and returns that ED (the stage's wire contract §4):
//   - sender's node ILK (the one whose handler_node is sender) works for an ED as its conscious, and
//     for edILK when it is not "" (a request names its ED; WF_HELP names none, and the ED is the one
//     sender works for);
//   - a door of one ED, whose own ILK works for that ED, serves that ED only;
//   - a door for all of its tenant's EDs, whose own ILK works for nobody, serves a person of its
//     tenant.
func (rt *NodeRuntime) checkConscious(sender, edILK string) (string, error) {
	id := rt.identity()
	_, facts, found, err := id.ilkByNode(sender)
	switch {
	case err != nil:
		return "", fmt.Errorf("identity could not be read: %v", err)
	case !found:
		return "", fmt.Errorf("%s has no ILK in identity", sender)
	case facts.WorkRole != workRoleConscious || facts.WorksFor == "":
		return "", fmt.Errorf("%s is no ED's conscious in identity", sender)
	case edILK != "" && !strings.EqualFold(facts.WorksFor, edILK):
		return "", fmt.Errorf("%s is the conscious of %s, not of %s", sender, facts.WorksFor, edILK)
	}
	ed := facts.WorksFor
	var door ilkFacts
	if selfILK := strings.TrimSpace(rt.ActCtx.SelfILK); selfILK != "" {
		if door, found, err = id.ilk(selfILK); err != nil || !found {
			return "", fmt.Errorf("this capability's own ILK %s is not active in identity (%v)", selfILK, err)
		}
	} else if _, door, found, err = id.ilkByNode(rt.NodeName); err != nil || !found {
		return "", fmt.Errorf("this capability's own ILK (%s) is not in identity (%v)", rt.NodeName, err)
	}
	if door.WorksFor != "" {
		if !strings.EqualFold(door.WorksFor, ed) {
			return "", fmt.Errorf("this capability is %s's, not %s's", door.WorksFor, ed)
		}
		return ed, nil
	}
	person, found, err := id.ilk(ed)
	switch {
	case err != nil || !found:
		return "", fmt.Errorf("%s is not active in identity (%v)", ed, err)
	case person.Type != "human":
		return "", fmt.Errorf("%s is no person", ed)
	case person.TenantID == "" || !strings.EqualFold(person.TenantID, door.TenantID):
		return "", fmt.Errorf("%s is not of this capability's tenant (%s)", ed, door.TenantID)
	}
	return ed, nil
}

// fromAConscious reports whether sender, the router-stamped name of a message's sender, is a conscious
// def takes requests from (docs/digital-executive-v1-stage-3.md §5): an agent its start_from names,
// or, under the consciouses marker, an agent whose ILK identity names a conscious. Such a sender
// starts and drives an instance only with a CAPABILITY_REQUEST: any other message of it, the answer
// of a conscious whose SDK took no capability_result (the door not one of its ED's capabilities in
// identity, which it then answers as an ordinary message back to its sender), is dropped and never
// answered (dispatchWorkflowEvent), so A-118's loop cannot start from the conscious's side either. Under the marker a capability's own agents are no consciouses: their
// answers go on as any agent's.
func (rt *NodeRuntime) fromAConscious(def *WorkflowDefinition, sender string) bool {
	if !def.TakesRequestsFrom(sender) {
		return false
	}
	for _, starter := range def.StartFrom {
		if starter.Consciouses == "" && starter.Node == sender {
			return true
		}
	}
	_, facts, found, err := rt.identity().ilkByNode(sender)
	if err != nil {
		log.Printf("wf: identity could not be read for %q: %v", sender, err)
	}
	return found && facts.WorkRole == workRoleConscious
}

// identity is what the door reads identity through: the runtime's, or the identity SHM of the node's
// hive.
func (rt *NodeRuntime) identity() identityView {
	if rt.Identity != nil {
		return rt.Identity
	}
	return shmIdentity{hive: nodeHive(rt.NodeName)}
}

// helpAskedByConscious reports whether sender, the router-stamped name of a WF_HELP's sender, is a
// conscious the definition takes requests from (TakesRequestsFrom, then checkConscious): the help is
// a capability's interface, which its conscious reads (the stage's wire contract §3).
func (rt *NodeRuntime) helpAskedByConscious(sender string) bool {
	def := rt.Def
	if def == nil && rt.storeDown != nil {
		def = rt.storeDown.def
	}
	if !def.TakesRequestsFrom(sender) {
		return false
	}
	if _, err := rt.checkConscious(sender, ""); err != nil {
		log.Printf("wf: %s from %q refused: %v", MsgWFHelp, sender, err)
		return false
	}
	return true
}

// refuseRequest answers msg, a CAPABILITY_REQUEST, status error, for refusal: the response to it, on
// its trace, which its sender waits on.
func (rt *NodeRuntime) refuseRequest(msg sdk.Message, refusal requestRefusal) error {
	var named struct {
		RequestID string `json:"request_id"`
	}
	_ = json.Unmarshal(msg.Payload, &named)
	log.Printf("wf: %s from %q refused (request_id=%q trace_id=%s): %s: %s",
		MsgCapabilityRequest, msg.SourceL2Name(), named.RequestID, msg.Routing.TraceID, refusal.code, refusal.message)
	if rt.ActCtx.Dispatcher == nil {
		return nil
	}
	answer, err := sdk.BuildSystemResponse(&msg, rt.NodeUUID, MsgCapabilityRequestResponse, map[string]any{
		"request_id": strings.TrimSpace(named.RequestID),
		"status":     wfcel.AnswerError,
		"error_code": refusal.code,
		"message":    refusal.message,
	}, sdk.SystemEnvelopeOptions{})
	if err != nil {
		return fmt.Errorf("%s not sent: %w", MsgCapabilityRequestResponse, err)
	}
	if err := rt.ActCtx.Dispatcher.SendMsg(answer, sdk.TraceNote{}); err != nil {
		return fmt.Errorf("%s not sent: %w", MsgCapabilityRequestResponse, err)
	}
	return nil
}

// alreadyRepliedError is a reply to a request already answered: it is not sent, whatever its
// on_error, and the transition goes on (runActions), the instance's log and the node's saying so.
type alreadyRepliedError struct {
	requestID, status string
}

func (e alreadyRepliedError) Error() string {
	return fmt.Sprintf("reply refused: request %s was answered already (%s), and a request is answered once", e.requestID, e.status)
}

// execReply answers the request that started the instance (wf-orchestration-v1 §5.6): a
// CAPABILITY_REQUEST_RESPONSE, a system message to the conscious that asked, on the request's trace,
// {request_id, status, result?, error_code?, message?, files?}, its files the blob refs the reply
// carries (answerFiles). A request is answered once: a second reply is refused
// (alreadyRepliedError). The request goes as answered with the instance's commit.
func execReply(ctx context.Context, action ActionDefinition, inst *WFInstance, event sdk.Message, actx ActionContext) error {
	if actx.Dispatcher == nil {
		return fmt.Errorf("reply: no dispatcher configured")
	}
	req := inst.request
	if req == nil {
		return fmt.Errorf("reply: the instance was not started by a capability request")
	}
	if req.Replied != "" {
		return alreadyRepliedError{requestID: req.RequestID, status: req.Replied}
	}
	answer, err := answerOf(action, inst, event)
	if err != nil {
		return fmt.Errorf("reply: %w", err)
	}
	files, err := answerFiles(action, inst, event)
	if err != nil {
		return fmt.Errorf("reply: %w", err)
	}
	if len(files) > 0 {
		answer["files"] = files
	}
	answer["request_id"] = req.RequestID
	raw, err := wfcel.EncodeJSON(answer)
	if err != nil {
		return fmt.Errorf("reply: marshal: %w", err)
	}
	to := req.SenderUUID
	if to == "" {
		to = req.Sender
	}
	// The response to the request, as the SDK builds one: to its sender, on its trace.
	asked := sdk.Message{Routing: sdk.Routing{Src: to, TTL: 16, TraceID: req.TraceID}}
	msg, err := sdk.BuildSystemResponse(&asked, actx.Dispatcher.NodeUUID(), MsgCapabilityRequestResponse, json.RawMessage(raw), sdk.SystemEnvelopeOptions{})
	if err != nil {
		return fmt.Errorf("reply: %w", err)
	}
	if err := sendWithRetry(ctx, actx, "reply", msg, sdk.TraceNote{}); err != nil {
		return err
	}
	req.Replied = action.Status
	return nil
}

// execNotify gives the conscious that asked the result of its request, after a reply pending
// (wf-orchestration-v1 §5.6; docs/digital-executive-v1-stage-3.md §6.1): a user message to it, and
// only to it, on the person's conversation (meta.thread_id, the conversation's thread_id), whose
// meta.context.capability_result is {request_id, capability (the door's node name), status, result?,
// error_code?, message?, conversation (as the request carried it)}, and whose payload is a text/v1
// payload: a short text rendering the result for the model, and the files the notify carries
// (answerFiles) as its attachments, which its text names (docs/digital-executive-v1-layer-3.md §14,
// step 4). The conscious answers the person through the IO node the conversation names, never the
// WF. The store keeps what goes until it arrives (resultSent).
func execNotify(ctx context.Context, action ActionDefinition, inst *WFInstance, event sdk.Message, actx ActionContext) error {
	if actx.Dispatcher == nil {
		return fmt.Errorf("notify: no dispatcher configured")
	}
	req := inst.request
	switch {
	case req == nil:
		return fmt.Errorf("notify: the instance was not started by a capability request")
	case req.Replied != wfcel.AnswerPending:
		return fmt.Errorf("notify: a notify gives the result after a reply pending, and request %s was %s", req.RequestID, repliedWords(req.Replied))
	}
	thread, err := req.thread()
	if err != nil {
		return fmt.Errorf("notify: %w", err)
	}
	answer, err := answerOf(action, inst, event)
	if err != nil {
		return fmt.Errorf("notify: %w", err)
	}
	files, err := answerFiles(action, inst, event)
	if err != nil {
		return fmt.Errorf("notify: %w", err)
	}
	capability := actx.Dispatcher.NodeL2Name()
	result := map[string]any{"request_id": req.RequestID, "capability": capability}
	for key, value := range answer {
		result[key] = value
	}
	if req.Conversation != nil {
		result["conversation"] = req.Conversation
	}
	metaContext := map[string]any{contextCapabilityResult: result}
	inst.withCycleTrace(metaContext)
	metaContext[sdk.WriterKey] = actx.writer()
	contextRaw, err := wfcel.EncodeJSON(metaContext)
	if err != nil {
		return fmt.Errorf("notify: marshal meta.context: %w", err)
	}
	text, err := renderCapabilityResult(capability, req.RequestID, answer, files)
	if err != nil {
		return fmt.Errorf("notify: %w", err)
	}
	textPayload := map[string]any{"type": "text", "content": text}
	if len(files) > 0 {
		textPayload["attachments"] = files
	}
	payload, err := wfcel.EncodeJSON(textPayload)
	if err != nil {
		return fmt.Errorf("notify: marshal payload: %w", err)
	}
	msg := sdk.Message{
		Routing: sdk.Routing{
			Src:     actx.Dispatcher.NodeUUID(),
			Dst:     sdk.UnicastDestination(req.Sender),
			TTL:     16,
			TraceID: transitionTraceID(inst, event),
		},
		Meta: sdk.Meta{
			MsgType:  wfMsgType,
			ThreadID: &thread,
			Context:  contextRaw,
		},
		Payload: payload,
	}
	if err := sendWithRetry(ctx, actx, "notify", msg, traceNote("notify", actx)); err != nil {
		return err
	}
	actx.resultSent(ctx, inst.InstanceID, req.Sender, msg)
	return nil
}

// repliedWords says how a request was answered, for an error.
func repliedWords(status string) string {
	if status == "" {
		return "not answered yet"
	}
	return "answered " + status
}

// thread is the person's thread the request's conversation names, the one a notify goes on.
func (req *capabilityRequest) thread() (string, error) {
	var conversation struct {
		ThreadID string `json:"thread_id"`
	}
	if req.Conversation != nil {
		if err := json.Unmarshal(req.Conversation, &conversation); err != nil {
			return "", fmt.Errorf("the request's conversation: %w", err)
		}
	}
	if strings.TrimSpace(conversation.ThreadID) == "" {
		return "", fmt.Errorf("request %s carried no conversation.thread_id, the person's thread a notify goes on", req.RequestID)
	}
	return conversation.ThreadID, nil
}

// answerOf is what a reply or a notify answers: its status, its result, $ref-resolved as a payload,
// its error_code and its message, each when it has one.
func answerOf(action ActionDefinition, inst *WFInstance, event sdk.Message) (map[string]any, error) {
	answer := map[string]any{"status": action.Status}
	if action.Result != nil {
		result, err := Resolve(action.Result, inst.Input, inst.StateVars, messageToMap(event))
		if err != nil {
			return nil, fmt.Errorf("resolve result: %w", err)
		}
		answer["result"] = result
	}
	if action.ErrorCode != "" {
		answer["error_code"] = action.ErrorCode
	}
	if action.Message != "" {
		answer["message"] = action.Message
	}
	return answer, nil
}

// answerFiles is what a reply's or a notify's files give when it runs
// (docs/digital-executive-v1-layer-3.md §14, step 4): its files, $ref-resolved as its result is,
// which must give a list of at most wfcel.MaxAnswerFiles blob refs (blobRefOf); anything else fails
// the action. None without files, nor for an empty list. The WF reads no blob: the refs are those of
// the messages it got, an agent's made files above all, its answer's text/v1 attachments.
func answerFiles(action ActionDefinition, inst *WFInstance, event sdk.Message) ([]sdk.BlobRef, error) {
	if action.Files == nil {
		return nil, nil
	}
	resolved, err := Resolve(action.Files, inst.Input, inst.StateVars, messageToMap(event))
	if err != nil {
		return nil, fmt.Errorf("resolve files: %w", err)
	}
	entries, ok := resolved.([]any)
	switch {
	case !ok:
		return nil, fmt.Errorf("files resolved to %T, not a list of blob refs", resolved)
	case len(entries) > wfcel.MaxAnswerFiles:
		return nil, fmt.Errorf("files resolved to %d blob refs: a reply or a notify carries %d at most", len(entries), wfcel.MaxAnswerFiles)
	}
	files := make([]sdk.BlobRef, 0, len(entries))
	for i, entry := range entries {
		file, err := blobRefOf(entry)
		if err != nil {
			return nil, fmt.Errorf("files[%d]: %w", i, err)
		}
		files = append(files, file)
	}
	return files, nil
}

// blobNamePattern is a blob's name as the Rust SDK takes one (validate_blob_name,
// crates/fluxbee_sdk/src/blob/mod.rs): <name>_<hash16>.<ext>, its name 128 of [A-Za-z0-9._-] at
// most, its hash the first 16 hex digits of the SHA-256 of its bytes, its extension 10 lowercase
// letters or digits at most; never with "..". spoolDayPattern is a blob ref's spool_day.
var (
	blobNamePattern = regexp.MustCompile(`^[A-Za-z0-9._-]{1,128}_[0-9A-Fa-f]{16}\.[a-z0-9]{1,10}$`)
	spoolDayPattern = regexp.MustCompile(`^[0-9]{4}-[0-9]{2}-[0-9]{2}$`)
)

// blobRefOf reads value, an entry of a reply's or a notify's files, as the blob ref a message carries
// (the Rust SDK's BlobRef, and what its validate checks): {"type": "blob_ref", blob_name, size,
// mime, filename_original, spool_day}, written back with those keys alone. Only its shape is
// checked, never the file: a ref the conscious cannot read would fail the text/v1 payload of a
// notify whole. The errors never name the blob, which is the permission to read it (FINDINGS A-106).
func blobRefOf(value any) (sdk.BlobRef, error) {
	var ref sdk.BlobRef
	if _, ok := value.(map[string]any); !ok {
		return ref, fmt.Errorf("is a %T, not a blob ref", value)
	}
	raw, err := wfcel.EncodeJSON(value)
	if err == nil {
		err = json.Unmarshal(raw, &ref)
	}
	switch {
	case err != nil:
		return ref, fmt.Errorf("is no blob ref: %v", err)
	case ref.Type != "blob_ref":
		return ref, fmt.Errorf(`is no blob ref: its type is not "blob_ref"`)
	case !blobNamePattern.MatchString(ref.BlobName) || strings.Contains(ref.BlobName, ".."):
		return ref, fmt.Errorf("is no blob ref: its blob_name is no blob's name, <name>_<hash16>.<ext>")
	case strings.TrimSpace(ref.Mime) == "":
		return ref, fmt.Errorf("is no blob ref: it has no mime")
	case strings.TrimSpace(ref.FilenameOriginal) == "":
		return ref, fmt.Errorf("is no blob ref: it has no filename_original")
	case !spoolDayPattern.MatchString(ref.SpoolDay):
		return ref, fmt.Errorf("is no blob ref: its spool_day is not YYYY-MM-DD")
	}
	return ref, nil
}

// renderCapabilityResult is a notify's text: what the capability says of the request, for the model,
// with its result as JSON, cut at maxResultText, and the names of its files.
func renderCapabilityResult(capability, requestID string, answer map[string]any, files []sdk.BlobRef) (string, error) {
	var text strings.Builder
	if answer["status"] == wfcel.AnswerError {
		fmt.Fprintf(&text, "The capability %s could not complete your request %s: error %v.", capability, requestID, answer["error_code"])
	} else {
		fmt.Fprintf(&text, "The capability %s completed your request %s.", capability, requestID)
	}
	if message, ok := answer["message"].(string); ok {
		text.WriteString(" " + message)
	}
	if result, ok := answer["result"]; ok {
		raw, err := wfcel.EncodeJSON(result)
		if err != nil {
			return "", fmt.Errorf("marshal result: %w", err)
		}
		shown := string(raw)
		if len(shown) > maxResultText {
			cut := maxResultText
			for cut > 0 && !utf8.RuneStart(shown[cut]) {
				cut--
			}
			shown = shown[:cut] + " [cut]"
		}
		text.WriteString("\nResult: " + shown)
	}
	if len(files) > 0 {
		names := make([]string, len(files))
		for i, file := range files {
			names[i] = file.FilenameOriginal
		}
		text.WriteString("\nFiles: " + strings.Join(names, ", "))
	}
	return text.String(), nil
}

// requestersSend refuses a send_message or a forward to the conscious whose request started the
// instance (wf-orchestration-v1 §5.6): only reply and notify reach it. The language refuses a send to
// a conscious start_from names; with the consciouses marker the one that asked is known only at run
// time.
func (inst *WFInstance) requestersSend(verb, target string) error {
	if inst.request == nil || !strings.EqualFold(strings.TrimSpace(target), inst.request.Sender) {
		return nil
	}
	return fmt.Errorf("%s: %s is the conscious whose request started the instance: only reply and notify reach it (the WF↔AI loop, FINDINGS A-118)", verb, target)
}
