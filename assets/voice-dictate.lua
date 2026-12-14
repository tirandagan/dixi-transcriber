-- voice-dictate: push-to-talk dictation for Claude Code (or any app) with local models.
-- Managed by the voice-dictate Claude skill (~/.claude/skills/voice-dictate). Version 1.
-- Hold fn (Globe), speak, release: the transcript is pasted into the focused window and
-- stays on the clipboard so Cmd+V pastes it again. Press Return yourself to send it.
require("hs.ipc")  -- lets the `hs` command-line tool reload and inspect this config

local SERVER   = "http://127.0.0.1:8765"
local WAV      = os.getenv("HOME") .. "/voice-dictate/last.wav"
local KEYCODE  = 63                            -- fn / Globe
local MIN_SECS = 0.35                          -- shorter holds are ignored
local AUTO_ENTER = false                       -- true: press Return after pasting
local CLEANUP = true                           -- false: paste the raw transcript, no LLM cleanup
local TOGGLE_MODE = false                      -- false: hold fn to talk. true: tap fn to start, tap to stop
local APP      = os.getenv("HOME") .. "/voice-dictate"
local LABEL    = "com.voice-dictate.server"

-- Audible cues: any name from /System/Library/Sounds (Tink, Pop, Morse, Bottle, Glass...)
local START_SOUND = hs.sound.getByName("Tink")
local STOP_SOUND  = hs.sound.getByName("Pop")
local function cue(sound) if sound then sound:stop(); sound:play() end end

-- sox's `rec` lives in a different place on Apple-silicon and Intel Homebrew.
local REC
for _, p in ipairs({ "/opt/homebrew/bin/rec", "/usr/local/bin/rec" }) do
  if hs.fs.attributes(p) then REC = p; break end
end

local recTask, startedAt, cancelled = nil, 0, false
local menu = hs.menubar.new()
local function setIcon(s) menu:setTitle(s) end
setIcon("🎙")

local lastText = nil

-- The transcript stays on the clipboard afterwards, so Cmd+V pastes it again.
local function pasteText(text)
  lastText = text
  hs.pasteboard.setContents(text)
  hs.eventtap.keyStroke({ "cmd" }, "v", 0)
  if AUTO_ENTER then hs.timer.doAfter(0.08, function() hs.eventtap.keyStroke({}, "return", 0) end) end
end

local function startRecording()
  if recTask then return end
  if not REC then hs.alert.show("voice-dictate: sox `rec` not found. brew install sox"); return end
  cancelled = false
  startedAt = hs.timer.secondsSinceEpoch()
  os.remove(WAV)
  recTask = hs.task.new(REC, nil, { "-q", "-r", "16000", "-c", "1", "-b", "16", WAV })
  recTask:start()
  cue(START_SOUND)
  setIcon("🔴")
end

local function stopRecording()
  if not recTask then return end
  local task = recTask
  recTask = nil
  task:interrupt()                             -- SIGINT lets sox finish the WAV header
  cue(STOP_SOUND)
  local held = hs.timer.secondsSinceEpoch() - startedAt
  if cancelled or held < MIN_SECS then setIcon("🎙") return end
  setIcon("⏳")
  -- Watchdog: if the server dies mid-request the callback may never fire; do not leave ⏳ forever.
  local pending = true
  hs.timer.doAfter(60, function()
    if pending then pending = false; setIcon("🎙"); hs.alert.show("Dictation timed out; the server may be restarting") end
  end)
  hs.timer.doAfter(0.15, function()
    hs.http.asyncPost(SERVER .. "/transcribe" .. (CLEANUP and "" or "?raw=1"), WAV, nil, function(status, body)
      if not pending then return end
      pending = false
      setIcon("🎙")
      if status ~= 200 then
        hs.alert.show("Dictation failed (" .. tostring(status) .. "): " .. tostring(body))
        return
      end
      local text = (body or ""):gsub("^%s+", ""):gsub("%s+$", "")
      if text ~= "" then pasteText(text) end
    end)
  end)
