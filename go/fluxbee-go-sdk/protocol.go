package sdk

import (
	"encoding/json"
	"fmt"
)

// PrimaryHiveID is the single motherbee: home of the singleton SY.admin and SY.vault.
// Mirrors Rust `system_policy::PRIMARY_HIVE_ID`.
const PrimaryHiveID = "motherbee"

// PrimaryAdminNode is the only SY.admin in the mesh.
const PrimaryAdminNode = "SY.admin@" + PrimaryHiveID

type Message struct {
	Routing Routing         `json:"routing"`
	Meta    Meta            `json:"meta"`
	Payload json.RawMessage `json:"payload"`
}

type Routing struct {
	Src       string      `json:"src"`
	SrcL2Name *string     `json:"src_l2_name,omitempty"`
	Dst       Destination `json:"dst"`
	TTL       uint8       `json:"ttl"`
	TraceID   string      `json:"trace_id"`
}

type destinationKind uint8

const (
	destinationUnicast destinationKind = iota + 1
	destinationBroadcast
	destinationResolve
)

type Destination struct {
	kind  destinationKind
	value string
}

func UnicastDestination(value string) Destination {
	return Destination{kind: destinationUnicast, value: value}
}

func BroadcastDestination() Destination {
	return Destination{kind: destinationBroadcast}
}

func ResolveDestination() Destination {
	return Destination{kind: destinationResolve}
}

func (d Destination) IsUnicast() bool {
	return d.kind == destinationUnicast
}

func (d Destination) IsBroadcast() bool {
	return d.kind == destinationBroadcast
}

func (d Destination) IsResolve() bool {
	return d.kind == destinationResolve
}

func (d Destination) Value() string {
	return d.value
}

func (d Destination) MarshalJSON() ([]byte, error) {
	switch d.kind {
	case destinationUnicast:
		return json.Marshal(d.value)
	case destinationBroadcast:
		return json.Marshal("broadcast")
	case destinationResolve, 0:
		return []byte("null"), nil
	default:
		return nil, fmt.Errorf("invalid destination kind: %d", d.kind)
	}
}

func (d *Destination) UnmarshalJSON(data []byte) error {
	if string(data) == "null" {
		*d = ResolveDestination()
		return nil
	}
	var value string
	if err := json.Unmarshal(data, &value); err != nil {
		return fmt.Errorf("invalid dst: %w", err)
	}
	if value == "broadcast" {
		*d = BroadcastDestination()
		return nil
	}
	*d = UnicastDestination(value)
	return nil
}

type Meta struct {
	MsgType          string          `json:"type"`
	Msg              *string         `json:"msg,omitempty"`
	SrcIlk           *string         `json:"src_ilk,omitempty"`
	DstIlk           *string         `json:"dst_ilk,omitempty"`
	Ich              *string         `json:"ich,omitempty"`
	ThreadID         *string         `json:"thread_id,omitempty"`
	MemoryPackage    *MemoryPackage  `json:"memory_package,omitempty"`
	Scope            *string         `json:"scope,omitempty"`
	Target           *string         `json:"target,omitempty"`
	Action           *string         `json:"action,omitempty"`
	ActionClass      *string         `json:"action_class,omitempty"`
	ActionResult     *string         `json:"action_result,omitempty"`
	ResultOrigin     *string         `json:"result_origin,omitempty"`
	ResultDetailCode *string         `json:"result_detail_code,omitempty"`
	Priority         *string         `json:"priority,omitempty"`
	Context          json.RawMessage `json:"context,omitempty"`
}

