package checks

import "strings"

// Reading Rust forward from a line and column: comments, literals, brace blocks, and match
// arms. For a scanner that goes line by line and only looks ahead at a hit; one that reads
// a whole file at once uses the masked copy in `rust-source.go`.

// findBraceBlock scans forward from lines[idx] at byte offset col for the next
// `{`, and returns the block's body (braces excluded, newlines preserved) plus
// the position just past its matching `}`. ok is false when the file ends first,
// which the callers read as "no handler here".
//
// Comments are blanked, not removed, so a brace or a `panic!` mentioned in prose
// neither unbalances the depth count nor reads as recorded intent, while every
// byte offset still points at the same place in the original line.
func findBraceBlock(lines []string, idx, col int) (body string, endIdx, endCol int, ok bool) {
	depth := 0
	var sb strings.Builder
	for i := idx; i < len(lines); i++ {
		line := blankLineComment(lines[i])
		start := 0
		if i == idx {
			start = col
		}
		for j := start; j < len(line); j++ {
			switch line[j] {
			case '{':
				depth++
				if depth == 1 {
					continue
				}
			case '}':
				depth--
				if depth == 0 {
					return sb.String(), i, j + 1, true
				}
			}
			if depth > 0 {
				sb.WriteByte(line[j])
			}
		}
		if depth > 0 {
			sb.WriteByte('\n')
		}
	}
	return "", 0, 0, false
}

// nextMeaningful returns the text at the next non-blank, non-comment position at
// or after lines[idx][col], with the position it was found at.
func nextMeaningful(lines []string, idx, col int) (string, int, int) {
	for i := idx; i < len(lines); i++ {
		line := blankLineComment(lines[i])
		start := 0
		if i == idx {
			start = col
		}
		if start > len(line) {
			continue
		}
		rest := line[start:]
		trimmed := strings.TrimLeft(rest, " \t")
		if strings.TrimRight(trimmed, " \t") == "" {
			continue
		}
		return trimmed, i, start + len(rest) - len(trimmed)
	}
	return "", idx, col
}

// blankLineComment replaces a line's `//` comment with spaces, leaving every
// other byte where it was so offsets stay comparable across the two scanners.
func blankLineComment(line string) string {
	at := lineCommentStart(line)
	if at < 0 {
		return line
	}
	return line[:at] + strings.Repeat(" ", len(line)-at)
}

// lineCommentStart returns the offset where a line's `//` comment begins, or -1
// when it has none. A `//` inside a string or char literal doesn't count.
func lineCommentStart(line string) int {
	for i := 0; i < len(line); i++ {
		switch {
		case line[i] == '"':
			i = skipLiteral(line, i, '"')
		case line[i] == '\'' && opensCharLiteral(line, i):
			i = skipLiteral(line, i, '\'')
		case line[i] == '/' && i+1 < len(line) && line[i+1] == '/':
			return i
		}
	}
	return -1
}

// skipLiteral returns the index of the literal's closing quote, or the line
// length when it never closes, so the caller's loop resumes past it.
func skipLiteral(line string, start int, quote byte) int {
	for i := start + 1; i < len(line); i++ {
		if line[i] == '\\' {
			i++
			continue
		}
		if line[i] == quote {
			return i
		}
	}
	return len(line)
}

// opensCharLiteral tells a char literal from a lifetime: `'a'` and `'\n'` close
// within two bytes, `&'a str` never does.
func opensCharLiteral(line string, i int) bool {
	return (i+1 < len(line) && line[i+1] == '\\') || (i+2 < len(line) && line[i+2] == '\'')
}

// matchArm is one `<pattern> => <body>` pair of a match expression.
type matchArm struct {
	pattern string
	body    string
}

// splitMatchArms breaks a match body into its arms, tracking bracket depth so a
// nested match, tuple, or struct literal doesn't end an arm early. An arm ends
// at its top-level `,`, or at the closing brace of a block-bodied arm (which
// carries no comma).
func splitMatchArms(body string) []matchArm {
	s := matchArmSplitter{body: body, arrow: -1}
	for i := 0; i < len(body); i++ {
		s.step(i)
	}
	s.finish()
	return s.arms
}

// matchArmSplitter carries splitMatchArms' cursor: the depth of the brackets
// we're nested in, where the current arm started, where its `=>` sits (-1 before
// we've seen one), and whether its body is a brace block rather than an
// expression.
type matchArmSplitter struct {
	body     string
	arms     []matchArm
	depth    int
	armStart int
	arrow    int
	blockArm bool
}

func (s *matchArmSplitter) step(i int) {
	switch s.body[i] {
	case '(', '[':
		s.depth++
	case ')', ']':
		s.depth--
	case '{':
		s.openBrace(i)
	case '}':
		s.closeBrace(i)
	case '=':
		s.arrowAt(i)
	case ',':
		s.commaAt(i)
	}
}

// openBrace opens a block-bodied arm when the brace is the first thing after the
// arrow; otherwise it's a struct literal or a nested block, and only the depth
// moves.
func (s *matchArmSplitter) openBrace(i int) {
	if s.arrow >= 0 && s.depth == 0 && strings.TrimSpace(s.body[s.arrow+2:i]) == "" {
		s.blockArm = true
	}
	s.depth++
}

func (s *matchArmSplitter) closeBrace(i int) {
	s.depth--
	if s.depth == 0 && s.blockArm {
		s.emit(i+1, i+1)
	}
}

func (s *matchArmSplitter) arrowAt(i int) {
	if s.depth == 0 && s.arrow < 0 && i+1 < len(s.body) && s.body[i+1] == '>' {
		s.arrow = i
	}
}

func (s *matchArmSplitter) commaAt(i int) {
	if s.depth == 0 && s.arrow >= 0 {
		s.emit(i, i+1)
	}
}

// emit closes the current arm at bodyEnd and reopens the cursor at next.
func (s *matchArmSplitter) emit(bodyEnd, next int) {
	s.arms = append(s.arms, matchArm{pattern: s.body[s.armStart:s.arrow], body: s.body[s.arrow+2 : bodyEnd]})
	s.armStart, s.arrow, s.blockArm = next, -1, false
}

// finish closes a trailing arm that ended with neither a comma nor a block.
func (s *matchArmSplitter) finish() {
	if s.arrow >= 0 {
		s.emit(len(s.body), len(s.body))
	}
}
