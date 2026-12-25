__gd_bin() { command gd "$@"; }

__gd_hook() {
    __gd_bin hook "$PWD" &>/dev/null &
}

PROMPT_COMMAND="__gd_hook;${PROMPT_COMMAND}"

gd() {
    # 非互動式 shell = agent 或腳本(Claude Code 會把 alias cd=gd 一起帶進去)。它們的
    # cd 必須就是原生 cd:不搜尋、不套 link、不記錄,`cd config` 也是指 ./config。
    # 在那裡要用 gd 的子指令,打 `command gd list`。
    [[ $- == *i* ]] || { builtin cd "$@"; return; }

    case "$1" in
        link|unlink|config|list|clean|export|init|doctor|setup|"--update"|boost|unboost|version|help|hook|"-h"|"--help"|"-V"|"--version")
            __gd_bin "$@"
            return $?
            ;;
        -)
            builtin cd -
            return $?
            ;;
    esac

    local result
    result="$(__gd_bin "$@")" || return $?
    # 用明確的 if：沒有輸出就單純不跳轉，不要讓 test 的 false 變成函式的失敗狀態
    if [ -n "$result" ]; then
        builtin cd -- "$result"
    fi
}

_gd_complete() {
    local cur="${COMP_WORDS[COMP_CWORD]}"
    if [ "$COMP_CWORD" -eq 1 ]; then
        COMPREPLY=( $(compgen -W "link unlink config list clean export init doctor help" -- "$cur") )
    fi
}
complete -F _gd_complete gd
