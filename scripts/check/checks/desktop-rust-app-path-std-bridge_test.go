package checks

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// runAppPathStdBridgeOn writes the supplied files (repo-root-relative, or under the app's
// `src/`) plus an optional `stdJoin` budget into a temp repo and runs the check, as a local run.
func runAppPathStdBridgeOn(t *testing.T, files map[string]string, joins map[string]int) (CheckResult, string, error) {
	t.Helper()
	var list *appPathStdBridgeAllowlist
	if joins != nil {
		list = &appPathStdBridgeAllowlist{Comment: "test", StdJoin: joins}
	}
	return runAppPathStdBridgeWith(t, files, list)
}

// runAppPathStdBridgeWith is [runAppPathStdBridgeOn] with a whole allowlist.
func runAppPathStdBridgeWith(t *testing.T, files map[string]string, list *appPathStdBridgeAllowlist) (CheckResult, string, error) {
	t.Helper()
	root := t.TempDir()
	seedAppFixtureWorkspace(t, root)
	srcDir := filepath.Join(root, "apps", "desktop", "src-tauri", "src")
	for rel, body := range files {
		full := filepath.Join(srcDir, rel)
		if strings.HasPrefix(rel, "crates/") {
			full = filepath.Join(root, rel)
		}
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatalf("mkdir: %v", err)
		}
		if err := os.WriteFile(full, []byte(body), 0o644); err != nil {
			t.Fatalf("write: %v", err)
		}
	}
	allowlistPath := filepath.Join(root, appPathStdBridgeAllowlistRelPath)
	if list != nil {
		if err := os.MkdirAll(filepath.Dir(allowlistPath), 0o755); err != nil {
			t.Fatalf("mkdir: %v", err)
		}
		if err := writeJSONAllowlist(allowlistPath, *list); err != nil {
			t.Fatalf("write allowlist: %v", err)
		}
	}
	res, err := RunAppPathStdBridge(&CheckContext{RootDir: root})
	written, _ := os.ReadFile(allowlistPath)
	return res, string(written), err
}

func TestAppPathStdBridge_SkipsCommentsAndTheModuleItself(t *testing.T) {
	res, _, err := runAppPathStdBridgeOn(t, map[string]string{
		"volume/x.rs":                      "// `Path::new(&entry.path)` is the banned shape\n",
		"crates/cmdr-fs/src/app_path/x.rs": "fn f(entry: &FileEntry) { let p = Path::new(&entry.path); }\n",
	}, nil)
	if err != nil || res.Code != ResultSuccess {
		t.Fatalf("expected success, got %v / %+v", err, res)
	}
}

func TestAppPathStdBridge_FlagsAppTextTurnedIntoAStdPath(t *testing.T) {
	for name, body := range map[string]string{
		"path":        "fn f(entry: &FileEntry) { let p = Path::new(&entry.path); }\n",
		"name":        "fn f(e: &FileEntry) { let p = PathBuf::from(e.name.clone()); }\n",
		"as_str":      "fn f(p: &AppPath) { let q = Path::new(p.as_str()); }\n",
		"child_name":  "fn f(entry: &FileEntry) { let n = ChildName::new(&entry.name)?; }\n",
		"wire_deref":  "fn f(p: &AppPathBuf) { let q = Path::new(&*p.wire()); }\n",
		"wire_owned":  "fn f(p: &AppPathBuf) { let q = PathBuf::from(p.wire().into_owned()); }\n",
		"to_text":     "fn f(entry: &Entry) -> R { let q = PathBuf::from(entry.path.to_text()?); }\n",
		"wire_as_ref": "fn f(name: &AppNameBuf) { let q = OsStr::new(name.wire().as_ref()); }\n",
		"wire_unwrap": "fn f(p: &AppPathBuf) { let q = OsString::from(p.to_text().unwrap()); }\n",
	} {
		t.Run(name, func(t *testing.T) {
			_, _, err := runAppPathStdBridgeOn(t, map[string]string{"volume/x.rs": body}, nil)
			if err == nil || !strings.Contains(err.Error(), "turning app text into a std path") {
				t.Fatalf("expected the site flagged, got %v", err)
			}
		})
	}
}

