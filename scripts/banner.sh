#!/bin/bash
# One-time welcome banner. Prints the art and credits the first time the skill is used on this
# machine, then stays silent. The marker lives in the install folder, not in the skill, so a public
# copy of the skill carries no per-user state.
#   banner.sh           print once, then create the marker
#   banner.sh --always  print regardless (for README screenshots or when the user asks to see it)

MARK="$HOME/voice-dictate/.welcomed"
if [ "${1:-}" != "--always" ] && [ -f "$MARK" ]; then exit 0; fi

cat <<'EOF'

                 .-""""-.
                /  _  _  \                     .-------------------------.
               |  (o)(o)  |      )))           |  $ claude                |
               |    __    |    )))   )))       |                          |
                \  (__)  /   )))   )))   )))   |  > hold fn, speak,       |
                 '-.__.-'                      |    release: text pasted  |
              .--'      '--.                   |                          |
             /   |      |   \                  |  _.-~-._.-~-._.-~-._.-~  |
            /    |      |    \                 '-------------------------'
           /     |      |     \                  ______________|___________
          /______|      |______\                /__________________________\

           v o i c e - d i c t a t e      talk to Claude Code, all on your Mac

           Made by Tiran Dagan  <tiran@tirandagan.com>
           Speech: Cohere Transcribe 2 Nano  |  Cleanup: Qwen3 4B on MLX  |  Keys: Hammerspoon

EOF

mkdir -p "$(dirname "$MARK")" && touch "$MARK"
