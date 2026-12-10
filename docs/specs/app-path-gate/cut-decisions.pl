#!/usr/bin/perl
# Cuts a decision table from a validated tree, hunk by hunk (run from the repo root):
#   perl docs/specs/app-path-gate/cut-decisions.pl <base-ref> <class-script> <file>... > waveN-decisions.tsv
# For each file, diffs `<base-ref>:<file>` against the working tree and writes one row per
# hunk, widened by context lines until its `before` stands exactly once in the file as the
# rows before it left it, so `apply-decisions.pl` replays the tree byte for byte. A file the
# base doesn't hold is skipped (say so in the wave's notes). `<class-script>` is a Perl file
# defining `classify($before, $after)`, which answers `(class, note)` for a row.
use strict;
use warnings;
use File::Spec;
use File::Temp qw(tempfile);

my ($base, $classes, @files) = @ARGV;
die "usage: $0 <base-ref> <class-script> <file>...\n" unless $base && $classes && @files;
our $classify;
do File::Spec->rel2abs($classes) or die "$classes: $@ $!";
die "$classes defines no \$classify\n" unless ref $classify eq 'CODE';

sub esc { my ($s) = @_; $s =~ s/\\/\\\\/g; $s =~ s/\n/\\n/g; $s =~ s/\t/\\t/g; return $s; }

sub crate_of {
    my ($f) = @_;
    return 'cmdr' if $f =~ m{^apps/desktop/src-tauri/};
    return $1 if $f =~ m{^crates/([^/]+)/};
    return '';
}

print join("\t", 'crate', 'file', 'line', 'class',
    'before (exact text; escaped: \n newline, \t tab, \\\\ backslash)', 'after (same escaping)',
    'interim (WAIT rows only: the stand-in the validation compiled with; not to apply)',
    'compile_verified', 'note',
    'occurrences (how many times `before` stands when the row applies; each is replaced)'), "\n";

for my $f (@files) {
    my $old = `git show '$base:$f' 2>/dev/null`;
    if ($? != 0) { print STDERR "SKIP $f: not in $base\n"; next; }
    my $new = do { open my $h, '<', $f or die "$f: $!"; local $/; <$h> };
    next if $old eq $new;
    my ($ofh, $oname) = tempfile();
    print $ofh $old;
    close $ofh;
    my @diff = `diff -U0 '$oname' '$f'`;
    unlink $oname;
    my @cur = split /(?<=\n)/, $old;
    my @newl = split /(?<=\n)/, $new;
    my $delta = 0;
    for my $line (@diff) {
        next unless $line =~ /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;
        my ($a, $b, $c, $d) = ($1, $2 // 1, $3, $4 // 1);
        my $idx = ($b == 0 ? $a : $a - 1) + $delta;
        my $nidx = $d == 0 ? $c : $c - 1;
        my @oldseg = @cur[$idx .. $idx + $b - 1];
        my @newseg = @newl[$nidx .. $nidx + $d - 1];
        my ($before, $after);
        for (my $k = 0; ; $k++) {
            die "$f: no unique context for the hunk at $a\n" if $k > 40;
            next if $k == 0 && $b == 0;
            my $lo = $idx - $k < 0 ? 0 : $idx - $k;
            my $hi = $idx + $b + $k - 1 > $#cur ? $#cur : $idx + $b + $k - 1;
            my @pre = @cur[$lo .. $idx - 1];
            my @post = @cur[$idx + $b .. $hi];
            $before = join '', @pre, @oldseg, @post;
            next if $before eq '';
            my $whole = join '', @cur;
            my ($n, $pos) = (0, 0);
            while ((my $i = index($whole, $before, $pos)) >= 0) { $n++; $pos = $i + 1; }
            if ($n == 1) { $after = join '', @pre, @newseg, @post; last; }
        }
        splice @cur, $idx, $b, @newseg;
        $delta += $d - $b;
        my ($class, $note) = $classify->($before, $after);
        print join("\t", crate_of($f), $f, $c, $class, esc($before), esc($after), '', 'yes', $note, 1), "\n";
    }
    die "$f: the cut doesn't rebuild the file\n" unless join('', @cur) eq $new;
}
