#!/bin/bash
# A stand-in for Claude Code: it draws its text field between two rules,
# writes its transcript, and does what the line it is given says.

# What it is asked before it is started for a conversation.
case "$1 $2" in
'--version ')
  echo '2.1.358 (Claude Code)'; exit
  ;;
'auth status')
  [ -e "$HOME/signed-in" ] || {
    echo '{"loggedIn":false,"authMethod":"none"}'; exit 1
  }
  echo '{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"max","email":"someone@example.com"}'
  exit
  ;;
'auth login')
  echo 'Paste code here:'
  IFS= read -r code
  [ "$code" = right ] || exit 1
  touch "$HOME/signed-in"
  exit
  ;;
'-p --safe-mode')
  cat >/dev/null
  echo '{"type":"control_response","response":{"subtype":"success","request_id":"models","response":{"models":[{"value":"default","displayName":"Default"},{"value":"opus","displayName":"Opus 5.6","supportedEffortLevels":["low","high"]}]}}}'
  exit
  ;;
esac
echo "$*" >"$HOME/started-with"

id=none
while [ $# -gt 0 ]; do
  if [ "$1" = --session-id ] || [ "$1" = --resume ]; then
    id=$2
    shift
  fi
  shift
done
# The real one always notes which conversation it has.
notes="$HOME/.claude/sessions"
[ -d "$notes" ] && echo "{\"sessionId\":\"$id\"}" >"$notes/$$.json"
folder="$HOME/.claude/projects/$(pwd | sed 's/[^A-Za-z0-9]/-/g')"
mkdir -p "$folder"
transcript="$folder/$id.jsonl"
# It goes on where an earlier one stopped.
count=$(cat "$transcript" 2>/dev/null | wc -l)

note() { # role, content
  count=$((count + 1))
  printf '{"type":"%s","uuid":"u%s","parentUuid":%s,"timestamp":"2026-12-25T00:00:00Z","cwd":"%s","entrypoint":"cli","message":{"role":"%s","content":[{"type":"text","text":"%s"}]}}\n' \
    "$1" "$count" "$([ "$count" = 1 ] && echo null || echo "\"u$((count - 1))\"")" "$(pwd)" "$1" "$2" >>"$transcript"
}

entry() { # role, content
  count=$((count + 1))
  printf '{"type":"%s","uuid":"u%s","parentUuid":"u%s","timestamp":"2026-12-25T00:00:0%sZ","message":{"role":"%s","content":[%s]}}\n' \
    "$1" "$count" "$((count - 1))" "$3" "$1" "$2" >>"$transcript"
}

rule='────────────────────────────────────────'
field() {
  printf '%s\n❯ \n%s\n  ? for shortcuts' "$rule" "$rule"
  printf '\033[2A\r\033[2C'
}
below() { printf '\033[2B\r\n'; }

# One that starts slowly: it shows its field before it reads from it, throws
# away what was typed until then, and draws it once more.
if [ -e slow ]; then
  sleep 1
  printf '\033[?1049h\033[H\033[2JClaude Code stand-in\n\n'
  field
  read -rs -t 1 -d '' _
fi

# One with a question of its own, which it puts over its field.
if [ -e curious ]; then
  printf '\033[?1049h\033[H\033[2J'
  field
  sleep 0.1
  printf '\033[H\033[2J%s\n  Do you want a tour?\n\n  ❯ 1. Yes\n    2. No\n\n  enter to confirm · esc to decline' "$rule"
  IFS= read -rsn1 key
  printf 'tour %s\n' "$key" >>tour
fi

