package sdk

import (
	"bytes"
	"encoding/binary"
	"fmt"
	"os"
	"runtime"
	"strings"
	"sync/atomic"
	"syscall"
	"time"
	"unsafe"

	"github.com/google/uuid"
)

const (
	identityMagic            uint32 = 0x4A534944 // "JSID"
	identityVersionCurrent   uint32 = 10
	identityRegionAlign             = 64
	identitySeqlockTimeoutMs        = 50

	// Struct sizes mirroring Rust #[repr(C)] layouts in src/shm/mod.rs (Identity
	// structs). The Rust file has const-asserts pinning these exact bytes; keep
	// the Go constants in lockstep or this SDK will read every entry at the
	// wrong offset and silently miss them.
	// This SDK reads the header, the ILK entries and the alias entries. The channels' table and the
	// identifiers' table between them (version 8, docs/ich-and-identifiers-v1.md §11.1) have no
	// reader in Go: their sizes are here to find the aliases' table, which comes after them.
	identityHeaderSize  = 176
	tenantEntrySize     = 320
	ilkEntrySize        = 1184
	ichEntrySize        = 208
	identifierEntrySize = 344
	ilkAliasEntrySize   = 64
	// The channels' table holds one entry for each ILK the region has room for, and the identifiers'
	// table eight slots for each (src/shm/mod.rs IdentityRegionLimits; testdata/identity_layout/
	// identifier_entry.json holds both).
	ichsPerIlk            = 1
	identifierSlotsPerIlk = 8

	// Field offsets within IlkAliasEntry (64 bytes; testdata/identity_layout/alias_entry.json holds
	// them for the three copies): an ILK merged into another, and the ILK that stays. An alias has
	// no end (version 9, docs/ich-and-identifiers-v1.md §11.2).
	aliasOffOldIlkID       = 0  // [u8; 16]
	aliasOffCanonicalIlkID = 16 // [u8; 16]
	aliasOffMergedAt       = 32 // u64, epoch milliseconds. This SDK does not read it.
	aliasOffFlags          = 40 // u16: ilkFlagActive

	// Field offsets within IlkEntry (1184 bytes total; testdata/identity_layout/ilk_entry.json holds
	// them for the three copies).
	ilkOffIlkID       = 0
	ilkOffType        = 16   // u8: 0 human, 1 agent, 2 system
	ilkOffRegStatus   = 17   // u8: 0 temporary, 1 partial, 2 complete, 3 registering
	ilkOffFlags       = 18   // u16
	ilkOffTenantID    = 20   // [u8; 16]: the tenant the ILK is charged to
	ilkOffDisplayName = 36   // [u8; 128]
	ilkOffHandlerNode = 164  // [u8; 128]
	ilkOffWorksFor    = 1152 // [u8; 16]: the person's ILK, zeros for nobody (version 7)
	ilkOffWorkRole    = 1168 // u8: ilkWorkRole* (version 7)
	// [u8; 8]: a person's document, the first 8 bytes of its SHA-256, zeros for none (version 7;
	// SY.identity writes it from the Digital Executive's release 2C). This SDK does not read it.
	ilkOffDocumentHash = 1176

	// IlkEntry flags.
	ilkFlagActive uint16 = 0x0001
	// ilkFlagVirtual marks a virtual person, a Digital Executive (src/shm/mod.rs ILK_FLAG_VIRTUAL).
	ilkFlagVirtual uint16 = 0x0100

	// IlkEntry work_role bytes, what the ILK is to the person it works for (src/shm/mod.rs
	// ILK_WORK_ROLE_*); 0 is none. A capability may work for nobody: a capability of every ED of its
	// tenant (docs/digital-executive-v1-stage-3.md §2).
	ilkWorkRoleConscious  byte = 1
	ilkWorkRoleChannel    byte = 2
	ilkWorkRoleAgent      byte = 3
	ilkWorkRoleConnector  byte = 4
	ilkWorkRoleCapability byte = 5

	// Field offsets within IdentityHeader.
	hdrOffMagic         = 0
	hdrOffVersion       = 4
	hdrOffSeq           = 8 // AtomicU64
	hdrOffIlkCount      = 20
	hdrOffIlkAliasCount = 36
	hdrOffMaxIlks       = 40
	hdrOffMaxTenants    = 44
	hdrOffMaxIlkAliases = 60
)

