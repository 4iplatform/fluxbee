package sdk

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/google/uuid"
)

// The identity SHM's layout is shared with src/shm and the Rust SDK (crates/fluxbee_sdk/src/
// identity.rs), whose tests read the same file: an entry read at another offset misses every ILK.
func TestIlkEntryLayoutMatchesTheFixtureSharedWithRust(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("testdata", "identity_layout", "ilk_entry.json"))
	if err != nil {
		t.Fatalf("read the layout: %v", err)
	}
	var fixture struct {
		Version      uint32          `json:"version"`
		IlkEntrySize int             `json:"ilk_entry_size"`
		Offsets      map[string]int  `json:"offsets"`
		WorkRoles    map[string]byte `json:"work_roles"`
		Statuses     map[string]byte `json:"registration_statuses"`
	}
	if err := json.Unmarshal(raw, &fixture); err != nil {
		t.Fatalf("decode the layout: %v", err)
	}
	if fixture.Version != identityVersionCurrent {
		t.Fatalf("version: fixture %d, Go %d", fixture.Version, identityVersionCurrent)
	}
	if fixture.IlkEntrySize != ilkEntrySize {
		t.Fatalf("entry size: fixture %d, Go %d", fixture.IlkEntrySize, ilkEntrySize)
	}
	// The offsets this SDK reads, and document_hash, which it names without reading.
	for field, offset := range map[string]int{
		"ilk_id":              ilkOffIlkID,
		"ilk_type":            ilkOffType,
		"registration_status": ilkOffRegStatus,
		"flags":               ilkOffFlags,
		"tenant_id":           ilkOffTenantID,
		"display_name":        ilkOffDisplayName,
		"handler_node":        ilkOffHandlerNode,
		"works_for":           ilkOffWorksFor,
		"work_role":           ilkOffWorkRole,
		"document_hash":       ilkOffDocumentHash,
	} {
		got, ok := fixture.Offsets[field]
		if !ok || got != offset {
			t.Fatalf("%s: fixture %d (%v), Go %d", field, got, ok, offset)
		}
	}
	if len(fixture.WorkRoles) != 6 || fixture.WorkRoles["none"] != 0 {
		t.Fatalf("work roles: %v", fixture.WorkRoles)
	}
	for name, code := range fixture.WorkRoles {
		want := name
		if name == "none" {
			want = ""
		}
		if got := ilkWorkRoleName(code); got != want {
			t.Fatalf("work role %d: %q, want %q", code, got, want)
		}
	}
	if len(fixture.Statuses) != 4 {
		t.Fatalf("registration statuses: %v", fixture.Statuses)
	}
	for name, code := range fixture.Statuses {
		if got := ilkRegistrationStatusName(code); got != name {
			t.Fatalf("registration status %d: %q, want %q", code, got, name)
		}
	}
}

// The alias table's layout, and where a region's tables start, are shared with src/shm and the Rust
// SDK, whose tests read the same file: an alias read at another offset is never followed.
func TestAliasEntryLayoutMatchesTheFixtureSharedWithRust(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("testdata", "identity_layout", "alias_entry.json"))
	if err != nil {
		t.Fatalf("read the layout: %v", err)
	}
	var fixture struct {
		Version    uint32 `json:"version"`
		AliasEntry struct {
			Size    int            `json:"size"`
			Offsets map[string]int `json:"offsets"`
		} `json:"alias_entry"`
		Header map[string]int `json:"header"`
		Layout map[string]int `json:"layout"`
	}
	if err := json.Unmarshal(raw, &fixture); err != nil {
		t.Fatalf("decode the layout: %v", err)
	}
	if fixture.Version != identityVersionCurrent {
		t.Fatalf("version: fixture %d, Go %d", fixture.Version, identityVersionCurrent)
	}
	if fixture.AliasEntry.Size != ilkAliasEntrySize {
		t.Fatalf("entry size: fixture %d, Go %d", fixture.AliasEntry.Size, ilkAliasEntrySize)
	}
	same := func(section map[string]int, want map[string]int) {
		t.Helper()
		if len(section) != len(want) {
			t.Fatalf("fields: fixture %v, Go %v", section, want)
		}
		for field, value := range want {
			if got, ok := section[field]; !ok || got != value {
				t.Fatalf("%s: fixture %d (%v), Go %d", field, got, ok, value)
			}
		}
	}
	same(fixture.AliasEntry.Offsets, map[string]int{
		"old_ilk_id":       aliasOffOldIlkID,
		"canonical_ilk_id": aliasOffCanonicalIlkID,
		"merged_at":        aliasOffMergedAt,
		"flags":            aliasOffFlags,
	})
	same(fixture.Header, map[string]int{
		"ilk_alias_count": hdrOffIlkAliasCount,
		"max_ilk_aliases": hdrOffMaxIlkAliases,
	})
	layout := identityLayoutOf(fixture.Layout["max_tenants"], fixture.Layout["max_ilks"])
	same(fixture.Layout, map[string]int{
		"max_tenants":       fixture.Layout["max_tenants"],
		"max_ilks":          fixture.Layout["max_ilks"],
		"max_ilk_aliases":   fixture.Layout["max_ilk_aliases"],
		"ilk_offset":        layout.ilks,
		"ich_offset":        layout.ichs,
		"identifier_offset": layout.identifiers,
		"ilk_alias_offset":  layout.aliases,
	})

	// The two tables between the ILKs and the aliases, which this SDK does not read.
	raw, err = os.ReadFile(filepath.Join("testdata", "identity_layout", "identifier_entry.json"))
	if err != nil {
		t.Fatalf("read the tables before: %v", err)
	}
	var before struct {
		IchEntry        struct{ Size int } `json:"ich_entry"`
		IdentifierEntry struct{ Size int } `json:"identifier_entry"`
		PerIlk          map[string]int     `json:"per_ilk"`
	}
	if err := json.Unmarshal(raw, &before); err != nil {
		t.Fatalf("decode the tables before: %v", err)
	}
	if before.IchEntry.Size != ichEntrySize || before.IdentifierEntry.Size != identifierEntrySize {
		t.Fatalf("sizes: fixture %d and %d, Go %d and %d", before.IchEntry.Size, before.IdentifierEntry.Size, ichEntrySize, identifierEntrySize)
	}
	if before.PerIlk["channels"] != ichsPerIlk || before.PerIlk["identifier_slots"] != identifierSlotsPerIlk {
		t.Fatalf("per ILK: fixture %v, Go %d and %d", before.PerIlk, ichsPerIlk, identifierSlotsPerIlk)
	}
}

