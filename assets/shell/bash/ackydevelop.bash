# ackyDevelop's shell integration for bash 3.2 and later (#38).
#
# The app starts bash with PROMPT_COMMAND reading this file, so it runs at
# the first prompt, after all of the user's start-up files. If they set their
# own PROMPT_COMMAND without keeping what was there, it never runs, and the
# app reads the shell's folder from its process instead.
_acky_code=$?

# $1 as it goes in a URL.
_acky_url() {
  local LC_ALL=C i c n
  for ((i = 0; i < ${#1}; i++)); do
    c=${1:i:1}
    case $c in
      [A-Za-z0-9/._~-]) printf %s "$c" ;;
      *)
        printf -v n %d "'$c"
        printf %%%02X $((n & 255))
        ;;
    esac
  done
}

# Before each prompt: how the last command went, the folder, and marks around
# the prompt. Passes the last command's status on.
_acky_prompt() {
  local code=$? dir=$PWD
  case $dir in
    # Only for names that need it: this starts a process.
    *[!A-Za-z0-9/._~-]*) dir=$(_acky_url "$dir") ;;
  esac
  printf '\e]133;D;%d\a\e]7;file://%s%s\a' "$code" "${HOSTNAME-}" "$dir"
  # Both marks are in the prompt, so one that's set afresh each time has
  # neither. The second ends at Enter; bash won't redraw the prompt itself.
  case ${PS1-} in
    *'133;A'*) ;;
    *) PS1='\[\e]133;A;redraw=0\a\]'"${PS1-}"'\[\e]133;I\a\]' ;;
  esac
  return "$code"
}

# From here on, call it directly, and don't pass it to other programs.
export -n PROMPT_COMMAND
PROMPT_COMMAND=${PROMPT_COMMAND//". '${BASH_SOURCE[0]}'"/_acky_prompt}

# sudo drops TERMINFO, without which programs don't know this terminal.
if [ -n "${TERMINFO-}" ]; then
  case $(type -t sudo) in
    file)
      sudo() {
        case ${1--} in
          -*) command sudo "$@" ;;
          *) command sudo TERMINFO="$TERMINFO" "$@" ;;
        esac
      }
      ;;
  esac
fi

(exit "$_acky_code")
_acky_prompt