// identityLayout is where a region's tables start, as src/shm/mod.rs layout_identity lays them out:
// the header, the tenants, the ILKs, the channels, the identifiers and the aliases, each at a
// multiple of identityRegionAlign.
type identityLayout struct {
	ilks, ichs, identifiers, aliases int
}

func identityLayoutOf(maxTenants, maxIlks int) identityLayout {
	tenants := identityAlignUp(identityHeaderSize, identityRegionAlign)
	ilks := identityAlignUp(tenants+tenantEntrySize*maxTenants, identityRegionAlign)
	ichs := identityAlignUp(ilks+ilkEntrySize*maxIlks, identityRegionAlign)
	identifiers := identityAlignUp(ichs+ichEntrySize*ichsPerIlk*maxIlks, identityRegionAlign)
	aliases := identityAlignUp(identifiers+identifierEntrySize*identifierSlotsPerIlk*maxIlks, identityRegionAlign)
	return identityLayout{ilks: ilks, ichs: ichs, identifiers: identifiers, aliases: aliases}
}

// identityTables is what a read of the identity memory hands a scan: the ILK entries and the alias
// entries the region uses.
type identityTables struct {
	ilks       []byte
	ilkCount   int
	aliases    []byte
	aliasCount int
}

func identityAlignUp(n, align int) int {
	return (n + align - 1) &^ (align - 1)
}

// identityFixedStrMatches checks whether the null-terminated fixed-length byte
// buffer equals value.
func identityFixedStrMatches(buf []byte, value string) bool {
	end := len(buf)
	for i, b := range buf {
		if b == 0 {
			end = i
			break
		}
	}
	return string(buf[:end]) == value
}

// shmFilePath converts a POSIX SHM name to a Linux /dev/shm file path.
// On Linux, shm_open("/foo") maps to /dev/shm/foo.
func shmFilePath(name string) string {
	return "/dev/shm/" + strings.TrimPrefix(name, "/")
}

// LookupIlkByHandlerNode resolves the active ILK whose `handler_node` matches
// the given L2 name (e.g. "SY.timer@motherbee") from the hive's identity SHM.
// Returns ("ilk:<uuid>", true, nil) on hit, ("", false, nil) on miss.
func LookupIlkByHandlerNode(hiveID, handlerNode string) (string, bool, error) {
	name := fmt.Sprintf("/jsr-identity-%s", strings.TrimSpace(hiveID))
	return lookupIlkByHandlerNodeShm(name, handlerNode)
}

func lookupIlkByHandlerNodeShm(shmName, handlerNode string) (string, bool, error) {
	handler := strings.TrimSpace(handlerNode)
	if handler == "" {
		return "", false, nil
	}
	var ilkBytes [16]byte
	var found bool
	read, err := readIlkEntries(shmFilePath(shmName), func(entries []byte, count int) {
		ilkBytes, found = scanIlkEntriesByHandler(entries, count, handler)
	})
	if err != nil || !read || !found {
		return "", false, err
	}
	return "ilk:" + uuid.UUID(ilkBytes).String(), true, nil
}

// LookupIlkByNode is the active ILK whose handler_node is nodeName (a node's L2 name, as the router
// stamps a sender: "AI.ed4qm7k2xa@worker1"), "ilk:<uuid>", and what the identity memory of hiveID
// says of it, as LookupIlk does. ("", _, false, nil) on a miss, and when the region is absent.
func LookupIlkByNode(hiveID, nodeName string) (string, IlkFacts, bool, error) {
	name := fmt.Sprintf("/jsr-identity-%s", strings.TrimSpace(hiveID))
	return lookupIlkByNodeAt(shmFilePath(name), nodeName)
}

