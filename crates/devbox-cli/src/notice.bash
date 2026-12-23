# devbox: what the gateway says about a sleep (its warning with the seconds, that it was kept
# awake, that its memory is being saved, that it is awake again) is drawn by this shell itself,
# over its prompt, and the prompt comes back under it with what was typed. Only a shell that
# waits at its prompt draws, never one in the editor. `devbox nudge --tell` writes the notice
# and sends SIGWINCH, the one signal whose trap bash runs while it waits for a key.
if [ -n "${BASH_VERSION-}" ] && [ -t 0 ] && [ "${TERM_PROGRAM-}" != vscode ] &&
  { [ "${BASH_VERSINFO[0]}" -gt 4 ] || { [ "${BASH_VERSINFO[0]}" -eq 4 ] && [ "${BASH_VERSINFO[1]}" -ge 4 ]; }; }; then
  case $- in *i*)
    __devbox_seq='' __devbox_sub='' __devbox_state='' __devbox_hs='' __devbox_rows='' __devbox_width=0 __devbox_at=0
    __devbox_owed='' __devbox_asked=0

    # Before every prompt: the shell is at its prompt from here, and a line drawn over the
    # prompt before is no longer just over this one.
    __devbox_prompt() {
      local kept=$?
      __devbox_at=1 __devbox_rows='' __devbox_owed=''
      if [ -n "$__devbox_hs" ]; then
        bind "set horizontal-scroll-mode $__devbox_hs" 2>/dev/null
        __devbox_hs='' __devbox_state=''
      fi
      return "$kept"
    }

    # The two places bash tells a shell that it shows its prompt (PROMPT_COMMAND) and that it
    # runs a command (PS0), put back if something else set them since.
    __devbox_hooks() {
      case ${PS0-} in
        *__devbox_at=0*) ;;
        *) PS0='${__devbox_ps0[$((__devbox_at=0))]}'${PS0-} ;;
      esac
      case "${PROMPT_COMMAND[*]-}" in
        *__devbox_prompt*) ;;
        *)
          if [ "${BASH_VERSINFO[0]}" -gt 5 ] || { [ "${BASH_VERSINFO[0]}" -eq 5 ] && [ "${BASH_VERSINFO[1]}" -ge 1 ]; }; then
            PROMPT_COMMAND+=(__devbox_prompt)
          else
            PROMPT_COMMAND=${PROMPT_COMMAND:+$PROMPT_COMMAND$'\n'}__devbox_prompt
          fi
          ;;
      esac
    }

    # Has readline draw the prompt and what is typed again, where the cursor is: it does that
    # when the window's size changes, so `devbox session redraw` makes it one row taller and,
    # once this shell has answered that readline took it for that, as it was.
    __devbox_redraw() {
      : "$("$__devbox_bin" session redraw "$$" >/dev/null 2>&1 &)"
    }

    __devbox_notice() {
      local kept=$? seq sub kind expires width text end now cols rows
      if [ "$__devbox_at" = 1 ] && [ -r "$__devbox_dir/notice" ] &&
        { IFS=$'\t' read -r seq sub kind expires width && IFS= read -r text && IFS= read -r end; } \
          <"$__devbox_dir/notice" 2>/dev/null && [ "$end" = end ]; then
        __devbox_hooks
        if [ "$seq" != "$__devbox_seq" ]; then
          printf -v now '%(%s)T' -1
          if [ "$now" -le "$expires" ] 2>/dev/null; then
            __devbox_seq=$seq __devbox_sub=''
            if [ -z "$__devbox_hs" ]; then
              # What is typed is drawn on one row while the line is drawn, so that the row
              # above the cursor is the row above the prompt, however long it is.
              case $(bind -v 2>/dev/null) in
                *'horizontal-scroll-mode on'*) __devbox_hs=on ;;
                *) __devbox_hs=off ;;
              esac
              bind 'set horizontal-scroll-mode on' 2>/dev/null
              __devbox_state=prep
              __devbox_redraw
            else
              __devbox_state=draw
            fi
          fi
        elif [ "$__devbox_state" = prep ]; then
          __devbox_state=draw
        elif [ "$__devbox_state" = drawn ] && [ "$sub" != "$__devbox_sub" ] &&
          [ -n "$__devbox_hs" ] && [ -n "$__devbox_rows" ]; then
          __devbox_state=tick
        fi
        case $__devbox_state in draw | tick)
          cols=${COLUMNS:-80}
          [ "$cols" -gt 0 ] 2>/dev/null || cols=80
          rows=$(((width + cols - 1) / cols))
          [ "$rows" -ge 1 ] 2>/dev/null || rows=1
          if [ "$__devbox_state" = tick ] && [ "$rows" = "$__devbox_rows" ]; then
            # The seconds, in place: the cursor comes back to where it was.
            printf '\0337\033[%dA\r\033[1m%-*s\033[0m\0338' "$rows" "$__devbox_width" "$text"
          else
            [ -z "$__devbox_rows" ] || printf '\033[%dA' "$__devbox_rows"
            printf '\r\033[J\033[1m%s\033[0m\r\n' "$text"
            # The prompt is gone from here, until readline draws for a window of another size.
            __devbox_owed="${LINES-} ${COLUMNS-}" __devbox_asked=0
          fi
          __devbox_rows=$rows __devbox_width=$width __devbox_sub=$sub __devbox_state=drawn
          printf '%s %s\n' "$__devbox_start" "$seq" 2>/dev/null >"$__devbox_dir/shells/$$"
          if [ "$kind" != warning ]; then
            bind "set horizontal-scroll-mode $__devbox_hs" 2>/dev/null
            __devbox_hs=''
          fi
          ;;
        esac
      fi
      # The prompt under a line: readline drew it again once it took the window for another
      # size than when the line was drawn (it draws for nothing else, and this runs after it).
      # Until then, whenever this runs and no redraw is under way, one is asked for: after the
      # line, and again when the terminal's client next sets its size.
      if [ -n "$__devbox_owed" ]; then
        if [ "${LINES-} ${COLUMNS-}" != "$__devbox_owed" ]; then
          __devbox_owed=''
        elif [ ! -e "$__devbox_dir/shells/$$.redraw" ] && [ "$__devbox_asked" -lt 3 ]; then
          __devbox_asked=$((__devbox_asked + 1))
          __devbox_redraw
        fi
      fi
      # Answers `devbox session redraw`: the rows readline takes the window to have. Added to the
      # file, never over it: a file that is emptied first is empty for as long as the disk takes.
      [ ! -e "$__devbox_dir/shells/$$.redraw" ] ||
        printf '%s\n' "${LINES-}" 2>/dev/null >>"$__devbox_dir/shells/$$.redraw"
      return "$kept"
    }

    __devbox_load() {
      local stat seq prev
      read -r stat </proc/$$/stat || return 0
      # shellcheck disable=SC2086 # the fields of /proc/<pid>/stat after the name
      set -- ${stat##*) }
      __devbox_start=${20}
      mkdir -p "$__devbox_dir/shells" 2>/dev/null || return 0
      printf '%s -\n' "$__devbox_start" 2>/dev/null >"$__devbox_dir/shells/$$" || return 0
      # A notice from before this shell opened is not for it.
      if [ -r "$__devbox_dir/notice" ] && IFS=$'\t' read -r seq _ <"$__devbox_dir/notice"; then
        __devbox_seq=$seq
      fi
      __devbox_hooks
      prev=$(trap -p WINCH)
      case $prev in
        *__devbox_notice*) return 0 ;;
        '') ;;
        *)
          eval "set -- $prev"
          prev=$3
          ;;
      esac
      # shellcheck disable=SC2064 # the trap there was is kept, after this one
      trap "__devbox_notice${prev:+; $prev}" WINCH
    }
    __devbox_load
    ;;
  esac
fi
