package checks

import (
	"path/filepath"
	"regexp"
	"slices"
	"strings"
)

// What `app-globals` counts, read from the masked source of the app crate's production files
// (`walkRustModuleTree`, so a file counts for the module that declares it, on every OS's arm).
// `DETAILS.md` § "App globals" has the decisions and the blind spots.

// appGlobalGetter is a function that hands out one of the app's big shared objects.
type appGlobalGetter struct{ module, name string }

// appGlobalGetters are the functions whose calls count.
var appGlobalGetters = []appGlobalGetter{
	{"volume_registry", "get_volume_manager"},
	{"index_host", "index"},
	{"listing_host", "listings"},
	{"operations_host", "operations"},
	{"volume_host", "host"},
}

// appGlobalEdgeModules are where the app meets the outside: a command or the launch wiring fetches
// the shared objects and hands them on, so calls there don't count. Globals there do.
var appGlobalEdgeModules = []string{"commands", "host_wiring"}

// appGlobalSite is one counted global or call. key names a global by its module path
// (`crash_reporter::contain::CONTAINED`); a call has the function's name there.
type appGlobalSite struct {
	module  string
	relPath string
	line    int
	key     string
	what    string
}

// appGlobalSites returns one file's globals and its calls to the getters, in source order.
func (f *rustModuleFile) appGlobalSites(rootDir string) (globals, calls []appGlobalSite) {
	lineStarts := lineStartOffsets(f.source)
	site := func(at int, name, what string) appGlobalSite {
		modPath := f.modPathAt(at)
		module, key := "lib.rs", name
		if len(modPath) > 0 {
			module, key = modPath[0], strings.Join(modPath, "::")+"::"+name
		}
		return appGlobalSite{
			module: module, relPath: f.relPath(rootDir), line: lineForOffset(lineStarts, at), key: key, what: what,
		}
	}
	for _, s := range rustStatics(f.masked) {
		if !inRegions(f.testSpans, s.start) && !s.isFixed(f.masked) {
			globals = append(globals, site(s.start, s.name, s.typ))
		}
	}
	for _, c := range f.getterCalls() {
		s := site(c.offset, c.name, c.name+"()")
		if !slices.Contains(appGlobalEdgeModules, s.module) {
			s.key = c.name
			calls = append(calls, s)
		}
	}
	return globals, calls
}

// ── Globals ──────────────────────────────────────────────────────────

// rustStatic is one `static NAME: TYPE = …;`, a thread-local or task-local one included.
type rustStatic struct {
	start   int
	name    string
	typ     string
	mutable bool
}

// rustStatics finds every `static` item with a value of ours. An `extern` block's declarations
// belong to a system library and have none.
func rustStatics(masked string) []rustStatic {
	var taskLocals [][2]int
	for at := range rustWords(masked, "task_local") {
		if open := skipPast(masked, at, '{') - 1; open < len(masked) {
			taskLocals = append(taskLocals, [2]int{at, matchBrace(masked, open)})
		}
	}
	var out []rustStatic
	for at := range rustWords(masked, "static") {
		if at > 0 && masked[at-1] == '\'' {
			continue // the `'static` lifetime
		}
		s := rustStatic{start: at}
		name, end := rustIdentAfter(masked, at+len("static"))
		if name == "mut" {
			s.mutable = true
			name, end = rustIdentAfter(masked, end)
		}
		colon := skipRustSpace(masked, end)
		if name == "" || colon >= len(masked) || masked[colon] != ':' {
			continue
		}
		stop := endOfRustType(masked, colon+1)
		if stop >= len(masked) || masked[stop] != '=' && !inRegions(taskLocals, at) {
			continue
		}
		s.name, s.typ = name, strings.Join(strings.Fields(masked[colon+1:stop]), " ")
		out = append(out, s)
	}
	return out
}

// endOfRustType returns the offset of the `=` or `;` after a type, past any inside its brackets
// (`[u8; 4]`, `dyn Iterator<Item = u8>`).
func endOfRustType(masked string, at int) int {
	depth := 0
	for i := at; i < len(masked); i++ {
		switch masked[i] {
		case '(', '[', '{':
			depth++
		case ')', ']', '}':
			depth--
		case '<', '>':
			depth += angleStep(masked, i)
		case '=', ';':
			if depth == 0 {
				return i
			}
		}
	}
	return len(masked)
}