func lookupIlkByNodeAt(path, nodeName string) (string, IlkFacts, bool, error) {
	handler := strings.TrimSpace(nodeName)
	if handler == "" {
		return "", IlkFacts{}, false, nil
	}
	var ilkBytes [16]byte
	var facts IlkFacts
	var found bool
	read, err := readIlkEntries(path, func(entries []byte, count int) {
		ilkBytes, found = scanIlkEntriesByHandler(entries, count, handler)
		if found {
			facts, found = scanIlkEntriesByID(entries, count, ilkBytes)
		}
	})
	if err != nil || !read || !found {
		return "", IlkFacts{}, false, err
	}
	ilk := "ilk:" + uuid.UUID(ilkBytes).String()
	if strings.EqualFold(facts.Name, ilk) {
		facts.Name = ""
	}
	return ilk, facts, true, nil
}

// IsConsciousOf reports whether the node nodeName works for person ("ilk:<uuid>") as its conscious,
// in the identity memory of hiveID: its ILK's works_for is that person and its work_role is
// "conscious" (docs/digital-executive-v1-stage-3.md §4: a capability's door takes a request only
// from the conscious of the ED it names). False on a miss, and when the region is absent.
func IsConsciousOf(hiveID, nodeName, person string) (bool, error) {
	name := fmt.Sprintf("/jsr-identity-%s", strings.TrimSpace(hiveID))
	return isConsciousOfAt(shmFilePath(name), nodeName, person)
}

func isConsciousOfAt(path, nodeName, person string) (bool, error) {
	person = strings.TrimSpace(person)
	if person == "" {
		return false, nil
	}
	_, facts, found, err := lookupIlkByNodeAt(path, nodeName)
	if err != nil || !found {
		return false, err
	}
	return facts.WorkRole == "conscious" && strings.EqualFold(facts.WorksFor, person), nil
}

// LookupIlk is what the identity memory of hiveID says of the active ILK ilkID ("ilk:<uuid>"): its
// type (human, agent or system), its display name, its tenant, and whom it works for and in what
// role. The id of an ILK merged into another gives the ILK that stays (CanonicalIlk).
// (_, false, nil) on a miss, and when the region is absent.
func LookupIlk(hiveID, ilkID string) (IlkFacts, bool, error) {
	name := fmt.Sprintf("/jsr-identity-%s", strings.TrimSpace(hiveID))
	return lookupIlkAt(shmFilePath(name), ilkID)
}

func lookupIlkAt(path, ilkID string) (IlkFacts, bool, error) {
	wanted, ok := parseIlkID(ilkID)
	if !ok {
		return IlkFacts{}, false, nil
	}
	var facts IlkFacts
	var found bool
	var canonical [16]byte
	read, err := readIdentityTables(path, func(tables identityTables) {
		canonical = canonicalIlkIn(tables.aliases, tables.aliasCount, wanted)
		facts, found = scanIlkEntriesByID(tables.ilks, tables.ilkCount, canonical)
	})
	if err != nil || !read || !found {
		return IlkFacts{}, false, err
	}
	// A person with no name has an empty one in the identity memory (FINDINGS A-483); a name that is
	// the ILK's own id is no name either.
	if strings.EqualFold(facts.Name, "ilk:"+uuid.UUID(canonical).String()) {
		facts.Name = ""
	}
	return facts, true, nil
}

// CanonicalIlk is the ILK a person's id answers in the identity memory of hiveID
// (docs/ich-and-identifiers-v1.md §8.4): the ILK a merged one points to, else the id itself,
// "ilk:<uuid>" in lower case. It does not say that the ILK exists. For who kept an ILK and writes to
// it later: the message goes to the ILK that stays. An alias has no end, and it points at an ILK
// that stays, so it is followed in one step. The id itself when the region is absent, and for a text
// that is no ILK id.
func CanonicalIlk(hiveID, ilkID string) (string, error) {
	name := fmt.Sprintf("/jsr-identity-%s", strings.TrimSpace(hiveID))
	return canonicalIlkAt(shmFilePath(name), ilkID)
}

func canonicalIlkAt(path, ilkID string) (string, error) {
	wanted, ok := parseIlkID(ilkID)
	if !ok {
		return strings.TrimSpace(ilkID), nil
	}
	canonical := wanted
	read, err := readIdentityTables(path, func(tables identityTables) {
		canonical = canonicalIlkIn(tables.aliases, tables.aliasCount, wanted)
	})
	if err != nil {
		return "", err
	}
	if !read {
		canonical = wanted
	}
	return "ilk:" + uuid.UUID(canonical).String(), nil
}

