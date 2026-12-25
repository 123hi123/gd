#![warn(clippy::pedantic)]
#![allow(
    clippy::module_name_repetitions,
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::must_use_candidate
)]

mod cli;
mod commands;
mod i18n;
mod tui;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Command};
use gd_core::db::KeyStore;
use std::ffi::OsString;

fn main() -> Result<()> {
    let cli = Cli::parse_from(expand_uk(std::env::args_os()));
    if cli.update {
        // clap 的 conflicts_with 管不到 subcommand,自己擋
        if cli.command.is_some() {
            anyhow::bail!("--update takes no subcommand");
        }
        return commands::update::run();
    }
    let data_dir = cli.data_dir.as_deref();

    if !cli.query.is_empty() {
        let query = cli.query.join(" ");
        let mut store = KeyStore::open(data_dir)?;
        return commands::jump::run(&mut store, &query, cli.uk);
    }

    match cli.command {
        Some(Command::Jump { ref query }) => {
            let query_str = query.join(" ");
            let mut store = KeyStore::open(data_dir)?;
            commands::jump::run(&mut store, &query_str, false)
        }
        Some(Command::Hook { ref path }) => {
            let mut store = KeyStore::open(data_dir)?;
            commands::hook::run(&mut store, path)
        }
        Some(Command::Link { ref alias, ref path }) => {
            let mut store = KeyStore::open(data_dir)?;
            commands::link::add(&mut store, alias, path)
        }
        Some(Command::Unlink { ref alias }) => {
            let mut store = KeyStore::open(data_dir)?;
            commands::link::remove(&mut store, alias)
        }
        Some(Command::Config { ref args }) => {
            let mut store = KeyStore::open(data_dir)?;
            commands::config::run(&mut store, args)
        }
        Some(Command::List) => {
            let store = KeyStore::open(data_dir)?;
            commands::list::run(&store, cli.json)
        }
        Some(Command::Clean) => {
            let mut store = KeyStore::open(data_dir)?;
            commands::clean::run(&mut store)
        }
        Some(Command::Export) => {
            let store = KeyStore::open(data_dir)?;
            commands::export::run(&store)
        }
        Some(Command::Init { ref shell }) => {
            commands::init::run(shell.as_deref())
        }
        Some(Command::Doctor) => {
            let store = KeyStore::open(data_dir)?;
            if !commands::doctor::run(&store, data_dir) {
                std::process::exit(1);
            }
            Ok(())
        }
        Some(Command::Setup) => {
            commands::setup::run()
        }
        Some(Command::Boost { ref path, weight }) => {
            let mut store = KeyStore::open(data_dir)?;
            commands::boost::add(&mut store, path.as_ref(), weight)
        }
        Some(Command::Unboost { ref path }) => {
            let mut store = KeyStore::open(data_dir)?;
            commands::boost::remove(&mut store, path)
        }
        None => {
            match dirs::home_dir() {
                Some(home) => {
                    println!("{}", home.display());
                    Ok(())
                }
                None => {
                    eprintln!("gd: cannot determine home directory");
                    std::process::exit(1);
                }
            }
        }
    }
}

/// clap 的短旗標只能是一個字母,`-uk` 會被拆成 `-u -k`,所以解析前先換成 `--uk`。
/// `--` 之後的是字面目錄名,不動。
fn expand_uk(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut literal = false;
    args.into_iter()
        .map(|arg| {
            literal |= arg == "--";
            if !literal && arg == "-uk" {
                "--uk".into()
            } else {
                arg
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(expand_uk(args.iter().map(OsString::from)))
    }

    #[test]
    fn uk_is_one_flag_wherever_it_is_typed() {
        for args in [["gd", "lab", "-uk"], ["gd", "-uk", "lab"]] {
            let cli = parse(&args).unwrap();
            assert!(cli.uk);
            assert_eq!(cli.query, ["lab"]);
        }
        assert!(!parse(&["gd", "lab"]).unwrap().uk);
    }

    #[test]
    fn uk_after_double_dash_is_a_directory_name() {
        let cli = parse(&["gd", "--", "-uk"]).unwrap();
        assert!(!cli.uk);
        assert_eq!(cli.query, ["-uk"]);
    }

    #[test]
    fn uk_without_a_key_is_an_error() {
        assert!(parse(&["gd", "-uk"]).is_err());
    }
}
