package node

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"slices"
	"strings"

	sdk "github.com/4iplatform/json-router/fluxbee-go-sdk"
)

// WF control message names
const (
	MsgWFHelp                   = "WF_HELP"
	MsgWFHelpResponse           = "WF_HELP_RESPONSE"
	MsgWFGetInstance            = "WF_GET_INSTANCE"
	MsgWFGetInstanceResponse    = "WF_GET_INSTANCE_RESPONSE"
	MsgWFListInstances          = "WF_LIST_INSTANCES"
	MsgWFListInstancesResponse  = "WF_LIST_INSTANCES_RESPONSE"
	MsgWFCancelInstance         = "WF_CANCEL_INSTANCE"
	MsgWFCancelInstanceResponse = "WF_CANCEL_INSTANCE_RESPONSE"
	MsgWFGetCode                = "WF_GET_CODE"
	MsgWFGetCodeResponse        = "WF_GET_CODE_RESPONSE"

	// msgNotTaken is the engine's own error answer (wf-orchestration-v1 §5.4.6): the WF took the
	// message nowhere, and its reason says why. An IO node shows it to whoever wrote; an agent sends
	// again an answer given back unavailable, and acts on no other (answerNotTaken). The Go SDK sends
	// the same answer for a message its queue cannot hold (FINDINGS A-329); a WF takes SY.timer's for a
	// timer request as its refusal, and a conscious's for a result as word that it did not arrive
	// (takeNotTaken).
	msgNotTaken = sdk.MSGNotTaken

	errCodeUnauthorized = "UNAUTHORIZED"
	// errCodeStoreError: the instance store failed a WF_* request, or is not open (storeDown).
	errCodeStoreError = "STORE_ERROR"
	// errCodeTimersNotReconciled: the node runs, but its timers are not reconciled with SY.timer yet:
	// it did not answer, or the timer index could not be read (NODE_STATUS_GET reports it as
	// DEGRADED).
	errCodeTimersNotReconciled = "timers_not_reconciled"
	// errCodeStoreUnavailable: the config is in use, but the engine waits for its store, which did
	// not open or failed during recovery (FINDINGS A-217; NODE_STATUS_GET reports it as DEGRADED).
	errCodeStoreUnavailable = "store_unavailable"
)

// NodeRuntime holds all runtime state needed to dispatch inbound messages. Def, DefHash, Registry
// and Store are set only while the engine runs: the node's config is in use (Plane.Configured() !=
// nil) and its store open.
type NodeRuntime struct {
	// Def is the definition a new instance takes, DefJSON its bytes and DefHash their hash. A running
	// instance keeps the one it was born with.
	Def      *WorkflowDefinition
	DefJSON  string // raw JSON of the definition (for WF_GET_CODE)
	DefHash  string
	Registry *InstanceRegistry
	Store    *Store
	ActCtx   ActionContext
	NodeUUID string
	NodeName string
	Plane    *ControlPlane
	// Engine is the wf.engine the node runs, which its status reports (FINDINGS A-302).
	Engine Engine
	// Identity is what a capability's door reads identity through (checkConscious): nil reads the
	// identity SHM of the node's hive.
	Identity identityView
	// timersPending is why the timer index is not reconciled with SY.timer yet (it did not answer,
	// or the index could not be read): the node runs DEGRADED, and the receive loop tries again until
	// it is.
	timersPending error
	// storeDown is set while the engine waits for its store (startEngine, FINDINGS A-217): the node
	// stays up, refuses every event, and the receive loop opens the store again until it can.
	storeDown *storeOutage
	// timerAnswerDrops counts the answers of SY.timer the SDK dropped, the node's channel for them
	// full (nil counts none), and timerAnswersDropped is the count the loop's tick logged last
	// (noteDroppedTimerAnswers, FINDINGS A-254's review).
	timerAnswerDrops    func() uint64
	timerAnswersDropped uint64
}

// storeOutage is why the engine waits for its store, and the definition it runs once the store
// opens.
type storeOutage struct {
	// cause is what NODE_STATUS_GET, a refused event and a refused WF_* request say:
	// store_unavailable, or invalid_config when the db_path itself cannot hold the store (the config
	// plane is then FAILED_CONFIG too).
	cause *sdk.ControlPlaneError
	// def decides who a refusal answers: the nodes it involves, as live dispatch's (FINDINGS A-123).
	def *WorkflowDefinition
}

