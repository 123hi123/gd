# fish 的 `cd -` 是 cd 這個「函式」處理的,builtin cd 不認得,所以先留一份原版給 gd 用。
# gd 裡面不能直接寫 cd:`alias cd gd` 之後會一直呼叫到自己。
functions -q __gd_cd; or functions --copy cd __gd_cd

function __gd_hook --on-variable PWD
    status is-interactive; or return
    command gd hook "$PWD" &>/dev/null &
end

function gd
    # 非互動式 shell = agent 或腳本(Claude Code 會把 alias cd=gd 一起帶進去)。它們的
    # cd 必須就是原生 cd:不搜尋、不套 link、不記錄,`cd config` 也是指 ./config。
    # 在那裡要用 gd 的子指令,打 `command gd list`。
    if not status is-interactive
        __gd_cd $argv
        return
    end

    switch $argv[1]
        case link unlink config list clean export init doctor setup '--update' boost unboost version help hook '-h' '--help' '-V' '--version'
            command gd $argv
            return $status
        case '-'
            __gd_cd -
            return $status
    end

    set -l result (command gd $argv)
    or return $status
    # 用明確的 if：沒有輸出就單純不跳轉，不要讓 test 的 false 變成函式的失敗狀態
    if test -n "$result"
        __gd_cd $result
    end
end

complete -c gd -f -a "link unlink config list clean export init doctor help"