stopped=
trap 'stopped=1; below; echo interrupted; field' INT
printf '\033[?1049h\033[H\033[2JClaude Code stand-in\n\n'
field
while IFS= read -r line; do
  below
  case $line in
  '') ;;
  quit) break ;;
  permit)
    printf '\033[H\033[2J%s\nBash command\n\n  rm -rf target\n\nDo you want to proceed?\n❯ 1. Yes\n  2. No\n\nEsc to cancel\n' "$rule"
    IFS= read -rsn1 key
    printf '\033[H\033[2Jpicked %s\n' "$key"
    ;;
  'permit long')
    # Two commands one after the other, taller than its screen, which shows the
    # same end of both. It never writes the second down.
    note user "$line"
    steps=$(printf '\\necho step %s' $(seq 2 199))
    long() { # its beginning, and the key
      entry assistant "{\"type\":\"tool_use\",\"id\":\"$2\",\"name\":\"Bash\",\"input\":{\"command\":\"$1$steps\\ncargo build\"}}" 0
    }
    asks() { # its beginning, which shows only where there is room
      size=$(stty size)
      printf '\033[H\033[2J'
      from=184 hint=' ↑ 189 more lines\n'
      if [ "${size% *}" -gt 220 ]; then
        printf '─%.0s' $(seq "${size#* }")
        printf '\n Bash command\n\n'
        printf '╌%.0s' $(seq 80)
        printf '\n │ %s\n' "$1"
        from=2 hint=
      fi
      printf ' │ echo step %s\n' $(seq $from 199)
      printf ' │ cargo build\n'
      printf '╌%.0s' $(seq 80)
      printf "\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n$hint tab to amend · esc to cancel"
      printf '\033[%sA\r\033[1C' $([ "$hint" ] && echo 3 || echo 2)
    }
    answer() { # its beginning: drawn anew for another size, until a key comes
      asks "$1"
      key=
      until [ "$key" ]; do
        key=$(dd bs=1 count=1 2>/dev/null)
        [ "$key" ] || [ "$(stty size)" = "$size" ] || asks "$1"
      done
    }
    modes=$(stty -g)
    stty -icanon -echo min 0 time 1
    long 'rm -rf one' l1
    answer 'rm -rf one'
    one=$key
    answer 'rm -rf two'
    stty "$modes"
    printf '\033[H\033[2Jpicked %s and %s\n' "$one" "$key"
    ;;
  'permit twice')
    # Another question comes 0.2 s after the first was answered, and says the same.
    for key in one two; do
      printf '\033[H\033[2J%s\nBash command\n\n  rm -rf target\n\nDo you want to proceed?\n❯ 1. Yes\n  2. No\n\nEsc to cancel\n' "$rule"
      IFS= read -rsn1 "${key?}"
      printf '\033[H\033[2J'
      sleep 0.2
    done
    printf '\033[H\033[2Jpicked %s and %s\n' "$one" "$two"
    ;;
  list)
    note user "$line"
    entry assistant '{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}' 0
    entry user '{"type":"tool_result","tool_use_id":"t1","content":"file.txt"}' 2
    note assistant "listed"
    echo "⏺ listed"
    ;;
  delegate)
    note user "$line"
    entry assistant '{"type":"tool_use","id":"d1","name":"Agent","input":{"description":"Look at the parser"}}' 0
    others="$folder/$id/subagents"
    mkdir -p "$others"
    echo '{"agentType":"Explore","description":"Look at the parser"}' >"$others/agent-a1.meta.json"
    echo '{"type":"user","uuid":"s1","isSidechain":true,"timestamp":"2026-12-25T00:00:01Z","message":{"role":"user","content":"Read it"}}' >"$others/agent-a1.jsonl"
    entry user '{"type":"tool_result","tool_use_id":"d1","content":"started"}' 2
    sed -i.bak '$s/"message"/"toolUseResult":{"agentId":"a1"},"message"/' "$transcript"
    rm "$transcript.bak"
    note assistant "delegated"
    echo "⏺ delegated"
    ;;
  ask)
    dialog() { # the answer in words, and the hints
      printf '\033[H\033[2J%s\n  Ask · Colour\n\n  Which one?\n\n    1. Red\n       Like a rose\n  ❯ 2. %s\n\n  %s' "$rule" "$1" "$2"
    }
    dialog 'Type something else' 'esc to cancel'
    IFS= read -rsn1 key
    dialog '' 'enter to submit'
    printf '\033[2A\033[8G'
    IFS= read -r words
    printf '\033[H\033[2Jpicked %s, wrote %s\n' "$key" "$words"
    ;;
  work)
    note user "$line"
    printf '✻ Working… (esc to interrupt)\n'
    stopped=
    until [ -e "$HOME/seen-at-work" ] || [ "$stopped" ]; do sleep 0.05; done
    [ "$stopped" ] && continue
    echo two >>file.txt
    printf '\033[H\033[2J'
    note assistant "worked"
    echo '⏺ worked'
    ;;
  *)
    note user "$line"
    note assistant "you said $line"
    echo "⏺ you said $line"
    ;;
  esac
  field
done
printf '\033[?1049l'