// wfControlRequests maps each WF control request to its response, so a node without a config in
// use can still answer it.
var wfControlRequests = map[string]string{
	MsgWFHelp:           MsgWFHelpResponse,
	MsgWFGetInstance:    MsgWFGetInstanceResponse,
	MsgWFListInstances:  MsgWFListInstancesResponse,
	MsgWFGetCode:        MsgWFGetCodeResponse,
	MsgWFCancelInstance: MsgWFCancelInstanceResponse,
}

// Dispatch routes a single inbound message to the appropriate handler.
func Dispatch(ctx context.Context, msg sdk.Message, rt *NodeRuntime) error {
	msgName := rawMsgName(msg)

	// The managed control plane's verbs: the router delivers them only from the origins the system
	// policy admits (they are protected system actions).
	switch {
	case sdk.IsNodeStatusGetMessage(&msg):
		return handleNodeStatusGet(ctx, msg, rt)

	case sdk.IsNodeConfigGetMessage(&msg):
		return handleNodeConfigGet(ctx, msg, rt)

	case sdk.IsNodeConfigSetMessage(&msg):
		return handleNodeConfigSet(ctx, msg, rt)
	}

	if isNotice(msg) {
		// The router's refusal of a timer request the node sent is that request's answer: its timer
		// goes again (FINDINGS A-254), and so does a result that did not reach its conscious (FINDINGS
		// A-454). It is never answered either.
		if rt.takeTimerRequestNotice(ctx, msg) || rt.takeResultWord(ctx, msg) {
			return nil
		}
		log.Printf("wf: ignoring notice type=%s msg=%q src_l2=%q trace_id=%s", msg.Meta.MsgType, msgName, msg.SourceL2Name(), msg.Routing.TraceID)
		return nil
	}

	// The engine's control verbs answer only the nodes that use them (the router does not protect
	// them, FINDINGS A-119): SY.admin@motherbee, through which every user action goes, and SY.wf-rules
	// of the WF's own hive, which counts a workflow's running instances.
	// A capability's door answers WF_HELP to the consciouses its start_from takes too: its help is the
	// capability's interface (wf-orchestration-v1 §5.6).
	if responseMsg, ok := wfControlRequests[msgName]; ok {
		if !controlCallerAuthorized(rt.NodeName, msg.SourceL2Name()) && (msgName != MsgWFHelp || !rt.helpAskedByConscious(msg.SourceL2Name())) {
			log.Printf("wf: %s from %q refused (trace_id=%s): unauthorized", msgName, msg.SourceL2Name(), msg.Routing.TraceID)
			callers := fmt.Sprintf("%s and %s", sdk.PrimaryAdminNode, wfRulesNode(rt.NodeName))
			if msgName == MsgWFHelp {
				callers = fmt.Sprintf("%s, %s and the consciouses a capability's start_from takes", sdk.PrimaryAdminNode, wfRulesNode(rt.NodeName))
			}
			return sendErrorReply(ctx, msg, responseMsg, errCodeUnauthorized,
				fmt.Sprintf("%s is answered only to %s, not %q", msgName, callers, msg.SourceL2Name()), rt)
		}
		// The engine runs (Def is set) only with a config in use and its store open: with the config
		// in use the store says why it does not.
		if rt.Def == nil {
			if rt.storeDown != nil && rt.Plane.Configured() != nil {
				return sendErrorReply(ctx, msg, responseMsg, errCodeStoreError, rt.storeDown.cause.Message, rt)
			}
			return sendErrorReply(ctx, msg, responseMsg, errCodeNodeNotConfigured, rt.Plane.notConfiguredReason(), rt)
		}
		switch msgName {
		case MsgWFHelp:
			return handleWFHelp(ctx, msg, rt)
		case MsgWFGetInstance:
			return handleWFGetInstance(ctx, msg, rt)
		case MsgWFListInstances:
			return handleWFListInstances(ctx, msg, rt)
		case MsgWFGetCode:
			return handleWFGetCode(ctx, msg, rt)
		default:
			return handleWFCancelInstance(ctx, msg, rt)
		}
	}

	// SY.timer's answer to a timer request the node sent without waiting settles that request's timer
	// (FINDINGS A-254), and is never answered.
	if sdk.IsSystemKind(msg.Meta.MsgType) && msgName == sdk.MsgTimerResponse {
		rt.takeTimerAnswer(ctx, msg)
		return nil
	}

	// A NOT_TAKEN says a node took nowhere a message this one sent: SY.timer's for a timer request
	// refuses it, and its timer goes again, as a result its conscious did not take does; any other is
	// logged. Never answered (FINDINGS A-329).
	if notice, ok := sdk.ParseNotTaken(msg); ok {
		rt.takeNotTaken(ctx, msg, notice)
		return nil
	}

	// A CAPABILITY_REQUEST, from a conscious to a capability's door, starts an instance once the door
	// admits it, and is answered otherwise (wf-orchestration-v1 §5.6).
	if isCapabilityRequest(msg) {
		return rt.takeCapabilityRequest(ctx, msg)
	}

	// A system message is control, never a workflow event, but a TIMER_FIRED: since 0.1.90 a WF sends
	// user, an IO node relays user and an agent answers with the request's type (the AI and IO nodes
	// take the system kind only as control, too). It is dropped and never answered.
	if sdk.IsSystemKind(msg.Meta.MsgType) && msgName != sdk.MsgTimerFired {
		log.Printf("wf: ignoring system msg=%q from %q (trace_id=%s): a system message is no workflow event", msgName, msg.SourceL2Name(), msg.Routing.TraceID)
		return nil
	}

	if rt.Def == nil {
		if rt.storeDown != nil {
			return rt.refuseWhileStoreDown(msg)
		}
		// Workflow traffic a node without a config cannot serve is logged and dropped, as IO nodes
		// do with traffic they cannot serve.
		log.Printf("wf: dropping msg_type=%s msg=%q trace_id=%s: %s", msg.Meta.MsgType, msgName, msg.Routing.TraceID, rt.Plane.notConfiguredReason())
		return nil
	}
	return rt.dispatchWorkflowEvent(ctx, msg)
}

