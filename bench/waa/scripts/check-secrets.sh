#!/usr/bin/env bash
# Fails when anything under the given folders holds the API key or anything
# shaped like one. Prints file names only, never the match.
set -u
status=0
for dir in "$@"; do
  [ -d "$dir" ] || continue
  if hits=$(grep -rIl -e 'sk-ant' "$dir" 2>/dev/null) && [ -n "$hits" ]; then
    echo "::error::something shaped like an Anthropic key is in:"; echo "$hits"; status=1
  fi
  if [ -n "${ANTHROPIC_API_KEY:-}" ]; then
    if hits=$(printf '%s' "$ANTHROPIC_API_KEY" | grep -rIl -F -f - "$dir" 2>/dev/null) && [ -n "$hits" ]; then
      echo "::error::the API key itself is in:"; echo "$hits"; status=1
    fi
  fi
  # Binary files (screenshots) too, by the same two tests.
  if hits=$(grep -rl -a -e 'sk-ant' "$dir" 2>/dev/null) && [ -n "$hits" ]; then
    echo "::error::a binary file holds an Anthropic key prefix:"; echo "$hits"; status=1
  fi
done
[ $status -eq 0 ] && echo "secret scan: clean"
exit $status
