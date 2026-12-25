def --env --wrapped gd [...args] {
    # 非互動式 shell = agent 或腳本(Claude Code 會把 alias cd=gd 一起帶進去)。它們的
    # cd 必須就是原生 cd:不搜尋、不套 link、不記錄,`cd config` 也是指 ./config。
    # 在那裡要用 gd 的子指令,打 `command gd list`。
    if not $nu.is-interactive {
        if ($args | is-empty) { cd } else { cd $args.0 }
        return
    }
    let first = $args.0?
    let info_cmds = [link unlink config list clean export init doctor setup --update boost unboost version help hook -h --help -V --version]
    if ($first | is-not-empty) and ($first in $info_cmds) {
        ^gd ...$args
        return
    }
    if ($first == "-") {
        cd -
        return
    }
    let result = (^gd ...$args | str trim)
    if ($result | is-not-empty) { cd $result }
}
