package sdk

import (
	"encoding/json"
	"testing"
	"time"
)

// The waits before a message goes again are the Rust SDK's and SY.timer's: 5, 10, 20 and 40 s, then
// each minute.
func TestRetryDelay(t *testing.T) {
	for tries, want := range []time.Duration{5 * time.Second, 5 * time.Second, 10 * time.Second, 20 * time.Second, 40 * time.Second, time.Minute, time.Minute} {
		if got := RetryDelay(tries); got != want {
			t.Errorf("after %d tries: %s, not %s", tries, got, want)
		}
	}
}

// Word that a message did not arrive is the router's, which stamps no name, or a NOT_TAKEN of the node
// it went to: it names the node, and says whether it passes. No node speaks for the router, and
// nothing else is such word.
func TestUndeliveredOf(t *testing.T) {
	const agent = "AI.laura@worker1"
	word := func(name, from, payload string) Message {
		msg := Message{
			Routing: Routing{Src: "uuid", TraceID: "t-1"},
			Meta:    Meta{MsgType: SYSTEMKind, Msg: &name},
			Payload: json.RawMessage(payload),
		}
		if from != "" {
			msg.Routing.SrcL2Name = &from
		}
		return msg
	}
	unreachable := func(reason string) string {
		return `{"original_dst":"` + agent + `","reason":"` + reason + `"}`
	}
	const busy = `{"ok":false,"error":"not_taken","reason":"node_busy","detail":"it is stopping","retryable":true}`
	for _, tc := range []struct {
		name string
		msg  Message
		want *Undelivered
	}{
		{"the node is down", word(MSGUnreachable, "", unreachable("NODE_NOT_FOUND")),
			&Undelivered{TraceID: "t-1", Node: agent, Reason: "NODE_NOT_FOUND", Passing: true}},
		{"its link is full", word(MSGUnreachable, "", unreachable("LINK_BUSY")),
			&Undelivered{TraceID: "t-1", Node: agent, Reason: "LINK_BUSY", Passing: true}},
		{"a rule keeps it out", word(MSGUnreachable, "", unreachable("VPN_BLOCKED")),
			&Undelivered{TraceID: "t-1", Node: agent, Reason: "VPN_BLOCKED"}},
		{"its hops ran out", word(MSGTTLExceeded, "", `{"original_dst":"`+agent+`","last_hop":"router:x"}`),
			&Undelivered{TraceID: "t-1", Node: agent, Reason: MSGTTLExceeded}},
		{"the node did not take it", word(MSGNotTaken, agent, busy),
			&Undelivered{TraceID: "t-1", Node: agent, Reason: "node_busy", Detail: "it is stopping", Passing: true}},
		{"nor ever will", word(MSGNotTaken, agent, `{"reason":"not_expected"}`),
			&Undelivered{TraceID: "t-1", Node: agent, Reason: "not_expected"}},
		{"a node that speaks for the router", word(MSGUnreachable, agent, unreachable("NODE_NOT_FOUND")), nil},
		{"a NOT_TAKEN of nobody", word(MSGNotTaken, "", busy), nil},
		{"another system message", word(MSGHello, "", `{}`), nil},
	} {
		got, ok := UndeliveredOf(tc.msg)
		if ok != (tc.want != nil) || (ok && got != *tc.want) {
			t.Errorf("%s: %+v %t", tc.name, got, ok)
		}
	}
	answer := word(MSGNotTaken, agent, busy)
	answer.Meta.MsgType = "user"
	if got, ok := UndeliveredOf(answer); ok {
		t.Errorf("an agent's answer is no such word: %+v", got)
	}
}
