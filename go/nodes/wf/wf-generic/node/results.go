package node

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"time"

	sdk "github.com/4iplatform/json-router/fluxbee-go-sdk"
)

// The results a capability gives later (FINDINGS A-454). A notify carries what a person was told to
// wait for, and its instance has often ended once it goes: nobody asks for it again. The router keeps
// no message, so the node keeps each result in its store from its send, and reads the word that it did
// not reach its conscious (takeResultWord): the router's UNREACHABLE, the agent down or restarting, or
// the agent's own NOT_TAKEN, as it stops or while identity does not confirm yet its ED.
//
// On word that passes, the result goes again on its trace after 5, 10, 20 and 40 s, then each minute,
// for an hour from its first send (sdk.RetryDelay, sdk.RetryWindow), a restart of the WF in between or
// not. Past the hour, or on word that does not pass, it is lost, and the node's log and its instance's
// say so. With no word in resultWordWindow it arrived, and the store drops it.

const (
	// resultWordWindow is how long a result waits for word that it did not arrive, from its last
	// send. The router says it at once; an agent that stops gives back what waits in its queue, which
	// can be minutes old.
	resultWordWindow = 15 * time.Minute
	// maxResultsPerTick bounds the results one tick of the receive loop takes.
	maxResultsPerTick = 32
	// resentAct is what a message's trace says of one that goes again (docs/message-trace-v1.md §5).
	resentAct = "resent"
)

// sentResults says when the receive loop next takes a result of the store: dueAtMS, 0 when the store
// keeps none. Only the loop's goroutine touches it (Recover runs on it, before the loop). A node
// without one keeps no result.
type sentResults struct {
	dueAtMS int64
}

// due notes that a result of the store is due at atMS.
func (r *sentResults) due(atMS int64) {
	if r.dueAtMS == 0 || atMS < r.dueAtMS {
		r.dueAtMS = atMS
	}
}

// waiting reports whether the store keeps any result.
func (r *sentResults) waiting() bool { return r != nil && r.dueAtMS != 0 }

// resultSent keeps msg, the result a notify of instanceID just sent to conscious, for word that it did
// not arrive. A result that cannot be kept went all the same: the node's log says it does not go again.
func (actx ActionContext) resultSent(ctx context.Context, instanceID, conscious string, msg sdk.Message) {
	if actx.Results == nil {
		return
	}
	now := nowMS(actx.Clock)
	raw, err := sdk.MarshalMessage(msg)
	if err == nil {
		err = actx.Store.KeepResult(ctx, SentResultRow{
			InstanceID:    instanceID,
			Conscious:     conscious,
			TraceID:       msg.Routing.TraceID,
			MessageJSON:   string(raw),
			Sends:         1,
			FirstSentAtMS: now,
			DueAtMS:       now + resultWordWindow.Milliseconds(),
		})
	}
	if err != nil {
		log.Printf("wf: the result of instance %s went to %s (trace_id=%s) and could not be kept, so it does not go again: %v",
			instanceID, conscious, msg.Routing.TraceID, err)
		return
	}
	actx.Results.due(now + resultWordWindow.Milliseconds())
}

// takeResultWord takes word that a result the store keeps did not reach its conscious: it goes again,
// or is lost (resultUndelivered). It reports whether msg was one. As any notice or reply, it is never
// answered.
func (rt *NodeRuntime) takeResultWord(ctx context.Context, msg sdk.Message) bool {
	word, ok := sdk.UndeliveredOf(msg)
	if !ok || rt.Store == nil || !rt.ActCtx.Results.waiting() {
		return false
	}
	row, found, err := rt.Store.ResultSentTo(ctx, word.Node, word.TraceID)
	if err != nil {
		log.Printf("wf: the results sent to %s could not be read (trace_id=%s): %v", word.Node, word.TraceID, err)
	}
	if !found {
		return false
	}
	why := word.Reason
	if word.Detail != "" {
		why += ": " + word.Detail
	}
	rt.resultUndelivered(ctx, row, why, word.Passing)
	return true
}