// A merged ILK's id answers the ILK that stays: the canonical ILK, whether two ids are one person,
// and a lookup by id (docs/ich-and-identifiers-v1.md §8.4). An inactive slot is no alias; with no
// region an id answers itself, and two different ids are not one person.
func TestAMergedIlksIDAnswersTheIlkThatStays(t *testing.T) {
	ana, pedro := uuid.New(), uuid.New()
	wroteFirst, wroteLater, taken := uuid.New(), uuid.New(), uuid.New()
	ilk := func(id uuid.UUID) string { return "ilk:" + id.String() }
	path := writeIdentityRegionWithAliases(t, []testIlk{
		{id: ana, kind: 0, name: "Ana Pérez", active: true},
		{id: pedro, kind: 0, name: "Pedro", active: true},
	}, []testAlias{
		{old: wroteFirst, stays: ana},
		{old: taken, stays: pedro, inactive: true},
		{old: wroteLater, stays: ana},
	})

	for _, name := range []uuid.UUID{ana, wroteFirst, wroteLater} {
		// The id as a node may hold it: spaces around it, its uuid in upper case.
		if got, err := canonicalIlkAt(path, " ilk:"+strings.ToUpper(name.String())+" "); err != nil || got != ilk(ana) {
			t.Fatalf("canonical of %s: %q %v, want %q", name, got, err, ilk(ana))
		}
		if facts, ok, err := lookupIlkAt(path, ilk(name)); err != nil || !ok || facts.Name != "Ana Pérez" {
			t.Fatalf("lookup of %s: %+v %v %v", name, facts, ok, err)
		}
		for _, other := range []uuid.UUID{ana, wroteFirst, wroteLater} {
			if same, err := samePersonAt(path, ilk(name), ilk(other)); err != nil || !same {
				t.Fatalf("%s and %s are one person: %v %v", name, other, same, err)
			}
		}
		if same, err := samePersonAt(path, ilk(name), ilk(pedro)); err != nil || same {
			t.Fatalf("%s and pedro are two people: %v %v", name, same, err)
		}
	}
	// An inactive slot is no alias, and an id nothing knows answers itself.
	for _, alone := range []uuid.UUID{taken, pedro, uuid.New()} {
		if got, err := canonicalIlkAt(path, ilk(alone)); err != nil || got != ilk(alone) {
			t.Fatalf("canonical of %s: %q %v", alone, got, err)
		}
	}
	if same, err := samePersonAt(path, ilk(taken), ilk(pedro)); err != nil || same {
		t.Fatalf("an inactive slot joins nobody: %v %v", same, err)
	}
	// A text that is no ILK id is nobody, and stays as it came: a bare uuid and another prefix too.
	for _, text := range []string{"not-an-ilk", ana.String(), "ILK:" + ana.String(), "ich:" + ana.String()} {
		if got, err := canonicalIlkAt(path, " "+text+" "); err != nil || got != text {
			t.Fatalf("no ILK id %q: %q %v", text, got, err)
		}
		if same, err := samePersonAt(path, text, text); err != nil || same {
			t.Fatalf("no ILK id %q is nobody: %v %v", text, same, err)
		}
	}
	if same, err := samePersonAt(path, "", ""); err != nil || same {
		t.Fatalf("no ILK id is nobody: %v %v", same, err)
	}
	// No region: an id is itself alone.
	none := filepath.Join(t.TempDir(), "none")
	if got, err := canonicalIlkAt(none, ilk(wroteFirst)); err != nil || got != ilk(wroteFirst) {
		t.Fatalf("no region: %q %v", got, err)
	}
	if same, err := samePersonAt(none, ilk(wroteFirst), ilk(wroteFirst)); err != nil || !same {
		t.Fatalf("no region, one id: %v %v", same, err)
	}
	if same, err := samePersonAt(none, ilk(wroteFirst), ilk(ana)); err != nil || same {
		t.Fatalf("no region, two ids: %v %v", same, err)
	}
}
