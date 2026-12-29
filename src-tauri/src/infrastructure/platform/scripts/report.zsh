# Loaded as .zshenv from a folder of the app's own. Puts the user's folder back first, so their files
# load as always. Then reports, before each prompt, how the last command ended and the current folder.
if [[ -n ${NEX_ZDOTDIR+x} ]]; then
  export ZDOTDIR=$NEX_ZDOTDIR
  unset NEX_ZDOTDIR
else
  unset ZDOTDIR
fi
[[ -r ${ZDOTDIR:-$HOME}/.zshenv ]] && source ${ZDOTDIR:-$HOME}/.zshenv
if [[ -o interactive ]]; then
  _nex_report() { printf '\e]133;D;%s\a\e]7;file://%s%s\a' $? $HOST ${PWD//\%/%25} }
  typeset -ga precmd_functions
  precmd_functions=(_nex_report $precmd_functions)
fi