type MemoryPackage struct {
	PackageVersion  uint32                  `json:"package_version"`
	ThreadID        string                  `json:"thread_id"`
	DominantContext *MemoryContextSummary   `json:"dominant_context,omitempty"`
	DominantReason  *MemoryReasonSummary    `json:"dominant_reason,omitempty"`
	Contexts        []MemoryContextSummary  `json:"contexts,omitempty"`
	Reasons         []MemoryReasonSummary   `json:"reasons,omitempty"`
	Memories        []MemorySummary         `json:"memories,omitempty"`
	Feelings        []FeelingSummary        `json:"feelings,omitempty"`
	News            []NewsSummary           `json:"news,omitempty"`
	Turns           []MemoryTurn            `json:"turns,omitempty"`
	Pace            *MemoryPace             `json:"pace,omitempty"`
	Truncated       *MemoryPackageTruncated `json:"truncated,omitempty"`
}

// MemoryPace is a communication's pace, as its memory package carries it (FINDINGS A-549): its turns
// in a row with no pause of ten minutes between one and the next, counted by SY.cognition. Since and
// Last are when its first and last turns were taken; Answers, those of Turns its agent sent.
type MemoryPace struct {
	Since   string `json:"since"`
	Last    string `json:"last"`
	Turns   uint32 `json:"turns"`
	Answers uint32 `json:"answers"`
}

// MemoryTurn is one turn of a communication, as its memory package carries it: a message its agent
// received (Direction "in") or sent ("out"). Via, on "in" only, is the node it came in through, and
// Writer who wrote it; To, on "out", whom the agent answered; Choice, on "out" only, the option the
// agent chose from a WF's menu. A relay, what a WF sent an IO node on the agent's thread, is an "in"
// that names where it went: ToVia, the IO node, and To, the person when the message names them
// (docs/cognition-hands-v1.md §12.9).
type MemoryTurn struct {
	Direction   string            `json:"direction"`
	SrcIlk      *string           `json:"src_ilk,omitempty"`
	Via         *string           `json:"via,omitempty"`
	Writer      *MemoryTurnParty  `json:"writer,omitempty"`
	To          *MemoryTurnParty  `json:"to,omitempty"`
	ToVia       *string           `json:"to_via,omitempty"`
	Text        string            `json:"text,omitempty"`
	Attachments uint32            `json:"attachments,omitempty"`
	Choice      *MemoryTurnChoice `json:"choice,omitempty"`
	Ts          string            `json:"ts"`
}

// MemoryTurnParty is who is at one end of a turn (docs/cognition-hands-v1.md §6): their ILK, their
// name, and their kind (person, agent, workflow or system) when the identity knows the ILK.
type MemoryTurnParty struct {
	Ilk  *string `json:"ilk,omitempty"`
	Name *string `json:"name,omitempty"`
	Kind *string `json:"kind,omitempty"`
}

// MemoryTurnChoice is an option an agent chose from a WF's menu, its params as compact JSON.
type MemoryTurnChoice struct {
	Option string `json:"option"`
	Params string `json:"params,omitempty"`
}

type MemoryContextSummary struct {
	ContextID string  `json:"context_id"`
	Label     string  `json:"label"`
	Weight    float64 `json:"weight"`
}

type MemoryReasonSummary struct {
	ReasonID string  `json:"reason_id"`
	Label    string  `json:"label"`
	Weight   float64 `json:"weight"`
}

type MemorySummary struct {
	MemoryID          string  `json:"memory_id"`
	Summary           string  `json:"summary"`
	Weight            float64 `json:"weight"`
	DominantContextID *string `json:"dominant_context_id,omitempty"`
	DominantReasonID  *string `json:"dominant_reason_id,omitempty"`
}

// FeelingSummary is a person's feeling, as the package carries it (docs/cognition-hands-v1.md
// §10.3): whose it is, what (Affect) about what (Context), how strong it is now (Level: strong,
// present or faint; and its Weight), when its owner last showed it, and its text.
type FeelingSummary struct {
	FeelingID  string          `json:"feeling_id"`
	Owner      MemoryTurnParty `json:"owner"`
	Affect     string          `json:"affect"`
	Context    string          `json:"context"`
	Title      string          `json:"title"`
	Level      string          `json:"level"`
	Weight     float64         `json:"weight"`
	LastFeltAt string          `json:"last_felt_at"`
	Summary    string          `json:"summary,omitempty"`
}