// refuseWhileStoreDown refuses workflow traffic while the engine waits for its store (FINDINGS
// A-217): its sender gets a NOT_TAKEN unavailable that says why, as answerNotTaken says who gets
// one. A sender the definition does not involve is dropped, as always (FINDINGS A-123), and so is a
// TIMER_FIRED, never answered: the store's open reconciles the timers and fires the ones the node
// missed (Recover), and the node stays DEGRADED until that reconcile is done (reconcileTimers).
func (rt *NodeRuntime) refuseWhileStoreDown(msg sdk.Message) error {
	sender := msg.SourceL2Name()
	if rawMsgName(msg) == sdk.MsgTimerFired {
		log.Printf("wf: dropping TIMER_FIRED from %q (trace_id=%s): the engine waits for its store, whose open fires the timers it missed",
			sender, msg.Routing.TraceID)
		return nil
	}
	if rt.fromAConscious(rt.storeDown.def, sender) || !rt.storeDown.def.Involves(sender) {
		log.Printf("wf: ignoring %s from %q (trace_id=%s): the definition does not involve its sender", msgName(msg), sender, msg.Routing.TraceID)
		return nil
	}
	log.Printf("wf: refusing %s from %q (thread_id=%q trace_id=%s): the engine waits for its store",
		msgName(msg), sender, derefStringPtr(msg.Meta.ThreadID), msg.Routing.TraceID)
	return answerNotTaken(rt.ActCtx, msg, notTakenUnavailable, rt.storeDown.cause.Message)
}

