package checks

import (
	"slices"
	"strings"
)

// A branch-scoped local run documents the crates the branch can affect: the ones it
// changed plus everything that depends on them, since a dependent's doc link can name
// an item the branch renamed or removed. That's the Rust test scope's own closure
// (`rust-test-scope.go`), and its valves (`Cargo.toml`, `Cargo.lock`, the toolchain,
// the runner with the lint list in it) mean every crate here too.

// rustdocScope is which crates this run documents. CI covers every crate, although its
// Rust test lanes set the same variable.
func rustdocScope(ctx *CheckContext) (RustTestScope, error) {
	if ctx.CI {
		return RustTestScope{}, nil
	}
	return rustTestScopeFromEnv(ctx.RootDir)
}

// scopedRustdocArgs is `rustdocArgs` narrowed to the scope, or ok=false when a narrowed
// build can't ask the full one's question, and every crate has to run.
//
// ❗ Leaving a crate out of `-p` also drops it from `--all-features`, so a link to one
// of its `testing` items would stop resolving, and cargo would build it, and all that
// depends on it, a second time. So each dependency left out gets its features by name
// (`--features cmdr-fs/testing`), which makes the narrowed build a strict subset of the
// full one (`DETAILS.md` § "Rustdoc in a branch-scoped run").
func scopedRustdocArgs(members []WorkspaceMember, targetOS string, scope RustTestScope, graph rustCrateGraph) (args []string, documented int, ok bool) {
	if !scope.Narrowed {
		return nil, 0, false
	}
	var selected []WorkspaceMember
	names := map[string]bool{}
	for _, m := range members {
		if !scope.includes(m.Name) || m.Kind == KindVendored || !m.BuildsOn(targetOS) {
			continue
		}
		if _, known := graph.dirs[m.Name]; !known {
			return nil, 0, false
		}
		selected = append(selected, m)
		names[m.Name] = true
	}
	// The app pulls in nearly every third-party crate, so without it their features
	// come out different and cargo rebuilds them.
	if !names[appPackage] {
		return nil, 0, false
	}
	features, ok := undocumentedFeatures(names, graph)
	if !ok {
		return nil, 0, false
	}
	args, documented = rustdocArgs(selected, targetOS)
	if len(features) > 0 {
		args = append(args, "--features", strings.Join(features, ","))
	}
	return args, documented, true
}

// undocumentedFeatures lists every feature of the members that get built for the
// selected ones without being documented, as `member/feature`. ok is false when one of
// them has features and no selected crate depends on it directly: cargo takes
// `member/feature` through a selected crate's own dependency only.
func undocumentedFeatures(selected map[string]bool, graph rustCrateGraph) (features []string, ok bool) {
	requestable, seen := map[string]bool{}, map[string]bool{}
	var queue []string
	for name := range selected {
		seen[name] = true
		queue = append(queue, name)
	}
	for len(queue) > 0 {
		name := queue[0]
		queue = queue[1:]
		for _, dep := range graph.docDeps[name] {
			if selected[name] && !dep.renamed {
				requestable[dep.name] = true
			}
			if !seen[dep.name] {
				seen[dep.name] = true
				queue = append(queue, dep.name)
			}
		}
	}
	for name := range seen {
		if selected[name] {
			continue
		}
		if len(graph.features[name]) > 0 && !requestable[name] {
			return nil, false
		}
		for _, f := range graph.features[name] {
			features = append(features, name+"/"+f)
		}
	}
	slices.Sort(features)
	return features, true
}