// SamePerson reports whether two ILK ids are one person in the identity memory of hiveID
// (docs/ich-and-identifiers-v1.md §8.4): the same ILK, or one merged into the other, or both into a
// third. The one comparison for who kept an ILK, since nobody rewrites the ILK it kept. Two equal
// ids are one person without a read; two different ones are not when the region is absent. False
// for a text that is no ILK id.
func SamePerson(hiveID, ilkID, other string) (bool, error) {
	name := fmt.Sprintf("/jsr-identity-%s", strings.TrimSpace(hiveID))
	return samePersonAt(shmFilePath(name), ilkID, other)
}

func samePersonAt(path, ilkID, other string) (bool, error) {
	a, okA := parseIlkID(ilkID)
	b, okB := parseIlkID(other)
	if !okA || !okB {
		return false, nil
	}
	if a == b {
		return true, nil
	}
	same := false
	read, err := readIdentityTables(path, func(tables identityTables) {
		same = canonicalIlkIn(tables.aliases, tables.aliasCount, a) ==
			canonicalIlkIn(tables.aliases, tables.aliasCount, b)
	})
	if err != nil || !read {
		return false, err
	}
	return same, nil
}

// parseIlkID is an ILK id's 16 bytes, from "ilk:<uuid>": the prefix as written, the uuid in its
// 36-character form in either case, as the Rust SDK reads it (parse_prefixed_uuid).
func parseIlkID(ilkID string) ([16]byte, bool) {
	rest, found := strings.CutPrefix(strings.TrimSpace(ilkID), "ilk:")
	if !found || len(rest) != 36 {
		return [16]byte{}, false
	}
	id, err := uuid.Parse(rest)
	if err != nil {
		return [16]byte{}, false
	}
	return [16]byte(id), true
}

// canonicalIlkIn is the ILK id answers among count alias entries: the one its active alias points
// to, else id itself.
func canonicalIlkIn(buf []byte, count int, id [16]byte) [16]byte {
	for i := 0; i < count; i++ {
		off := i * ilkAliasEntrySize
		if off+ilkAliasEntrySize > len(buf) {
			break
		}
		entry := buf[off : off+ilkAliasEntrySize]
		if binary.LittleEndian.Uint16(entry[aliasOffFlags:])&ilkFlagActive == 0 {
			continue
		}
		if !bytes.Equal(entry[aliasOffOldIlkID:aliasOffOldIlkID+16], id[:]) {
			continue
		}
		var canonical [16]byte
		copy(canonical[:], entry[aliasOffCanonicalIlkID:aliasOffCanonicalIlkID+16])
		return canonical
	}
	return id
}

// readIlkEntries runs scan over the ILK entries of the identity memory at path
// (readIdentityTables).
func readIlkEntries(path string, scan func(entries []byte, count int)) (bool, error) {
	return readIdentityTables(path, func(tables identityTables) {
		scan(tables.ilks, tables.ilkCount)
	})
}

