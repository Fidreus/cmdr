package checks

import (
	"slices"
	"testing"
)

func TestTestOnlyFeaturesIn(t *testing.T) {
	const app = "cmdr v0.66.0 (/repo/apps/desktop/src-tauri)|\n"
	tests := []struct {
		name string
		tree string
		want []string
	}{
		{"a release tree", app + "cmdr-fs v0.0.0 (/repo/crates/cmdr-fs)|default,mimalloc\ntokio v1.54.2|full,test-util\n", nil},
		{"a crate named like a feature", app + "testing v1.0.0|default\n", nil},
		{"a test door of ours", app + "cmdr-smb v0.0.0 (/repo/crates/cmdr-smb)|testing\n", []string{"`cmdr-smb/testing`"}},
		{"the package's own feature", "cmdr v0.66.0 (/repo/apps/desktop/src-tauri)|default,virtual-mtp\n", []string{"`cmdr/virtual-mtp`"}},
		{"a feature of ours nobody named", app + "cmdr-x v0.0.0 (/repo/crates/cmdr-x)|brand-new\n", []string{"`cmdr-x/brand-new`"}},
		{"a Windows path", app + `cmdr-x v0.0.0 (C:\repo\crates\cmdr-x)|brand-new` + "\n", []string{"`cmdr-x/brand-new`"}},
		{"a test door outside, printed twice", app + "smb2 v1.0.0|default,testing\nsmb2 v1.0.0|default,testing (*)\n", []string{"`smb2/testing`"}},
		{"only on a repeated line", app + "mtp-rs v1.0.0|virtual-device (*)\n", []string{"`mtp-rs/virtual-device`"}},
		{"other people's own features", app + "rfd v0.18.0 (/repo/vendor/rfd)|gtk3\nx v1.0.0 (https://github.com/x/x#abc)|y\nz v1.0.0 (proc-macro)|w\n", nil},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			got, err := testOnlyFeaturesIn(tt.tree, "cmdr")
			if err != nil {
				t.Fatal(err)
			}
			if !slices.Equal(got, tt.want) {
				t.Errorf("got %v, want %v", got, tt.want)
			}
		})
	}
}

func TestTestOnlyFeaturesInRefusesATreeItCannotRead(t *testing.T) {
	for _, tree := range []string{"", "cmdr v0.66.0 (/repo/apps/desktop/src-tauri)\n", "cmdr-fs v0.0.0 (/repo/crates/cmdr-fs)|\n"} {
		if got, err := testOnlyFeaturesIn(tree, "cmdr"); err == nil {
			t.Errorf("%q passed with %v", tree, got)
		}
	}
}