// NewsSummary is an episode, as the package carries it (docs/cognition-hands-v1.md §12.4): a
// social event between people, public like the news, which belongs to the people it is about and
// fades with time. Lens is friction, discomfort, appreciation or shame; State is resolved,
// pending, follow_up or inconclusive; Summary is a paragraph; Weight is out of 10, its intensity
// halved every 7 days, when the package was written.
type NewsSummary struct {
	EpisodeID string            `json:"episode_id"`
	Lens      string            `json:"lens"`
	Title     string            `json:"title"`
	Summary   string            `json:"summary"`
	State     string            `json:"state"`
	People    []MemoryTurnParty `json:"people"`
	BornAt    string            `json:"born_at"`
	Weight    float64           `json:"weight"`
}

type MemoryPackageTruncated struct {
	Applied         bool   `json:"applied"`
	DroppedContexts uint32 `json:"dropped_contexts"`
	DroppedReasons  uint32 `json:"dropped_reasons"`
	DroppedMemories uint32 `json:"dropped_memories"`
	DroppedFeelings uint32 `json:"dropped_feelings"`
	DroppedNews     uint32 `json:"dropped_news,omitempty"`
}

type NodeHelloPayload struct {
	UUID    string `json:"uuid"`
	Name    string `json:"name"`
	Version string `json:"version"`
}

type NodeAnnouncePayload struct {
	UUID       string `json:"uuid"`
	Name       string `json:"name"`
	Status     string `json:"status"`
	VpnID      uint32 `json:"vpn_id"`
	RouterName string `json:"router_name"`
}

type WithdrawPayload struct {
	UUID string `json:"uuid"`
}

// UnreachablePayload is what the router's UNREACHABLE says (docs/reference/protocol.md §6.1): the
// destination of the message it could not deliver, as that message named it (original_dst: a name
// or a UUID, "broadcast", or "null" for a resolve), and why (reason: NODE_NOT_FOUND, LINK_BUSY,
// FRAME_TOO_LARGE and the others listed there). The Rust SDK's UnreachablePayload.
type UnreachablePayload struct {
	OriginalDst string `json:"original_dst"`
	Reason      string `json:"reason"`
}

// TTLExceededPayload is what the router's TTL_EXCEEDED says: the destination, and the router where
// the message's ttl ran out (last_hop: router:<uuid>). The Rust SDK's TtlExceededPayload.
type TTLExceededPayload struct {
	OriginalDst string `json:"original_dst"`
	LastHop     string `json:"last_hop"`
}

const (
	SYSTEMKind               = "system"
	MSGHello                 = "HELLO"
	MSGAnnounce              = "ANNOUNCE"
	MSGWithdraw              = "WITHDRAW"
	MSGUnreachable           = "UNREACHABLE"
	MSGTTLExceeded           = "TTL_EXCEEDED"
	MSGConfigChanged         = "CONFIG_CHANGED"
	MSGConfigGet             = "CONFIG_GET"
	MSGConfigSet             = "CONFIG_SET"
	MSGConfigResponse        = "CONFIG_RESPONSE"
	MSGOPAReload             = "OPA_RELOAD"
	MSGNodeStatusGet         = "NODE_STATUS_GET"
	MSGNodeStatusGetResponse = "NODE_STATUS_GET_RESPONSE"
	ScopeVPN                 = "vpn"
	ScopeGlobal              = "global"
)

// MSGVaultSecretChanged is SY.vault's notice that a secret changed: a system message it broadcasts
// to every node at each change, and at its start once for each secret it holds (the Rust SDK's
// MSG_VAULT_SECRET_CHANGED, docs/nodes/sy-vault.md). SY.vault reads no answer to it, so a node
// leaves it unanswered, whether it acts on it or not: since 0.1.141 SY.timer does, and so does this
// SDK when a command channel cannot hold it (IsNoticeOrReply: no NOT_TAKEN); ai.generic still
// answers it with an error (FINDINGS A-325).
const MSGVaultSecretChanged = "VAULT_SECRET_CHANGED"