// readIdentityTables maps the identity memory at path and runs scan over its ILK entries and its
// alias entries under the region's seqlock: scan runs again when a writer moved the region
// meanwhile, for identitySeqlockTimeoutMs at most. False when the region is absent, not of this
// SDK's version, or still moving at the deadline: what scan left then is not to be used.
func readIdentityTables(path string, scan func(tables identityTables)) (bool, error) {
	f, err := os.Open(path)
	if err != nil {
		if os.IsNotExist(err) {
			return false, nil
		}
		return false, fmt.Errorf("identity shm open %q: %w", path, err)
	}
	defer f.Close()
	fi, err := f.Stat()
	if err != nil {
		return false, fmt.Errorf("identity shm stat: %w", err)
	}
	size := int(fi.Size())
	if size < identityHeaderSize {
		return false, nil
	}
	data, err := syscall.Mmap(int(f.Fd()), 0, size, syscall.PROT_READ, syscall.MAP_SHARED)
	if err != nil {
		return false, fmt.Errorf("identity shm mmap: %w", err)
	}
	defer syscall.Munmap(data) //nolint:errcheck

	magic := binary.LittleEndian.Uint32(data[hdrOffMagic:])
	if magic != identityMagic {
		return false, nil
	}
	version := binary.LittleEndian.Uint32(data[hdrOffVersion:])
	if version != identityVersionCurrent {
		return false, nil
	}

	ilkCount := int(binary.LittleEndian.Uint32(data[hdrOffIlkCount:]))
	maxIlks := int(binary.LittleEndian.Uint32(data[hdrOffMaxIlks:]))
	maxTenants := int(binary.LittleEndian.Uint32(data[hdrOffMaxTenants:]))
	if maxIlks <= 0 {
		return false, nil
	}
	if ilkCount > maxIlks {
		ilkCount = maxIlks
	}

	aliasCount := int(binary.LittleEndian.Uint32(data[hdrOffIlkAliasCount:]))
	if maxAliases := int(binary.LittleEndian.Uint32(data[hdrOffMaxIlkAliases:])); aliasCount > maxAliases {
		aliasCount = maxAliases
	}

	layout := identityLayoutOf(maxTenants, maxIlks)
	ilksEnd := layout.ilks + ilkCount*ilkEntrySize
	if ilksEnd > size {
		return false, nil
	}
	tables := identityTables{ilks: data[layout.ilks:ilksEnd], ilkCount: ilkCount}
	if aliasCount > 0 {
		aliasesEnd := layout.aliases + aliasCount*ilkAliasEntrySize
		if aliasesEnd > size {
			return false, nil
		}
		tables.aliases = data[layout.aliases:aliasesEnd]
		tables.aliasCount = aliasCount
	}

	seqPtr := (*uint64)(unsafe.Pointer(&data[hdrOffSeq]))
	deadline := time.Now().Add(identitySeqlockTimeoutMs * time.Millisecond)
	for {
		s1 := atomic.LoadUint64(seqPtr)
		if s1&1 != 0 {
			runtime.Gosched()
			if time.Now().After(deadline) {
				return false, nil
			}
			continue
		}
		scan(tables)
		s2 := atomic.LoadUint64(seqPtr)
		if s1 == s2 {
			return true, nil
		}
		if time.Now().After(deadline) {
			return false, nil
		}
		runtime.Gosched()
	}
}

// scanIlkEntriesByID finds the active entry of id: its type, its display name, its virtual flag, its
// tenant, and whom it works for and in what role.
func scanIlkEntriesByID(buf []byte, count int, id [16]byte) (IlkFacts, bool) {
	for i := 0; i < count; i++ {
		off := i * ilkEntrySize
		if off+ilkEntrySize > len(buf) {
			break
		}
		entry := buf[off : off+ilkEntrySize]
		if binary.LittleEndian.Uint16(entry[ilkOffFlags:])&ilkFlagActive == 0 {
			continue
		}
		if !bytes.Equal(entry[ilkOffIlkID:ilkOffIlkID+16], id[:]) {
			continue
		}
		return IlkFacts{
			Type:               ilkTypeName(entry[ilkOffType]),
			Name:               identityFixedStr(entry[ilkOffDisplayName : ilkOffDisplayName+128]),
			Virtual:            binary.LittleEndian.Uint16(entry[ilkOffFlags:])&ilkFlagVirtual != 0,
			WorksFor:           ilkWorksFor(entry[ilkOffWorksFor : ilkOffWorksFor+16]),
			WorkRole:           ilkWorkRoleName(entry[ilkOffWorkRole]),
			TenantID:           ilkTenantID(entry[ilkOffTenantID : ilkOffTenantID+16]),
			RegistrationStatus: ilkRegistrationStatusName(entry[ilkOffRegStatus]),
		}, true
	}
	return IlkFacts{}, false
}

// ilkWorksFor is the person an entry's works_for names, "ilk:<uuid>"; "" for zeros, nobody.
func ilkWorksFor(raw []byte) string {
	var id uuid.UUID
	copy(id[:], raw)
	if id == (uuid.UUID{}) {
		return ""
	}
	return "ilk:" + id.String()
}

