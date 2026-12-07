package node

import (
	"context"
	"fmt"
	"path/filepath"
	"strings"
	"testing"
	"time"

	sdk "github.com/4iplatform/json-router/fluxbee-go-sdk"
)

// FINDINGS A-454: the result a notify gives its conscious is kept until it arrives.

// resultTest is doorWorkflowJSON's door once its instance gave AI.ed1@motherbee the result of its
// request, on a clock the test moves.
type resultTest struct {
	t          *testing.T
	path       string
	rt         *NodeRuntime
	disp       *mockDispatcher
	now        time.Time
	instanceID string
	result     sdk.Message // as it went first
}

func newResultTest(t *testing.T) *resultTest {
	t.Helper()
	tc := &resultTest{t: t, path: filepath.Join(t.TempDir(), "wf.db"), now: fixedClock()}
	tc.run(nil)
	tc.instanceID = startInstance(t, tc.rt, capabilityRequestFrom("AI.ed1@motherbee", "r-1", "ilk:ed1", `{"action":"reconcile"}`))
	dispatchOK(t, tc.rt, realTimerFired(t, tc.rt, tc.instanceID, "check"))
	tc.result = sentTo(t, tc.disp, "AI.ed1@motherbee")
	return tc
}

// run is a start of the node on the test's store.
func (tc *resultTest) run(timer TimerSender) {
	tc.t.Helper()
	tc.rt, tc.disp = newDoorRuntime(tc.t, tc.path, doorWorkflowJSON, "ilk:ed1", timer)
	tc.rt.ActCtx.Clock = func() time.Time { return tc.now }
	tc.rt.ActCtx.Results = &sentResults{}
}

// unreachable is the router's word that the result did not arrive, for reason.
func (tc *resultTest) unreachable(reason string) {
	tc.t.Helper()
	dispatchOK(tc.t, tc.rt, routerRefusal(sdk.MSGUnreachable, tc.result.Routing.TraceID, map[string]any{"original_dst": "AI.ed1@motherbee", "reason": reason}))
}

// notTaken is sender's NOT_TAKEN of the result, as an agent that stops answers it.
func (tc *resultTest) notTaken(sender string) {
	tc.t.Helper()
	word, err := sdk.BuildNotTaken("agent-uuid", tc.result, sdk.NotTakenReasonNodeBusy, "it is stopping", true)
	if err != nil {
		tc.t.Fatal(err)
	}
	dispatchOK(tc.t, tc.rt, from(sender, word))
}

// after is what the loop's tick sends once d went by.
func (tc *resultTest) after(d time.Duration) []sdk.Message {
	tc.now = tc.now.Add(d)
	before := len(tc.disp.sent)
	tc.rt.tickResults(context.Background())
	return tc.disp.sent[before:]
}

// lost checks that the store keeps nothing, and that the instance's log says the result is lost, for
// why.
func (tc *resultTest) lost(why string) {
	tc.t.Helper()
	if sent := tc.after(2 * time.Hour); len(sent) != 0 || tc.rt.ActCtx.Results.waiting() {
		tc.t.Fatalf("a lost result goes again: %+v %+v", sent, tc.rt.ActCtx.Results)
	}
	entry := lastLog(tc.t, tc.rt, tc.instanceID)
	if entry.OK || entry.ActionType != "notify" || !strings.HasPrefix(entry.ErrorDetail, "AI.ed1@motherbee did not get the result in ") || !strings.HasSuffix(entry.ErrorDetail, why) {
		tc.t.Fatalf("the instance's log: %+v", entry)
	}
}

