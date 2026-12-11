#!/usr/bin/env bash
# End-to-end check of Fleet-51 against a stand-in Ollama: first launch creates a bot, bots
# chat (with reasoning), use different models, write files only inside their folder, and
# survive an update handoff. Needs bash, curl and Python 3. Nothing outside a temp dir is touched.
# Runs on Linux, macOS and Windows (Git Bash).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/fleet51-smoke.XXXXXX")"
PY=python3
WINDOWS=""
if command -v cygpath >/dev/null 2>&1; then
  # Windows: paths both bash and Windows programs understand (C:/Users/...).
  WINDOWS=1
  WORK="$(cygpath -m "$WORK")"
  ROOT="$(cygpath -m "$ROOT")"
  PY=python
fi
# Is this (Windows or Unix) process id still running?
alive() {
  if [ -n "$WINDOWS" ]; then tasklist //FI "PID eq $1" //NH 2>/dev/null | grep -q " $1 "; else kill -0 "$1" 2>/dev/null; fi
}
export FLEET51_HOME="$WORK/home" FLEET51_BOTS_DIR="$WORK/bots" OLLAMA_HOST="127.0.0.1:11499" FLEET51_ONLINE=1
PORT=7499
BIN="$ROOT/target/debug/fleet51"
FAKE_PID=""
cleanup() {
  "$BIN" down >/dev/null 2>&1 || true
  [ -n "$FAKE_PID" ] && kill "$FAKE_PID" 2>/dev/null || true
  sleep 1
  rm -rf "$WORK"
}
trap cleanup EXIT
step() { printf '\n== %s\n' "$*"; }
fail() { echo "FAIL: $*"; exit 1; }
api() { curl -sS -H "Authorization: Bearer $(cat "$FLEET51_HOME/token")" -H 'Content-Type: application/json' "http://127.0.0.1:$PORT$1" ${2:+-d "$2"}; }
json() { "$PY" -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
# Wait until the bot's messages contain an event matching a Python expression over `e`.
wait_for() {
  for _ in $(seq 100); do
    if api "/api/bots/$1/messages" | "$PY" -c "import json,sys; sys.exit(0 if any($2 for e in json.load(sys.stdin)) else 1)"; then return 0; fi
    sleep 0.2
  done
  api "/api/bots/$1/messages"; echo; fail "timed out waiting for: $2"
}

(cd "$ROOT" && cargo build -q)
"$PY" "$ROOT/scripts/fake_ollama.py" 11499 & FAKE_PID=$!
# Fleet-51 checks for Ollama once at startup; if the stand-in isn't answering yet it goes off
# to download the real one. Python can be slow to start on CI runners, so wait for it.
for _ in $(seq 100); do curl -sf "http://$OLLAMA_HOST/api/version" >/dev/null && break; sleep 0.2; done
curl -sf "http://$OLLAMA_HOST/api/version" >/dev/null || fail "stand-in Ollama did not start"

step "First launch: the service starts, finds Ollama and creates the first bot"
"$BIN" up --listen "127.0.0.1:$PORT"
# First-run setup (finding Ollama, pulling the first model) can take a while on slow CI runners,
# so wait on a clock rather than a count of tries.
deadline=$((SECONDS + 90))
until [ "$(api /api/bots | json 'len(d)')" = "1" ] && "$BIN" status | grep -q "models: ready (system"; do
  [ "$SECONDS" -lt "$deadline" ] || { "$BIN" status; fail "model engine not ready after 90s"; }
  sleep 0.5
done
"$BIN" status
FLEET=$(api /api/bots | json 'd[0]["id"]')
[ "$(api /api/models | json "[m['cloud'] for m in d['installed'] if m['name'].endswith('-cloud')][0]")" = "True" ] || fail "cloud model not marked"
[ "$(api /api/models | json "[m['cloud'] for m in d['installed'] if m['name']=='qwen3:1.7b'][0]")" = "False" ] || fail "local model marked as cloud"
[ "$(api /api/bots | json 'd[0]["name"]')" = "Fleet" ] || fail "first bot is not called Fleet"

step "Chat: the reply and its reasoning arrive"
api "/api/bots/$FLEET/messages" '{"text":"hello"}' >/dev/null
wait_for "$FLEET" "e['type']=='text' and 'Hello from qwen3:1.7b' in e['text']"
wait_for "$FLEET" "e['type']=='reasoning'"

step "A second bot on a different model, chatting at the same time"
SCOUT=$(api /api/bots '{"name":"Scout","shape":"star","color":"green"}' | json 'd["id"]')
api "/api/bots/$SCOUT/model" '{"model":"qwen3:0.6b"}' >/dev/null
api "/api/bots/$SCOUT/messages" '{"text":"hi scout"}' >/dev/null
api "/api/bots/$FLEET/messages" '{"text":"hi again"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and 'qwen3:0.6b' in e['text']"
[ "$(api "/api/bots/$FLEET/messages" | json "sum(e['type']=='text' for e in d)")" = "2" ] || wait_for "$FLEET" "e['type']=='text' and e['seq']>8"

step "Think off: no reasoning in the next reply"
api "/api/bots/$SCOUT/think" '{"think":false}' >/dev/null
BEFORE=$(api "/api/bots/$SCOUT/messages" | json "sum(e['type']=='reasoning' for e in d)")
api "/api/bots/$SCOUT/messages" '{"text":"quick one"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and e['text'].startswith('Hello') and e['seq']>12"
AFTER=$(api "/api/bots/$SCOUT/messages" | json "sum(e['type']=='reasoning' for e in d)")
[ "$BEFORE" = "$AFTER" ] || fail "reasoning appeared with Think off"

step "Think: switching it doesn't restart the bot; a model without a thinking mode still answers"
SPAWNS=$(api "/api/bots/$SCOUT/messages" | json "sum(e['type']=='spawned' for e in d)")
api "/api/bots/$SCOUT/think" '{"think":true}' >/dev/null
api "/api/bots/$SCOUT/think" '{"think":false}' >/dev/null
[ "$(api "/api/bots/$SCOUT/messages" | json "sum(e['type']=='spawned' for e in d)")" = "$SPAWNS" ] || fail "switching Think restarted the bot"
PLAINBOT=$(api /api/bots '{"name":"Plain","shape":"gem","color":"blue"}' | json 'd["id"]')
api "/api/bots/$PLAINBOT/model" '{"model":"plain:1b"}' >/dev/null
api "/api/bots/$PLAINBOT/think" '{"think":true}' >/dev/null
api "/api/bots/$PLAINBOT/messages" '{"text":"hello plain"}' >/dev/null
wait_for "$PLAINBOT" "e['type']=='text' and 'Hello from plain:1b' in e['text']"
api "/api/bots/$PLAINBOT/messages" | json "[e for e in d if e['type']=='turn_done' and not e['ok']]" | grep -q "^\[\]$" || fail "a model without thinking failed with Think on"
[ "$(api /api/models | json "[m['thinking'] for m in d['installed'] if m['name']=='plain:1b'][0]")" = "False" ] || fail "thinking capability not reported"
api "/api/bots/$PLAINBOT/delete" '{}' >/dev/null

step "Progress: a reply on its way says what the bot is doing (live, not saved)"
curl -sN -H "Authorization: Bearer $(cat "$FLEET51_HOME/token")" "http://127.0.0.1:$PORT/api/stream" > "$WORK/stream.txt" & STREAM_PID=$!
sleep 0.5
api "/api/bots/$SCOUT/messages" '{"text":"tell me something"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and e['text'].startswith('Hello') and e['seq']>$(api "/api/bots/$SCOUT/messages" | json "d[-1]['seq']")"
sleep 0.5; kill "$STREAM_PID" 2>/dev/null || true
grep -q '"kind":"progress"' "$WORK/stream.txt" || fail "no progress on the live stream"
grep -q '"phase":"writing"' "$WORK/stream.txt" || fail "no writing phase reported"
api "/api/bots/$SCOUT/messages" | grep -q '"type":"progress"' && fail "progress was saved in the chat"

step "Stop: a long reply is stopped, the bot carries on with the next message"
LAST=$(api "/api/bots/$SCOUT/messages" | json "d[-1]['seq']")
api "/api/bots/$SCOUT/messages" '{"text":"take your time"}' >/dev/null
wait_for "$SCOUT" "e['type']=='prompt_acked' and e['seq']>$LAST"
sleep 1
api "/api/bots/$SCOUT/stop" '{}' >/dev/null
wait_for "$SCOUT" "e['type']=='cancelled' and e['seq']>$LAST"
sleep 1
api "/api/bots/$SCOUT/messages" | json "[e for e in d if e['seq']>$LAST and e['type']=='text']" | grep -q "^\[\]$" || fail "the stopped reply still arrived"
api "/api/bots/$SCOUT/messages" '{"text":"are you back?"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and e['text'].startswith('Hello') and e['seq']>$LAST"

step "Long replies: the model gets a big context, and a cut-off reply says so"
api "/api/bots/$SCOUT/messages" '{"text":"what is your context size?"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and e['text'].startswith('My context is') and int(e['text'].split()[3]) >= 8192"
api "/api/bots/$SCOUT/messages" '{"text":"this one gets cut off"}' >/dev/null
wait_for "$SCOUT" "e['type']=='note' and 'cut off' in e['message']"

step "Files: a bot writes inside its folder, and cannot write outside it"
api "/api/bots/$SCOUT/messages" '{"text":"save a note"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and 'wrote notes.md' in e['text']"
[ -f "$FLEET51_BOTS_DIR/Scout/notes.md" ] || fail "notes.md missing"
api "/api/bots/$SCOUT/messages" '{"text":"escape please"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and 'outside your folder' in e['text']"
[ ! -e "$FLEET51_BOTS_DIR/escaped.txt" ] || fail "bot wrote outside its folder"

step "Tools: messy JSON from a small model still writes the file; a call made over and over is stopped"
api "/api/bots/$SCOUT/messages" '{"text":"messy json please"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and 'wrote app.py (2 lines' in e['text']"
[ "$(cat "$FLEET51_BOTS_DIR/Scout/app.py")" = "$(printf 'print(1)\nprint(2)')" ] || fail "app.py not written from messy JSON"
api "/api/bots/$SCOUT/messages" '{"text":"repeat yourself"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and 'already made this exact call' in e['text']"

step "Undo: a reply that changed files can be undone"
api "/api/bots/$SCOUT/messages" '{"text":"break it"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and 'wrote notes.md' in e['text'] and e['seq']>$(api "/api/bots/$SCOUT/messages" | json "max(x['seq'] for x in d if x['type']=='checkpoint')")"
[ "$(cat "$FLEET51_BOTS_DIR/Scout/notes.md")" = "broken" ] || fail "notes.md not overwritten"
CK=$(api "/api/bots/$SCOUT/messages" | json "[e['id'] for e in d if e['type']=='checkpoint'][-1]")
# The reply's text can arrive a moment before the bot finishes its turn, and undo waits for that.
UNDONE=""
for _ in $(seq 50); do
  OUT=$(api "/api/bots/$SCOUT/undo" "{\"checkpoint\":\"$CK\"}")
  echo "$OUT" | grep -q '"ok":true' && { UNDONE=1; break; }
  sleep 0.2
done
[ -n "$UNDONE" ] || fail "undo refused: $OUT"
[ "$(cat "$FLEET51_BOTS_DIR/Scout/notes.md")" = "hi" ] || fail "undo did not restore notes.md"
wait_for "$SCOUT" "e['type']=='undone'"

step "Run code: off unless switched on; then only inside the sandbox (on Windows, unprotected)"
api "/api/bots/$FLEET/messages" '{"text":"run code"}' >/dev/null
wait_for "$FLEET" "e['type']=='text' and 'switched off' in e['text']"
[ ! -e "$FLEET51_BOTS_DIR/Fleet/out.txt" ] || fail "a bot ran code with running code off"
if api "/api/bots/$SCOUT/run-code" '{"run_code":true}' | grep -q '"run_code":true'; then
api "/api/bots/$SCOUT/messages" '{"text":"run code"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and e['text'].startswith('Tool said') and e['seq']>$(api "/api/bots/$SCOUT/messages" | json "d[-1]['seq']")"
RAN=$(api "/api/bots/$SCOUT/messages" | json "[e['text'] for e in d if e['type']=='text'][-1]")
echo "$RAN"
[ ! -e "$FLEET51_BOTS_DIR/sandbox-escape.txt" ] || fail "code wrote outside the bot folder"
if [ -n "$WINDOWS" ]; then
  # No sandbox on Windows yet: the command runs in the bot's folder and its output comes back.
  echo "$RAN" | grep -q "ran-unprotected" && [ -f "$FLEET51_BOTS_DIR/Scout/out.txt" ] || fail "code did not run in the bot's folder"
elif echo "$RAN" | grep -q "ran-in-sandbox"; then
  [ -f "$FLEET51_BOTS_DIR/Scout/out.txt" ] || fail "sandboxed code could not write in its folder"
else
  fail "the sandbox did not run the code"
fi
elif [ "$(uname)" = Darwin ] || [ -n "$WINDOWS" ]; then
  fail "running code could not be switched on"
else
  echo "(no sandbox on this machine: running code cannot be switched on)"
fi

step "Adding files: copied into the bot's folder, documents read in the sandbox, images seen"
"$PY" "$ROOT/scripts/make_test_files.py" "$WORK/in"
upload() { curl -sS -H "Authorization: Bearer $(cat "$FLEET51_HOME/token")" --data-binary "@$1" "http://127.0.0.1:$PORT/api/bots/$SCOUT/files?name=$2"; }
upload "$WORK/in/report.pdf" report.pdf | grep -q '"text_file":"report.pdf.txt"' || fail "PDF text not read"
grep -q "Fleet-51 test document" "$FLEET51_BOTS_DIR/Scout/report.pdf.txt" || fail "wrong PDF text"
upload "$WORK/in/letter.docx" letter.docx >/dev/null
grep -q "Dear Fleet & crew" "$FLEET51_BOTS_DIR/Scout/letter.docx.txt" || fail "Word text not read"
# A name that tries to leave the folder is cleaned; nothing lands outside.
upload "$WORK/in/alien.png" "..%2F..%2Fescaped-upload.png" | grep -q '"name":"escaped-upload.png"' || fail "upload name not cleaned"
[ ! -e "$FLEET51_BOTS_DIR/escaped-upload.png" ] && [ -f "$FLEET51_BOTS_DIR/Scout/escaped-upload.png" ] || fail "upload landed outside the folder"
# Adding the same name again never overwrites.
upload "$WORK/in/alien.png" alien.png >/dev/null; upload "$WORK/in/alien.png" alien.png | grep -q '"name":"alien (2).png"' || fail "upload overwrote a file"
api "/api/bots/$SCOUT/messages" '{"text":"what is this?","attachments":["../../etc/passwd"]}' | grep -q "not in" || fail "a file outside the folder was attached"
LAST=$(api "/api/bots/$SCOUT/messages" | json "d[-1]['seq']")
api "/api/bots/$SCOUT/model" '{"model":"gemma4:e4b"}' >/dev/null
api "/api/bots/$SCOUT/messages" '{"text":"what is in the picture and the report?","attachments":["alien.png","report.pdf"]}' >/dev/null
wait_for "$SCOUT" "e['type']=='prompt_queued' and e.get('attachments')==['alien.png','report.pdf']"
wait_for "$SCOUT" "e['type']=='text' and 'I can see 1 image' in e['text'] and 'report.pdf.txt' in e['text'] and e['seq']>$LAST"

step "Clear chat: messages go, the bot starts fresh"
api "/api/bots/$FLEET/clear" '{}' >/dev/null
[ "$(api "/api/bots/$FLEET/messages" | json 'len(d)')" -le 2 ] || fail "chat not cleared"
api "/api/bots/$FLEET/messages" '{"text":"fresh start"}' >/dev/null
wait_for "$FLEET" "e['type']=='text'"

step "Automations: a bot runs saved instructions on a schedule, and on demand"
AUTO=$(api /api/automations "{\"bot\":\"$SCOUT\",\"name\":\"Morning report\",\"instructions\":\"daily summary please\",\"schedule\":{\"repeat\":\"daily\",\"times\":[\"07:30\"]}}" | json 'd["id"]')
[ "$(api /api/automations | json 'd[0]["next_run"] is not None')" = "True" ] || fail "no next run"
api /api/automations "{\"bot\":\"$SCOUT\",\"name\":\"Past\",\"instructions\":\"x\",\"schedule\":{\"repeat\":\"once\",\"times\":[\"09:00\"],\"date\":\"2020-01-01\"}}" | grep -q "already passed" || fail "a time in the past was accepted"
api "/api/automations/$AUTO/run" '{}' >/dev/null
wait_for "$SCOUT" "e['type']=='prompt_queued' and e.get('automation')=='Morning report'"
for _ in $(seq 100); do [ "$(api /api/automations | json 'd[0]["last_status"]')" = "done" ] && break; sleep 0.2; done
[ "$(api /api/automations | json 'd[0]["last_status"]')" = "done" ] || { api /api/automations; fail "automation run did not finish"; }
[ "$(api /api/automations | json 'len(d[0]["history"])')" = "1" ] || fail "run not in history"
# The bot gets the instructions as a standalone task (system prompt + task), not the whole chat.
api /api/automations | json 'd[0]["last_result"]' | grep -q "with 2 messages" || { api /api/automations; fail "automation was not run as a standalone task"; }
RUN=$(api /api/automations | json 'd[0]["history"][0]["id"]')
api "/api/automations/$AUTO/history/delete" "{\"run\":\"$RUN\"}" >/dev/null
[ "$(api /api/automations | json 'len(d[0]["history"])')" = "0" ] || fail "run not deleted from history"

step "Teams: bots take turns on a goal by themselves, and stop when one says it's done"
team() { api /api/teams | json "[t for t in d if t['id']=='$1'][0]$2"; }
TEAM=$(api /api/teams "{\"name\":\"Party\",\"goal\":\"plan a party\",\"members\":[\"$FLEET\",\"$SCOUT\"],\"max_turns\":3}" | json 'd["id"]')
api /api/teams "{\"name\":\"Solo\",\"goal\":\"x\",\"members\":[\"$FLEET\"]}" | grep -q "2 to 6 bots" || fail "a team of one was accepted"
for _ in $(seq 150); do [ "$(team "$TEAM" "['status']")" = "done" ] && break; sleep 0.2; done
[ "$(team "$TEAM" "['status']")" = "done" ] || { api /api/teams; fail "team did not finish its turns"; }
# Three turns, in order: Fleet, Scout, Fleet; then a note about the turn limit.
[ "$(team "$TEAM" "['turns']")" = "3" ] || fail "wrong number of turns"
FROM=$(api /api/teams | json "' '.join(m['name'] for m in [t for t in d if t['id']=='$TEAM'][0]['messages'] if m['from']!='system')")
[ "$FROM" = "Fleet Scout Fleet" ] || { api /api/teams; fail "turns out of order: $FROM"; }
wait_for "$SCOUT" "e['type']=='prompt_queued' and e.get('team')=='Party' and 'Fleet: ' in e['text']"
# Joining in starts it again; "wrap up" makes the next bot say [DONE].
api "/api/teams/$TEAM/say" '{"text":"please wrap up"}' >/dev/null
for _ in $(seq 150); do team "$TEAM" "['messages'][-1]['text']" | grep -q "says the goal is done" && break; sleep 0.2; done
team "$TEAM" "['messages'][-1]['text']" | grep -q "says the goal is done" || { api /api/teams; fail "team did not stop at [DONE]"; }
[ "$(team "$TEAM" "['status']")" = "done" ] || fail "team still running after [DONE]"
api "/api/teams/$TEAM/delete" '{}' >/dev/null
[ "$(api /api/teams | json 'len(d)')" = "0" ] || fail "team not deleted"

step "Teams: Stop interrupts the bot that is speaking, and Continue gives it its turn again"
T=$(api /api/teams "{\"name\":\"Slow\",\"goal\":\"do it slowly\",\"members\":[\"$FLEET\",\"$SCOUT\"],\"max_turns\":2}" | json 'd["id"]')
for _ in $(seq 50); do [ "$(team "$T" "['current']")" = "$FLEET" ] && break; sleep 0.2; done
sleep 1
api "/api/teams/$T/stop" '{}' >/dev/null
for _ in $(seq 25); do [ "$(team "$T" "['current']")" = "None" ] && break; sleep 0.2; done
[ "$(team "$T" "['current']")" = "None" ] || { api /api/teams; fail "Stop waited for the speaking bot"; }
[ "$(team "$T" "['status']")" = "stopped" ] || fail "team not stopped"
[ "$(team "$T" "['turns']")" = "0" ] || fail "an interrupted turn was counted"
team "$T" "['messages']" | grep -q "y\{50\}" && fail "the interrupted reply reached the team chat"
api "/api/teams/$T/delete" '{}' >/dev/null

step "Teams: a failed or empty reply is tried once more; a bot that keeps failing stops the team"
said() { api /api/teams | json "' '.join(m['name'] for m in [t for t in d if t['id']=='$1'][0]['messages'] if m['from']!='system')"; }
notes() { api /api/teams | json "' | '.join(m['text'] for m in [t for t in d if t['id']=='$1'][0]['messages'] if m['from']=='system')"; }
for WORD in flaky quiet; do
  T=$(api /api/teams "{\"name\":\"$WORD\",\"goal\":\"a $WORD job\",\"members\":[\"$FLEET\",\"$SCOUT\"],\"max_turns\":2}" | json 'd["id"]')
  for _ in $(seq 150); do [ "$(team "$T" "['status']")" = "done" ] && break; sleep 0.2; done
  [ "$(team "$T" "['status']")" = "done" ] || { api /api/teams; fail "$WORD team did not recover"; }
  [ "$(said "$T")" = "Fleet Scout" ] || { api /api/teams; fail "$WORD team: wrong speakers: $(said "$T")"; }
  [ "$(team "$T" "['turns']")" = "2" ] || fail "$WORD team: the second try was counted as a turn"
  [ "$(notes "$T" | grep -o "Trying once more" | wc -l | tr -d ' ')" = "1" ] || { api /api/teams; fail "$WORD team: expected one retry"; }
  team "$T" "['messages']" | grep -q "(no reply)" && fail "$WORD team passed on an empty reply"
  api "/api/teams/$T/delete" '{}' >/dev/null
done
T=$(api /api/teams "{\"name\":\"Stuck\",\"goal\":\"a hopeless job\",\"members\":[\"$FLEET\",\"$SCOUT\"],\"max_turns\":2}" | json 'd["id"]')
for _ in $(seq 150); do [ "$(team "$T" "['status']")" = "stopped" ] && break; sleep 0.2; done
[ "$(team "$T" "['status']")" = "stopped" ] || { api /api/teams; fail "a team whose bot keeps failing did not stop"; }
[ "$(notes "$T" | grep -o "Trying once more" | wc -l | tr -d ' ')" = "1" ] || { api /api/teams; fail "expected exactly one retry"; }
notes "$T" | grep -q "could not reply: model runner has unexpectedly stopped" || { api /api/teams; fail "the reason for stopping is not shown"; }
[ -z "$(said "$T")" ] || fail "a failed reply reached the team chat"
api "/api/teams/$T/delete" '{}' >/dev/null
[ "$(api /api/teams | json 'len(d)')" = "0" ] || fail "teams not deleted"

step "Hugging Face: a model page link downloads as hf.co/<owner>/<repo>"
api /api/models/pull '{"name":"https://huggingface.co/someone/Tiny-GGUF/blob/main/Tiny-Q8_0.gguf"}' | grep -q '"pulling":"hf.co/someone/Tiny-GGUF:Q8_0"' || fail "Hugging Face link not understood"

step "Update handoff: a newer service takes over and keeps the bots"
OLD=$("$PY" -c "import json; print(json.load(open('$FLEET51_HOME/daemon.json'))['pid'])")
"$BIN" daemon --listen "127.0.0.1:$PORT" > "$WORK/daemon2.log" 2>&1 &
for _ in $(seq 50); do alive "$OLD" || break; sleep 0.2; done
alive "$OLD" && fail "old service still running"
for _ in $(seq 50); do api /api/health >/dev/null 2>&1 && break; sleep 0.2; done
[ "$(api /api/bots | json 'len(d)')" = "2" ] || fail "bots lost in handoff"
[ "$(api /api/automations | json 'len(d)')" = "1" ] || fail "automations lost in handoff"
LAST=$(api "/api/bots/$SCOUT/messages" | json "d[-1]['seq']")
api "/api/bots/$SCOUT/messages" '{"text":"still there?"}' >/dev/null
wait_for "$SCOUT" "e['type']=='text' and e['text'].startswith('Hello') and e['seq']>$LAST"

step "Models: free space is known, and a bot on a missing model takes the next one downloaded"
[ "$(api /api/models | json "d['free_bytes'] > 0 and all(s['bytes'] for s in d['suggested'])")" = "True" ] || fail "free space or model sizes missing"
[ "$(api /api/models | json "d['hardware']['ram_total'] > 0 and all(m['fit']['verdict'] for m in d['installed'] if not m['cloud']) and all(s['fit'] for s in d['suggested'])")" = "True" ] || { api /api/models; fail "no hardware or fit verdicts"; }
api /api/models | json "[m['fit'] for m in d['installed'] if m['name']=='gemma4:e4b'][0]"
api /api/models | json "[m['used_by'] for m in d['installed'] if m['name']=='qwen3:1.7b'][0]" | grep -q "Fleet" || fail "used_by missing"
# Deleting a model a bot uses moves the bot to another model.
api "/api/bots/$SCOUT/model" '{"model":"qwen3:0.6b"}' >/dev/null
OUT=$(api /api/models/delete '{"name":"qwen3:0.6b"}')
echo "$OUT"
echo "$OUT" | grep -q '"switched":\["Scout"\]' && echo "$OUT" | grep -q '"to":"qwen3:1.7b"' || fail "the bot was not moved off the deleted model"
[ "$(api /api/bots | json "[b['model'] for b in d if b['id']=='$SCOUT'][0]")" = "qwen3:1.7b" ] || fail "Scout still on the deleted model"
api "/api/bots/$SCOUT/model" '{"model":"not-downloaded:1b"}' >/dev/null
api /api/models/pull '{"name":"tinydolphin"}' >/dev/null
for _ in $(seq 100); do [ "$(api /api/bots | json "[b['model'] for b in d if b['id']=='$SCOUT'][0]")" = "tinydolphin" ] && break; sleep 0.2; done
[ "$(api /api/bots | json "[b['model'] for b in d if b['id']=='$SCOUT'][0]")" = "tinydolphin" ] || fail "the bot did not switch to the downloaded model"

step "Delete a bot"
api "/api/bots/$FLEET/delete" '{}' >/dev/null
[ "$(api /api/bots | json 'len(d)')" = "1" ] || fail "bot not deleted"
api "/api/bots/$SCOUT/delete" '{}' >/dev/null
[ "$(api /api/automations | json 'len(d)')" = "0" ] || fail "a deleted bot's automations remain"

echo
echo "smoke test passed"
