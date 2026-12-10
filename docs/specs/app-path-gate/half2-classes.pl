# The class and note of a half-2 row (`app-path-gate.md` § "The classes (half 2)"), read off
# its edit, for `cut-decisions.pl`. First match wins; a row no form explains is `H`, hand-decided.
use strict;
use warnings;

our $classify = sub {
    my ($before, $after) = @_;
    return ('X2', 'own-spelling round trip: the text goes straight back to a door that reads the own spelling (`from_wire`, `RelativeAppPath::new`), under a reasoned `#[expect(clippy::disallowed_methods)]`')
        if $after =~ /reason = "own-spelling round trip/ && $before !~ /reason = "own-spelling round trip/;
    return ('X1', 'store writer keeps the own spelling: a reasoned `#[expect(clippy::disallowed_methods)]`')
        if $after =~ /#\[expect\(\s*clippy::disallowed_methods/ && $before !~ /#\[expect\(\s*clippy::disallowed_methods/;
    return ('W7', 'escape view, typed: `holds_escape()` / `listed_text()` / `listed_row_text()` read the own spelling inside `cmdr-fs`')
        if $after =~ /\.(holds_escape|listed_text|listed_row_text)\(\)/ && $before !~ /\.(holds_escape|listed_text|listed_row_text)\(\)/;
    return ('W5', '`LogPrivate` takes the typed value as it is (it logs the wire text)')
        if $before =~ /LogPrivate::\w+\([^()]*\.as_str\(\)\)/;
    return ('W6', 'a function path to a banned exit becomes a closure over `wire()`')
        if $before =~ /App(?:Path|Name)(?:Buf)?::(?:as_str|into_string)\b/ && $after =~ /\|(?:path|name)\| (?:path|name)\.wire\(\)/;
    return ('W8', 'removed import or `use` the conversion left unused, or one it needs')
        if $before =~ /^\s*use / && $after !~ /\.wire\(\)/ && $before !~ /\.as_str\(\)|into_string\(\)/;
    return ('W2', 'owned text: `.wire().into_owned()` (the old `as_str().to_owned()` / `into_string()` / `to_string()`)')
        if $after =~ /\.wire\(\)\s*\.into_owned\(\)/ && $before =~ /\.(?:into_string|to_string|to_owned)\(\)/;
    return ('W4', 'format argument: no `Display` on the app path types, so `{}` / `{x}` reads `x.wire()`')
        if $after =~ /\b(\w+) = \1\.wire\(\)/ || ($before !~ /\.as_str\(\)|into_string\(\)/ && $after =~ /\.wire\(\)/);
    return ('W1', 'text argument or receiver: `wire()` (`&X.wire()` where a `&str` is taken)')
        if $before =~ /\.as_str\(\)/ && $after =~ /\.wire\(\)/ && $after !~ /let \w+_text = /;
    return ('H', 'hand-decided: see the before/after (a hoisted `wire()`, a signature that answers `Cow<str>`, or a typed comparison)');
};

1;
