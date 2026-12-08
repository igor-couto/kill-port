# bash completion for killport.

_killport() {
    local current="${COMP_WORDS[COMP_CWORD]}"

    # --timeout takes a value, so do not offer flags for its argument.
    if [[ "${COMP_WORDS[COMP_CWORD-1]}" == "--timeout" ]]; then
        return 0
    fi

    if [[ "${current}" == -* ]]; then
        COMPREPLY=($(compgen -W "-n --dry-run --json --list -q --quiet --skip-protected --timeout -h --help -V --version" -- "${current}"))
    fi
}

complete -F _killport killport