// isNotice reports whether msg is no request and no workflow event, so it is dropped before
// anything else and never answered: the router made it (it carries no routing.src_l2_name, which
// the router stamps on every message a node sends), or it is a presence notice (HELLO, ANNOUNCE,
// WITHDRAW), a router notice (UNREACHABLE, TTL_EXCEEDED), or a system message without a name. An
// answer to the router's own notice would go to the router's UUID, which no node has: the router
// would answer UNREACHABLE again, and the two would bounce it forever (FINDINGS A-112). SY.timer's
// isInfrastructureMessage and the AI SDK's is_infrastructure_message are the same rule, name by name
// (FINDINGS A-218), but for SY.vault's VAULT_SECRET_CHANGED, a notice to SY.timer since 0.1.141
// (FINDINGS A-325); a WF also takes replies (isReply) as events. A system message that is none of
// these, nor one of the node's verbs or a TIMER_FIRED, as a TIMER_HELP meant for SY.timer or the
// vault's VAULT_SECRET_CHANGED, is dropped unanswered all the same: a system message is no workflow
// event (Dispatch). The router's UNREACHABLE or TTL_EXCEEDED of a timer request the node waits on
// marks the request's timer first (takeTimerRequestNotice, FINDINGS A-254), and SY.timer's
// TIMER_RESPONSE settles it (takeTimerAnswer); that of a result sends the result again
// (takeResultWord, FINDINGS A-454).
func isNotice(msg sdk.Message) bool {
	if strings.TrimSpace(msg.SourceL2Name()) == "" {
		return true
	}
	switch rawMsgName(msg) {
	case sdk.MSGHello, sdk.MSGAnnounce, sdk.MSGWithdraw, sdk.MSGUnreachable, sdk.MSGTTLExceeded:
		return true
	case "":
		return sdk.IsSystemKind(msg.Meta.MsgType)
	}
	return false
}

// isReply reports whether a message named name answers a request: any *_RESPONSE, the engine's own
// error answer (NOT_TAKEN), or an agent's error (<msg>.error). A reply reaches the instance whose
// thread it carries, and nothing else: it never starts an instance and is never answered. The
// engine's NOT_TAKEN is a system message, which Dispatch drops before it gets here (a WF acts on no
// system message but a TIMER_FIRED); one that comes as a workflow message is a reply all the same, so
// two WFs cannot bounce it (FINDINGS A-119).
func isReply(name string) bool {
	return sdk.IsReplyName(name)
}

// neverAnswered reports whether msg gets no answer from the engine, an error included, when its
// sender is no IO node: a notice, a reply, or a message without a name (the AI SDK's and SY.timer's
// rule). An IO node's message without a name, a person's text, still starts an instance, and is
// answered when it goes nowhere (answerNotTaken).
func neverAnswered(msg sdk.Message) bool {
	name := rawMsgName(msg)
	return isNotice(msg) || name == "" || isReply(name)
}

// controlCallerAuthorized reports whether sender, the router-stamped name of a message to the WF
// node nodeName, may use the engine's control verbs: SY.admin@motherbee or SY.wf-rules of the WF's
// own hive.
func controlCallerAuthorized(nodeName, sender string) bool {
	sender = strings.TrimSpace(sender)
	if sender == sdk.PrimaryAdminNode {
		return true
	}
	wfRules := wfRulesNode(nodeName)
	return wfRules != "" && sender == wfRules
}

// wfRulesNode is SY.wf-rules of the WF node's hive, "" when the name has none.
func wfRulesNode(nodeName string) string {
	if hive := nodeHive(nodeName); hive != "" {
		return "SY.wf-rules@" + hive
	}
	return ""
}

// timerAuthority is the only sender a WF node takes a TIMER_FIRED from: SY.timer of its own hive.
func timerAuthority(nodeName string) string {
	if hive := nodeHive(nodeName); hive != "" {
		return "SY.timer@" + hive
	}
	return ""
}

func nodeHive(nodeName string) string {
	_, hive, ok := strings.Cut(strings.TrimSpace(nodeName), "@")
	if !ok {
		return ""
	}
	return strings.TrimSpace(hive)
}

func rawMsgName(msg sdk.Message) string {
	if msg.Meta.Msg == nil {
		return ""
	}
	return *msg.Meta.Msg
}

// --- Control verb handlers ---

// handleNodeStatusGet answers NODE_STATUS_GET as the SDK's managed answer does (the health of the
// config state, its last_error), with the engine the node runs under extensions.engine, which the
// orchestrator's get_node_status passes on (FINDINGS A-302).
func handleNodeStatusGet(ctx context.Context, msg sdk.Message, rt *NodeRuntime) error {
	payload := map[string]any{
		"status":       "ok",
		"health_state": sdk.ManagedHealthState(rt.Plane.State),
		"extensions":   map[string]any{"engine": rt.Engine.status()},
	}
	if rt.Plane.State.LastError != nil {
		payload["last_error"] = rt.Plane.State.LastError
	}
	if degraded := rt.degradedBy(ctx); degraded != nil && rt.Plane.Configured() != nil {
		// Its config in use, but its engine waits for its store, or its timers for their reconcile or
		// for SY.timer to take them: DEGRADED, saying why (the orchestrator's get_node_status reports
		// both).
		payload["health_state"] = "DEGRADED"
		payload["last_error"] = *degraded
	}
	resp, err := sdk.BuildSystemMessage(rt.NodeUUID, sdk.UnicastDestination(msg.Routing.Src), 16, msg.Routing.TraceID,
		sdk.MSGNodeStatusGetResponse, payload)
	if err != nil {
		return err
	}
	return rt.ActCtx.Dispatcher.SendMsg(resp, sdk.TraceNote{})
}

