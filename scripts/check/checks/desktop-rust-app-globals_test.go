package checks

import (
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

// runAppGlobalsOn runs the check on a fixture app of modules a to d with the given files and
// accepted counts, and returns the list as the run left it.
func runAppGlobalsOn(t *testing.T, files map[string]string, accepted appGlobalsAllowlist, ci bool) (appGlobalsAllowlist, CheckResult, error) {
	t.Helper()
	root := t.TempDir()
	seedAppFixtureWorkspace(t, root)
	for rel, body := range withFourModules(files) {
		mustWrite(t, filepath.Join(root, modulePairsFixtureSrc, rel), body)
	}
	seeded, err := json.Marshal(accepted)
	if err != nil {
		t.Fatal(err)
	}
	mustWrite(t, filepath.Join(root, appGlobalsAllowlistRelPath), string(seeded))
	res, err := RunAppGlobals(&CheckContext{RootDir: root, CI: ci})

	data, readErr := os.ReadFile(filepath.Join(root, appGlobalsAllowlistRelPath))
	if readErr != nil {
		t.Fatal(readErr)
	}
	var left appGlobalsAllowlist
	if jsonErr := json.Unmarshal(data, &left); jsonErr != nil {
		t.Fatal(jsonErr)
	}
	return left, res, err
}

// appGlobalSitesOf scans a fixture app and returns its globals' keys and its calls as
// `module:getter`, both in file order.
func appGlobalSitesOf(t *testing.T, files map[string]string) (globals, calls []string) {
	t.Helper()
	root := t.TempDir()
	seedAppFixtureWorkspace(t, root)
	for rel, body := range withFourModules(files) {
		mustWrite(t, filepath.Join(root, modulePairsFixtureSrc, rel), body)
	}
	g, c, _, err := scanAppGlobals(root, filepath.Join(root, modulePairsFixtureSrc))
	if err != nil {
		t.Fatal(err)
	}
	for _, s := range g {
		globals = append(globals, s.key)
	}
	for _, s := range c {
		calls = append(calls, s.module+":"+s.key)
	}
	return globals, calls
}

func TestAppGlobals_CountsWhatChangesOrIsSetAtLaunch(t *testing.T) {
	for _, body := range []string{
		"static X: Mutex<Vec<u8>> = Mutex::new(Vec::new());",
		"pub(crate) static X: std::sync::RwLock<u8> = RwLock::new(0);",
		"static X: AtomicBool = AtomicBool::new(false);",
		"static X: LazyLock<Mutex<HashMap<String, u8>>> = LazyLock::new(Default::default);",
		"static X: OnceLock<AppHandle> = OnceLock::new();",
		"static X: LazyLock<VolumeManager> = LazyLock::new(VolumeManager::new);",
		"static X: Stash = Stash::new();",
		"static X: [AtomicU8; 4] = [const { AtomicU8::new(0) }; 4];",
		"static X: LazyLock<Box<dyn Store>> = LazyLock::new(open);",
		"static mut X: u8 = 0;",
		"thread_local! {\n    static X: Cell<bool> = const { Cell::new(false) };\n}",
		"tokio::task_local! {\n    static X: RefCell<u8>;\n}",
		"fn f() -> u8 {\n    static X: AtomicU8 = AtomicU8::new(0);\n    X.load(Relaxed)\n}",
		// Handed its value by somebody, so what it holds depends on who came first.
		"static X: OnceLock<PathBuf> = OnceLock::new();\nfn install(p: PathBuf) { let _ = X.set(p); }",
	} {
		if globals, _ := appGlobalSitesOf(t, map[string]string{"a.rs": body}); !slices.Equal(globals, []string{"a::X"}) {
			t.Errorf("globals = %v, want a::X, for:\n%s", globals, body)
		}
	}
}

func TestAppGlobals_LeavesOutTablesPatternsAndTestCode(t *testing.T) {
	for _, body := range []string{
		"static X: &[(&str, Rule)] = &[(\"a\", Rule::A)];",
		"static X: [u8; 4] = [0; 4];",
		"static X: &str = \"Mutex\";",
		"static X: LazyLock<Regex> = LazyLock::new(|| Regex::new(\"a\").unwrap());",
		"static X: OnceLock<regex::Regex> = OnceLock::new();\nfn re() -> &'static Regex { X.get_or_init(build) }",
		"static X: LazyLock<HashMap<u8, Vec<Rule>>> = LazyLock::new(table);",
		"extern \"C\" {\n    static X: CFStringRef;\n}",
		"fn f(x: &'static Mutex<u8>) {}",
		"// static X: Mutex<u8> = Mutex::new(0);",
		"#[cfg(test)]\nstatic X: Mutex<u8> = Mutex::new(0);",
		"#[cfg(test)]\nmod tests {\n    static X: Mutex<u8> = Mutex::new(0);\n}",
	} {
		if globals, _ := appGlobalSitesOf(t, map[string]string{"a.rs": body}); len(globals) > 0 {
			t.Errorf("globals = %v, want none, for:\n%s", globals, body)
		}
	}
}

// getterFiles is a fixture app that has the listing engine's module beside a to d.
func getterFiles(a string) map[string]string {
	return map[string]string{
		"lib.rs":          fourModules + "mod listing_host;\nmod commands;\nmod host_wiring;\n",
		"listing_host.rs": "pub fn listings() -> &'static Listings { todo!() }",
		"commands.rs":     "", "host_wiring.rs": "",
		"a.rs": a,
	}
}

func TestAppGlobals_FindsEverySpellingOfACall(t *testing.T) {
	for _, body := range []string{
		"fn f() { crate::listing_host::listings().get(); }",
		"use crate::listing_host::listings;\nfn f() { listings().get(); }",
		"use crate::{b::X, listing_host::{self, listings}};\nfn f() { listings().get(); }",
		"use crate::listing_host::listings as engine;\nfn f() { engine().get(); }",
		"use crate::listing_host;\nfn f() { listing_host::listings().get(); }",
		"use crate::listing_host as host;\nfn f() { host::listings().get(); }",
		"use crate::listing_host::*;\nfn f() { listings().get(); }",
		"use super::listing_host::listings;\nfn f() { listings().get(); }",
		"fn f() -> Deps { Deps { listings: crate::listing_host::listings } }",
		"fn f() {\n    use crate::listing_host::listings;\n    listings()\n        .get();\n}",
	} {
		if _, calls := appGlobalSitesOf(t, getterFiles(body)); !slices.Equal(calls, []string{"a:listings"}) {
			t.Errorf("calls = %v, want one, for:\n%s", calls, body)
		}
	}
}

func TestAppGlobals_ANameAloneIsNoCall(t *testing.T) {
	for _, body := range []string{
		"use crate::listing_host::listings;",
		"fn f(host: &VolumeHost) { host.listings().get(); }",
		"fn listings() {}\nfn f() { listings(); }",
		"use cmdr_listing::listings;\nfn f() { listings(); }",
		"use crate::listing_host::listings;\nfn f(d: Deps) { let listings = d.listings; }",
		"use crate::listing_host::listings;\n#[cfg(test)]\nmod tests {\n    fn t() { super::listings(); }\n}",
	} {
		if _, calls := appGlobalSitesOf(t, getterFiles(body)); len(calls) > 0 {
			t.Errorf("calls = %v, want none, for:\n%s", calls, body)
		}
	}
}

// A command or the launch wiring fetches the shared objects and hands them on. A global of its own
// counts as anywhere.
func TestAppGlobals_CallsAtTheEdgeAreFreeAndGlobalsArent(t *testing.T) {
	files := getterFiles("")
	files["commands.rs"] = "fn f() { crate::listing_host::listings(); }\nstatic X: AtomicU8 = AtomicU8::new(0);"
	files["host_wiring.rs"] = "fn f() { crate::listing_host::listings(); }"
	globals, calls := appGlobalSitesOf(t, files)
	if len(calls) > 0 || !slices.Equal(globals, []string{"commands::X"}) {
		t.Errorf("globals = %v, calls = %v", globals, calls)
	}
}

func TestAppGlobals_ANewGlobalOrCallFailsAndNamesEverySite(t *testing.T) {
	files := getterFiles("static OLD: AtomicU8 = AtomicU8::new(0);\nstatic NEW: AtomicU8 = AtomicU8::new(0);\n" +
		"fn f() { crate::listing_host::listings(); }")
	accepted := appGlobalsAllowlist{Modules: map[string]appGlobalCounts{"a": {Globals: 1}}}
	for _, ci := range []bool{false, true} {
		left, _, err := runAppGlobalsOn(t, files, accepted, ci)
		if err == nil {
			t.Fatalf("ci=%v: a new global and a new call passed", ci)
		}
		for _, want := range []string{
			"2 globals, 1 accepted", "a.rs:1  a::OLD", "a.rs:2  a::NEW",
			"1 call to the shared getters, 0 accepted", "a.rs:3  listings",
			"§ \"Shared state\"", "needs David's OK",
		} {
			if !strings.Contains(err.Error(), want) {
				t.Errorf("ci=%v: no %q in:\n%v", ci, want, err)
			}
		}
		if left.Modules["a"].Globals != 1 {
			t.Errorf("ci=%v: a failing run changed the list: %v", ci, left.Modules)
		}
	}
}

func TestAppGlobals_AnotherModulesRoomDoesntHelp(t *testing.T) {
	files := map[string]string{"a.rs": "static X: AtomicU8 = AtomicU8::new(0);"}
	accepted := appGlobalsAllowlist{Modules: map[string]appGlobalCounts{"b": {Globals: 5}}}
	left, _, err := runAppGlobalsOn(t, files, accepted, false)
	if err == nil {
		t.Fatal("a took b's room")
	}
	// It may as well be b's code under a new name, so the message says how to follow a move.
	for _, want := range []string{"Nothing is left to count in `b`", "The totals didn't grow"} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("no %q in:\n%v", want, err)
		}
	}
	if left.Modules["b"].Globals != 5 {
		t.Errorf("the entry to move is gone: %v", left.Modules)
	}
}

