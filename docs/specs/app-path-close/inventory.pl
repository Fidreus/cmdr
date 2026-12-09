#!/usr/bin/perl
# Lists every transition-bridge crossing left in the tree, one TSV row per site, with a
# first-guess class (run from the repo root):
#   perl docs/specs/app-path-close/inventory.pl > docs/specs/app-path-close/sites.tsv
# A crossing is a call of `AppPath::legacy_unchecked` / `as_std_legacy`, a use of
# `BridgedPath` / `ListedFolder`, or a call through a named wrapper over them (`std_of`,
# `into_std`, `on_volume`, `seam_path`, `engine_path`, `std_seam_path`). The class is a
# lexical guess for the lead to confirm or overrule per site, ❌ never an applier's form.
use strict;
use warnings;

my @files = split /\n/, `rg -l -g '*.rs' 'legacy_unchecked|as_std_legacy|BridgedPath\\b|ListedFolder\\b|\\b(std_of|into_std|on_volume|seam_path|engine_path|std_seam_path)\\(' crates apps`;
my $site = qr/(legacy_unchecked|as_std_legacy|BridgedPath\b|ListedFolder\b|\b(?:std_of|into_std|on_volume|seam_path|engine_path|std_seam_path)\()/;

sub crate_of {
    my ($f) = @_;
    return $1 if $f =~ m{^crates/([^/]+)/};
    return 'cmdr' if $f =~ m{^apps/desktop/src-tauri/};
    return '?';
}

sub is_test {
    my ($f) = @_;
    return $f =~ m{(_test\.rs|_tests\.rs|/tests?/|tests\.rs|test_support|testing|test_fixtures|/examples/|/benches/|fixtures\.rs)};
}

sub guess {
    my ($test, $kind, $text) = @_;
    return 'def' if $text =~ /\bfn (legacy_unchecked|as_std_legacy|std_of|into_std|on_volume|seam_path|engine_path|std_seam_path)\b|\bstruct (BridgedPath|ListedFolder)\b|^\s*(\/\/|\*)/;
    return 'doc' if $text =~ /^\s*\/\/[\/!]/;
    if ($test) {
        return 'T1-abs-literal' if $text =~ /legacy_unchecked\((std::path::)?Path::new\("\//;
        return 'T2-rel-literal' if $text =~ /legacy_unchecked\((std::path::)?Path::new\("[^\/]/;
        return 'T4-std-out' if $kind eq 'as_std_legacy';
        return 'T3-std-in' if $kind eq 'legacy_unchecked';
        return 'T5-wrapper';
    }
    return 'P4-bridged-field' if $kind eq 'BridgedPath';
    return 'P5-listed-folder' if $kind eq 'ListedFolder';
    return 'P1-std-in' if $kind eq 'legacy_unchecked';
    return 'P2-std-out' if $kind eq 'as_std_legacy';
    return 'P3-engine-wrapper';
}

print join("\t", qw(crate file line target kind guess text)), "\n";
for my $f (sort @files) {
    next if $f =~ m{^crates/cmdr-fs/src/app_path/};
    open my $fh, '<', $f or die "$f: $!";
    my $n = 0;
    while (my $line = <$fh>) {
        $n++;
        next unless $line =~ $site;
        chomp $line;
        my $kind = $1;
        $kind =~ s/\($//;
        my $test = is_test($f);
        (my $text = $line) =~ s/\t/ /g;
        $text =~ s/^\s+//;
        print join("\t", crate_of($f), $f, $n, $test ? 'test' : 'lib', $kind, guess($test, $kind, $line), $text), "\n";
    }
    close $fh;
}