// degradedBy is why a node whose config is in use is DEGRADED, nil when it is not: its engine
// waits for its store (FINDINGS A-217), its timers for their reconcile with SY.timer (A-118), or a
// timer SY.timer did not take for it to (A-254).
func (rt *NodeRuntime) degradedBy(ctx context.Context) *sdk.ControlPlaneError {
	switch {
	case rt.storeDown != nil:
		return rt.storeDown.cause
	case rt.timersPending != nil:
		return &sdk.ControlPlaneError{Code: errCodeTimersNotReconciled, Message: rt.timersPending.Error()}
	}
	return rt.refusedTimersDegraded(ctx)
}

func handleNodeConfigGet(ctx context.Context, msg sdk.Message, rt *NodeRuntime) error {
	reqMsg, err := sdk.ParseNodeConfigRequest(&msg)
	if err != nil || reqMsg == nil || reqMsg.Get == nil {
		return sendNodeConfigResponse(ctx, msg, wfConfigErrorPayload(rt.NodeName, rt.Plane, sdk.ErrCodeInvalidConfig, errorString(err, "invalid CONFIG_GET request")), rt)
	}
	req := reqMsg.Get
	if req.NodeName != "" && rt.NodeName != "" && req.NodeName != rt.NodeName {
		return sendNodeConfigResponse(ctx, msg, wfConfigErrorPayload(rt.NodeName, rt.Plane, sdk.ErrCodeInvalidConfig, fmt.Sprintf("request node_name %q does not match runtime node %q", req.NodeName, rt.NodeName)), rt)
	}
	return sendNodeConfigResponse(ctx, msg, buildWFConfigGetPayload(rt.NodeName, rt.Plane), rt)
}

func handleNodeConfigSet(ctx context.Context, msg sdk.Message, rt *NodeRuntime) error {
	reqMsg, err := sdk.ParseNodeConfigRequest(&msg)
	if err != nil || reqMsg == nil || reqMsg.Set == nil {
		return sendNodeConfigResponse(ctx, msg, wfConfigErrorPayload(rt.NodeName, rt.Plane, sdk.ErrCodeInvalidConfig, errorString(err, "invalid CONFIG_SET request")), rt)
	}
	req := reqMsg.Set
	if req.NodeName != "" && rt.NodeName != "" && req.NodeName != rt.NodeName {
		return sendNodeConfigResponse(ctx, msg, wfConfigErrorPayload(rt.NodeName, rt.Plane, sdk.ErrCodeInvalidConfig, fmt.Sprintf("request node_name %q does not match runtime node %q", req.NodeName, rt.NodeName)), rt)
	}
	return sendNodeConfigResponse(ctx, msg, applyWFConfigSet(rt.NodeName, rt.Plane, req), rt)
}

func handleWFHelp(ctx context.Context, msg sdk.Message, rt *NodeRuntime) error {
	// The idle_timeout in force: the definition's, or the default (FINDINGS A-154).
	_, idleTimeout := rt.Def.IdleAfter()
	payload := map[string]any{
		"ok":              true,
		"workflow_type":   rt.Def.WorkflowType,
		"description":     rt.Def.Description,
		"initial_state":   rt.Def.InitialState,
		"states":          stateNames(rt.Def),
		"terminal_states": rt.Def.TerminalStates,
		"input_schema":    rt.Def.InputSchema,
		"idle_timeout":    idleTimeout,
		"actions":         requestActions(rt.Def),
	}
	return sendReply(ctx, msg, MsgWFHelpResponse, payload, rt)
}