// resultUndelivered puts row off to its next send: its last one did not arrive, for why. Past the hour
// of its first send, or when why does not pass, the result is lost.
func (rt *NodeRuntime) resultUndelivered(ctx context.Context, row SentResultRow, why string, passing bool) {
	row.Undelivered = why
	row.DueAtMS = nowMS(rt.ActCtx.Clock) + sdk.RetryDelay(row.Sends).Milliseconds()
	if !passing || row.DueAtMS >= row.FirstSentAtMS+sdk.RetryWindow.Milliseconds() {
		rt.resultLost(ctx, row)
		return
	}
	if err := rt.Store.PutResult(ctx, row); err != nil {
		log.Printf("wf: the result of instance %s did not reach %s (trace_id=%s): %s; it could not be put off, so it does not go again: %v",
			row.InstanceID, row.Conscious, row.TraceID, why, err)
		return
	}
	rt.ActCtx.Results.due(row.DueAtMS)
	log.Printf("wf: the result of instance %s did not reach %s (trace_id=%s): %s; it goes again at %s",
		row.InstanceID, row.Conscious, row.TraceID, why, msTime(row.DueAtMS))
}

// resultLost drops row, which does not go again: its instance's log says so, beside the node's.
func (rt *NodeRuntime) resultLost(ctx context.Context, row SentResultRow) {
	detail := fmt.Sprintf("%s did not get the result in %d send(s): %s", row.Conscious, row.Sends, row.Undelivered)
	log.Printf("wf: the result of instance %s is lost (trace_id=%s): %s", row.InstanceID, row.TraceID, detail)
	entry := WFLogEntry{InstanceID: row.InstanceID, LoggedAtMS: nowMS(rt.ActCtx.Clock), ActionType: "notify", Summary: "result lost", ErrorDetail: detail}
	if err := rt.Store.AppendLog(ctx, entry); err != nil {
		log.Printf("wf: append log: %v", err)
	}
	rt.dropResult(ctx, row)
}

func (rt *NodeRuntime) dropResult(ctx context.Context, row SentResultRow) {
	if err := rt.Store.DropResult(ctx, row.ResultID); err != nil {
		log.Printf("wf: the result of instance %s (trace_id=%s) could not be dropped: %v", row.InstanceID, row.TraceID, err)
	}
}

// tickResults is the receive loop's tick while the store keeps any result: one that did not arrive and
// is due goes again, and one with no word in resultWordWindow arrived, and is dropped.
func (rt *NodeRuntime) tickResults(ctx context.Context) {
	now := nowMS(rt.ActCtx.Clock)
	if rt.Store == nil || !rt.ActCtx.Results.waiting() || now < rt.ActCtx.Results.dueAtMS {
		return
	}
	rows, err := rt.Store.ResultsDue(ctx, now, maxResultsPerTick)
	if err != nil {
		log.Printf("wf: read the results due: %v", err)
		return
	}
	for _, row := range rows {
		if row.Undelivered == "" {
			rt.dropResult(ctx, row)
			continue
		}
		rt.sendResultAgain(ctx, row, now)
	}
	rt.readResultsDue(ctx)
}

// sendResultAgain sends row again, on its trace, as a refused timer goes again: written first, so a
// store that fails sends nothing twice.
func (rt *NodeRuntime) sendResultAgain(ctx context.Context, row SentResultRow, nowMS int64) {
	var msg sdk.Message
	if err := json.Unmarshal([]byte(row.MessageJSON), &msg); err != nil {
		row.Undelivered = fmt.Sprintf("the message kept cannot be read: %v", err)
		rt.resultLost(ctx, row)
		return
	}
	msg.Routing.Src = rt.ActCtx.Dispatcher.NodeUUID()
	why := row.Undelivered
	row.Sends, row.Undelivered, row.DueAtMS = row.Sends+1, "", nowMS+resultWordWindow.Milliseconds()
	if err := rt.Store.PutResult(ctx, row); err != nil {
		log.Printf("wf: the result of instance %s (trace_id=%s) not sent again: %v", row.InstanceID, row.TraceID, err)
		return
	}
	if err := rt.ActCtx.Dispatcher.SendMsg(msg, sdk.TraceNote{Act: []string{"notify", resentAct}}); err != nil {
		rt.resultUndelivered(ctx, row, "not sent: "+err.Error(), true)
		return
	}
	log.Printf("wf: the result of instance %s sent again to %s (send %d, trace_id=%s) after %s",
		row.InstanceID, row.Conscious, row.Sends, row.TraceID, why)
}

// readResultsDue reads when the store's next result is due: the engine's start finds there the ones of
// before it.
func (rt *NodeRuntime) readResultsDue(ctx context.Context) {
	if rt.ActCtx.Results == nil {
		return
	}
	dueAtMS, err := rt.Store.NextResultDue(ctx)
	if err != nil {
		log.Printf("wf: read when the next result is due: %v", err)
		return
	}
	rt.ActCtx.Results.dueAtMS = dueAtMS
}
