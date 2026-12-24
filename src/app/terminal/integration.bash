# Loaded as Bash's interactive init file. Preserve the user's prompt hooks.
if [[ -r /etc/bash.bashrc ]]; then
    source /etc/bash.bashrc
fi
if [[ -r "$HOME/.bashrc" ]]; then
    source "$HOME/.bashrc"
fi

__rust_code_prompt() {
    local rc=$?
    printf '\033]633;D;%d\007' "$rc"
    printf '\033]633;P;Cwd=%s\007' "$PWD"
    printf '\033]633;A\007'
    return "$rc"
}

if [[ $(declare -p PROMPT_COMMAND 2>/dev/null) = "declare -a"* ]]; then
    PROMPT_COMMAND=(__rust_code_prompt "${PROMPT_COMMAND[@]}")
else
    PROMPT_COMMAND="__rust_code_prompt${PROMPT_COMMAND:+; $PROMPT_COMMAND}"
fi
PS0=$'\033]633;C\007'"$PS0"
PS1="$PS1"'\[\033]633;B\007\]'
