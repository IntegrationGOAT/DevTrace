# ============================================================================
# DevTrace shell integration for zsh
# ----------------------------------------------------------------------------
# Logs every failing command to the systemd journal (as the `zsh` identifier
# at error priority), where the devtrace daemon picks it up, groups it into
# incidents, and can investigate it with AI.
#
# Tracked events:
#   * command not found      -> "command not found: <cmd>"
#   * any nonzero exit code  -> "command failed (exit <rc>): <cmd>"
#
# Sourced from ~/.zshrc:
#   [ -f "$HOME/.config/devtrace/shell-integration.zsh" ] && \
#       source "$HOME/.config/devtrace/shell-integration.zsh"
# ============================================================================

# Only install once (protects against double-sourcing).
if [[ -n "${_DEVTRACE_SHELL_INTEGRATION:-}" ]]; then
  return 0
fi
_DEVTRACE_SHELL_INTEGRATION=1

# Send one message to the journal at error priority.
_devtrace_log() {
  if command -v systemd-cat >/dev/null 2>&1; then
    print -r -- "$1" | systemd-cat -t zsh -p err 2>/dev/null
  elif command -v logger >/dev/null 2>&1; then
    logger -t zsh -p user.err -- "$1" 2>/dev/null
  fi
}

# --- noise filter ------------------------------------------------------------
# Skip commands that are empty, shell prompt transcripts (e.g. pasted lines
# containing ❯ or bare directory echoes), or interactive cancellation codes.
_devtrace_is_noise() {
  local cmd="$1"
  local trimmed="${cmd#"${cmd%%[![:space:]]*}"}"
  trimmed="${trimmed%"${trimmed##*[![:space:]]}"}"

  # Empty or whitespace-only
  [[ -z "$trimmed" ]] && return 0

  # Contains prompt glyphs (copied/pasted terminal output such as "❯ cd ...")
  if [[ "$trimmed" == *"❯"* || "$trimmed" == *"➜"* ]]; then
    return 0
  fi

  # Bare path / directory echo with no command (e.g. "~/Projects/devtrace")
  if [[ "$trimmed" == "~/"* || "$trimmed" == "~" || "$trimmed" == "/"* ]]; then
    if [[ "$trimmed" != *" "* ]]; then
      return 0
    fi
  fi

  return 1
}

# --- command not found -------------------------------------------------------
# Preserve any pre-existing handler (e.g. pkgfile suggestions) by renaming it,
# then install ours on top. The standard zsh error message keeps printing to
# stderr so the terminal looks exactly as before.
if typeset -f command_not_found_handler >/dev/null; then
  eval "$(functions command_not_found_handler | sed 's/^command_not_found_handler /devtrace_orig_cnfh /; s/^command_not_found_handler()/devtrace_orig_cnfh()/')"
fi

command_not_found_handler() {
  if typeset -f devtrace_orig_cnfh >/dev/null 2>&1; then
    devtrace_orig_cnfh "$@"
  else
    print -u2 -- "zsh: command not found: $1"
  fi
  if ! _devtrace_is_noise "$1"; then
    _devtrace_log "command not found: $1"
  fi
  # Mark it so the exit-code hook below does not log the same failure twice.
  _devtrace_skip_rc_log=1
  return 127
}

# --- every failing command ---------------------------------------------------
# preexec remembers the command line; precmd (runs before each new prompt)
# checks the previous exit status and logs failures.
_devtrace_last_cmd=""
_devtrace_skip_rc_log=0

_devtrace_preexec() {
  _devtrace_last_cmd="$1"
  _devtrace_skip_rc_log=0
}

_devtrace_precmd() {
  local rc=$?
  # Only log genuine failures (ignore exit 0, Ctrl-C/SIGINT=130, Ctrl-Z=148)
  if [[ $rc -ne 0 && $rc -ne 130 && $rc -ne 148 && -n "$_devtrace_last_cmd" && $_devtrace_skip_rc_log -eq 0 ]]; then
    if ! _devtrace_is_noise "$_devtrace_last_cmd"; then
      _devtrace_log "command failed (exit $rc): $_devtrace_last_cmd"
    fi
  fi
  _devtrace_last_cmd=""
  _devtrace_skip_rc_log=0
}

autoload -Uz add-zsh-hook
add-zsh-hook preexec _devtrace_preexec
add-zsh-hook precmd _devtrace_precmd