func TestAppGlobals_AMovedExemptGlobalIsNamed(t *testing.T) {
	files := map[string]string{"a.rs": "static NEXT: AtomicU64 = AtomicU64::new(0);"}
	accepted := appGlobalsAllowlist{Exempt: map[string]string{"b::NEXT": "an id counter"}}
	left, _, err := runAppGlobalsOn(t, files, accepted, false)
	if err == nil {
		t.Fatal("an exempt global kept its entry under another module")
	}
	for _, want := range []string{"No global is at the exempt `b::NEXT`", "The totals didn't grow"} {
		if !strings.Contains(err.Error(), want) {
			t.Errorf("no %q in:\n%v", want, err)
		}
	}
	if len(left.Exempt) != 1 {
		t.Errorf("the entry to rename is gone: %v", left.Exempt)
	}
}

func TestAppGlobals_TheListOnlyShrinks(t *testing.T) {
	files := map[string]string{"a.rs": "static X: AtomicU8 = AtomicU8::new(0);"}
	accepted := appGlobalsAllowlist{
		Modules: map[string]appGlobalCounts{"a": {Globals: 3, Calls: 2}, "b": {Calls: 1}},
		Exempt:  map[string]string{"c::GONE": "an id counter"},
	}
	left, res, err := runAppGlobalsOn(t, files, accepted, true)
	if err != nil || len(left.Modules) != 2 || !strings.Contains(res.Message, "3 stale entries") {
		t.Errorf("CI: left %v, message %q, err %v", left, res.Message, err)
	}
	left, _, err = runAppGlobalsOn(t, files, accepted, false)
	if err != nil || len(left.Modules) != 1 || left.Modules["a"] != (appGlobalCounts{Globals: 1}) || len(left.Exempt) != 0 {
		t.Errorf("local: left %v, err %v", left, err)
	}
}

func TestAppGlobals_AnExemptGlobalIsNamedAndSaysWhy(t *testing.T) {
	one := "fn f() {\n    static NEXT: AtomicU64 = AtomicU64::new(0);\n}\n"
	exempt := appGlobalsAllowlist{Exempt: map[string]string{"a::NEXT": "an id counter"}}
	if _, _, err := runAppGlobalsOn(t, map[string]string{"a.rs": one}, exempt, true); err != nil {
		t.Errorf("an exempt global failed: %v", err)
	}
	// A second one of that name in the same file isn't the one the entry is about.
	if _, _, err := runAppGlobalsOn(t, map[string]string{"a.rs": one + one}, exempt, true); err == nil {
		t.Error("one entry covered two globals")
	}
	exempt.Exempt["a::NEXT"] = " "
	if _, _, err := runAppGlobalsOn(t, map[string]string{"a.rs": one}, exempt, true); err == nil {
		t.Error("an entry without a reason passed")
	}
}
