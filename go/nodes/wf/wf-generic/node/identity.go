package node

import (
	"log"

	sdk "github.com/4iplatform/json-router/fluxbee-go-sdk"
)

// identityView is what a capability's door reads of its hive's identity memory
// (docs/digital-executive-v1-stage-3.md §4, §5): the ILK a node handles, with what identity says of
// it, and what identity says of an ILK. The engine reads the identity SHM through the Go SDK
// (shmIdentity); a test gives its own. Shared state stays in shared memory: the door never asks
// SY.identity.
type identityView interface {
	// ilkByNode is the active ILK whose handler_node is nodeName ("ilk:<uuid>") and its facts, false
	// when none is.
	ilkByNode(nodeName string) (string, ilkFacts, bool, error)
	// ilk is what identity says of the active ILK ilk, false when it has no such ILK.
	ilk(ilk string) (ilkFacts, bool, error)
}

// ilkFacts is what the door reads of an ILK: its type, its tenant, and the person it works for in
// what role (sdk.IlkFacts).
type ilkFacts = sdk.IlkFacts

// workRoleConscious is the role, as sdk.IlkFacts.WorkRole names it, of an ED's conscious: the only
// sender a door takes a request from. The Go SDK exports no constant for the names.
const workRoleConscious = "conscious"

// shmIdentity reads the identity SHM of hive with the Go SDK.
type shmIdentity struct {
	hive string
}

func (s shmIdentity) ilkByNode(nodeName string) (string, ilkFacts, bool, error) {
	return sdk.LookupIlkByNode(s.hive, nodeName)
}

func (s shmIdentity) ilk(ilk string) (ilkFacts, bool, error) {
	return sdk.LookupIlk(s.hive, ilk)
}

// personView is how the engine compares the person an instance kept with the person a message names,
// and names that person in what it sends (docs/ich-and-identifiers-v1.md §8.4): identity merges a
// person's ILKs into one, the merged id answers the ILK that stays with no end, and nobody rewrites
// the ILK it kept. The engine reads the identity SHM through the Go SDK (shmPeople); a test gives
// its own.
type personView interface {
	// samePerson reports whether two ILKs are one person: the same ILK, or one merged into the other.
	samePerson(ilk, other string) bool
	// staying is the ILK a person's id answers now: the one a merged ILK points to, else the id itself.
	staying(ilk string) string
}

// shmPeople reads the identity SHM of hive with the Go SDK. When it cannot be read an ILK is itself
// alone, and the node's log says so.
type shmPeople struct {
	hive string
}

func (s shmPeople) samePerson(ilk, other string) bool {
	if ilk == other {
		return true
	}
	same, err := sdk.SamePerson(s.hive, ilk, other)
	if err != nil {
		log.Printf("wf: identity could not be read to compare %s and %s, taken as two people: %v", ilk, other, err)
		return false
	}
	return same
}

func (s shmPeople) staying(ilk string) string {
	canonical, err := sdk.CanonicalIlk(s.hive, ilk)
	if err != nil {
		log.Printf("wf: identity could not be read for the ILK %s answers, taken as itself: %v", ilk, err)
		return ilk
	}
	return canonical
}