var (
	// rustTypePath is one path in a type, `std::sync::Mutex`.
	rustTypePath = regexp.MustCompile(`[A-Za-z_][A-Za-z0-9_]*(?:\s*::\s*[A-Za-z_][A-Za-z0-9_]*)*`)
	// changingRustType matches the types whose content changes behind a shared reference.
	changingRustType = regexp.MustCompile(`^(?:Atomic\w*|\w*Mutex|\w*RwLock|\w*Cell|Once|OnceLock|LazyLock|Lazy|Condvar|Notify|Semaphore|\w*Sender|\w*Receiver)$`)
	// plainRustType matches the types that only hold a value: text, numbers, collections, and
	// compiled patterns.
	plainRustType = regexp.MustCompile(`^(?:str|String|bool|char|[iu](?:8|16|32|64|128|size)|f32|f64|Vec|VecDeque|HashMap|HashSet|BTreeMap|BTreeSet|Option|Box|Path|PathBuf|OsStr|OsString|CStr|CString|Duration|Regex|RegexSet|Glob|GlobSet|GlobMatcher|AhoCorasick)$`)
)

// isFixed reports whether the global can only ever hold one value the code itself works out: a
// table, a text, a compiled pattern. Its type holds nothing that changes, and a `OnceLock` around
// it fills itself (nobody hands it a value with `.set(…)`).
func (s rustStatic) isFixed(masked string) bool {
	if s.mutable {
		return false
	}
	typ := s.typ
	for _, wrapper := range []string{"LazyLock", "OnceLock"} {
		inner, wrapped := unwrapRustType(typ, wrapper)
		if !wrapped {
			continue
		}
		if wrapper == "OnceLock" && callsMethodOn(masked, s.name, "set") {
			return false
		}
		typ = inner
		break
	}
	for _, path := range rustTypePath.FindAllString(typ, -1) {
		// What a `dyn` holds can't be read off its name, so it counts as changing.
		if path == "dyn" || changingRustType.MatchString(lastPathSegment(path)) {
			return false
		}
	}
	// A borrowed or an array type is a table whatever it lists. Any other has to be one we know:
	// a type of ours by itself (`static STASH: Stash`) is there because it changes.
	if strings.HasPrefix(typ, "&") || strings.HasPrefix(typ, "[") || strings.HasPrefix(typ, "(") {
		return true
	}
	return plainRustType.MatchString(lastPathSegment(rustTypePath.FindString(typ)))
}

// unwrapRustType returns what `Wrapper<…>` holds.
func unwrapRustType(typ, wrapper string) (string, bool) {
	head, rest, found := strings.Cut(typ, "<")
	if !found || lastPathSegment(strings.TrimSpace(head)) != wrapper {
		return typ, false
	}
	return strings.TrimSpace(strings.TrimSuffix(strings.TrimSpace(rest), ">")), true
}

func lastPathSegment(path string) string {
	return strings.TrimSpace(path[strings.LastIndexByte(path, ':')+1:])
}

// callsMethodOn reports whether the source calls `NAME.method(`.
func callsMethodOn(masked, name, method string) bool {
	for at := range rustWords(masked, name) {
		dot := skipRustSpace(masked, at+len(name))
		if dot >= len(masked) || masked[dot] != '.' {
			continue
		}
		if called, _ := rustIdentAfter(masked, dot+1); called == method {
			return true
		}
	}
	return false
}

// ── Calls to the getters ─────────────────────────────────────────────

type getterCall struct {
	offset int
	name   string
}

// getterCalls finds where the file's production code reaches for a getter: a call by its path or
// by the name a `use` gave it, and its path handed on as a function value.
func (f *rustModuleFile) getterCalls() []getterCall {
	imports := f.rustImports()
	var out []getterCall
	for _, getter := range appGlobalGetters {
		if !strings.Contains(f.masked, getter.name) {
			continue
		}
		target := getter.module + "::" + getter.name
		names := map[string]bool{getter.name: true}
		for _, imp := range imports {
			if imp.path == target {
				names[imp.name] = true
			}
		}
		for _, name := range sortedKeys(names) {
			for at := range rustWords(f.masked, name) {
				if !inRegions(f.testSpans, at) && !imports.cover(at) && f.reaches(at, name, target, imports) {
					out = append(out, getterCall{at, getter.name})
				}
			}
		}
	}
	slices.SortFunc(out, func(a, b getterCall) int { return a.offset - b.offset })
	return out
}