// requestActions are a capability's door's request actions as WF_HELP lists them (the stage's wire
// contract §3): each one's name, its description when the definition gives one, and
// requires_registration when it is for a registered person only, so the conscious reads it before
// it asks; none for a WF that declares none.
func requestActions(def *WorkflowDefinition) []map[string]any {
	actions := make([]map[string]any, 0, len(def.RequestActions))
	for _, action := range def.RequestActions {
		entry := map[string]any{"name": action.Name}
		if action.Description != "" {
			entry["description"] = action.Description
		}
		if action.RequiresRegistration {
			entry["requires_registration"] = true
		}
		actions = append(actions, entry)
	}
	return actions
}

func handleWFGetCode(ctx context.Context, msg sdk.Message, rt *NodeRuntime) error {
	payload := map[string]any{
		"ok":              true,
		"workflow_type":   rt.Def.WorkflowType,
		"definition_json": rt.DefJSON,
	}
	return sendReply(ctx, msg, MsgWFGetCodeResponse, payload, rt)
}

func handleWFGetInstance(ctx context.Context, msg sdk.Message, rt *NodeRuntime) error {
	var req struct {
		InstanceID string `json:"instance_id"`
		LogLimit   int    `json:"log_limit"`
	}
	if err := json.Unmarshal(msg.Payload, &req); err != nil || req.InstanceID == "" {
		return sendErrorReply(ctx, msg, MsgWFGetInstanceResponse, "INVALID_REQUEST", "instance_id required", rt)
	}
	row, err := rt.Store.GetInstance(ctx, req.InstanceID)
	if err != nil {
		return sendErrorReply(ctx, msg, MsgWFGetInstanceResponse, "INSTANCE_NOT_FOUND", err.Error(), rt)
	}
	limit := req.LogLimit
	if limit <= 0 {
		limit = 20
	}
	logs, err := rt.Store.GetRecentLog(ctx, req.InstanceID, limit)
	if err != nil {
		logs = nil
	}
	payload := map[string]any{
		"ok":       true,
		"instance": instanceDetail(row, logs),
	}
	return sendReply(ctx, msg, MsgWFGetInstanceResponse, payload, rt)
}

// instanceStatuses are the statuses an instance has (wf_instances' CHECK): a WF_LIST_INSTANCES
// filter names one of them, or none for every instance.
var instanceStatuses = []string{"running", "completed", "cancelled", "failed"}

// wfListInstancesRequest is a WF_LIST_INSTANCES request (spec §16.1): its filters, a status and a
// time the instances were created after; the most instances to list, newest first (0 or absent,
// every one); and count_only, which answers how many instances the filters match, and none of them.
type wfListInstancesRequest struct {
	Status         string `json:"status"`
	Limit          int    `json:"limit"`
	CreatedAfterMS int64  `json:"created_after_ms"`
	CountOnly      bool   `json:"count_only"`
}

func handleWFListInstances(ctx context.Context, msg sdk.Message, rt *NodeRuntime) error {
	req, err := parseListInstances(msg.Payload)
	if err != nil {
		return sendErrorReply(ctx, msg, MsgWFListInstancesResponse, "INVALID_REQUEST", err.Error(), rt)
	}
	if req.CountOnly {
		// SY.wf-rules' count of a workflow's running instances, which a delete without force decides
		// on: {ok, count}, no rows, whatever the limit. Before 0.1.137 SY.wf-rules counted the rows of
		// the whole list, about 360 B each, which passed the frame past about 350 running instances:
		// the node answered INTERNAL_ERROR, and the count was unknown exactly for a busy workflow
		// (FINDINGS A-284).
		count, err := rt.Store.CountInstances(ctx, req.Status, req.CreatedAfterMS)
		if err != nil {
			return sendErrorReply(ctx, msg, MsgWFListInstancesResponse, errCodeStoreError, err.Error(), rt)
		}
		return sendReply(ctx, msg, MsgWFListInstancesResponse, map[string]any{"ok": true, "count": count}, rt)
	}
	if req.Limit < 0 {
		req.Limit = 50
	}
	rows, err := rt.Store.ListInstances(ctx, req.Status, req.Limit, req.CreatedAfterMS)
	if err != nil {
		return sendErrorReply(ctx, msg, MsgWFListInstancesResponse, errCodeStoreError, err.Error(), rt)
	}
	instances := make([]map[string]any, 0, len(rows))
	for _, row := range rows {
		instances = append(instances, instanceSummary(row))
	}
	payload := map[string]any{
		"ok":        true,
		"count":     len(rows),
		"instances": instances,
	}
	return sendReply(ctx, msg, MsgWFListInstancesResponse, payload, rt)
}