// ilkTenantID is the tenant an entry's tenant_id names, "tnt:<uuid>"; "" for zeros.
func ilkTenantID(raw []byte) string {
	var id uuid.UUID
	copy(id[:], raw)
	if id == (uuid.UUID{}) {
		return ""
	}
	return "tnt:" + id.String()
}

// ilkWorkRoleName is an entry's work_role as the identity names it (fluxbee_sdk work_role_from_shm):
// "" for none and for a byte no writer of this version writes.
func ilkWorkRoleName(value byte) string {
	switch value {
	case ilkWorkRoleConscious:
		return "conscious"
	case ilkWorkRoleChannel:
		return "channel"
	case ilkWorkRoleAgent:
		return "agent"
	case ilkWorkRoleConnector:
		return "connector"
	case ilkWorkRoleCapability:
		return "capability"
	default:
		return ""
	}
}

// The registration statuses of an ILK, as IlkFacts.RegistrationStatus names them (SY.identity's
// names): a person an IO node saw and nobody registered; one with part of their data; one
// registered; and one the frontdesk is registering (docs/registration-by-capability-v1.md §5.1).
const (
	RegistrationTemporary   = "temporary"
	RegistrationPartial     = "partial"
	RegistrationComplete    = "complete"
	RegistrationRegistering = "registering"
)

// ilkRegistrationStatusName is an entry's registration_status as the identity names it (fluxbee_sdk
// registration_status_from_shm): "" for a byte no writer of this version writes.
func ilkRegistrationStatusName(value byte) string {
	switch value {
	case 0:
		return RegistrationTemporary
	case 1:
		return RegistrationPartial
	case 2:
		return RegistrationComplete
	case 3:
		return RegistrationRegistering
	default:
		return ""
	}
}

// ilkTypeName is an entry's ilk_type as the identity names it (fluxbee_sdk ilk_type_from_shm).
func ilkTypeName(value byte) string {
	switch value {
	case 0:
		return "human"
	case 1:
		return "agent"
	case 2:
		return "system"
	case 3:
		return "legal_entity"
	default:
		return "unknown"
	}
}

// identityFixedStr is a null-terminated fixed-length buffer's text.
func identityFixedStr(buf []byte) string {
	if end := bytes.IndexByte(buf, 0); end >= 0 {
		buf = buf[:end]
	}
	return strings.TrimSpace(string(buf))
}

func scanIlkEntriesByHandler(buf []byte, count int, handler string) ([16]byte, bool) {
	var zero [16]byte
	for i := 0; i < count; i++ {
		off := i * ilkEntrySize
		if off+ilkEntrySize > len(buf) {
			return zero, false
		}
		entry := buf[off : off+ilkEntrySize]
		flags := binary.LittleEndian.Uint16(entry[ilkOffFlags:])
		if flags&ilkFlagActive == 0 {
			continue
		}
		handlerBuf := entry[ilkOffHandlerNode : ilkOffHandlerNode+128]
		if !identityFixedStrMatches(handlerBuf, handler) {
			continue
		}
		var ilkID [16]byte
		copy(ilkID[:], entry[ilkOffIlkID:ilkOffIlkID+16])
		return ilkID, true
	}
	return zero, false
}

// WaitForSelfSystemIlkID blocks until the SY node's own ILK (seeded by SY.identity)
// is visible in identity SHM and returns its "ilk:<uuid>" string. selfBaseName is
// the L2 base (e.g. "SY.timer") — the hive is appended automatically.
func WaitForSelfSystemIlkID(hiveID, selfBaseName string, timeout, pollInterval time.Duration) (string, error) {
	handler := strings.TrimSpace(selfBaseName)
	if handler == "" {
		return "", fmt.Errorf("self base name is empty")
	}
	if !strings.Contains(handler, "@") {
		handler = fmt.Sprintf("%s@%s", handler, strings.TrimSpace(hiveID))
	}
	deadline := time.Now().Add(timeout)
	for {
		ilkID, ok, err := LookupIlkByHandlerNode(hiveID, handler)
		if err != nil {
			return "", err
		}
		if ok {
			return ilkID, nil
		}
		if time.Now().After(deadline) {
			return "", fmt.Errorf("self system ILK not visible for handler_node=%q after %s", handler, timeout)
		}
		time.Sleep(pollInterval)
	}
}