// reaches reports whether the word at the offset means the target function.
func (f *rustModuleFile) reaches(at int, name, target string, imports rustImportList) bool {
	before := strings.TrimRight(f.masked[:at], " \t\r\n")
	if strings.HasSuffix(before, ".") && !strings.HasSuffix(before, "..") {
		return false // a method or a field
	}
	if head, qualified := strings.CutSuffix(before, "::"); qualified {
		start := len(head)
		for start > 0 && (isRustIdentByte(head[start-1]) || head[start-1] == ':') {
			start--
		}
		return imports.resolve(head[start:]+"::"+name, f.modPathAt(at)) == target
	}
	// By its bare name it's only ever called: a field, a parameter, or a binding can share it.
	if open := skipRustSpace(f.masked, at+len(name)); open >= len(f.masked) || f.masked[open] != '(' {
		return false
	}
	if strings.HasSuffix(before, "fn") {
		return false // its definition, or another function of that name
	}
	return imports.resolve(name, f.modPathAt(at)) == target
}

// rustImport is one name a `use` brings in, with the path it stands for from the crate root. A
// glob has the name `*` and the path of what it opens.
type rustImport struct {
	name, path string
	start, end int
}

type rustImportList []rustImport

func (f *rustModuleFile) rustImports() rustImportList {
	var out rustImportList
	for at := range rustWords(f.masked, "use") {
		text := f.masked[at+len("use"):]
		end := skipPast(text, 0, ';')
		for _, leaf := range flattenRustUse(strings.TrimSuffix(text[:end], ";")) {
			path, name, renamed := strings.Cut(leaf, " as ")
			if path = strings.TrimSuffix(path, "::self"); !renamed {
				name = lastPathSegment(path)
			}
			if name == "*" {
				path = strings.TrimSuffix(path, "::*")
			}
			out = append(out, rustImport{name, absoluteRustPath(path, f.modPathAt(at)), at, at + len("use") + end})
		}
	}
	return out
}

func (l rustImportList) cover(offset int) bool {
	return slices.ContainsFunc(l, func(i rustImport) bool { return offset >= i.start && offset < i.end })
}

// resolve returns the path from the crate root a path in module modPath stands for.
func (l rustImportList) resolve(path string, modPath []string) string {
	first, rest, nested := strings.Cut(path, "::")
	if first == "crate" || first == "super" || first == "self" {
		return absoluteRustPath(path, modPath)
	}
	for _, imp := range l {
		if imp.name == first {
			if !nested {
				return imp.path
			}
			return imp.path + "::" + rest
		}
	}
	// Not imported by name: it's from a glob over a getter's module, or from this module.
	for _, imp := range l {
		if imp.name == "*" && slices.ContainsFunc(appGlobalGetters, func(g appGlobalGetter) bool { return g.module == imp.path }) {
			return imp.path + "::" + path
		}
	}
	return strings.Join(append(slices.Clip(modPath), path), "::")
}

// absoluteRustPath turns a `crate::`, `self::`, or `super::` path in module modPath into one from
// the crate root. Any other path stays as it is.
func absoluteRustPath(path string, modPath []string) string {
	segments := strings.Split(path, "::")
	base := modPath
	switch segments[0] {
	case "crate":
		return strings.Join(segments[1:], "::")
	case "self":
		segments = segments[1:]
	case "super":
		for len(segments) > 0 && segments[0] == "super" && len(base) > 0 {
			base, segments = base[:len(base)-1], segments[1:]
		}
	default:
		return path
	}
	return strings.Join(append(slices.Clip(base), segments...), "::")
}

// flattenRustUse lists the paths a `use` tree holds, whitespace-free but for ` as `.
func flattenRustUse(tree string) []string {
	open := strings.IndexByte(tree, '{')
	if open < 0 {
		path, alias, renamed := strings.Cut(strings.Join(strings.Fields(tree), " "), " as ")
		if path = strings.ReplaceAll(path, " ", ""); path == "" {
			return nil
		}
		if renamed {
			return []string{path + " as " + alias}
		}
		return []string{path}
	}
	prefix := strings.Join(strings.Fields(tree[:open]), "")
	var out []string
	for _, member := range rustGroupMembers(tree, open) {
		for _, leaf := range flattenRustUse(member) {
			out = append(out, prefix+leaf)
		}
	}
	return out
}

// scanAppGlobals reads the whole crate under srcDir.
func scanAppGlobals(rootDir, srcDir string) (globals, calls []appGlobalSite, files int, err error) {
	tree, err := walkRustModuleTree(srcDir)
	if err != nil {
		return nil, nil, 0, err
	}
	foundGlobals, foundCalls := make([][]appGlobalSite, len(tree)), make([][]appGlobalSite, len(tree))
	inParallel(len(tree), func(i int) { foundGlobals[i], foundCalls[i] = tree[i].appGlobalSites(filepath.Clean(rootDir)) })
	return slices.Concat(foundGlobals...), slices.Concat(foundCalls...), len(tree), nil
}
