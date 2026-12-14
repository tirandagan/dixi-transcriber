#!/bin/bash
# Teach the dictation server a correction.
#   teach.sh "what it wrote" "what it should have written"
#   teach.sh --last "the whole corrected text"     corrects the most recent dictation in history.jsonl
# Exact mishearings become corrections.txt pairs; new names and emails go to dictionary.txt; the
# server rebuilds its prompt immediately (no restart). Prints what was learned as JSON.

set -u
APP="$HOME/voice-dictate"
PY="$APP/.venv/bin/python"
[ "$#" -ge 1 ] || { sed -n '2,6p' "$0"; exit 2; }

if [ "$1" = "--last" ]; then
  [ "$#" -eq 2 ] || { echo "usage: teach.sh --last \"corrected text\""; exit 2; }
  PASTED=$(grep '"mode": "clean"\|"mode": "raw"' "$APP/history.jsonl" | tail -1 | "$PY" -c 'import json,sys; print(json.loads(sys.stdin.read())["text"])')
  [ -n "$PASTED" ] || { echo "no dictation in history yet"; exit 1; }
  CORRECTED=$2
else
  [ "$#" -eq 2 ] || { echo "usage: teach.sh \"wrong\" \"right\""; exit 2; }
  PASTED=$1; CORRECTED=$2
fi

BODY=$(PASTED="$PASTED" CORRECTED="$CORRECTED" "$PY" -c 'import json,os; print(json.dumps({"pasted": os.environ["PASTED"], "corrected": os.environ["CORRECTED"]}))')
curl -sf -m 60 -X POST -H 'Content-Type: application/json' --data "$BODY" http://127.0.0.1:8765/learn \
  || { echo "server not answering; run scripts/doctor.sh"; exit 1; }
echo
