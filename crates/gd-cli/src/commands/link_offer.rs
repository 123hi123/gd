//! 「你常來這裡,要不要 link?」同一個目錄跳到第 5 次時問一次;拒絕就等第 50 次、
//! 第 500 次……(每次 ×10),也可以選擇這個路徑不再問。
//!
//! 鐵則:這裡出任何錯都不能弄丟使用者的跳轉。問不成就算了,呼叫端照樣把路徑
//! 印給 shell。

use crate::cli::Cli;
use crate::i18n::Lang;
use clap::CommandFactory;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use crossterm::terminal;
use gd_core::db::KeyStore;
use gd_core::path::display_with_tilde;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::time::Duration;

/// 使用者停手這麼久(毫秒)才跳出問題,理由見 [`is_typing`]。
const QUIET_MS: i32 = 300;

/// 記一次跳轉,次數到了就問。
pub fn run(store: &mut KeyStore, query: &str, target: &Path) {
    let target = std::fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
    if !worth_linking(query, &target) || store.is_linked(&target) {
        return;
    }
    let outcome = match store.count_jump(&target) {
        Ok((jumps, Some(ask_at))) if jumps >= ask_at => ask(store, query, &target, jumps, ask_at),
        Ok(_) => return,
        Err(e) => Err(e.into()),
    };
    if let Err(e) = outcome {
        eprintln!("gd: link offer failed: {e}");
    }
}

/// `cd ..`、`cd /`、`cd ~` 本來就比任何 link 短,問了只是打擾。
fn worth_linking(query: &str, target: &Path) -> bool {
    !query.chars().all(|c| matches!(c, '.' | '/')) && dirs::home_dir().as_deref() != Some(target)
}

enum Answer {
    Yes,
    Later,
    Never,
}

fn ask(
    store: &mut KeyStore,
    query: &str,
    target: &Path,
    jumps: u64,
    ask_at: u64,
) -> anyhow::Result<()> {
    let lang = Lang::resolve(store.get_setting("language").as_deref());
    let mut tty = File::options().read(true).write(true).open("/dev/tty")?;
    if !in_foreground(&tty) {
        return Ok(());
    }
    let _raw = RawMode::enter()?;
    if is_typing(&tty) {
        return Ok(());
    }

    let place = display_with_tilde(target);
    let later = ask_at * 10;
    let (header, question) = match lang {
        Lang::En => (
            format!("{jumps} jumps to {place}"),
            format!("Link it?  [y] yes  [n] not now, ask at {later}  [d] don't ask for this path  "),
        ),
        Lang::Zh => (
            format!("去過 {jumps} 次了：{place}"),
            format!("要 link 嗎？  [y] 要  [n] 先不要，{later} 次再問  [d] 這個路徑不再問  "),
        ),
    };

    // raw mode 下換行要自己補 \r。
    write!(tty, "{header}\r\n")?;
    loop {
        write!(tty, "{question}")?;
        match read_answer()? {
            Answer::Yes => {
                write!(tty, "y\r\n")?;
                let suggested = suggest(store, query, target, lang);
                if let Some(name) = read_name(&mut tty, store, suggested, lang)? {
                    store.add_link(&name, target)?;
                    match lang {
                        Lang::En => write!(tty, "linked {name} → {place} (skip it once: gd {name} -uk)\r\n")?,
                        Lang::Zh => write!(tty, "已 link：{name} → {place}（單次不走 link：gd {name} -uk）\r\n")?,
                    }
                    return Ok(());
                }
                // Esc 退回來:重新問一次
            }
            Answer::Later => {
                write!(tty, "n\r\n")?;
                store.postpone_link_offer(target)?;
                return Ok(());
            }
            Answer::Never => {
                write!(tty, "d\r\n")?;
                store.mute_link_offer(target)?;
                return Ok(());
            }
        }
    }
}

/// 其他按鍵(包括 Enter)一律不理:這個問題是突然冒出來的,不能讓順手按到的
/// 鍵變成答案。
fn read_answer() -> io::Result<Answer> {
    loop {
        let key = read_key()?;
        if is_ctrl(key) {
            // 其他 Ctrl 組合不算回答:Ctrl-D 不是 d
            if key.code == KeyCode::Char('c') {
                return Ok(Answer::Later);
            }
            continue;
        }
        match key.code {
            KeyCode::Char('y' | 'Y') => return Ok(Answer::Yes),
            KeyCode::Char('n' | 'N') | KeyCode::Esc => return Ok(Answer::Later),
            KeyCode::Char('d' | 'D') => return Ok(Answer::Never),
            _ => {}
        }
    }
}

/// 編輯 link 名稱。Enter 確定(不能用的名稱會說明原因並留在這裡),Esc 回傳 `None`。
fn read_name(
    tty: &mut File,
    store: &KeyStore,
    mut name: String,
    lang: Lang,
) -> io::Result<Option<String>> {
    let label = lang.pick("name (Enter to save, Esc to go back): ", "名稱（Enter 確定、Esc 返回）：");
    loop {
        write!(tty, "\r\x1b[K{label}{name}")?;
        let key = read_key()?;
        match key.code {
            KeyCode::Enter => {
                write!(tty, "\r\n")?;
                let Some(problem) = problem_with(store, &name, lang) else {
                    return Ok(Some(name));
                };
                write!(tty, "{problem}\r\n")?;
            }
            KeyCode::Char('c') if is_ctrl(key) => {
                write!(tty, "\r\n")?;
                return Ok(None);
            }
            KeyCode::Esc => {
                write!(tty, "\r\n")?;
                return Ok(None);
            }
            KeyCode::Char('u') if is_ctrl(key) => name.clear(),
            KeyCode::Char(c) if !is_ctrl(key) => name.push(c),
            KeyCode::Backspace => {
                name.pop();
            }
            _ => {}
        }
    }
}