// A result its conscious was not there for goes again, as it was and on its trace, after word of each
// send and across a restart of the WF. Only the router and its conscious say that it did not arrive.
// With no word for 15 minutes it did, and the store drops it.
func TestAResultGoesAgainUntilItsConsciousGetsIt(t *testing.T) {
	tc := newResultTest(t)
	tc.unreachable("NODE_NOT_FOUND")
	if sent := tc.after(4 * time.Second); len(sent) != 0 {
		t.Fatalf("it waits 5 s: %+v", sent)
	}
	again := tc.after(time.Second)
	if len(again) != 1 || again[0].Routing.TraceID != tc.result.Routing.TraceID || again[0].Routing.Dst.Value() != "AI.ed1@motherbee" ||
		derefString(again[0].Meta.ThreadID) != "conv-person-1" || string(again[0].Payload) != string(tc.result.Payload) ||
		contextWithoutTrace(t, again[0]) != contextWithoutTrace(t, tc.result) {
		t.Fatalf("the result again: %+v", again)
	}
	first, entries := sdk.TraceEntries(tc.result.Meta.Context), sdk.TraceEntries(again[0].Meta.Context)
	if len(entries) != len(first) || fmt.Sprint(entries[len(entries)-1].Act) != "[notify resent]" {
		t.Fatalf("its trace says once that it goes again: %+v", entries)
	}

	tc.notTaken("AI.ed2@motherbee")
	if sent := tc.after(10 * time.Second); len(sent) != 0 {
		t.Fatalf("another node's word says nothing of it: %+v", sent)
	}
	tc.notTaken("AI.ed1@motherbee")
	tc.run(&mockTimerLister{})
	if err := tc.rt.Recover(context.Background(), recoverOpts); err != nil {
		t.Fatal(err)
	}
	tc.rt.readResultsDue(context.Background())
	if sent := tc.after(9 * time.Second); len(sent) != 0 {
		t.Fatalf("it waits 10 s the second time: %+v", sent)
	}
	if sent := tc.after(time.Second); len(sent) != 1 || sent[0].Routing.TraceID != tc.result.Routing.TraceID {
		t.Fatalf("it goes again after the restart: %+v", sent)
	}

	if sent := tc.after(resultWordWindow); len(sent) != 0 || tc.rt.ActCtx.Results.waiting() {
		t.Fatalf("it arrived: %+v %+v", sent, tc.rt.ActCtx.Results)
	}
}

// A result that does not arrive in an hour of sends is lost, and so is, at once, one refused for a
// reason that does not pass: its instance's log says so.
func TestAResultThatNeverArrivesIsLost(t *testing.T) {
	tc := newResultTest(t)
	start := tc.now
	for sends := 1; ; sends++ {
		tc.unreachable("NODE_NOT_FOUND")
		if len(tc.after(sdk.RetryDelay(sends))) == 0 {
			break
		}
	}
	if lasted := tc.now.Sub(start); lasted < 59*time.Minute || lasted > 61*time.Minute {
		t.Fatalf("it goes again for an hour, not %s", lasted)
	}
	tc.lost("NODE_NOT_FOUND")

	tc = newResultTest(t)
	tc.unreachable("VPN_BLOCKED")
	tc.lost("in 1 send(s): VPN_BLOCKED")
}

// The receive loop sends again the result its start finds in the store (serve).
func TestTheReceiveLoopSendsAResultAgain(t *testing.T) {
	tc := newResultTest(t)
	tc.unreachable("NODE_NOT_FOUND")
	if err := tc.rt.Store.Close(); err != nil {
		t.Fatal(err)
	}
	document := spawnConfig(writeWorkflowPackage(t, doorWorkflowJSON))
	document["db_path"] = tc.path
	plane := bootstrap(t, writeNodeConfig(t, document))
	disp := &chanDispatcher{sent: make(chan sdk.Message, 8)}
	rt := &NodeRuntime{
		ActCtx: ActionContext{Dispatcher: disp, Timer: &mockTimerLister{}, Requests: newTimerRequests(), Results: &sentResults{},
			Clock: func() time.Time { return fixedClock().Add(5 * time.Second) }},
		NodeUUID: "wf-uuid", NodeName: testNodeName, Plane: plane, Identity: testIdentity("ilk:ed1"),
	}
	ctx, cancel := context.WithCancel(context.Background())
	served := make(chan struct{})
	go func() {
		defer close(served)
		rt.serve(ctx, make(chan sdk.Message), nil, plane.Configured(), loopIntervals{storeRetry: 10 * time.Millisecond, timerRetry: 10 * time.Millisecond, timerRequests: 10 * time.Millisecond})
	}()
	defer func() {
		cancel()
		<-served
		if rt.Store != nil {
			rt.Store.Close()
		}
	}()
	select {
	case msg := <-disp.sent:
		if msg.Routing.TraceID != tc.result.Routing.TraceID || msg.Routing.Dst.Value() != "AI.ed1@motherbee" {
			t.Fatalf("the loop sent %+v", msg.Routing)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("the result does not go again")
	}
}
