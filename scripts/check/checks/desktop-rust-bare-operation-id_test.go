package checks

import (
	"path/filepath"
	"strings"
	"testing"
)

// runBareOperationIDOn writes the files (under the app's `src/`) into a temp repo and runs the check.
func runBareOperationIDOn(t *testing.T, files map[string]string) (CheckResult, error) {
	t.Helper()
	root := t.TempDir()
	seedAppFixtureWorkspace(t, root)
	for rel, body := range files {
		mustWrite(t, filepath.Join(root, "apps", "desktop", "src-tauri", "src", rel), body)
	}
	return RunBareOperationID(&CheckContext{RootDir: root})
}

func TestBareOperationID_FlagsAnIDDeclaredAsText(t *testing.T) {
	for name, body := range map[string]string{
		"param":         "fn f(op_id: &str) {}\n",
		"long_name":     "fn f(operation_id: String) {}\n",
		"listing":       "fn f(listing_id: &str) {}\n",
		"lifetime":      "struct S<'a> {\n    op_id: &'a str,\n}\n",
		"optional":      "struct S {\n    operation_id: Option<String>,\n}\n",
		"prefixed":      "struct S {\n    inverse_op_id: String,\n}\n",
		"plain_derive":  "#[derive(Debug, Clone)]\nstruct S {\n    op_id: String,\n}\n",
		"after_wire":    "#[derive(Serialize)]\nstruct W {\n    op_id: String,\n}\nstruct S {\n    op_id: String,\n}\n",
		"command_body":  "#[tauri::command]\nfn f(op_id: OperationId) {\n    let op_id: String = op_id.to_string();\n}\n",
		"after_a_test":  "#[cfg(test)]\nfn t() {}\nfn f(op_id: &str) {}\n",
		"wrapped_param": "fn f(\n    a: u8,\n    op_id: &str,\n) {}\n",
		"volume":        "fn f(volume_id: &str) {}\n",
		"volume_field":  "struct S {\n    source_volume_id: Option<String>,\n}\n",
		"volume_short":  "fn f(vid: String) {}\n",
		"volume_let":    "fn f() {\n    let volume_id: String = g();\n}\n",
		"volume_ref":    "fn f(volume_id: Option<&String>) {}\n",
		"volume_slice":  "fn f(volume_ids: &[String]) {}\n",
		"volume_vec":    "struct S {\n    volume_ids: Vec<String>,\n}\n",
		"volume_set":    "fn f(volume_ids: &HashSet<String>) {}\n",
		"volume_into":   "fn f(volume_id: impl Into<String>) {}\n",
		"os_or_test":    "#[cfg(any(test, target_os = \"macos\"))]\nfn f(volume_id: &str) {}\n",
	} {
		t.Run(name, func(t *testing.T) {
			_, err := runBareOperationIDOn(t, map[string]string{"x.rs": body})
			if err == nil || !strings.Contains(err.Error(), "found 1 bare id") {
				t.Fatalf("expected one site flagged, got %v", err)
			}
		})
	}
}

func TestBareOperationID_LetsTheWireTestsAndTypedIDsPass(t *testing.T) {
	for name, files := range map[string]map[string]string{
		"typed":        {"x.rs": "fn f(op_id: &OperationId, listing_id: ListingId, volume_id: &VolumeId, vid: Option<VolumeId>) {}\n"},
		"reader":       {"x.rs": "fn f(volume_id: &(impl Borrow<str> + ?Sized)) {}\n"},
		"volume_door":  {"x.rs": "#[tauri::command]\nfn f(volume_id: String) {\n    let volume_id = VolumeId::from_wire(volume_id);\n}\n"},
		"mint":         {"x.rs": "fn f(volume_id: impl Fn(&str) -> VolumeId) {}\n"},
		"serde_struct": {"x.rs": "#[derive(Debug, Serialize, specta::Type)]\n#[serde(rename_all = \"camelCase\")]\npub struct S {\n    /// It's text.\n    pub op_id: String,\n}\n"},
		"wire_variant": {"x.rs": "#[derive(Deserialize)]\nenum E {\n    A,\n    Gone { listing_id: String },\n}\n"},
		"command":      {"x.rs": "#[tauri::command]\n#[specta::specta]\npub async fn f(\n    operation_id: String,\n) -> bool {\n    true\n}\n"},
		"test_mod":     {"x.rs": "#[cfg(test)]\nmod tests {\n    fn f(op_id: &str) {}\n}\n"},
		"test_kit":     {"x.rs": "#[cfg(any(test, feature = \"testing\"))]\nmod kit {\n    fn f(volume_id: &str) {}\n}\n"},
		"test_file":    {"x_tests.rs": "fn f(op_id: &str) {}\n"},
		"comment":      {"x.rs": "// fn f(op_id: &str) {}\n"},
		"other_id":     {"x.rs": "fn f(drop_id: &str, device_id: String) {}\n"},
		"literal":      {"x.rs": "fn f() -> W {\n    W { op_id: String::new() }\n}\n"},
	} {
		t.Run(name, func(t *testing.T) {
			res, err := runBareOperationIDOn(t, files)
			if err != nil || res.Code != ResultSuccess {
				t.Fatalf("expected success, got %v / %+v", err, res)
			}
		})
	}
}