end

-- Hold mode: fn down starts, fn up stops; any other key while held cancels, so fn shortcuts
-- (fn+arrows, fn+F-keys) still work normally. Toggle mode: each fn press flips recording.
-- Escape cancels a recording in either mode.
local tap = hs.eventtap.new({ hs.eventtap.event.types.flagsChanged, hs.eventtap.event.types.keyDown },
  function(e)
    if e:getType() == hs.eventtap.event.types.keyDown then
      if recTask and (not TOGGLE_MODE or e:getKeyCode() == 53) then cancelled = true; stopRecording() end
      return false
    end
    if e:getKeyCode() ~= KEYCODE then return false end
    local down = e:getFlags().fn
    if TOGGLE_MODE then
      if down then if recTask then stopRecording() else startRecording() end end
    else
      if down then startRecording() else stopRecording() end
    end
    return false
  end)
tap:start()

-- Learning loop: show the last pasted text, let the user fix it, send both versions to the server.
-- It diffs them, stores "wrong -> right" pairs and new names, and rebuilds its prompt at once.
local function correctLast()
  if not lastText then hs.alert.show("Nothing dictated yet"); return end
  local button, fixed = hs.dialog.textPrompt("Correct the last dictation",
    "Edit the text to what it should have been. Names and emails you fix are remembered.", lastText, "Learn", "Cancel")
  if button ~= "Learn" or fixed == lastText then return end
  local body = hs.json.encode({ pasted = lastText, corrected = fixed })
  hs.http.asyncPost(SERVER .. "/learn", body, { ["Content-Type"] = "application/json" }, function(status, resp)
    if status ~= 200 then hs.alert.show("Learn failed: " .. tostring(resp)); return end
    local r = hs.json.decode(resp) or {}
    local n = #(r.corrections or {}) + #(r.terms or {})
    hs.alert.show(n > 0 and ("Learned " .. n .. " thing(s): " .. table.concat(r.corrections or {}, "; ") .. " " .. table.concat(r.terms or {}, ", "))
      or "Nothing new to learn from that edit")
    lastText = fixed
    hs.pasteboard.setContents(fixed)
  end)
end

local function buildMenu()
  menu:setMenu({
    { title = "Hold fn to dictate", disabled = true },
    { title = "Correct last dictation...", fn = correctLast },
    { title = "Clean up with AI", checked = CLEANUP, fn = function() CLEANUP = not CLEANUP; buildMenu() end },
    { title = "Server status", fn = function()
        hs.http.asyncGet(SERVER .. "/health", nil, function(s) hs.alert.show(s == 200 and "Server ready" or "Server down") end)
      end },
    { title = "-" },
    { title = "Open history", fn = function() hs.execute("open -t '" .. APP .. "/history.jsonl'") end },
    { title = "Edit dictionary", fn = function() hs.execute("open -t '" .. APP .. "/dictionary.txt'") end },
    { title = "Edit corrections", fn = function() hs.execute("open -t '" .. APP .. "/corrections.txt'") end },
    { title = "Edit cleanup prompt", fn = function() hs.execute("open -t '" .. APP .. "/cleanup_prompt.txt'") end },
    { title = "Reload dictionary & prompt", fn = function()
        hs.http.asyncPost(SERVER .. "/reload", "", nil, function(s, b) hs.alert.show(s == 200 and ("Reloaded: " .. tostring(b)) or "Reload failed") end)
      end },
    { title = "Restart server", fn = function()
        local uid = hs.execute("id -u"):gsub("%s+", "")
        hs.execute("/bin/launchctl kickstart -k gui/" .. uid .. "/" .. LABEL)
        hs.alert.show("Server restarting (about 15 s)")
      end },
    { title = "-" },
    { title = "Reload config", fn = hs.reload },
  })
end
buildMenu()

-- Global handle so the skill's doctor script can inspect state through `hs -c`.
VoiceDictate = { version = 1, rec = REC, tap = tap, menu = menu }

hs.alert.show("Dictation ready: hold fn")