/// 預設名稱:先用使用者剛打的字(他的習慣就是打這個),不行才用目錄名;都不能用
/// 就留白讓他自己取。
fn suggest(store: &KeyStore, query: &str, target: &Path, lang: Lang) -> String {
    let folder = target.file_name().and_then(|n| n.to_str()).unwrap_or("");
    [query, folder]
        .into_iter()
        .find(|name| problem_with(store, name, lang).is_none())
        .unwrap_or("")
        .to_string()
}

/// 這個名稱為什麼不能用;`None` = 可以。擋的都是「建了也永遠用不到」或「會蓋掉
/// 別的 link」的名稱。
fn problem_with(store: &KeyStore, name: &str, lang: Lang) -> Option<String> {
    // 空字串也算「全部是點」
    if name.chars().all(|c| c == '.')
        || name.starts_with('-')
        || name.contains(|c: char| c == '/' || c.is_whitespace())
    {
        return Some(
            lang.pick(
                "a name can't be empty or only dots, contain spaces or /, or start with -",
                "名稱不能是空的或只有點、不能有空白或 /、不能以 - 開頭",
            )
            .to_string(),
        );
    }
    if is_command(name) {
        return Some(match lang {
            Lang::En => format!("'{name}' is a gd command, pick another name"),
            Lang::Zh => format!("「{name}」是 gd 的指令，換一個名稱"),
        });
    }
    store.get_link(name).map(|path| {
        let place = display_with_tilde(&path);
        match lang {
            Lang::En => format!("'{name}' already points to {place}, pick another name"),
            Lang::Zh => format!("「{name}」已經指到 {place}，換一個名稱"),
        }
    })
}

/// `gd <name>` 會被當成子指令的字。直接問 clap,不另外維護一份清單。
fn is_command(name: &str) -> bool {
    matches!(name, "help" | "version")
        || Cli::command().get_subcommands().any(|c| c.get_name() == name)
}

/// 剛按下 Enter 的人常常直接接著打下一個指令,這時跳出問題會把 `python` 的 y 當成
/// 「要」。所以先等一小段安靜時間,期間有按鍵就這次不問(次數還在,下次再問)。
/// 只 poll、不讀:那些按鍵原封不動留給 shell。
///
/// 後面的 `event::poll` 查的是 crossterm 自己的佇列:剛用過選單的話,跟著 Enter 一起
/// 進來的按鍵已經被它讀走,從 tty 看不到。
fn is_typing(tty: &File) -> bool {
    let mut fd = libc::pollfd {
        fd: tty.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let waiting = unsafe { libc::poll(&mut fd, 1, QUIET_MS) > 0 };
    waiting || event::poll(Duration::ZERO).unwrap_or(false)
}

/// `cd foo && make &` 這種背景工作一改終端機設定就會被系統暫停(SIGTTOU),後面的
/// 指令跟著卡住。所以不在前景就不問,次數還在,下次再問。
fn in_foreground(tty: &File) -> bool {
    unsafe { libc::tcgetpgrp(tty.as_raw_fd()) == libc::getpgrp() }
}

fn read_key() -> io::Result<KeyEvent> {
    loop {
        if let Event::Key(key) = event::read()? {
            return Ok(key);
        }
    }
}

fn is_ctrl(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
}

/// 不管從哪條路離開(包括 `?`),都把終端機還原。
struct RawMode;

impl RawMode {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_store(tag: &str, test: impl FnOnce(&mut KeyStore, &Path)) {
        let dir = std::env::temp_dir().join(format!("gd-offer-{tag}-{}", std::process::id()));
        let mut store = KeyStore::open(Some(&dir)).unwrap();
        test(&mut store, &dir);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn dots_root_and_home_are_never_offered() {
        let dir = Path::new("/srv/app");
        for query in ["..", ".", "/", "../..", "./", ""] {
            assert!(!worth_linking(query, dir), "{query:?}");
        }
        assert!(worth_linking("app", dir));
        assert!(worth_linking("../app", dir));
        if let Some(home) = dirs::home_dir() {
            assert!(!worth_linking("anything", &home));
        }
    }

    #[test]
    fn names_that_could_never_work_are_refused() {
        with_store("names", |store, dir| {
            store.add_link("taken", dir).unwrap();
            for bad in ["", "..", "a b", "a/b", "-x", "config", "jump", "help", "taken"] {
                assert!(problem_with(store, bad, Lang::En).is_some(), "{bad:?}");
            }
            for good in ["lab", "下載", ".config", "update"] {
                assert!(problem_with(store, good, Lang::En).is_none(), "{good:?}");
            }
        });
    }

    #[test]
    fn suggests_what_was_typed_then_the_folder_name() {
        with_store("suggest", |store, dir| {
            let lab4 = Path::new("/srv/lab4");
            assert_eq!(suggest(store, "lab", lab4, Lang::En), "lab");
            assert_eq!(suggest(store, "/srv/lab4", lab4, Lang::En), "lab4");
            store.add_link("lab", dir).unwrap();
            assert_eq!(suggest(store, "lab", lab4, Lang::En), "lab4");
            assert_eq!(suggest(store, "one up", Path::new("/srv/one up"), Lang::En), "");
        });
    }
}
