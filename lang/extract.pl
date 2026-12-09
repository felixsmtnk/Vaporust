#!/usr/bin/perl
# Collects every interface string (tr!/trf! in src/) into lang/template.tsv: "English<TAB>Russian".
# A translation file (lang/<code>.tsv or <data>\lang\<code>.tsv) has the same English column and the
# translation instead of Russian. Run from the project folder: perl lang/extract.pl
use strict;
use warnings;
use File::Find;

my %seen;
my @rows;

# A Rust string literal starting at $pos (on the opening quote): its value and the position after it.
sub literal {
    my ($s, $pos) = @_;
    return undef unless substr($s, $pos, 1) eq '"';
    my $i = $pos + 1;
    my $out = '';
    while ($i < length $s) {
        my $c = substr($s, $i, 1);
        if ($c eq '"') { return ($out, $i + 1); }
        if ($c eq '\\') {
            my $n = substr($s, $i + 1, 1);
            if ($n eq "\n" || $n eq "\r") {
                # Line continuation: the newline and the leading whitespace of the next line go away.
                $i += 2;
                $i++ while $i < length $s && substr($s, $i, 1) =~ /[\s]/;
                next;
            }
            if ($n eq 'n') { $out .= "\n"; }
            elsif ($n eq 't') { $out .= "\t"; }
            elsif ($n eq 'r') { $out .= "\r"; }
            elsif ($n eq '0') { $out .= "\0"; }
            elsif ($n eq 'u') {
                my ($hex) = substr($s, $i + 2) =~ /^\{([0-9a-fA-F]+)\}/;
                $out .= chr(hex $hex);
                $i += 4 + length($hex);
                next;
            }
            else { $out .= $n; }
            $i += 2;
            next;
        }
        $out .= $c;
        $i++;
    }
    return undef;
}

sub esc {
    my $s = shift;
    $s =~ s/\\/\\\\/g;
    $s =~ s/\n/\\n/g;
    $s =~ s/\t/\\t/g;
    $s =~ s/\r/\\r/g;
    return $s;
}

find(sub {
    return unless /\.rs$/;
    open my $f, '<:encoding(UTF-8)', $_ or return;
    local $/;
    my $s = <$f>;
    close $f;
    while ($s =~ /\btrf?!\(\s*/g) {
        my $p = pos $s;
        my ($ru, $next) = literal($s, $p);
        next unless defined $ru;
        my $rest = substr($s, $next);
        my ($skip) = $rest =~ /^(\s*,\s*)/ or next;
        my ($en) = literal($s, $next + length $skip);
        next unless defined $en;
        next if $seen{$en}++;
        push @rows, [$en, $ru];
    }
}, 'src');

@rows = sort { $a->[0] cmp $b->[0] } @rows;
open my $out, '>:encoding(UTF-8)', 'lang/template.tsv' or die "lang/template.tsv: $!";
print $out "# Vaporust interface strings: English<TAB>Russian. Copy to <code>.tsv and replace the second column.\n";
print $out "# Keep {...} placeholders exactly as in English (their order may change). Header lines:\n";
print $out "# #name=<language name in itself>, #steam=<Steam language name, e.g. german>.\n";
for my $r (@rows) {
    print $out esc($r->[0]), "\t", esc($r->[1]), "\n";
}
close $out;
print scalar(@rows), " strings\n";