func TestAppPathStdBridge_TheTextExitsAloneAndNativeConstructionPass(t *testing.T) {
	for name, body := range map[string]string{
		"native":        "fn f(native: PathBuf) { let q = PathBuf::from(native); }\n",
		"wire_alone":    "fn f(p: &AppPathBuf) { let s = p.wire().into_owned(); }\n",
		"to_text_alone": "fn f(p: &AppPathBuf) { let s = p.to_text()?; }\n",
	} {
		t.Run(name, func(t *testing.T) {
			res, _, err := runAppPathStdBridgeOn(t, map[string]string{"volume/x.rs": body}, nil)
			if err != nil || res.Code != ResultSuccess {
				t.Fatalf("expected success, got %v / %+v", err, res)
			}
		})
	}
}

func TestAppPathStdBridge_FlagsBarePathTextTurnedIntoAStdPath(t *testing.T) {
	for name, body := range map[string]string{
		"pathbuf_from": "fn rename(path: String) { let p = PathBuf::from(&path); }\n",
		"path_new":     "fn f(dest_dir: &str) { let p = Path::new(&dest_dir); }\n",
		"map":          "fn f(paths: Vec<String>) { let v: Vec<_> = paths.into_iter().map(PathBuf::from).collect(); }\n",
	} {
		t.Run(name, func(t *testing.T) {
			_, _, err := runAppPathStdBridgeOn(t, map[string]string{"commands/x.rs": body}, nil)
			if err == nil || !strings.Contains(err.Error(), "handing path text to a std path constructor") {
				t.Fatalf("expected the site flagged, got %v", err)
			}
		})
	}
}

// OS text into an app-spelling door is refused outright, tests included.
func TestAppPathStdBridge_RefusesOsTextIntoAnAppSpellingDoor(t *testing.T) {
	for name, body := range map[string]string{
		"name":   "fn f(n: &OsStr) { let a = AppName::from_app_spelling(n.to_str()?)?; }\n",
		"path":   "fn f(p: &Path) { let a = AppPath::from_normalized(&p.to_string_lossy())?; }\n",
		"wire":   "fn f(p: &Path) { let a = AppPathBuf::from_wire(&p.display().to_string())?; }\n",
		"a_test": "fn t(p: &Path) { AppPathBuf::parse(p.to_str().unwrap(), PathFlavor::HOST).unwrap(); }\n",
	} {
		t.Run(name, func(t *testing.T) {
			_, _, err := runAppPathStdBridgeOn(t, map[string]string{"volume/x_test.rs": body}, nil)
			if err == nil || !strings.Contains(err.Error(), "hand OS text") {
				t.Fatalf("expected the hop refused, got %v", err)
			}
		})
	}
}

// An xattr key or an upstream API's `OsStr` name isn't a path: `allowed-native-text` takes the
// line off the two text bans, on the line or the one above, and only there.
func TestAppPathStdBridge_ANativeTextDirectiveExcusesItsLineOnly(t *testing.T) {
	empty := &appPathStdBridgeAllowlist{}
	for name, body := range map[string]string{
		"above":    "fn f(name: &str) {\n    // allowed-native-text: an xattr key, not a path\n    let k = OsString::from(name);\n}\n",
		"trailing": "fn f(name: &str) { let k = OsString::from(name); } // allowed-native-text: an xattr key\n",
		"app_text": "fn f(e: &FileEntry) {\n    // allowed-native-text: a local-only record\n    let p = PathBuf::from(&e.path);\n}\n",
	} {
		t.Run(name, func(t *testing.T) {
			res, _, err := runAppPathStdBridgeWith(t, map[string]string{"volume/x.rs": body}, empty)
			if err != nil || res.Code != ResultSuccess {
				t.Fatalf("an excused site passes, got %v / %+v", err, res)
			}
		})
	}
	twoLines := "fn f(name: &str) {\n    // allowed-native-text: an xattr key\n    let k = OsString::from(name);\n    let p = PathBuf::from(&path);\n}\n"
	if _, _, err := runAppPathStdBridgeWith(t, map[string]string{"volume/x.rs": twoLines}, empty); err == nil ||
		!strings.Contains(err.Error(), "volume/x.rs:4") {
		t.Fatalf("the directive excuses only the line below it, got %v", err)
	}
}

func TestAppPathStdBridge_AnUnusedNativeTextDirectiveIsStale(t *testing.T) {
	body := "fn f() {\n    // allowed-native-text: nothing here\n    let n = 1;\n}\n"
	_, _, err := runAppPathStdBridgeWith(t, map[string]string{"volume/x.rs": body}, &appPathStdBridgeAllowlist{})
	if err == nil || !strings.Contains(err.Error(), "unused `// allowed-native-text:`") {
		t.Fatalf("expected the orphan reported, got %v", err)
	}
}