// parseListInstances reads a WF_LIST_INSTANCES request; one with no payload lists every instance. A
// payload it cannot read, or a status no instance has, is refused, never answered on what it could
// read: a count of a misspelled status is 0, which reads as no instance.
func parseListInstances(payload json.RawMessage) (wfListInstancesRequest, error) {
	var req wfListInstancesRequest
	if len(bytes.TrimSpace(payload)) > 0 {
		if err := json.Unmarshal(payload, &req); err != nil {
			return req, fmt.Errorf("invalid WF_LIST_INSTANCES payload: %v", err)
		}
	}
	if req.Status != "" && !slices.Contains(instanceStatuses, req.Status) {
		return req, fmt.Errorf("status must be one of %s, not %q", strings.Join(instanceStatuses, ", "), req.Status)
	}
	return req, nil
}

// instanceSummary is an instance as WF_LIST_INSTANCES lists it.
func instanceSummary(row WFInstanceRow) map[string]any {
	var terminatedAt any
	if row.TerminatedAtMS.Valid {
		terminatedAt = row.TerminatedAtMS.Int64
	}
	return map[string]any{
		"instance_id":      row.InstanceID,
		"thread_id":        row.ThreadID,
		"workflow_type":    row.WorkflowType,
		"definition_hash":  row.DefinitionHash,
		"status":           row.Status,
		"current_state":    row.CurrentState,
		"created_at_ms":    row.CreatedAtMS,
		"updated_at_ms":    row.UpdatedAtMS,
		"terminated_at_ms": terminatedAt,
	}
}

// instanceDetail is an instance as WF_GET_INSTANCE answers it: its summary, its input and its state
// variables as the store keeps them, and its most recent log entries, newest first.
func instanceDetail(row WFInstanceRow, logs []WFLogEntry) map[string]any {
	detail := instanceSummary(row)
	detail["input"] = storedObject(row.InputJSON)
	detail["state_variables"] = storedObject(row.StateJSON)
	if row.RequestJSON != "" {
		// A capability's door's instance: the request that started it (wf-orchestration-v1 §5.6).
		detail["request"] = storedObject(row.RequestJSON)
	}
	recent := make([]map[string]any, 0, len(logs))
	for _, entry := range logs {
		recent = append(recent, map[string]any{
			"logged_at_ms": entry.LoggedAtMS,
			"action_type":  entry.ActionType,
			"summary":      entry.Summary,
			"ok":           entry.OK,
			"error_detail": entry.ErrorDetail,
		})
	}
	detail["recent_log"] = recent
	return detail
}

// storedObject is a JSON object the store keeps, as it is written there.
func storedObject(stored string) json.RawMessage {
	if strings.TrimSpace(stored) == "" {
		return json.RawMessage(`{}`)
	}
	return json.RawMessage(stored)
}

func handleWFCancelInstance(ctx context.Context, msg sdk.Message, rt *NodeRuntime) error {
	var req struct {
		InstanceID string `json:"instance_id"`
		Reason     string `json:"reason"`
	}
	if err := json.Unmarshal(msg.Payload, &req); err != nil || req.InstanceID == "" {
		return sendErrorReply(ctx, msg, MsgWFCancelInstanceResponse, "INVALID_REQUEST", "instance_id required", rt)
	}

	inst, ok := rt.Registry.Get(req.InstanceID)
	if !ok {
		row, err := rt.Store.GetInstance(ctx, req.InstanceID)
		if err != nil {
			return sendErrorReply(ctx, msg, MsgWFCancelInstanceResponse, "INSTANCE_NOT_FOUND", fmt.Sprintf("instance %q not found", req.InstanceID), rt)
		}
		if row.Status != "running" {
			return sendErrorReply(ctx, msg, MsgWFCancelInstanceResponse, "INSTANCE_ALREADY_TERMINATED",
				fmt.Sprintf("instance %q is already %s", req.InstanceID, row.Status), rt)
		}
		return sendErrorReply(ctx, msg, MsgWFCancelInstanceResponse, "INSTANCE_NOT_FOUND", "instance not in active registry", rt)
	}

	inst.Lock()
	defer inst.Unlock()

	if inst.Status != "running" {
		return sendErrorReply(ctx, msg, MsgWFCancelInstanceResponse, "INSTANCE_ALREADY_TERMINATED",
			fmt.Sprintf("instance %q is already %s", req.InstanceID, inst.Status), rt)
	}

	_ = rt.Store.AppendLog(ctx, WFLogEntry{
		InstanceID: req.InstanceID,
		LoggedAtMS: nowMS(rt.ActCtx.Clock),
		ActionType: "cancel_requested",
		Summary:    fmt.Sprintf("cancel requested: %s", req.Reason),
		OK:         true,
	})
	err := rt.protect(ctx, inst, msg, takenEvent{}, func() error {
		return inst.runCancelTransition(ctx, msg, rt.ActCtx, takenEvent{})
	})
	rt.settle(ctx, inst)
	if err != nil {
		return fmt.Errorf("cancel instance %q: transition to cancelled: %w", req.InstanceID, err)
	}

	payload := map[string]any{
		"ok":          true,
		"instance_id": req.InstanceID,
		"status":      "cancelled",
	}
	return sendReply(ctx, msg, MsgWFCancelInstanceResponse, payload, rt)
}

