#!/bin/bash
# Teach dictation a correction.
#   teach.sh "what it wrote" "what it should have written"
#   teach.sh --last "the whole corrected text"     corrects the most recent dictation in history.jsonl
# Exact mishearings become corrections.txt pairs; new names and emails go to dictionary.txt. Prints
# what was learned as JSON. The running app reloads when it offers a reload command; otherwise use
# Rules > Reload or restart it.

set -u
. "$(dirname "$0")/common.sh"
[ "$#" -ge 1 ] || { sed -n '2,7p' "$0"; exit 2; }

PY=$(command -v python3 || true)
[ -n "$PY" ] || { echo "python3 is needed to learn from a correction (xcode-select --install on a Mac); or use Correct last dictation… in the app"; exit 1; }
LEARN="$SKILL_DIR/scripts/learn.py"
mkdir -p "$DATA"

if [ "$1" = "--last" ]; then
  [ "$#" -eq 2 ] || { echo "usage: teach.sh --last \"corrected text\""; exit 2; }
  PASTED=$("$PY" "$LEARN" "$DATA" --last) || { echo "no dictation in history yet"; exit 1; }
  CORRECTED=$2
else
  [ "$#" -eq 2 ] || { echo "usage: teach.sh \"wrong\" \"right\""; exit 2; }
  PASTED=$1; CORRECTED=$2
fi

# Write the files (the same rules the app uses), then ask the app to reload.
"$PY" "$LEARN" "$DATA" "$PASTED" "$CORRECTED" || { echo "could not write to $DATA"; exit 1; }
if app_installed && app_running; then
  if app_supports --reload && "$APP_BIN" --reload >/dev/null 2>&1; then echo "app reloaded its rules"
  else echo "saved. The running app picks it up after Rules > Reload (or restart the app)."; fi
elif app_installed; then
  echo "saved. The app reads it when it starts."
fi
