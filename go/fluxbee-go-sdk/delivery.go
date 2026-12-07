package sdk

import (
	"encoding/json"
	"strings"
	"time"
)

// Word that a message did not reach its node, and when it goes again (FINDINGS A-454): the Rust SDK's
// delivery module. The router keeps no message. One it cannot deliver it answers UNREACHABLE (or
// TTL_EXCEEDED) to its sender, on the message's own trace; a node that takes one nowhere answers
// NOT_TAKEN. What was not delivered is its interlocutors' matter, never the router's (the operator,
// 2026-12-01): a sender that must not lose its message keeps it, reads that word here, and sends it
// again on SY.timer's delays (FINDINGS A-115).

// RetryWindow is how long a message is sent again, from its first try.
const RetryWindow = time.Hour

// retryDelays are the waits before each new try; the last one repeats.
var retryDelays = [...]time.Duration{5 * time.Second, 10 * time.Second, 20 * time.Second, 40 * time.Second, time.Minute}

// RetryDelay is the wait after tries tries, counted from 1: 5, 10, 20 and 40 s, then a minute.
func RetryDelay(tries int) time.Duration {
	return retryDelays[min(max(tries, 1), len(retryDelays))-1]
}

// UnreachablePasses reports whether reason, an UNREACHABLE's, passes by itself: the node is down,
// restarting or behind a link that is down, or its link's queue is full, which clears as the node
// reads (LINK_BUSY, FINDINGS A-222). Any other (VPN_BLOCKED, OPA_*, FRAME_TOO_LARGE) does not.
func UnreachablePasses(reason string) bool {
	switch reason {
	case "NODE_NOT_FOUND", "PEER_UNAVAILABLE", "WAN_UNAVAILABLE", "GATEWAY_UNAVAILABLE", "LINK_BUSY":
		return true
	}
	return false
}

// Undelivered is word that a message this node sent did not reach its node.
type Undelivered struct {
	// TraceID is the message's trace.
	TraceID string
	// Node is the node that did not get it: the message's destination, as it named it, in the
	// router's word; the node that did not take it, by the name its router stamps, in the node's own.
	Node string
	// Reason is why: the router's reason (NODE_NOT_FOUND), TTL_EXCEEDED, or the node's (node_busy),
	// and Detail what a node says besides.
	Reason string
	Detail string
	// Passing says it passes: the same message may go later.
	Passing bool
}

// UndeliveredOf is what msg says of a message this node sent, when msg is such word. Only the router
// says UNREACHABLE and TTL_EXCEEDED, and it stamps no name on its own messages; a NOT_TAKEN is a
// node's, which always carries one. The Rust SDK also reads an agent's ai_runtime_busy here: to a WF,
// the Go node that asks agents, it is the agent's answer, an event of its workflow.
func UndeliveredOf(msg Message) (Undelivered, bool) {
	if !IsSystemKind(msg.Meta.MsgType) {
		return Undelivered{}, false
	}
	word := Undelivered{TraceID: msg.Routing.TraceID}
	from := strings.TrimSpace(msg.SourceL2Name())
	switch name := stringValue(msg.Meta.Msg); {
	case name == MSGUnreachable && from == "":
		var notice UnreachablePayload
		_ = json.Unmarshal(msg.Payload, &notice)
		word.Node, word.Reason, word.Passing = notice.OriginalDst, notice.Reason, UnreachablePasses(notice.Reason)
	case name == MSGTTLExceeded && from == "":
		var notice TTLExceededPayload
		_ = json.Unmarshal(msg.Payload, &notice)
		word.Node, word.Reason = notice.OriginalDst, MSGTTLExceeded
	case name == MSGNotTaken && from != "":
		notice, _ := ParseNotTaken(msg)
		word.Node, word.Reason, word.Detail, word.Passing = from, notice.Reason, notice.Detail, notice.Retryable
	default:
		return Undelivered{}, false
	}
	return word, true
}
