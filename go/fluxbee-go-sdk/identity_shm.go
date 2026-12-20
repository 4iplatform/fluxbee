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
	identityVersionCurrent   uint32 = 8
	identityRegionAlign             = 64
	identitySeqlockTimeoutMs        = 50

	// Struct sizes mirroring Rust #[repr(C)] layouts in src/shm/mod.rs (Identity
	// structs). The Rust file has const-asserts pinning these exact bytes; keep
	// the Go constants in lockstep or this SDK will read every entry at the
	// wrong offset and silently miss them.
	// This SDK reads the header and the ILK entries alone. The channels' table and the identifiers'
	// table that follow them (version 8, docs/ich-and-identifiers-v1.md §11.1) have no reader in Go.
	identityHeaderSize = 176
	tenantEntrySize    = 320
	ilkEntrySize       = 1184

	// Field offsets within IlkEntry (1184 bytes total; testdata/identity_layout/ilk_entry.json holds
	// them for the three copies).
	ilkOffIlkID       = 0
	ilkOffType        = 16   // u8: 0 human, 1 agent, 2 system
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
	hdrOffMagic      = 0
	hdrOffVersion    = 4
	hdrOffSeq        = 8 // AtomicU64
	hdrOffIlkCount   = 20
	hdrOffMaxIlks    = 40
	hdrOffMaxTenants = 44
)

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
// role. (_, false, nil) on a miss, and when the region is absent.
func LookupIlk(hiveID, ilkID string) (IlkFacts, bool, error) {
	name := fmt.Sprintf("/jsr-identity-%s", strings.TrimSpace(hiveID))
	return lookupIlkAt(shmFilePath(name), ilkID)
}

func lookupIlkAt(path, ilkID string) (IlkFacts, bool, error) {
	wanted, err := uuid.Parse(strings.TrimPrefix(strings.TrimSpace(ilkID), "ilk:"))
	if err != nil {
		return IlkFacts{}, false, nil
	}
	var facts IlkFacts
	var found bool
	read, err := readIlkEntries(path, func(entries []byte, count int) {
		facts, found = scanIlkEntriesByID(entries, count, [16]byte(wanted))
	})
	if err != nil || !read || !found {
		return IlkFacts{}, false, err
	}
	// A person with no name has an empty one in the identity memory (FINDINGS A-483); a name that is
	// the ILK's own id is no name either.
	if strings.EqualFold(facts.Name, "ilk:"+wanted.String()) {
		facts.Name = ""
	}
	return facts, true, nil
}

// readIlkEntries maps the identity memory at path and runs scan over its ILK entries under the
// region's seqlock: scan runs again when a writer moved the region meanwhile, for
// identitySeqlockTimeoutMs at most. False when the region is absent, not of this SDK's version, or
// still moving at the deadline.
func readIlkEntries(path string, scan func(entries []byte, count int)) (bool, error) {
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

	ilkOffset := identityAlignUp(identityHeaderSize, identityRegionAlign)
	ilkOffset = identityAlignUp(ilkOffset+tenantEntrySize*maxTenants, identityRegionAlign)
	needed := ilkOffset + ilkCount*ilkEntrySize
	if needed > size {
		return false, nil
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
		scan(data[ilkOffset:], ilkCount)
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
			Type:     ilkTypeName(entry[ilkOffType]),
			Name:     identityFixedStr(entry[ilkOffDisplayName : ilkOffDisplayName+128]),
			Virtual:  binary.LittleEndian.Uint16(entry[ilkOffFlags:])&ilkFlagVirtual != 0,
			WorksFor: ilkWorksFor(entry[ilkOffWorksFor : ilkOffWorksFor+16]),
			WorkRole: ilkWorkRoleName(entry[ilkOffWorkRole]),
			TenantID: ilkTenantID(entry[ilkOffTenantID : ilkOffTenantID+16]),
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