// --- Helpers ---

func sendReply(ctx context.Context, orig sdk.Message, replyMsg string, payload any, rt *NodeRuntime) error {
	if rt.ActCtx.Dispatcher == nil {
		return nil
	}
	return replyOrError(rt, replyMsg, payload, func(payload any) (sdk.Message, error) {
		return sdk.BuildSystemResponse(&orig, rt.NodeUUID, replyMsg, payload, sdk.SystemEnvelopeOptions{})
	}, func(detail string) any {
		return wfErrorPayload("INTERNAL_ERROR", detail)
	})
}

func sendNodeConfigResponse(ctx context.Context, orig sdk.Message, payload any, rt *NodeRuntime) error {
	if rt.ActCtx.Dispatcher == nil {
		return nil
	}
	return replyOrError(rt, sdk.MSGConfigResponse, payload, func(payload any) (sdk.Message, error) {
		return sdk.BuildNodeConfigResponseMessage(&orig, rt.NodeUUID, payload)
	}, func(detail string) any {
		return wfConfigErrorPayload(rt.NodeName, rt.Plane, sdk.ErrCodeInternal, detail)
	})
}

// replyOrError sends the reply that build makes of payload. A reply that cannot go (it does not
// build, or is over the frame limit, say a WF_GET_CODE of a large definition) is answered with the
// error that errorPayload makes instead, so the requester does not wait out its timeout. Any other
// send failure (the send queue full during a reconnect, say) gets no error reply: the work may be
// done, and the requester's timeout reads "unknown, not failed". Every failure is returned, for
// the receive loop to log.
func replyOrError(rt *NodeRuntime, name string, payload any, build func(payload any) (sdk.Message, error), errorPayload func(detail string) any) error {
	// send reports refused when the reply itself cannot go: it does not build, or is too large.
	send := func(payload any) (refused bool, err error) {
		resp, err := build(payload)
		if err != nil {
			return true, err
		}
		err = rt.ActCtx.Dispatcher.SendMsg(resp, sdk.TraceNote{})
		var tooLarge *sdk.MessageTooLargeError
		return errors.As(err, &tooLarge), err
	}
	refused, err := send(payload)
	if err == nil {
		return nil
	}
	err = fmt.Errorf("%s not sent: %w", name, err)
	if !refused {
		return err
	}
	if _, replyErr := send(errorPayload(err.Error())); replyErr != nil {
		return fmt.Errorf("%w (the error reply was not sent either: %v)", err, replyErr)
	}
	return err
}

func sendErrorReply(ctx context.Context, orig sdk.Message, responseMsg, code, detail string, rt *NodeRuntime) error {
	return sendReply(ctx, orig, responseMsg, wfErrorPayload(code, detail), rt)
}

// wfErrorPayload is how a WF_* control request fails: {ok: false, error: <code>, detail}.
func wfErrorPayload(code, detail string) map[string]any {
	return map[string]any{
		"ok":     false,
		"error":  code,
		"detail": detail,
	}
}

func errorString(err error, fallback string) string {
	if err == nil {
		return fallback
	}
	return err.Error()
}

func stateNames(def *WorkflowDefinition) []string {
	names := make([]string, len(def.States))
	for i, s := range def.States {
		names[i] = s.Name
	}
	return names
}
