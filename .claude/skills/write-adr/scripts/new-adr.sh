#!/usr/bin/env bash
# Creates docs/adr/NNNN-<slug>.md from the template, with the next number and today's date.
# Usage (from the repo root): bash .agents/skills/write-adr/scripts/new-adr.sh "Decision title"
set -euo pipefail

if [ "$#" -lt 1 ] || [ -z "$1" ]; then
  echo "usage: new-adr.sh \"Decision title\"" >&2
  exit 1
fi
title="$1"
dir="docs/adr"
template="$dir/0000-template.md"
[ -f "$template" ] || { echo "template not found: $template (run from the repo root)" >&2; exit 1; }

# Next number: max of the NNNN-*.md files + 1 (0000 = template). Portable (Git Bash, macOS, Linux).
last=0
for f in "$dir"/[0-9][0-9][0-9][0-9]-*.md; do
  [ -e "$f" ] || continue
  n="$(basename "$f" | cut -c1-4)"
  [ $((10#$n)) -gt "$last" ] && last=$((10#$n))
done
next=$(printf '%04d' $((last + 1)))

# ASCII slug: French accents replaced (byte substitutions, locale-independent),
# lowercased, non-alphanumerics -> '-'.
slug="$(printf '%s' "$title" | sed -e 's/à/a/g;s/â/a/g;s/ä/a/g;s/é/e/g;s/è/e/g;s/ê/e/g;s/ë/e/g;s/î/i/g;s/ï/i/g;s/ô/o/g;s/ö/o/g;s/ù/u/g;s/û/u/g;s/ü/u/g;s/ç/c/g;s/œ/oe/g;s/æ/ae/g;s/À/a/g;s/Â/a/g;s/É/e/g;s/È/e/g;s/Ê/e/g;s/Î/i/g;s/Ô/o/g;s/Ù/u/g;s/Û/u/g;s/Ç/c/g;s/Œ/oe/g;s/Æ/ae/g')"
slug="$(printf '%s' "$slug" | tr '[:upper:]' '[:lower:]' | sed -e 's/[^a-z0-9]\{1,\}/-/g' -e 's/^-//' -e 's/-$//' | cut -c1-60)"
[ -n "$slug" ] || slug="decision"

target="$dir/$next-$slug.md"
[ -e "$target" ] && { echo "already exists: $target" >&2; exit 1; }

today="$(date +%Y-%m-%d)"
title_sed="$(printf '%s' "$title" | sed 's/[\/&]/\\&/g')"   # escape / and & for sed
sed -e "s/^date: AAAA-MM-JJ/date: $today/" \
    -e "s/^# ADR-NNNN : .*/# ADR-$next : $title_sed/" \
    "$template" > "$target"

echo "$target"
echo "Don't forget to add the line to docs/adr/README.md." >&2
