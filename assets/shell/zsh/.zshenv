# ackyDevelop's shell integration for zsh (#38).
#
# zsh reads this first because the app pointed ZDOTDIR at this folder. Put
# ZDOTDIR back and read the user's own file, so the rest of their start-up
# files are found and run as if this one weren't here.
if [[ -n ${ACKY_ZDOTDIR+x} ]]; then
  export ZDOTDIR=$ACKY_ZDOTDIR
  unset ACKY_ZDOTDIR
else
  unset ZDOTDIR
fi
if [[ -r ${ZDOTDIR-$HOME}/.zshenv ]]; then
  source ${ZDOTDIR-$HOME}/.zshenv
fi

if [[ -o interactive ]]; then
  # $1 as it goes in a URL, in REPLY.
  _acky_url() {
    emulate -L zsh
    setopt no_multibyte
    local LC_ALL=C c
    REPLY=
    for c in ${(s::)1}; do
      if [[ $c == [A-Za-z0-9/._~-] ]]; then
        REPLY+=$c
      else
        REPLY+=%${(l:2::0:)$(( [##16] #c ))}
      fi
    done
  }

  # Before each prompt: how the last command went, the folder, a prompt.
  _acky_precmd() {
    local code=$?
    emulate -L zsh
    if [[ -n $_acky_ran ]]; then
      printf '\e]133;D;%d\a' $code
      _acky_ran=
    elif (( ! ${+_acky_ready} )); then
      typeset -g _acky_ready=1
      # sudo drops TERMINFO, without which programs don't know this terminal.
      if [[ -n $TERMINFO ]] && (( ! ${+functions[sudo]} && ${+commands[sudo]} )); then
        functions[sudo]='
          if [[ $# -eq 0 || $1 == -* ]]; then command sudo "$@"
          else command sudo TERMINFO="$TERMINFO" "$@"; fi'
      fi
    fi
    local REPLY
    _acky_url "$PWD"
    printf '\e]7;file://%s%s\a\e]133;A\a' "$HOST" "$REPLY"
  }

  _acky_preexec() {
    typeset -g _acky_ran=1
    printf '\e]133;C\a'
  }

  typeset -ga precmd_functions preexec_functions
  precmd_functions+=(_acky_precmd)
  preexec_functions+=(_acky_preexec)
fi