// IsSystemKind reports whether a msg_type is the system kind, ignoring ASCII case, as the router
// and the Rust SDK compare it (`is_system_kind`).
func IsSystemKind(msgType string) bool {
	if len(msgType) != len(SYSTEMKind) {
		return false
	}
	for i := 0; i < len(msgType); i++ {
		c := msgType[i]
		if 'A' <= c && c <= 'Z' {
			c += 'a' - 'A'
		}
		if c != SYSTEMKind[i] {
			return false
		}
	}
	return true
}

// SourceL2Name returns the canonical L2 name of the sender as stamped by the
// router on delivery. Node code should read sender identity from here rather
// than performing any router SHM lookup.
//
// Returns an empty string when the field is absent, which only happens for
// messages constructed locally before sending or for router-generated control
// messages (UNREACHABLE, TTL_EXCEEDED, ANNOUNCE).
func (m *Message) SourceL2Name() string {
	if m.Routing.SrcL2Name == nil {
		return ""
	}
	return *m.Routing.SrcL2Name
}

func MarshalPayload(value any) (json.RawMessage, error) {
	if raw, ok := value.(json.RawMessage); ok {
		return raw, nil
	}
	data, err := json.Marshal(value)
	if err != nil {
		return nil, err
	}
	return json.RawMessage(data), nil
}

func BuildSystemMessage(src string, dst Destination, ttl uint8, traceID, msg string, payload any) (Message, error) {
	raw, err := MarshalPayload(payload)
	if err != nil {
		return Message{}, err
	}
	msgCopy := msg
	return Message{
		Routing: Routing{
			Src:     src,
			Dst:     dst,
			TTL:     ttl,
			TraceID: traceID,
		},
		Meta: Meta{
			MsgType: SYSTEMKind,
			Msg:     &msgCopy,
		},
		Payload: raw,
	}, nil
}

func BuildMessageEnvelope(src string, dst Destination, ttl uint8, traceID, msgType string, msgName, action *string, payload any) (Message, error) {
	raw, err := MarshalPayload(payload)
	if err != nil {
		return Message{}, err
	}
	return Message{
		Routing: Routing{
			Src:     src,
			Dst:     dst,
			TTL:     ttl,
			TraceID: traceID,
		},
		Meta: Meta{
			MsgType: msgType,
			Msg:     msgName,
			Action:  action,
		},
		Payload: raw,
	}, nil
}

func BuildHello(src, traceID string, payload NodeHelloPayload) (Message, error) {
	return BuildSystemMessage(src, ResolveDestination(), 1, traceID, MSGHello, payload)
}

func BuildAnnounce(src, dst, traceID string, payload NodeAnnouncePayload) (Message, error) {
	return BuildSystemMessage(src, UnicastDestination(dst), 1, traceID, MSGAnnounce, payload)
}

func BuildWithdraw(src string, dst Destination, traceID, uuid string) (Message, error) {
	return BuildSystemMessage(src, dst, 1, traceID, MSGWithdraw, WithdrawPayload{UUID: uuid})
}

func BuildCommandResponse(src, dst, traceID, action string, payload any) (Message, error) {
	actionCopy := action
	return BuildMessageEnvelope(src, UnicastDestination(dst), 16, traceID, "command_response", nil, &actionCopy, payload)
}

func BuildQueryResponse(src, dst, traceID, action string, payload any) (Message, error) {
	actionCopy := action
	return BuildMessageEnvelope(src, UnicastDestination(dst), 16, traceID, "query_response", nil, &actionCopy, payload)
}

func BuildSystemUnicast(src, dst, traceID, msg string, payload any) (Message, error) {
	return BuildSystemMessage(src, UnicastDestination(dst), 16, traceID, msg, payload)
}

func BuildSystemBroadcast(src, traceID, msg string, payload any, ttl uint8) (Message, error) {
	return BuildSystemMessage(src, BroadcastDestination(), ttl, traceID, msg, payload)
}
